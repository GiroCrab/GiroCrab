import Foundation
import GiroCrabCore
#if canImport(UserNotifications)
@preconcurrency import UserNotifications
#endif
#if os(macOS)
import CoreGraphics
#endif

/// PSD2 (Enable Banking) consents: expiry display, scheduled background
/// syncs while the app runs, and a notification before a consent expires.
enum ConsentStage: Equatable {
    case none          // no stored consent
    case valid         // more than `warnDays` left
    case expiringSoon  // within `warnDays`
    case expired
}

enum PSD2Consent {
    /// Badge in the connection view from this many days before expiry.
    static let warnDays = 14
    /// System notification from this many days before expiry.
    static let notifyDays = 7

    /// `valid_until` as stored by the connector (RFC 3339, optional fraction).
    static func parse(_ s: String?) -> Date? {
        guard let s, !s.isEmpty else { return nil }
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let d = f.date(from: s) { return d }
        f.formatOptions = [.withInternetDateTime]
        return f.date(from: s)
    }

    /// Whole days left (negative once expired).
    static func daysLeft(until end: Date, now: Date = Date()) -> Int {
        Int((end.timeIntervalSince(now) / 86_400).rounded(.down))
    }

    static func stage(until end: Date?, now: Date = Date(), warnDays: Int = warnDays) -> ConsentStage {
        guard let end else { return .none }
        if end <= now { return .expired }
        return daysLeft(until: end, now: now) < warnDays ? .expiringSoon : .valid
    }

    /// A scheduled sync may run: setting on, consent still valid (it must
    /// never pop up a bank login), and the last sync at least `hours` ago –
    /// manual syncs reset the clock, so the bank's daily limit is respected.
    static func autoSyncDue(lastSyncUnix: Int64?, consentEnd: Date?, hours: Int, now: Date = Date()) -> Bool {
        guard hours > 0, let consentEnd, consentEnd > now else { return false }
        guard let last = lastSyncUnix else { return true }
        return now.timeIntervalSince1970 - TimeInterval(last) >= TimeInterval(hours) * 3600
    }
}

extension AppModel {
    // MARK: consent per connection

    func consentEnd(_ connection: BankConnection) -> Date? {
        guard connection.connector == .enableBanking else { return nil }
        return PSD2Consent.parse(connectionStatus(connection.id)?.consentValidUntil)
    }

    /// "Neu verbinden …": drop the stored consent and start a new one (the bank's
    /// login opens). Accounts and bookings stay; accounts the new consent no
    /// longer includes are marked "Zugriff entzogen" by the sync.
    func reconnect(_ connection: BankConnection) {
        guard let vault else { return }
        do {
            try vault.clearConnectionSession(connectionId: connection.id)
        } catch {
            errorMessage = describe(error)
            return
        }
        requestFullSync(connections.first { $0.id == connection.id } ?? connection)
    }

    // MARK: scheduled sync

    /// Read only the legacy preference for connections without their own schedule.
    private var inheritedAutoSyncHours: Int {
        let stored = AppDefaults.store.object(forKey: AutoSync.hoursKey) as? Int
        let oldVaultValue = settingEntry("sync.psd2_auto_hours")?.value.trimmingCharacters(in: .whitespaces)
        return AutoSync.hours(stored: stored ?? oldVaultValue.flatMap { Int($0) })
    }

    func supportsSyncSchedule(_ connection: BankConnection) -> Bool {
        !usesPortal(connection) && !usesFileImport(connection)
    }

    func syncSchedule(_ id: Int64) -> Int {
        if let hours = Int(revealSetting(AutoSync.scheduleKey(id))), hours >= AutoSync.never {
            return hours
        }
        return inheritedAutoSyncHours
    }

    @discardableResult
    func setSyncSchedule(_ id: Int64, _ hours: Int) -> Bool {
        guard let vault, connections.contains(where: { $0.id == id && supportsSyncSchedule($0) }) else { return false }
        do {
            try vault.setSetting(key: AutoSync.scheduleKey(id), value: String(hours))
            return true
        } catch {
            errorMessage = describe(error)
            return false
        }
    }

    var hasScheduledBankSync: Bool {
        !isDemo && connections.contains {
            !$0.allAccountsArchived && supportsSyncSchedule($0) && syncSchedule($0.id) > 0
        }
    }

    /// Why the automatic fetch of this connection is not running although an
    /// interval is set (#1997); nil when nothing blocks it. The consent state
    /// itself is shown separately in the connection view (`consentRows`).
    func autoSyncHint(_ connection: BankConnection, now: Date = Date()) -> String? {
        guard !connection.allAccountsArchived, supportsSyncSchedule(connection),
              syncSchedule(connection.id) > 0 else { return nil }
        // Logins without their own secret (Bitcoin Core) are not blocked by a
        // missing PIN; the hint would only mislead there.
        let needsSecret = !(bankCatalog().first { $0.kind == connection.connector }?.secretLabel.hasPrefix("(") ?? false)
        if needsSecret, let status = connectionStatus(connection.id), !status.hasPin, !status.hasSession {
            return String(localized: "Der automatische Abruf braucht die gespeicherte PIN. Ohne sie ruft GiroCrab diese Verbindung nur manuell ab.")
        }
        if AutoSync.scaBackOffActive(connectionID: connection.id, defaults: AppDefaults.store, now: now) {
            return String(localized: "Diese Bank verlangt für den Abruf eine Freigabe in der Banking-App, die ein Abruf im Hintergrund nicht geben kann. GiroCrab versucht den automatischen Abruf für diese Verbindung deshalb nur noch einmal am Tag; einen selbst gestarteten Abruf gib in der App frei.")
        }
        return nil
    }

    func startAutoSync() {
        autoSyncTask?.cancel()
        guard !isDemo else { return }
        #if os(macOS)
        observeScreenLock()
        #endif
        autoSyncTask = Task { [weak self] in
            // let the launch / unlock settle first
            try? await Task.sleep(nanoseconds: 60 * 1_000_000_000)
            while !Task.isCancelled {
                self?.autoSyncTick()
                self?.checkConsentExpiry()
                try? await Task.sleep(nanoseconds: 15 * 60 * 1_000_000_000)
            }
        }
    }

    func stopAutoSync() {
        autoSyncTask?.cancel()
        autoSyncTask = nil
        scheduledRunClock = nil
    }

    /// Lock state of the Mac's screen (#3641). While locked the schedule only
    /// skips; the unlock starts it anew, so a fetch missed meanwhile is caught
    /// up once after the settling minute, not once per missed slot.
    func screenLockChanged(locked: Bool) {
        guard locked != screenLocked else { return }
        screenLocked = locked
        if !locked, autoSyncTask != nil { startAutoSync() }
    }

    #if os(macOS)
    /// The distributed lock notifications: posted for every lock (menu, hot
    /// corner, ⌃⌘Q, lid), also while the display stays on, unlike
    /// `NSWorkspace.screensDidSleepNotification` (display sleep) or
    /// `sessionDidResignActiveNotification` (only fast user switching).
    /// Delivered immediately: AppKit holds distributed notifications back while
    /// the app is inactive, which it is behind the lock screen. After the
    /// registration the current state is read once (a lock before the first
    /// schedule start, e.g. while the vault loads).
    private func observeScreenLock() {
        guard screenLockObservers.isEmpty else { return }
        let center = DistributedNotificationCenter.default()
        screenLockObservers = [("com.apple.screenIsLocked", true), ("com.apple.screenIsUnlocked", false)].map { name, locked in
            let observer = ScreenLockObserver { [weak self] in self?.screenLockChanged(locked: locked) }
            center.addObserver(observer, selector: #selector(ScreenLockObserver.fire), name: Notification.Name(name),
                               object: nil, suspensionBehavior: .deliverImmediately)
            return observer
        }
        let session = CGSessionCopyCurrentDictionary() as? [String: Any]
        if session?["CGSSessionScreenIsLocked"] as? Bool == true { screenLockChanged(locked: true) }
    }
    #endif

    /// Fetches every due login quietly, one after the other, when nothing else is going on (#1997).
    func autoSyncTick(now: Date = Date()) {
        guard canStartScheduledBankSync else { return }
        // Preserve the legacy periodic refresh of gold prices.
        if inheritedAutoSyncHours > 0 || hasScheduledBankSync { refreshAssetPrices() }
        startNextScheduledFetch(now: now, goesOn: false)
    }

    /// A scheduled fetch is over, however it ended: a login the user asked for meanwhile is next, else
    /// the next due one. After a cancel by the user the rest waits for the next tick.
    func continueAfterScheduledSync() {
        resumeAfterScheduledSync()
        guard let clock = scheduledRunClock else { return }
        startNextScheduledFetch(now: Date(timeIntervalSinceNow: clock), goesOn: true)
    }

    /// `goesOn`: not the first one of this tick. The attempt of each login counts, so none comes again before its
    /// interval has passed, not even in a long run.
    private func startNextScheduledFetch(now: Date, goesOn: Bool) {
        scheduledRunClock = nil
        guard let initialVault = vault, canStartScheduledBankSync else { return }
        // The longest waiting one first: a run can end early (lock, cancel), and the
        // list order would then leave the last ones out again and again (#1997).
        let waiting = connections.sorted { (lastScheduledTouch($0), $0.id) < (lastScheduledTouch($1), $1.id) }
        guard let due = waiting.first(where: { isScheduledSyncDue($0, now: now, beforePolicyCheck: true) }) else { return }
        withFreshBankingPolicy { [self] in
            // The vault or the settings may have changed while the policy refreshed.
            guard vault === initialVault, canStartScheduledBankSync,
                  let current = connections.first(where: { $0.id == due.id }),
                  isScheduledSyncDue(current, now: now) else { return }
            quietSyncConnectionID = current.id
            AppDefaults.store.set(now.timeIntervalSince1970, forKey: AutoSync.attemptKey(current.id))
            // a login that failed earlier in this run stays reported
            autoSyncStatus = AutoSyncStatus(lastRun: now, failureDetail: goesOn ? autoSyncStatus.failureDetail : nil)
            scheduledRunClock = now.timeIntervalSinceNow
            startSync(current, secret: "")
        }
    }

    private var canStartScheduledBankSync: Bool {
        vault != nil && !isDemo && syncingConnectionID == nil && activeChallenge == nil
            && !retiredVaultFetchBarrier
            && !transferBusy && !orderUsesBankDialog && pendingLogin == nil && webLoginConnection == nil
            // a finished sync window waits for "Fertig" and only shows its result (#1997)
            && setupRequest == nil && syncQueue.isEmpty && !syncRunActive
            // a sync asked for in the closing Einstellungen sheet comes first (#1831)
            && afterSettingsDismiss == nil
            // so does one that waits for the banking policy: after this fetch started, "Alle Konten
            // abrufen" and "Ausgewähltes Konto abrufen" would do nothing
            && requestsAwaitingPolicy == 0
            // it would keep the order in this form from being approved
            && !showsOrderSheet
    }

    /// Last fetch or scheduled attempt (Unix seconds, 0 = neither), as `AutoSync.isDue` counts it.
    private func lastScheduledTouch(_ connection: BankConnection) -> Int64 {
        max(connection.lastSyncUnix ?? 0, Int64(AppDefaults.store.double(forKey: AutoSync.attemptKey(connection.id))))
    }

    /// `beforePolicyCheck`: a block for want of an online check does not count yet, since
    /// the check that follows can lift it.
    private func isScheduledSyncDue(_ connection: BankConnection, now: Date, beforePolicyCheck: Bool = false) -> Bool {
        let gate = bankingGate(for: connection)
        guard !connection.allAccountsArchived, supportsSyncSchedule(connection),
              gate == nil || (beforePolicyCheck && gate?.reason == .checkUnavailable) else { return false }
        let hours = syncSchedule(connection.id)
        let attempt = AppDefaults.store.double(forKey: AutoSync.attemptKey(connection.id))
        guard AutoSync.decide(hours: hours, isUnlocked: !screenLocked, lastSyncUnix: connection.lastSyncUnix,
                              lastAttemptUnix: attempt > 0 ? Int64(attempt) : nil, now: now) == .run else { return false }
        // The last scheduled fetch of this login failed on a demanded approval
        // (FinTS TAN / app approval, #1997): retrying at every interval would
        // only log into the bank again, so it waits a day.
        guard !AutoSync.scaBackOffActive(connectionID: connection.id, defaults: AppDefaults.store, now: now) else { return false }
        // A scheduled fetch can only start with a current consent, PIN or session.
        if connection.connector == .enableBanking {
            return consentEnd(connection).map { $0 > now } ?? false
        }
        guard let status = connectionStatus(connection.id), status.hasPin || status.hasSession else { return false }
        return missingSettings(for: connection).isEmpty
    }

    // MARK: expiry notification

    /// Posts one system notification per consent when it expires within
    /// `notifyDays`, and one when it has expired.
    func checkConsentExpiry(now: Date = Date()) {
        guard !isDemo else { return }
        for c in connections where c.connector == .enableBanking {
            guard let raw = connectionStatus(c.id)?.consentValidUntil, let end = PSD2Consent.parse(raw) else { continue }
            let stage = PSD2Consent.stage(until: end, now: now, warnDays: PSD2Consent.notifyDays)
            guard stage == .expiringSoon || stage == .expired else { continue }
            let key = "consentNotice.\(c.id).\(raw).\(stage == .expired ? "expired" : "soon")"
            guard !AppDefaults.store.bool(forKey: key) else { continue }
            AppDefaults.store.set(true, forKey: key)
            let body = stage == .expired
                ? String(localized: "Die PSD2-Zustimmung für \(c.displayName) ist abgelaufen. Bitte in GiroCrab neu verbinden.")
                : String(localized: "Die PSD2-Zustimmung für \(c.displayName) läuft in \(max(0, PSD2Consent.daysLeft(until: end, now: now))) Tagen ab. Bitte in GiroCrab neu verbinden.")
            postNotification(title: String(localized: "Bankzugang erneuern"), body: body)
            toast = body
        }
    }

    private func postNotification(title: String, body: String) {
        #if canImport(UserNotifications)
        // Only inside a real app bundle (not `swift run` / unit tests).
        guard Bundle.main.bundleURL.pathExtension == "app" else { return }
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { granted, _ in
            guard granted else { return }
            let content = UNMutableNotificationContent()
            content.title = title
            content.body = body
            UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil))
        }
        #endif
    }

    // MARK: sync notice

    /// Toast text after a sync: bookings plus accounts that appeared or lost access, and
    /// a pointer to the log when parts failed (#1083; the texts name accounts, so not here)
    /// and the core's advice for it, which names none (#1627).
    func syncNotice(_ connection: BankConnection, _ s: SyncSummary) -> String {
        ([String(localized: "\(connection.displayName): \(s.transactionsImported) neue Buchungen, \(s.transactionsCategorized) kategorisiert")]
            + syncNoticeDetails(s)).joined(separator: " · ")
    }

    /// What a sync notice says besides the bookings (also a row of the sync window).
    func syncNoticeDetails(_ s: SyncSummary) -> [String] {
        var parts: [String] = []
        if !s.newAccounts.isEmpty {
            parts.append(String(localized: "Neue Konten: \(s.newAccounts.joined(separator: ", "))"))
        }
        if !s.revokedAccounts.isEmpty {
            parts.append(String(localized: "Kein Zugriff mehr: \(s.revokedAccounts.joined(separator: ", "))"))
        }
        if !s.warnings.isEmpty {
            #if os(macOS)
            parts.append(String(localized: "Nicht alles abgerufen, Details im Abruf-Protokoll"))
            #else
            parts.append(String(localized: "Nicht alles abgerufen"))
            #endif
        }
        parts.append(contentsOf: s.hints)
        return parts
    }
}

#if os(macOS)
/// Target of a selector-based observer (only that API takes a suspension behaviour).
private final class ScreenLockObserver: NSObject {
    private let action: @MainActor () -> Void
    init(_ action: @escaping @MainActor () -> Void) { self.action = action }
    @objc func fire() { Task { @MainActor [action] in action() } }
}
#endif
