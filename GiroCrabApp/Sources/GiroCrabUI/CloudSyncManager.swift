import Foundation
import Observation
import SwiftUI
import GiroCrabCore
#if os(iOS)
import UIKit
#endif

@Observable @MainActor
public final class CloudSyncManager {
    public static let shared = CloudSyncManager()

    public enum Location: String { case container, folder }

    private enum K {
        static let enabled = "girocrab.sync.enabled"
        static let location = "girocrab.sync.location"
        static let bookmark = "girocrab.sync.bookmark"
        static let chosen = "girocrab.sync.folderChosen"
        static let last = "girocrab.sync.last"
        static let stats = "girocrab.sync.stats"
        static let seen = "girocrab.sync.seen"
        static let failed = "girocrab.sync.failed"
        static let migrated = "girocrab.sync.folderMigrated"
        static let migratedHashes = "girocrab.sync.folderMigratedHashes"
    }
    /// Legacy plaintext key file of v0.4.0. Never written anymore; removed on sync.
    private let legacyKeyFileName = "tresor.key"
    /// A throw-away run never syncs: it starts with the sync off and keeps the switch and a picked folder to itself.
    private let defaults: UserDefaults = VaultKeyManager.isThrowAwayRun ? InMemoryDefaults() : AppDefaults.store
    /// Modification date of each peer snapshot when it was last merged.
    @ObservationIgnored private var seen: [String: Double]
    /// Same for peers this vault's key didn't open (not retried until they change).
    @ObservationIgnored private var failed: [String: Double]
    @ObservationIgnored private var cachedDeviceID: String?
    @ObservationIgnored private var folderOverride: URL?
    /// The picked-folder error last shown (#1703), cleared once the folder is usable again.
    @ObservationIgnored private var pickedFolderError: String?
    /// Counts the failures a manual sync showed, so an automatic run that ends later leaves them on screen.
    @ObservationIgnored private var manualFailures = 0

    public var isEnabled: Bool {
        didSet {
            defaults.set(isEnabled, forKey: K.enabled)
            if !isEnabled { stopAutoSync() }
            #if os(macOS)
            if isEnabled && folderName == nil {
                ensureDefaultMacICloudFolder()
            }
            #endif
        }
    }
    public var location: Location { didSet { defaults.set(location.rawValue, forKey: K.location) } }
    public private(set) var folderName: String?
    /// "GiroCrab" in iCloud Drive holds foreign files: the previous folder keeps being used.
    public private(set) var folderNotice = false
    /// Another device still writes into the old folder after the migration (older app version).
    public private(set) var legacyFolderWritten = false
    /// iOS: the chosen folder is the former one; choosing "GiroCrab" again joins the new folder.
    public private(set) var repickFolderHint = false
    /// macOS: both folders hold a vault; the previous one stays in use.
    public private(set) var folderBothVaults = false

    /// Whether this app copied the data to "GiroCrab" (set at migration).
    static var migratedByThisApp: Bool { AppDefaults.store.object(forKey: K.migrated) != nil }
    public private(set) var lastSync: Date?
    public private(set) var lastStats: String?
    public private(set) var isSyncing = false
    public private(set) var lastError: String?
    /// What to tell the user while this device's clock is wrong (`clock_warning` in the core).
    public private(set) var clockNote: String?
    public private(set) var keyMismatch = false
    /// The last merge read at least one snapshot of another device.
    public private(set) var lastMergeFoundSnapshot = false
    /// The user picked the sync folder („Ordner wählen …“): it beats the app's
    /// own iCloud container, so a device with a container can join a device
    /// without one, e.g. the iPhone a Mac that syncs via iCloud Drive (#484).
    public private(set) var folderChosen = false
    /// The sync folder can't be read (macOS: no permission for iCloud Drive yet).
    public private(set) var folderAccessDenied = false

    init() {
        isEnabled = defaults.bool(forKey: K.enabled)
        folderChosen = defaults.bool(forKey: K.chosen)
        location = .folder
        lastSync = defaults.object(forKey: K.last) as? Date
        lastStats = defaults.string(forKey: K.stats)
        seen = defaults.dictionary(forKey: K.seen) as? [String: Double] ?? [:]
        failed = defaults.dictionary(forKey: K.failed) as? [String: Double] ?? [:]
        let stored = storedFolder()
        var bookmarked: URL?
        if case .resolved(let url) = stored { bookmarked = url }
        #if os(macOS)
        let legacyBookmark = bookmarked?.lastPathComponent == ICloudFolderMigration.legacyFolderName
        #else
        let legacyBookmark = false
        #endif
        if case .unreachable(let last) = stored {
            // The picked folder doesn't resolve right now (e.g. iCloud Drive not ready at
            // launch): keep it, never bind another folder instead (#1703). The first sync
            // that still can't reach it says so.
            folderName = last.map(ICloudFolderMigration.displayName(for:)) ?? String(localized: "Gewählter Ordner")
        } else if let url = bookmarked, !(isEnabled && legacyBookmark) {
            folderName = ICloudFolderMigration.displayName(for: url)
            #if os(iOS)
            // iOS only sees the picked folder, not its siblings: it cannot migrate by itself.
            repickFolderHint = isEnabled && Self.folderWasMoved(url)
            #endif
        } else if isEnabled {
            // Only touch iCloud Drive when the user has actually enabled sync.
            #if os(macOS)
            ensureDefaultMacICloudFolder()
            #endif
        }
    }

    /// Whether this build has its own iCloud container (iCloud entitlement).
    public private(set) var containerAvailable = false
    @ObservationIgnored private var containerLookup: Task<URL?, Never>?

    #if os(macOS)
    /// Tests: stands in for iCloud Drive. Does not lift the guard below.
    @ObservationIgnored var cloudDocsForTesting: URL?

    private var defaultMacICloudURL: URL? {
        // `resolve` creates or migrates the folder: in a test run that is the developer's own (#4117).
        guard !AppModel.runningUnitTests, !VaultKeyManager.keychainBypassed else { return nil }
        let cloudDocs = cloudDocsForTesting ?? Self.cloudDocsURL
        guard FileManager.default.fileExists(atPath: cloudDocs.path) else { return nil }
        // Only reached once sync is enabled (init / isEnabled / sync call it gated).
        let r = ICloudFolderMigration.resolve(cloudDocs: cloudDocs, migratedByThisApp: defaults.object(forKey: K.migrated) != nil)
        if folderBothVaults != r.bothHaveVault { folderBothVaults = r.bothHaveVault }
        if r.didMigrate {
            defaults.set(r.legacyHashes, forKey: K.migratedHashes)
            defaults.set(Date(), forKey: K.migrated)
        }
        if folderNotice != r.conflict { folderNotice = r.conflict }
        return r.url
    }

    private static var cloudDocsURL: URL {
        FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Mobile Documents/com~apple~CloudDocs", isDirectory: true)
    }

    private func ensureDefaultMacICloudFolder() {
        if let dir = defaultMacICloudURL {
            _ = try? setFolder(dir)
            folderName = "iCloud Drive / " + ICloudFolderMigration.displayName(for: dir)
        }
    }
    #endif

    /// Looks (read-only) for writes into the old folder after the migration.
    public func refreshLegacyNotice() async {
        #if os(macOS)
        guard isEnabled, let since = defaults.object(forKey: K.migrated) as? Date else {
            legacyFolderWritten = false
            return
        }
        let docs = Self.cloudDocsURL
        let hashes = defaults.dictionary(forKey: K.migratedHashes) as? [String: String] ?? [:]
        legacyFolderWritten = await Task.detached {
            ICloudFolderMigration.legacyChanged(cloudDocs: docs, since: since, hashes: hashes)
        }.value
        #endif
    }

    /// iOS: whether the marker lies in the (security-scoped) folder `url`.
    nonisolated static func folderWasMoved(_ url: URL) -> Bool {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        return ICloudFolderMigration.hasMovedMarker(in: url)
    }

    /// `chosen`: picked by the user, see `folderChosen`.
    public func setFolder(_ url: URL, chosen: Bool = false) throws {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        #if os(macOS)
        // A folder picked in the open panel: keep the user's grant across launches.
        let scopedData = try? url.bookmarkData(options: [.withSecurityScope], includingResourceValuesForKeys: nil, relativeTo: nil)
        #else
        let scopedData: Data? = nil
        #endif
        if let data = scopedData ?? (try? url.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil)) {
            defaults.set(data, forKey: K.bookmark)
        }
        folderName = ICloudFolderMigration.displayName(for: url)
        #if os(iOS)
        repickFolderHint = ICloudFolderMigration.hasMovedMarker(in: url)
        #else
        repickFolderHint = false
        #endif
        location = .folder
        lastError = nil
        pickedFolderError = nil
        folderAccessDenied = false
        if chosen {
            folderChosen = true
            defaults.set(true, forKey: K.chosen)
        }
    }

    /// Back from a chosen folder to the app's own iCloud container (or, without
    /// one, to the default folder).
    public func useContainerAgain() {
        folderChosen = false
        defaults.removeObject(forKey: K.chosen)
        defaults.removeObject(forKey: K.bookmark)
        folderName = nil
        lastError = nil
        pickedFolderError = nil
        folderAccessDenied = false
    }

    /// Returns once no `sync` is running. `sync` returns at once while another
    /// one runs; a caller that reads its result (`lastMergeFoundSnapshot`,
    /// `lastError`) waits here first (#1503). Main actor: the next `sync` call
    /// right after this starts before any other can.
    public func waitUntilIdle() async {
        while isSyncing { do { try await Task.sleep(for: .milliseconds(100)) } catch { return } }
    }

    /// Merges the other devices' snapshots into `vault`, then writes this
    /// device's own snapshot. Uses the open vault's key: no keychain prompt.
    /// - Parameters:
    ///   - remoteKey: key pasted from another device, for snapshots this
    ///     vault's key doesn't open.
    ///   - mergeOnly: merge but don't write (used while adopting a pasted key).
    ///   - onStart: runs once this sync holds `isSyncing`, before any work.
    /// - Returns: false when it did not run (dev bypass, another sync running).
    @discardableResult
    public func sync(
        vault: Vault, remoteKey: Data? = nil, mergeOnly: Bool = false,
        onStart: (@MainActor () -> Void)? = nil
    ) async -> Bool {
        // Dev bypass (`tresor-dev.girocrab`, throw-away key): never write into the user's iCloud folder.
        guard !VaultKeyManager.keychainBypassed else { return false }
        guard !isSyncing else { return false }
        isSyncing = true; lastError = nil; pickedFolderError = nil; keyMismatch = false; folderAccessDenied = false
        defer { isSyncing = false }
        onStart?()
        do {
            let dir: URL
            let release: () -> Void
            do {
                (dir, release) = try await syncDirectory()
            } catch {
                await Self.recordFolderFailure(error)
                throw error
            }
            defer { release() }
            let folder = SyncFolder(dir: dir, deviceID: deviceID)
            let legacyKeyFile = dir.appendingPathComponent(legacyKeyFileName)
            let seen = self.seen
            let (result, written) = try await Task.detached { () throws -> (SyncMergeResult, SyncWrite) in
                // Security: never leave the raw vault key next to the vault in iCloud Drive.
                if let e = folder.accessError() {
                    AppLog.recordSyncFailure(.openFolder, e)
                    throw Self.folderAccessError(dir, e)
                }
                Self.removeLegacyKeyFile(legacyKeyFile)
                // Someone is waiting for this sync: give iCloud time to download.
                folder.waitForDownloads(timeout: 30)
                let r = folder.merge(vault: vault, peers: folder.peers(), remoteKey: remoteKey)
                for failure in r.failures { AppLog.shared.record(event: failure) }
                let w = mergeOnly ? SyncWrite() : try AppLog.recordingSyncFailure(of: .writeSnapshot) {
                    try folder.write(vault: vault, merged: seen.merging(r.seen) { $1 })
                }
                return (r, w)
            }.value
            record(result, written)
            // Counted here, not in `record`: an automatic merge calls `record` too.
            if result.keyMismatch || !result.errors.isEmpty { manualFailures += 1 }
            if let note = Self.skippedWriteNote(mergeOnly: mergeOnly, wrote: written.wrote, merged: !result.stats.isEmpty) {
                lastStats = note
                defaults.set(note, forKey: K.stats)
            }
            await refreshLegacyNotice()
            #if os(iOS)
            if location == .folder { repickFolderHint = ICloudFolderMigration.hasMovedMarker(in: dir) }
            #endif
        } catch {
            lastError = error.localizedDescription
            folderAccessDenied = Self.isFolderAccessError(error)
            // Cleared by the next run that can read the folder (#1703).
            pickedFolderError = folderChosen && Self.isPickedFolderError(error) ? lastError : nil
            manualFailures += 1
        }
        return true
    }

    /// Stores what a merge did: last sync time and summary, the peers'
    /// modification dates, a key mismatch or per-file errors.
    private func record(_ result: SyncMergeResult, _ written: SyncWrite = SyncWrite()) {
        lastMergeFoundSnapshot = !result.stats.isEmpty
        seen.merge(result.seen) { $1 }
        if let m = written.legacyModified { seen[SyncFolder.legacyName] = m }
        failed.merge(result.failed) { $1 }
        for name in result.seen.keys { failed[name] = nil }
        defaults.set(seen, forKey: K.seen)
        defaults.set(failed, forKey: K.failed)
        let note = clockWarning()
        if clockNote != note { clockNote = note }
        lastSync = Date()
        defaults.set(lastSync, forKey: K.last)
        if result.stats.isEmpty {
            lastStats = Self.writtenText(location)
        } else {
            let added = result.stats.reduce(UInt32(0)) { $0 + $1.bookingsAdded }
            let updated = result.stats.reduce(UInt32(0)) { $0 + $1.bookingsUpdated }
            let accounts = result.stats.reduce(UInt32(0)) { $0 + $1.accountsAdded }
            lastStats = String(localized: "\(added) neue / \(updated) aktualisierte Buchungen, \(accounts) Konten")
        }
        defaults.set(lastStats, forKey: K.stats)
        if result.keyMismatch {
            keyMismatch = true
            lastError = Self.keyMismatchError.localizedDescription
        } else if !result.errors.isEmpty {
            lastError = result.errors.joined(separator: "\n")
        }
    }

    /// Text for a sync that merged nothing and wrote nothing: `SyncFolder.write`
    /// skips a vault that never had an account, so the folder stays empty (#1703).
    /// nil when something was written or merged, or for a merge-only run.
    nonisolated static func skippedWriteNote(mergeOnly: Bool, wrote: Bool, merged: Bool) -> String? {
        guard !mergeOnly, !wrote, !merged else { return nil }
        return String(localized: "Noch nichts in iCloud gespeichert: Der Tresor wird erst synchronisiert, sobald er ein Konto enthält.")
    }

    /// Status after an automatic run whose poll went through `record`: a run
    /// that neither wrote nor merged anything (key mismatch, unreadable peer)
    /// keeps the previous text, e.g. the note from `skippedWriteNote`, instead
    /// of claiming „aktualisiert“ (#1703).
    nonisolated static func pollStats(previous: String?, recorded: String?, merged: Bool, wrote: Bool) -> String? {
        merged || wrote ? recorded : previous
    }

    /// The error an automatic run leaves on screen (#2131): a manual sync that
    /// failed while the run was going keeps its message (`shown`); otherwise the
    /// run's own result (`run`, nil clears) counts.
    nonisolated static func autoRunError(shown: String?, run: String?, manualFailedDuringRun: Bool) -> String? {
        manualFailedDuringRun ? shown : run
    }

    /// This installation's id in the sync folder's file names.
    private var deviceID: String {
        if let cachedDeviceID { return cachedDeviceID }
        let id = SyncDeviceID.current(defaults: defaults, hardwareID: SyncDeviceID.hardwareID())
        cachedDeviceID = id
        return id
    }

    /// Tests point the manager at a temporary folder; nil restores the user's.
    func setFolderForTesting(_ url: URL?) {
        folderOverride = url
    }

    // Automatic sync without its timer, for tests.
    func prepareAutoSyncForTesting(vault: Vault) {
        autoVault = vault
        autoState = AutoSyncState()
        _ = autoState.tick(changeCount: vault.changeCount(), now: Date())
    }

    /// Tests only: awaited inside an automatic run once it holds `inFlight`,
    /// before any work, so a test can keep that run going.
    @ObservationIgnored var testingRunGate: (@MainActor () async -> Void)?

    func runForTesting(write: Bool, poll: Bool) async {
        guard let autoVault else { return }
        await run(vault: autoVault, write: write, poll: poll)
    }

    func flushForTesting() async {
        guard let autoVault else { return }
        await flush(autoVault)
    }

    var isAutoBusy: Bool { autoBusy }

    /// Tests only: whether automatic sync holds a vault.
    var hasAutoVaultForTesting: Bool { autoVault != nil }

    // MARK: automatic sync

    @ObservationIgnored private var autoVault: Vault?
    @ObservationIgnored private var onMerged: (@MainActor () -> Void)?
    @ObservationIgnored private var autoState = AutoSyncState()
    @ObservationIgnored private var autoTask: Task<Void, Never>?
    @ObservationIgnored private var autoBusy = false
    /// The automatic run in progress; a flush waits for it instead of being dropped.
    @ObservationIgnored private var inFlight: Task<Void, Never>?
    /// Pending lock-time flush started by `stopAutoSync(flushing: true)`, so a quick
    /// re-unlock waits for its `Vault` reference to drop before reopening the file.
    @ObservationIgnored private var pendingFlush: Task<Void, Never>?
    @ObservationIgnored private var pendingFlushID = 0

    /// Keeps `vault` in sync while the app runs: writes this device's
    /// snapshot after local changes and merges other devices' snapshots
    /// when they change. `onMerged` runs after a merge that brought changes.
    public func startAutoSync(vault: Vault, onMerged: @escaping @MainActor () -> Void) {
        stopAutoSync()
        guard isEnabled, !VaultKeyManager.keychainBypassed else { return }
        autoVault = vault
        self.onMerged = onMerged
        autoState = AutoSyncState()
        startLoop()
    }

    /// „App zurücksetzen“ (#241): forgets folder, state and bookmark of this device
    /// (the UserDefaults domain is removed right after). Snapshots of other
    /// devices in the folder are left alone.
    public func resetForAppReset() {
        stopAutoSync()
        isEnabled = false
        folderOverride = nil
        folderName = nil
        folderNotice = false
        legacyFolderWritten = false
        repickFolderHint = false
        folderBothVaults = false
        lastSync = nil
        lastStats = nil
        lastError = nil
        pickedFolderError = nil
        keyMismatch = false
        folderChosen = false
        folderAccessDenied = false
        seen = [:]
        failed = [:]
    }

    /// Ends automatic sync; with `flushing`, a pending local change is
    /// written first (e.g. when the vault gets locked).
    public func stopAutoSync(flushing: Bool = false) {
        autoTask?.cancel()
        autoTask = nil
        if flushing, let vault = autoVault {
            let previous = pendingFlush
            pendingFlushID &+= 1
            let id = pendingFlushID
            pendingFlush = Task { [weak self] in
                await previous?.value
                await self?.flush(vault)
                if let self, self.pendingFlushID == id { self.pendingFlush = nil }
            }
        }
        autoVault = nil
        onMerged = nil
    }

    /// Waits for any in-flight flush started by `stopAutoSync(flushing: true)` so the
    /// previous `Vault` handle drops its advisory lock before a new unlock opens the file.
    public func waitForPendingFlush() async {
        while let task = pendingFlush {
            await task.value
        }
    }

    /// The app came to the front or went to the background.
    public func sceneChanged(_ phase: ScenePhase) {
        guard autoVault != nil else { return }
        switch phase {
        case .active:
            autoState.pollSoon()
            if autoTask == nil { startLoop() }
            Task { await autoTick() }
        #if os(iOS)
        case .background:
            // iOS suspends the app: write what's pending, then stop until it's back.
            // The background time covers a run still in progress, too.
            guard let vault = autoVault else { return }
            let background = BackgroundTask(name: "GiroCrab sync")
            autoTask?.cancel()
            autoTask = nil
            Task {
                await flush(vault)
                background.end()
            }
        #endif
        default:
            break
        }
    }

    private func startLoop() {
        autoTask = Task { [weak self] in
            while !Task.isCancelled {
                await self?.autoTick()
                try? await Task.sleep(for: .seconds(5))
            }
        }
    }

    /// The sync after a restore (#1090): waits until no sync (manual or
    /// automatic) runs, then starts its own. The last check and `sync` taking
    /// `isSyncing` run on the main actor without a suspension point in between
    /// (a same-actor call starts synchronously), so no other sync can take the
    /// turn and make `sync` drop this one. `onStart` runs once it started.
    /// - Parameter isCurrent: checked in that same turn; false (the vault was
    ///   locked or swapped while waiting) drops the sync before it writes.
    /// - Returns: false when it did not run (sync switched off or vault no
    ///   longer current while waiting, dev bypass).
    @discardableResult
    public func syncWhenIdle(
        vault: Vault, onStart: (@MainActor () -> Void)? = nil,
        isCurrent: @MainActor () -> Bool = { true }
    ) async -> Bool {
        while true {
            if let running = inFlight {
                await running.value
            } else if isSyncing || autoBusy {
                try? await Task.sleep(for: .milliseconds(100))
            } else {
                guard isEnabled, isCurrent() else { return false }
                return await sync(vault: vault, onStart: onStart)
            }
        }
    }

    private func flush(_ vault: Vault) async {
        while let running = inFlight { await running.value }
        _ = autoState.tick(changeCount: vault.changeCount(), now: Date())
        guard autoState.hasPendingWrite else { return }
        await run(vault: vault, write: true, poll: false)
    }

    private func autoTick() async {
        guard let vault = autoVault, !isSyncing, !autoBusy else { return }
        let actions = autoState.tick(changeCount: vault.changeCount(), now: Date())
        guard !actions.isEmpty else { return }
        await run(vault: vault, write: actions.contains(.write), poll: actions.contains(.poll))
    }

    private func run(vault: Vault, write: Bool, poll: Bool) async {
        guard inFlight == nil else { return }
        // Cleared inside the task, before anyone awaiting it resumes.
        let task = Task {
            if let gate = self.testingRunGate { await gate() }
            await self.perform(vault: vault, write: write, poll: poll)
            self.inFlight = nil
        }
        inFlight = task
        await task.value
    }

    private func perform(vault: Vault, write: Bool, poll: Bool) async {
        guard !autoBusy else { return }
        // Taken before the first suspension: a manual sync failing from here on counts as "during this run".
        let failures = manualFailures
        let dir: URL
        let release: () -> Void
        do {
            (dir, release) = try await syncDirectory()
        } catch {
            // A picked folder that can't be used is shown, not skipped in silence (#1703).
            if Self.isPickedFolderError(error) {
                let message = error.localizedDescription
                if lastError != message { lastError = message }
                pickedFolderError = message
                let denied = Self.isFolderAccessError(error)
                if folderAccessDenied != denied { folderAccessDenied = denied }
                await Self.recordFolderFailure(error)
            }
            return
        }
        autoBusy = true
        defer { autoBusy = false; release() }
        let folder = SyncFolder(dir: dir, deviceID: deviceID)
        let tracked = pickedFolderError
        let unreadable = await Task.detached { () -> Error? in
            let e = folder.accessError()
            if let e { AppLog.recordSyncFailure(.openFolder, e) }
            return e
        }.value
        if let e = unreadable {
            let message = Self.folderAccessError(dir, e).localizedDescription
            if lastError != message { lastError = message }
            if !folderAccessDenied { folderAccessDenied = true }
            if folderChosen { pickedFolderError = message }
            return
        }
        // The picked folder can be read again: its message goes, any other stays (#1703),
        // unless a manual sync failed while this check ran.
        if manualFailures == failures {
            if folderAccessDenied { folderAccessDenied = false }
            if let shown = tracked, pickedFolderError == shown {
                if lastError == shown { lastError = nil }
                pickedFolderError = nil
            }
        }
        let seen = self.seen
        let skip = seen.merging(failed) { $1 }
        let count = vault.changeCount()
        let outcome = await Task.detached { () -> (written: SyncWrite, merge: SyncMergeResult?, error: String?) in
            var written = SyncWrite()
            var error: String?
            if write {
                do {
                    written = try AppLog.recordingSyncFailure(of: .writeSnapshot) {
                        try folder.write(vault: vault, merged: seen)
                    }
                } catch let e { error = e.localizedDescription }
            }
            var merge: SyncMergeResult?
            if poll {
                let changed = folder.changedPeers(seen: skip)
                if !changed.isEmpty {
                    let r = folder.merge(vault: vault, peers: changed, remoteKey: nil)
                    for failure in r.failures { AppLog.shared.record(event: failure) }
                    merge = r
                }
            }
            return (written, merge, error)
        }.value
        if outcome.written.wrote {
            autoState.wrote(changeCount: count)
            if let m = outcome.written.legacyModified {
                self.seen[SyncFolder.legacyName] = m
                defaults.set(self.seen, forKey: K.seen)
            }
            let note = clockWarning()
            if clockNote != note { clockNote = note }
            lastSync = Date()
            defaults.set(lastSync, forKey: K.last)
            // Ein erfolgreiches Schreiben ersetzt den Hinweis „Noch nichts in iCloud gespeichert“.
            // Ein Merge im selben Lauf überschreibt den Text anschließend über `record`.
            lastStats = Self.writtenText(location)
            defaults.set(lastStats, forKey: K.stats)
        }
        // A manual sync that failed while this run was going keeps its message (#2131).
        let manualFailed = manualFailures != failures
        if let error = outcome.error {
            let shown = Self.autoRunError(shown: lastError, run: error, manualFailedDuringRun: manualFailed)
            if lastError != shown { lastError = shown }
        }
        if let merge = outcome.merge {
            autoState.merged(changes: merge.stats.reduce(UInt64(0)) { $0 + $1.changes })
            let cleared = Self.autoRunError(shown: lastError, run: nil, manualFailedDuringRun: manualFailed)
            if lastError != cleared { lastError = cleared }
            let previousError = lastError
            let previousStats = lastStats
            record(merge)
            let shownError = Self.autoRunError(shown: previousError, run: lastError, manualFailedDuringRun: manualFailed)
            if lastError != shownError { lastError = shownError }
            let kept = Self.pollStats(
                previous: previousStats, recorded: lastStats,
                merged: !merge.stats.isEmpty, wrote: outcome.written.wrote
            )
            if kept != lastStats {
                lastStats = kept
                defaults.set(kept, forKey: K.stats)
            }
            // `changes` also counts attached data the counters miss, e.g. a planned payment alone (#1745)
            let changed = merge.stats.contains {
                $0.accountsAdded + $0.categoriesAdded + $0.rulesAdded + $0.bookingsAdded + $0.bookingsUpdated + $0.groupsUpdated > 0 || $0.changes > 0
            }
            if changed { onMerged?() }
        }
    }

    /// Deletes `tresor.key` (and its iCloud placeholder) from the sync folder.
    nonisolated private static func removeLegacyKeyFile(_ keyFile: URL) {
        let fm = FileManager.default
        let placeholder = keyFile.deletingLastPathComponent()
            .appendingPathComponent("." + keyFile.lastPathComponent + ".icloud")
        for url in [keyFile, placeholder] where fm.fileExists(atPath: url.path) {
            try? fm.removeItem(at: url)
        }
    }

    /// The sync folder could not be looked up (`syncDirectory`): into the app log.
    nonisolated private static func recordFolderFailure(_ error: Error) async {
        AppLog.recordSyncFailure(.openFolder, error)
    }

    /// The sync folder can't be read. On macOS that usually means access to
    /// iCloud Drive hasn't been granted, which macOS doesn't always ask for.
    nonisolated private static func folderAccessError(_ dir: URL, _ underlying: Error) -> NSError {
        let name = dir.lastPathComponent
        #if os(macOS)
        let message = String(localized: "GiroCrab darf den Sync-Ordner „\(name)“ nicht lesen. Wählen Sie ihn mit „Ordner wählen …“ aus oder erlauben Sie den Zugriff in den Systemeinstellungen unter Datenschutz & Sicherheit › Dateien und Ordner (iCloud Drive).")
        #else
        let message = String(localized: "GiroCrab kann den Sync-Ordner „\(name)“ nicht lesen. Wählen Sie den Ordner in den Einstellungen unter Sicherheit neu aus.")
        #endif
        return NSError(domain: "CloudSync", code: 4, userInfo: [NSLocalizedDescriptionKey: message, NSUnderlyingErrorKey: underlying])
    }

    nonisolated static func isFolderAccessError(_ error: Error) -> Bool {
        let e = error as NSError
        return e.domain == "CloudSync" && e.code == 4
    }

    /// The picked sync folder doesn't resolve right now (macOS, #1703): iCloud Drive
    /// not ready yet, or the folder was moved or deleted. Not a permission problem.
    nonisolated static func folderUnreachableError(_ dir: URL?) -> NSError {
        let name = dir?.lastPathComponent ?? "…"
        let message = String(localized: "Der gewählte Sync-Ordner „\(name)“ ist gerade nicht erreichbar. GiroCrab versucht es beim nächsten Sync erneut. Wurde der Ordner gelöscht, wählen Sie mit „Ordner wählen …“ einen anderen oder neu angelegten aus.")
        return NSError(domain: "CloudSync", code: 5, userInfo: [NSLocalizedDescriptionKey: message])
    }

    /// An error about the folder the user picked (unreadable or unreachable).
    nonisolated static func isPickedFolderError(_ error: Error) -> Bool {
        let e = error as NSError
        return e.domain == "CloudSync" && (e.code == 4 || e.code == 5)
    }

    nonisolated private static var keyMismatchError: NSError {
        #if os(iOS)
        let message = String(localized: "Der Tresor im Ordner nutzt einen anderen Schlüssel. Aktivieren Sie den iCloud-Schlüsselbund oder fügen Sie den Tresor-Schlüssel von Ihrem anderen Gerät ein (Einstellungen › Sicherheit › Abgleich zwischen Geräten).")
        #else
        let message = String(localized: "Der Tresor im Ordner nutzt einen anderen Schlüssel. Aktivieren Sie den iCloud-Schlüsselbund oder fügen Sie den Tresor-Schlüssel von Ihrem anderen Gerät ein (Einstellungen › Sicherheit › Abgleich zwischen Geräten).")
        #endif
        return NSError(domain: "CloudSync", code: 3, userInfo: [NSLocalizedDescriptionKey: message])
    }

    /// The stored sync folder: none, resolved, or (macOS) kept although it doesn't
    /// resolve right now, with its last known place (#1703).
    private enum StoredFolder {
        case none
        case resolved(URL)
        case unreachable(URL?)
    }

    private func storedFolder() -> StoredFolder {
        guard let data = defaults.data(forKey: K.bookmark) else { return .none }
        var stale = false
        #if os(macOS)
        if let url = try? URL(resolvingBookmarkData: data, options: [.withSecurityScope], relativeTo: nil, bookmarkDataIsStale: &stale) {
            return .resolved(url)
        }
        #endif
        if let url = try? URL(resolvingBookmarkData: data, options: [], relativeTo: nil, bookmarkDataIsStale: &stale) {
            return .resolved(url)
        }
        #if os(macOS)
        if folderChosen {
            // Kept: iCloud Drive may just not be ready yet. Dropping it lost the folder
            // the user picked and bound the default or the old folder instead (#1703).
            let path = URL.resourceValues(forKeys: [.pathKey], fromBookmarkData: data)?.path
            return .unreachable(path.map { URL(fileURLWithPath: $0, isDirectory: true) })
        }
        defaults.removeObject(forKey: K.bookmark)
        return .none
        #else
        defaults.removeObject(forKey: K.bookmark)
        return .none
        #endif
    }


    /// Status after writing, naming the place that was written.
    nonisolated static func writtenText(_ location: Location) -> String {
        location == .container
            ? String(localized: "Tresor in iCloud aktualisiert")
            : String(localized: "Tresor in iCloud Drive aktualisiert")
    }

    /// Where to sync, in this order: a test folder; a folder the user picked
    /// (`folderChosen`); the app's own iCloud container (needs no permission
    /// and is the same on every device with this app); a folder set up before;
    /// the default folder in iCloud Drive.
    nonisolated static func syncLocation(override: URL?, chosen: URL? = nil, container: URL?, bookmark: URL?, fallback: URL?) -> (url: URL, location: Location)? {
        if let override { return (override, .folder) }
        if let chosen { return (chosen, .folder) }
        if let container { return (container, .container) }
        if let bookmark { return (bookmark, .folder) }
        if let fallback { return (fallback, .folder) }
        return nil
    }

    /// The `Documents` folder of the app's iCloud container, or nil when
    /// the build has no iCloud entitlement (ad-hoc builds, CI). Looked up
    /// once, off the main thread: Apple documents the call as blocking.
    private func ubiquityContainer() async -> URL? {
        if containerLookup == nil {
            containerLookup = Task.detached {
                guard let base = FileManager.default.url(forUbiquityContainerIdentifier: nil) else { return nil }
                let docs = base.appendingPathComponent("Documents", isDirectory: true)
                try? FileManager.default.createDirectory(at: docs, withIntermediateDirectories: true)
                return docs
            }
        }
        let url = await containerLookup?.value
        containerAvailable = url != nil
        return url
    }

    private func syncDirectory() async throws -> (URL, () -> Void) {
        let container = folderOverride == nil ? await ubiquityContainer() : nil
        var bookmark: URL?
        var release: () -> Void = {}
        if folderOverride == nil, container == nil || folderChosen {
            switch storedFolder() {
            case .resolved(let url):
                let ok = url.startAccessingSecurityScopedResource()
                bookmark = url
                release = { if ok { url.stopAccessingSecurityScopedResource() } }
                #if os(macOS)
                if !ok && !FileManager.default.isReadableFile(atPath: url.path) {
                    // A picked folder is never swapped for another one (#1703); the
                    // default folder the app set up itself is dropped and set up again.
                    if folderChosen {
                        // Not there (yet): unreachable. There but unreadable: no permission.
                        if !FileManager.default.fileExists(atPath: url.path) { throw Self.folderUnreachableError(url) }
                        throw Self.folderAccessError(url, CocoaError(.fileReadNoPermission))
                    }
                    defaults.removeObject(forKey: K.bookmark)
                    bookmark = nil
                    release = {}
                }
                #endif
            case .unreachable(let last):
                throw Self.folderUnreachableError(last)
            case .none:
                break
            }
        }
        var fallback: URL?
        #if os(macOS)
        if folderOverride == nil, container == nil, bookmark == nil { fallback = defaultMacICloudURL }
        #endif
        guard let choice = Self.syncLocation(override: folderOverride, chosen: folderChosen ? bookmark : nil, container: container, bookmark: bookmark, fallback: fallback) else {
            throw NSError(domain: "CloudSync", code: 2, userInfo: [NSLocalizedDescriptionKey: String(localized: "Bitte einmalig den Ordner „GiroCrab“ in iCloud Drive auswählen.")])
        }
        location = choice.location
        if choice.location == .container {
            folderName = "iCloud (GiroCrab)"
        } else if choice.url == fallback {
            folderName = "iCloud Drive / " + ICloudFolderMigration.displayName(for: choice.url)
        } else if folderChosen, choice.url == bookmark {
            // A picked folder that didn't resolve at launch shows its name once it does.
            folderName = ICloudFolderMigration.displayName(for: choice.url)
        }
        return (choice.url, release)
    }
}

#if os(iOS)
/// Background time for the last write before iOS suspends the app; ended
/// when the write is done or when the time runs out, whichever comes first.
@MainActor
final class BackgroundTask {
    private var id = UIBackgroundTaskIdentifier.invalid

    /// `onExpiration` cuts the work short. The work then ends the task itself and has a second for that.
    init(name: String, onExpiration: (@MainActor () -> Void)? = nil) {
        id = UIApplication.shared.beginBackgroundTask(withName: name) { [weak self] in
            guard let onExpiration else { self?.end(); return }
            onExpiration()
            Task { @MainActor in
                try? await Task.sleep(for: .seconds(1))
                self?.end()
            }
        }
    }

    func end() {
        guard id != .invalid else { return }
        UIApplication.shared.endBackgroundTask(id)
        id = .invalid
    }
}
#endif
