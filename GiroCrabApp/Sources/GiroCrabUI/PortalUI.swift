import SwiftUI
import WebKit
import CryptoKit
import UniformTypeIdentifiers
import GiroCrabCore

// MARK: - Model glue (American Express / Amazon Visa: keyless import)

/// Serialize Visa writes with the vault's lock/swap transition. A write that
/// already started finishes before the transition; queued writes are rejected.
final class VisaPortalWriteGate: @unchecked Sendable {
    private let lock = NSLock()
    private var closed = false

    func run<T>(_ work: () throws -> T) throws -> T {
        lock.lock()
        defer { lock.unlock() }
        guard !closed else { throw CoreError.Database(message: "vault locked") }
        return try work()
    }

    func close() {
        lock.lock()
        closed = true
        lock.unlock()
    }
}

extension AppModel {
    /// Amex / Amazon Visa use the embedded web portal unless the user switched
    /// that card to Enable Banking (PSD2) under "Erweitert" *and* set the
    /// credentials. The credentials alone don't count: they are shared with
    /// PSD2 banks such as C24 and must not move the cards off the web login.
    func usesPortal(_ c: BankConnection) -> Bool {
        if let route = portalWithoutAppLookup(c) { return route }
        let app = connectionEnableBankingApp(c.id)
        return !Self.cardUsesEnableBanking(
            optIn: settingEntry(Self.enableBankingOptInKey(c.connector))?.value,
            hasApp: !(app?.applicationId.isEmpty ?? true),
            hasKey: app?.hasKey ?? false)
    }

    /// Nil for cards whose route depends on their Enable Banking application.
    func portalWithoutAppLookup(_ c: BankConnection) -> Bool? {
        if Self.isMagicDemoLogin(c.loginName) { return false }
        if c.connector == .dab {
            #if os(macOS)
            return !isDemo
            #else
            return false
            #endif
        }
        // FNZ: direct login with the Zugangs-ID + PIN (PIN sheet, "PIN im
        // Tresor speichern"). The browser window with the FNZsecure approval
        // is the fallback, offered in the PIN sheet and on a missing PIN.
        if !isDemo, [.advanzia, .airPlus, .amazonOrders, .quirion, .sharinbox, .axaShareplan, .unionInvestment, .berghausCie, .raisin, .schwaebischHall, .equatePlus, .edenred].contains(c.connector) { return true }
        guard !isDemo, c.connector == .americanExpress || c.connector == .amazonVisa else { return false }
        return nil
    }

    /// Connections fed by an export file the user picks (no login, no sync).
    func usesFileImport(_: BankConnection) -> Bool {
        false
    }

    func importFinpension(_ c: BankConnection, url: URL) {
        guard let pin = pinVault() else { return }
        let ok = url.startAccessingSecurityScopedResource()
        defer { if ok { url.stopAccessingSecurityScopedResource() } }
        let fileName = url.lastPathComponent
        let data: Data
        do {
            data = try Data(contentsOf: url)
        } catch {
            showError(String(localized: "Finpension-Import fehlgeschlagen"), describe(error))
            return
        }
        let id = c.id
        Task {
            do {
                let s = try await pin.run { try $0.importFinpensionExport(connectionId: id, bytes: data) }
                guard isCurrent(pin) else { return }
                toast = String(localized: "\(c.displayName): \(s.transactionsImported) neue Buchungen aus \(fileName)")
                reloadAll()
            } catch where !isCurrent(pin) {
                // Locked or switched vault meanwhile: no error over another vault.
            } catch CoreError.InvalidInput {
                showError(String(localized: "Nichts erkannt"), String(localized: "In \(fileName) wurden keine Finpension-Positionen oder -Buchungen erkannt. Erwartet: CSV oder JSON-Export mit ISIN, Anzahl, Kurs, Marktwert bzw. Datum, Beschreibung, Betrag."))
            } catch {
                showError(String(localized: "Finpension-Import fehlgeschlagen"), describe(error))
            }
        }
    }

    static func enableBankingOptInKey(_ kind: ConnectorKind) -> String {
        kind == .amazonVisa ? "enablebanking.use.amazonvisa" : "enablebanking.use.amex"
    }

    nonisolated static func cardUsesEnableBanking(optIn: String?, hasApp: Bool, hasKey: Bool) -> Bool {
        optIn?.trimmingCharacters(in: .whitespaces) == "1" && hasApp && hasKey
    }

    /// Store bookings, leaving the Visa history obligation pending until close.
    @discardableResult
    func importPortalCapture(_ c: BankConnection, bodies: [String], cardKeys: [String] = [], cards: [PortalCard] = [],
                             domRowsJSON: String, visaHistory: VisaPortalHistory? = nil,
                             visaPin: VaultPin? = nil, visaComplete: Bool = false)
        async -> (stored: Bool, allStored: Bool, completion: VisaPortalCompletion?, unlistedHolds: [PortalHold]) {
        guard let vault else { return (false, false, nil, []) }
        do {
            let s: SyncSummary
            var completion: VisaPortalCompletion?
            var unlistedHolds: [PortalHold] = []
            if c.connector == .amazonVisa {
                guard let target = visaHistory, let pin = visaPin, isCurrent(pin) else {
                    return (false, false, nil, [])
                }
                // Core logs this attempt, including an import error. Notify only
                // the same vault generation, including after unlocking again.
                let revision = vaultRevision
                defer {
                    if isCurrent(pin), revision == vaultRevision { syncLogVersion += 1 }
                }
                let id = c.id
                let gate = visaPortalWriteGate
                let result = try await pin.run { vault in
                    try gate.run {
                        try vault.importAmazonVisaPortalCapture(connectionId: id, jsonBodies: bodies,
                            cardKeys: cardKeys, cards: cards, domRowsJson: domRowsJSON,
                            target: target, complete: visaComplete)
                    }
                }
                // A committed write is not a failure. Never publish its result
                // or complete history through a pin that is no longer active.
                guard isCurrent(pin), revision == vaultRevision else {
                    // The single Core log row remains partial. Never write to
                    // the retired vault again merely to report this outcome.
                    AppModel.debugLog("portal import: vault changed after committed Visa import")
                    return (true, false, nil, [])
                }
                s = result.summary
                completion = result.completion
                unlistedHolds = result.unlistedHolds
            } else {
                s = try vault.importPortalCaptureCards(connectionId: c.id, jsonBodies: bodies, cardKeys: cardKeys,
                                                       cards: cards, domRowsJson: domRowsJSON)
            }
            toast = String(localized: "\(c.displayName): \(s.transactionsImported) neue Buchungen, \(s.transactionsCategorized) kategorisiert")
                + Self.skippedArchivedNote(s)
            reloadAll()
            // several cards behind one login (#243): new ones wait for the choice
            checkPendingAccountSelection()
            let allStored = s.accountsUpdated > 0 && s.warnings.isEmpty
                && s.transactionsSkippedArchived == 0 && s.newAccounts.isEmpty
            return (true, allStored, completion, unlistedHolds)
        } catch {
            AppModel.debugLog("portal import failed: \(describe(error))")
            return (false, false, nil, [])
        }
    }

    /// Amex / Amazon Visa: statement PDFs of the card the portal shows, the ones not stored
    /// yet, downloaded in the signed-in page: at most 24 from the last two years, or with
    /// `all` every one the portal offers. Returns how many were added and how many could
    /// not be fetched or stored (`failed` > 0 also when the statement list itself could
    /// not be read).
    func importPortalStatementPDFs(_ c: BankConnection, browser: PortalBrowser, all: Bool = false)
        async -> (added: Int, failed: Int) {
        // one vault for the whole job: a vault switched meanwhile gets nothing
        guard let pin = pinVault() else { return (0, 0) }
        let id = c.id
        let gate = c.connector == .amazonVisa ? visaPortalWriteGate : nil
        let since = all ? "" : DateText.iso(Calendar.current.date(byAdding: .month, value: -24, to: Date()) ?? Date())
        // closing dates the card has already: the portal's statement ids change with every login
        let known: (String, String) async -> Set<String>? = { card, number in
            (try? await pin.run { try $0.portalStatementDates(connectionId: id, cardKey: card, cardNumber: number) })
                .map(Set.init)
        }
        let fetched = c.connector == .americanExpress
            ? await browser.amexStatements(known: known, since: since, limit: all ? .max : 24)
            : await browser.visaStatements(known: known, since: since, limit: all ? .max : 24)
        AppModel.debugLog("portal statements: listed=\(fetched.listed) new=\(fetched.statements.count) failed=\(fetched.failed)")
        guard !fetched.statements.isEmpty else { return (0, fetched.failed) }
        let card = fetched.card, number = fetched.number, statements = fetched.statements
        guard isCurrent(pin), let added = try? await pin.run({ vault in
            if let gate {
                return try gate.run {
                    try vault.importPortalStatements(connectionId: id, cardKey: card, cardNumber: number, statements: statements)
                }
            }
            return try vault.importPortalStatements(connectionId: id, cardKey: card, cardNumber: number, statements: statements)
        }), isCurrent(pin) else { return (0, fetched.failed + statements.count) }
        if added > 0 { documentsVersion += 1 }
        return (Int(added), fetched.failed)
    }

    /// Number of bookings currently recognised in the captured JSON / visible table (nothing stored).
    /// Runs off the main thread: the browser polls this every 1.5 s while the user types.
    func previewPortalCapture(_ c: BankConnection, bodies: [String], domRowsJSON: String) async -> Int {
        let id = c.id
        return Int((try? await vaultOffMain { try $0.previewPortalCapture(connectionId: id, jsonBodies: bodies, domRowsJson: domRowsJSON) }) ?? 0)
    }

    func visaPortalHistory(_ id: Int64, pin: VaultPin) async -> VisaPortalHistory? {
        guard isCurrent(pin) else { return nil }
        let revision = vaultRevision
        let gate = visaPortalWriteGate
        let target = try? await pin.run { vault in
            try gate.run { try vault.amazonVisaPortalHistory(connectionId: id) }
        }
        guard isCurrent(pin), revision == vaultRevision else { return nil }
        return target
    }

    func visaPortalCoverage(_ target: VisaPortalHistory, pages: [VisaPortalPage]) async -> VisaPortalCoverage? {
        try? await vaultOffMain { try $0.amazonVisaPortalHistoryCoverage(target: target, pages: pages) }
    }

    /// The small final transaction runs without suspension on the main actor,
    /// after the browser's last revision check and immediately before close.
    func finishVisaHistory(_ id: Int64, target: VisaPortalHistory,
                           completion: VisaPortalCompletion, pin: VaultPin) -> Bool {
        guard isCurrent(pin), let vault else { return false }
        do {
            let completed = try visaPortalWriteGate.run {
                try vault.finishAmazonVisaPortalHistory(connectionId: id, target: target, completion: completion)
            }
            if completed {
                syncLogVersion += 1
                reloadAll()
            }
            return completed
        } catch {
            AppModel.debugLog("portal: Visa history could not be completed")
            return false
        }
    }

    /// Pending charges the portal no longer lists as open whose posting was not found yet (#629).
    func portalOpenHolds(_ c: BankConnection, bodies: [String]) async -> [PortalHold] {
        let id = c.id
        return (try? await vaultOffMain { try $0.portalOpenHolds(connectionId: id, jsonBodies: bodies) }) ?? []
    }

    /// Deletes pending charges the user gave up on (after the warning in the portal sheet).
    func discardPortalHolds(_ c: BankConnection, ids: [Int64]) async {
        let id = c.id
        do {
            _ = try await requireVaultOffMain { try $0.discardPortalHolds(connectionId: id, ids: ids) }
            reloadAll()
        } catch {
            showError(String(localized: "Vormerkungen konnten nicht verworfen werden"), describe(error))
        }
    }

    func importStatement(_ c: BankConnection, url: URL) {
        guard let pin = pinVault() else { return }
        let ok = url.startAccessingSecurityScopedResource()
        defer { if ok { url.stopAccessingSecurityScopedResource() } }
        let fileName = url.lastPathComponent
        let data: Data
        do {
            data = try Data(contentsOf: url)
        } catch {
            showError(String(localized: "Kontoauszug-Import fehlgeschlagen"), describe(error))
            return
        }
        let id = c.id
        Task {
            do {
                let isPDF = data.starts(with: Array("%PDF".utf8))
                let hint = isPDF ? await ReceiptText.extract(data: data, fileName: fileName) ?? "" : ""
                // Parsing a large PDF statement takes seconds.
                let s = try await pin.run {
                    try $0.importStatement(connectionId: id, fileName: fileName, bytes: data, pdfTextHint: hint)
                }
                guard isCurrent(pin) else { return }
                toast = String(localized: "\(c.displayName): \(s.transactionsImported) neue Buchungen aus \(fileName)")
                reloadAll()
            } catch where !isCurrent(pin) {
                // Locked or switched vault meanwhile: no error over another vault.
            } catch CoreError.InvalidInput {
                showError(String(localized: "Keine Umsätze erkannt"), String(localized: "In \(fileName) wurden keine Umsätze erkannt. Erwartet: CSV mit Datum, Beschreibung, Betrag oder ein Kontoauszug als PDF mit Textebene."))
            } catch {
                showError(String(localized: "Kontoauszug-Import fehlgeschlagen"), describe(error))
            }
        }
    }
}

extension ConnectorKind {
    var portalURL: URL? {
        switch self {
        case .americanExpress: return URL(string: "https://global.americanexpress.com/activity/recent")
        // Amazon Visa customer portal (Open Bank / Zinia); www.openbank.de is
        // Open Bank's general site without the card login.
        case .amazonVisa: return URL(string: "https://kunden.openbankpay.com/amazon/login")
        case .equatePlus: return URL(string: "https://www.equateplus.com/EquatePlusParticipant2/?login")
        case .dab: return URL(string: "https://b2b.dab-bank.de/Tradingcenter/")
        case .quirion: return URL(string: "https://banking.quirion.de/login/")
        case .sharinbox: return URL(string: "https://sharinbox.sgmarkets.com/home")
        case .axaShareplan: return URL(string: "https://espace-salarie.axa-mon-epargne-entreprises.com/")
        case .unionInvestment: return URL(string: "https://anlegen.meindepot.union-investment.de/dashboard/super")
        case .airPlus: return URL(string: AirPlusScripts.origin + "/")
        case .berghausCie: return URL(string: "https://my.berghauscie.de/")
        case .raisin: return URL(string: "https://www.raisin.com/de-de/login/")
        case .schwaebischHall: return SchwaebischHallScripts.loginURL
        case .fnz: return URL(string: "https://portal.fnz.de/")
        case .edenred: return URL(string: "https://nutzer.edenred.de/")
        case .amazonOrders: return URL(string: "https://www.amazon.de/gp/css/order-history")
        default: return nil
        }
    }
    /// The portal shows one billing period at a time; older ones are picked in the portal
    /// itself while the sheet stays open (#629).
    var portalHasBillingPeriods: Bool { self == .americanExpress }
    /// Page with the booking list, opened once right after sign-in when the portal
    /// lands elsewhere (Open Bank starts on its overview, which loads no bookings).
    var portalTransactionsURL: URL? {
        switch self {
        case .amazonVisa: return URL(string: "https://kunden.openbankpay.com/amazon/transactions")
        default: return nil
        }
    }
    var portalHosts: [String] {
        switch self {
        case .americanExpress: return ["americanexpress.com", "aexp.com"]
        case .amazonVisa: return ["openbankpay.com", "openbank.de", "openbank.com", "zinia.de", "zinia.com"]
        case .amazonOrders: return ["amazon.de", "amazon.com"]
        case .fnz: return ["portal.fnz.de"]
        // the sign-in runs on Edenred's SSO host
        case .edenred: return ["edenred.de", "edenred.io"]
        case .equatePlus: return ["www.equateplus.com", "www.emea.equateplus.com", "www.na.equateplus.com"]
        case .dab: return ["b2b.dab-bank.de"]
        case .quirion: return ["banking.quirion.de"]
        // sign-in runs on sso.sgmarkets.com (SG Connect); the data pages are served by sharinbox.*
        case .sharinbox: return ["sharinbox.sgmarkets.com", "sso.sgmarkets.com"]
        // the portal page serves its sign-in and its data interface
        case .axaShareplan: return ["espace-salarie.axa-mon-epargne-entreprises.com"]
        // sign-in (Keycloak) and API run on service.*; the captcha on frcapi.com is a sub-resource
        case .unionInvestment: return ["anlegen.meindepot.union-investment.de", "service.meindepot.union-investment.de"]
        case .airPlus: return ["businesstravelportal.airplus.com", "sso.service.airplus.com"]
        // the portal page and its GraphQL service (sign-in and data)
        case .berghausCie: return ["my.berghauscie.de", "bc-cms.herokuapp.com"]
        // the portal page (sign-in, SMS code) and its API
        case .raisin: return ["www.raisin.com", "login.raisin.com", "api2.weltsparen.de"]
        case .schwaebischHall: return ["www.schwaebisch-hall.de", "login.schwaebisch-hall.de"]
        default: return []
        }
    }
}

/// Removes the persisted web-portal cookies/session for this connector from the shared
/// (default) data store: portals with a sheet of their own, and what `PortalWebSheet`
/// logins kept there before #3001.
@MainActor
func clearPortalSession(_ kind: ConnectorKind) async {
    let store = WKWebsiteDataStore.default()
    let records = await store.dataRecords(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes())
    let hosts = kind.portalHosts
    await store.removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), for: records.filter { portalRecord($0.displayName, belongsTo: hosts) })
}

/// Whether the website data record `name` holds data of one of `hosts`. WebKit names a
/// record after the registrable domain ("schwaebisch-hall.de" for "www.schwaebisch-hall.de"),
/// so a host also matches the record of the domain it lies in. Matching only on label
/// boundaries avoids deleting an unrelated record such as `openbankpay.com.evil.io`.
func portalRecord(_ name: String, belongsTo hosts: [String]) -> Bool {
    let name = name.lowercased()
    guard name.contains(".") else { return false }
    return hosts.contains { host in
        let host = host.lowercased()
        return name == host || name.hasSuffix("." + host) || host.hasSuffix("." + name)
    }
}

/// Deletes the data store of a removed login (`AppModel.removeDeletedPortalStores`).
/// false: WebKit kept it (still in use), try again later.
@MainActor
@discardableResult
func removePortalDataStore(_ id: UUID) async -> Bool {
    // WebKit crashes (SIGSEGV in `removeDataStoreWithIdentifierImpl`) on a class-level
    // data store call while this process has made no data store yet, as right after an
    // unlock (#3210): make the default one first.
    _ = WKWebsiteDataStore.default()
    do {
        try await WKWebsiteDataStore.remove(forIdentifier: id)
        return true
    } catch {
        return !(await WKWebsiteDataStore.allDataStoreIdentifiers).contains(id)
    }
}

/// What the clean-up of deleted logins removes outside the vault; tests pass their own.
struct PortalCleanupTools {
    /// nil: leave the keychain alone (unit tests never touch the user's).
    var keychain: AdvanziaKeychainClient? = AppModel.runningUnitTests ? nil : .system
    var removeStore: @MainActor (UUID) async -> Bool = { await removePortalDataStore($0) }
    var migrateDABQueue: @Sendable (Vault) throws -> Void = { try $0.migrateDabCleanupQueue() }
    /// Optional fake for tests. The real removal rechecks the pinned vault
    /// under the same lock as a credential save.
    var removeDABKeychain: (@MainActor (UUID) async -> Bool)? = nil
}

// MARK: - Own session per login (#3001)

extension AppModel {
    /// Vault setting naming the browser data store a `PortalWebSheet` login keeps its
    /// session in (the core drops it with the login). All logins shared the default store
    /// before: with two Amex logins the second sheet opened in the first login's session.
    nonisolated static func portalStoreKey(_ id: Int64) -> String { "web.portal_store.\(id)" }

    /// The login's own data store, made on first use. The session the portal kept in the
    /// shared store before is dropped then: it may belong to another login. Locked vault:
    /// a store that keeps nothing, never the shared one.
    ///
    /// A deleted login never gets a store. Claiming and confirming run in the core
    /// against the vault pinned at the start, so liveness and mapping stay one
    /// connection incarnation; a vault swap meanwhile returns the nonpersistent
    /// fallback without leaving a late store unqueued.
    func portalDataStore(_ c: BankConnection) async -> WKWebsiteDataStore {
        guard let pin = pinVault() else { return .nonPersistent() }
        let candidate = UUID().uuidString
        let claimed: String?
        do {
            claimed = try await pin.run { v in
                try v.claimPortalStore(connectionId: c.id, candidate: candidate)
            }
        } catch {
            claimed = nil
        }
        guard isCurrent(pin), let storeID = claimed, let id = UUID(uuidString: storeID) else {
            if isCurrent(pin) { await removeDeletedPortalStores() }
            return .nonPersistent()
        }
        if storeID == candidate {
            await clearPortalSession(c.connector)
            guard isCurrent(pin) else { return .nonPersistent() }
        }
        var store: WKWebsiteDataStore? = WKWebsiteDataStore(forIdentifier: id)
        let confirmed: Bool
        do {
            confirmed = try await pin.run { v in
                try v.confirmPortalStore(connectionId: c.id, storeId: id.uuidString)
            }
        } catch {
            confirmed = false
        }
        if confirmed, isCurrent(pin), let store { return store }
        store = nil
        if !confirmed, isCurrent(pin) { await removeDeletedPortalStores() }
        return .nonPersistent()
    }

    /// "Web-Sitzung löschen" of one login: its own store, and the login's leftovers in
    /// the shared one. `storeID` is read while the vault is open (see `portalStoreID`);
    /// without it the pinned vault still supplies it if the vault locks meanwhile.
    func forgetPortalSession(_ c: BankConnection, storeID: UUID? = nil) async {
        let key = Self.portalStoreKey(c.id)
        var store = storeID
        if store == nil, let pin = pinVault() {
            let stored = try? await pin.run { try $0.getSetting(key: key) }
            store = (stored ?? nil).flatMap(UUID.init(uuidString:))
        }
        await clearPortalSession(c.connector)
        guard let store else { return }
        let data = WKWebsiteDataStore(forIdentifier: store)
        let types = WKWebsiteDataStore.allWebsiteDataTypes()
        await data.removeData(ofTypes: types, for: await data.dataRecords(ofTypes: types))
    }

    /// Setting the core lists the stores of deleted logins in, whichever path deleted
    /// them (the login, its last account, an iCloud merge): one identifier per line.
    nonisolated static let removedPortalStoresKey = "web.portal_store.removed"
    nonisolated static let removedDABKeychainsKey = "web.dab_keychain.removed"
    nonisolated static let migratedDABCleanupKey = "web.dab_keychain.cleanup_v1"

    private static var portalCleanupRunning = false
    private static var portalCleanupAgain = false
    /// Saves of a password under way, and the clean-up that came up meanwhile.
    private static var portalCleanupHolds = 0
    private static var heldPortalCleanup: PortalCleanupTools?
    /// The clean-up made up for after a save, for tests to wait for.
    private(set) static var heldPortalCleanupTask: Task<Void, Never>?

    /// Runs a save that may write a password, and holds the clean-up of deleted logins until it
    /// is through. A login deleted meanwhile stays listed, so its password is still found if the
    /// save cannot check on it any more. `save` makes sure that the login exists before it writes.
    func holdingPortalCleanup<T>(during save: () async -> T) async -> T {
        Self.portalCleanupHolds += 1
        let result = await save()
        Self.portalCleanupHolds -= 1
        if Self.portalCleanupHolds == 0, let tools = Self.heldPortalCleanup {
            Self.heldPortalCleanup = nil
            // Not awaited: the save's caller still holds the vault open, and its file lock must be
            // free if the user locks and unlocks while WebKit removes a store.
            Self.heldPortalCleanupTask = Task { await removeDeletedPortalStores(using: tools) }
        }
        return result
    }

    /// One run at a time: WebKit crashes when two calls remove the same store at once (#3210).
    /// A call during a run only asks it for another pass.
    func removeDeletedPortalStores(using tools: PortalCleanupTools = PortalCleanupTools()) async {
        guard Self.portalCleanupHolds == 0 else {
            Self.heldPortalCleanup = tools
            return
        }
        if Self.portalCleanupRunning {
            Self.portalCleanupAgain = true
            return
        }
        Self.portalCleanupRunning = true
        defer { Self.portalCleanupRunning = false }
        repeat {
            Self.portalCleanupAgain = false
            let revision = vaultRevision
            let acknowledgePortal: Bool
            // Preserve possible legacy DAB work even on iOS. Browser data can
            // still be removed on a migration failure, but keep its list.
            do { try await requireVaultOffMain(tools.migrateDABQueue); acknowledgePortal = true }
            catch { acknowledgePortal = false }
            guard vaultRevision == revision else {
                Self.portalCleanupAgain = true
                continue
            }
            await removeListedPortalStores(using: tools, revision: revision, acknowledge: acknowledgePortal)
            #if os(macOS)
            await removeListedDABKeychains(using: tools, revision: revision)
            #endif
            if vaultRevision != revision { Self.portalCleanupAgain = true }
        } while Self.portalCleanupAgain
    }

    /// The DAB cleanup tests supply the same tools as a normal pass.
    func removeDeletedPortalStores(
        removePortalStore: @escaping @MainActor (UUID) async -> Bool,
        migrateDABQueue: @escaping @Sendable (Vault) throws -> Void = { try $0.migrateDabCleanupQueue() },
        removeDABKeychain: @escaping @MainActor (UUID) async -> Bool = { _ in true }
    ) async {
        await removeDeletedPortalStores(using: PortalCleanupTools(removeStore: removePortalStore,
            migrateDABQueue: migrateDABQueue, removeDABKeychain: removeDABKeychain))
    }

    /// Removes the stores of deleted logins (and a password kept with one) and takes
    /// them off the list. A store WebKit
    /// still uses, and identifiers listed meanwhile, stay for the next time (after a
    /// deletion and when a vault opens).
    private func removeListedPortalStores(using tools: PortalCleanupTools, revision: Int, acknowledge: Bool) async {
        // Read without holding the vault open across WebKit calls: the vault's file lock
        // must be free if the user locks and immediately unlocks while a store is removed.
        // `vaultRevision` binds the list and its acknowledgement to the same vault session.
        guard vaultRevision == revision,
              let listed = try? await vaultOffMain({ try $0.portalStoreRemovals() }) else { return }
        var done: [PortalStoreRemoval] = []
        for entry in listed {
            // A vault switch (lock/unlock, demo, restore) ends this pass: a store that the
            // restored vault now maps again must not be removed on the old list's orders.
            guard vaultRevision == revision else { return }
            guard Self.portalCleanupHolds == 0 else {
                Self.heldPortalCleanup = tools
                break
            }
            if let uuid = UUID(uuidString: entry.storeId) {
                // A restore or sync takes a login that is back off the list: ask right before
                // each delete, the list read above may be old by then.
                let stillListed: @Sendable (Vault) throws -> Bool = { v in
                    try v.portalStoreRemovals().contains(entry)
                }
                // no pin here: it would hold the vault open across the WebKit call
                guard (try? await vaultOffMain(stillListed)) == true else { continue }
                guard vaultRevision == revision else { return }
                let dataGone = await tools.removeStore(uuid)
                guard vaultRevision == revision else { return }
                // An Advanzia login keeps its password in the keychain under the same
                // identifier; for any other login there is none to delete.
                // Last, so that a password written meanwhile goes as well, and not while WebKit
                // still keeps the data: until both can go, the login may come back with both.
                // The entry leaves the list only once both are gone.
                guard dataGone else { continue }
                if let keychain = tools.keychain {
                    guard let pin = pinVault() else { return }
                    let passwordGone = try? await pin.run { v in
                        guard try stillListed(v) else { return false }
                        try AdvanziaLocalSecrets.delete(entry.storeId, using: keychain)
                        return true
                    }
                    guard passwordGone == true else { continue }
                }
            }
            done.append(entry)
        }
        guard acknowledge, !done.isEmpty, vaultRevision == revision, let pin = pinVault() else { return }
        // Acknowledge on the vault that supplied the list; if it was switched meanwhile the
        // completed entries stay listed and a later pass (already-removed stores return true)
        // cleans them, as after an error. The core keeps an entry listed anew since it was read:
        // by another deletion, or by a password written meanwhile (`keepsAdvanziaPassword`).
        _ = try? await pin.run { [done] in try $0.acknowledgePortalStoreRemovals(removals: done) }
    }

    #if os(macOS)
    /// A failed DAB Keychain deletion retains only its own obligation, not
    /// already finished browser/Advanzia work. A restored live profile stays.
    private func removeListedDABKeychains(using tools: PortalCleanupTools, revision: Int) async {
        guard vaultRevision == revision,
              let listed = try? await vaultOffMain({ try $0.dabKeychainRemovals() }) else { return }
        var done: [String] = []
        for id in listed {
            guard vaultRevision == revision else { return }
            guard Self.portalCleanupHolds == 0 else {
                Self.heldPortalCleanup = tools
                break
            }
            if let uuid = UUID(uuidString: id) {
                guard (try? await vaultOffMain({ try $0.dabKeychainRemovals().contains(id) })) == true,
                      vaultRevision == revision else { continue }
                if let remove = tools.removeDABKeychain {
                    guard await remove(uuid) else { continue }
                } else if !AppModel.runningUnitTests {
                    guard let pin = pinVault() else { return }
                    let removed = try? await pin.run { v in
                        try DABSecrets.delete(uuid, whileRetired: { try v.dabKeychainRemovals().contains(id) })
                        return true
                    }
                    guard removed == true else { continue }
                }
                guard vaultRevision == revision else { return }
            }
            done.append(id)
        }
        guard !done.isEmpty, vaultRevision == revision, let pin = pinVault() else { return }
        _ = try? await pin.run { [done] in
            try $0.acknowledgeDabKeychainRemovals(removed: done)
        }
    }
    #endif
}

/// `PortalWebSheet` in the login's own data store, once that is known (#3001).
struct PortalLoginSheet: View {
    @Environment(AppModel.self) private var model
    let connection: BankConnection
    @State private var store: WKWebsiteDataStore?

    var body: some View {
        if let store {
            PortalWebSheet(connection: connection, dataStore: store)
        } else {
            ProgressView()
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .macFrame(minWidth: 760, minHeight: 520)
                .task { store = await model.portalDataStore(connection) }
        }
    }
}

// MARK: - Embedded browser

/// Domains a portal browser may show and read: the portal's hosts and the
/// base domain of its start page, matched on label boundaries
/// (`kunden.openbankpay.com` matches `openbankpay.com`, `openbankpay.com.evil.io` does not).
struct PortalDomains: Sendable {
    let domains: [String]
    /// The portal kind behind the domains, when derived from a connection:
    /// gates the portal's own statement handling (Amex / Amazon Visa).
    let kind: ConnectorKind?

    init(_ hosts: [String], includeBaseDomains: Bool = true, kind: ConnectorKind? = nil) {
        var all = Set<String>()
        for h in hosts.map({ $0.lowercased() }) where !h.isEmpty {
            all.insert(h)
            if includeBaseDomains { all.insert(Self.baseDomain(h)) }
        }
        domains = all.sorted()
        self.kind = kind
    }

    init(kind: ConnectorKind) {
        self.init(kind.portalHosts + [kind.portalURL?.host].compactMap { $0 }, kind: kind)
    }

    /// Domains under which anyone can host a page: a host there stands for itself only.
    static let sharedHostingDomains: Set<String> = ["herokuapp.com"]

    /// Last two labels ("portal.fnz.de" -> "fnz.de"); enough for the portals' TLDs.
    /// A host on a shared hosting domain has no base domain of its own.
    static func baseDomain(_ host: String) -> String {
        let base = host.split(separator: ".").suffix(2).joined(separator: ".")
        return sharedHostingDomains.contains(base) ? host : base
    }

    func allows(_ host: String?) -> Bool {
        guard var h = host?.lowercased(), !h.isEmpty else { return false }
        if h.hasSuffix(".") { h.removeLast() }
        return domains.contains { h == $0 || h.hasSuffix("." + $0) }
    }
}

private final class WeakHandler: NSObject, WKScriptMessageHandler {
    weak var target: PortalBrowser?
    let domains: PortalDomains
    init(_ t: PortalBrowser, domains: PortalDomains) { target = t; self.domains = domains }
    func userContentController(_ c: WKUserContentController, didReceive m: WKScriptMessage) {
        // Only the portal page itself: no third-party iframe and no page the
        // user navigated to may hand "bookings" to the importer.
        guard m.frameInfo.isMainFrame,
              m.frameInfo.securityOrigin.protocol == "https",
              domains.allows(m.frameInfo.securityOrigin.host) else { return }
        guard let d = m.body as? [String: Any] else { return }
        let body = d["body"] as? String
        let url = d["url"] as? String ?? ""
        let card = d["card"] as? String ?? ""
        let method = d["method"] as? String ?? ""
        let status = d["status"] as? Int
        let event = d["visaEvent"] as? String
        let id = d["requestId"] as? String
        Task { @MainActor in
            if let event, let id, self.domains.kind == .amazonVisa {
                self.target?.visaTraffic(event: event, id: id, body: body, url: url,
                                         card: card, method: method, httpStatus: status)
            } else if let body {
                self.target?.captured(body, url: url, card: card, method: method, httpStatus: status)
            }
        }
    }
}

/// Main frame: any https page (bank SSO / OAuth logins may redirect to other
/// domains), never http, file, javascript, data or app schemes. Reading data
/// stays strict: the message handler and the DOM import accept only the
/// portal's own domains (`PortalDomains`, `PortalBrowser.onPortal`).
@MainActor
private final class PortalNavigationGuard: NSObject, WKNavigationDelegate {
    weak var browser: PortalBrowser?

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction,
                 decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
        // `<a download>` (blob links included) when the sheet takes downloads (#2379)
        if navigationAction.shouldPerformDownload, browser?.onDownload != nil { decisionHandler(.download); return }
        guard navigationAction.targetFrame?.isMainFrame ?? true else { decisionHandler(.allow); return }
        let url = navigationAction.request.url
        if ConsentRedirect.allowsMainFrame(url) {
            browser?.blockedHost = nil
            decisionHandler(.allow)
            return
        }
        let what = url?.host ?? url?.scheme ?? "?"
        browser?.blockedHost = what
        AppModel.debugLog("portal: blocked non-https main-frame navigation (\(url?.scheme ?? "?"))")
        decisionHandler(.cancel)
    }

    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
        browser?.visaDocumentReplaced()
    }

    /// Attachments and files the view cannot show become downloads when the sheet takes them.
    func webView(_ webView: WKWebView, decidePolicyFor navigationResponse: WKNavigationResponse,
                 decisionHandler: @escaping @MainActor @Sendable (WKNavigationResponsePolicy) -> Void) {
        let disposition = (navigationResponse.response as? HTTPURLResponse)?.value(forHTTPHeaderField: "Content-Disposition") ?? ""
        let file = disposition.lowercased().hasPrefix("attachment") || !navigationResponse.canShowMIMEType
        decisionHandler(file && browser?.onDownload != nil ? .download : .allow)
    }

    func webView(_ webView: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) {
        download.delegate = browser?.downloads
    }

    func webView(_ webView: WKWebView, navigationResponse: WKNavigationResponse, didBecome download: WKDownload) {
        download.delegate = browser?.downloads
    }
}

/// Downloads of a portal page (#2379): written to a private temporary folder, read, deleted,
/// and handed to `PortalBrowser.onDownload`. Only files from the portal's own https domains.
@MainActor
final class PortalDownloads: NSObject, WKDownloadDelegate {
    weak var browser: PortalBrowser?
    private var files: [ObjectIdentifier: (download: WKDownload, folder: URL, name: String)] = [:]

    /// A download the portal itself serves: https from its domains, or a `blob:` URL of such a page
    /// (`blob:https://host/…` carries the page's origin). data:, http and other hosts are refused.
    nonisolated static func fromPortal(_ url: URL?, domains: PortalDomains) -> Bool {
        guard var url else { return false }
        if url.scheme?.lowercased() == "blob" {
            guard let inner = URL(string: String(url.absoluteString.dropFirst(5))) else { return false }
            url = inner
        }
        return url.scheme?.lowercased() == "https" && domains.allows(url.host)
    }

    func download(_ download: WKDownload, decideDestinationUsing response: URLResponse, suggestedFilename: String,
                  completionHandler: @escaping @MainActor @Sendable (URL?) -> Void) {
        // the request and, after redirects, the response must both come from the portal
        guard let browser, browser.onDownload != nil,
              Self.fromPortal(download.originalRequest?.url, domains: browser.domains),
              Self.fromPortal(response.url, domains: browser.domains) else {
            AppModel.debugLog("portal: download refused (not from the portal)")
            completionHandler(nil)
            return
        }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("girocrab-download-\(UUID().uuidString)")
        let name = (suggestedFilename as NSString).lastPathComponent
        do { try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true) } catch {
            completionHandler(nil)
            return
        }
        files[ObjectIdentifier(download)] = (download, folder, name.isEmpty ? "Dokument.pdf" : name)
        completionHandler(folder.appendingPathComponent(name.isEmpty ? "Dokument.pdf" : name))
    }

    func download(_ download: WKDownload, willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
                  decisionHandler: @escaping @MainActor @Sendable (WKDownload.RedirectPolicy) -> Void) {
        let allowed = browser.map { Self.fromPortal(request.url, domains: $0.domains) } ?? false
        if !allowed { AppModel.debugLog("portal: download redirect refused (not to the portal)") }
        decisionHandler(allowed ? .allow : .cancel)
    }

    /// Sheet closed: running downloads are cancelled and their folders removed.
    func cancelAll() {
        for file in files.values {
            file.download.cancel(nil)
            try? FileManager.default.removeItem(at: file.folder)
        }
        files.removeAll()
    }

    func downloadDidFinish(_ download: WKDownload) {
        guard let file = files.removeValue(forKey: ObjectIdentifier(download)) else { return }
        let data = try? Data(contentsOf: file.folder.appendingPathComponent(file.name))
        try? FileManager.default.removeItem(at: file.folder)
        if let data { browser?.onDownload?(file.name, data) }
    }

    func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) {
        if let file = files.removeValue(forKey: ObjectIdentifier(download)) {
            try? FileManager.default.removeItem(at: file.folder)
        }
        AppModel.debugLog("portal: download failed")
    }
}

/// Persistent (default) WKWebsiteDataStore: cookies survive restarts, so later
/// syncs reuse the session. A user script mirrors the portal's own JSON
/// fetch/XHR responses to the app.
@MainActor
@Observable
final class PortalBrowser {
    let webView: WKWebView
    private(set) var bodies: [String] = []
    /// Card of each body (`cardKey`, "" = unknown), parallel to `bodies`.
    private(set) var bodyCards: [String] = []
    /// Which raw bodies still belong to the current Visa paging proof.
    @ObservationIgnored private var visaProofBodies: [Bool] = []
    /// Unstored booking bodies (even from retired documents) cannot be evicted.
    private var visaUnstoredBodies: [Int?] = []
    private var visaUnstoredCount = 0
    /// Earliest index not yet checked for eviction. Rewind only when older
    /// bodies become evictable (a successful store or document retirement).
    @ObservationIgnored private var visaEvictionCursor = 0
    private(set) var visaBodySequence = 0
    /// The budget limits uncommitted bookings, not the length of a proof.
    /// Stored current-document proof pages stay available for the final import.
    var visaNeedsFlush: Bool { domains.kind == .amazonVisa && visaUnstoredCount > 300 }
    var hasUnstoredVisaBookings: Bool { visaUnstoredCount > 0 }
    /// Remember ambiguity even if a body of another card is evicted.
    @ObservationIgnored private var visaSeenCardKeys = Set<String>()
    /// Visa: only genuine transaction-list responses are evidence of the paging order.
    private(set) var visaBookingPages: [VisaPortalPage] = []
    private(set) var visaCaptureTruncated = false
    private(set) var visaCaptureRevision = 0
    /// Unlike proof revision, this counts booking traffic, not document navigation.
    private(set) var visaBookingRevision = 0
    @ObservationIgnored private var visaInFlight = Set<String>()
    @ObservationIgnored private var visaDocumentID: String?
    @ObservationIgnored private var visaRetiredDocuments = Set<String>()
    var visaTrafficPending: Bool { !visaInFlight.isEmpty }
    /// A failed GET may be replaced only by an immediate successful retry of
    /// the identical, explicitly paged request for the same card. Memory only.
    @ObservationIgnored private var visaFailedGet: Data?
    @ObservationIgnored private var visaLastSuccessfulGet: Data?
    /// Labels of the card keys seen so far (Amex card switcher, #243).
    private(set) var cards: [PortalCard] = []
    /// The card the portal is being switched to, and the card shown before the switch.
    @ObservationIgnored private var expectedCard: (name: String, number: String, previous: String?)?
    /// Card of the latest booking-list response: the card the portal shows. Side
    /// requests (balances, eligibility) may name other cards of the login too.
    private(set) var listCard: String?
    private(set) var lastCapture: Date?
    private(set) var loading = true
    private(set) var currentURL: URL?
    private var observation: NSKeyValueObservation?
    private var urlObservation: NSKeyValueObservation?
    let domains: PortalDomains
    @ObservationIgnored private let navigationGuard: PortalNavigationGuard
    /// Host (or scheme) of the last main-frame navigation refused as not https.
    fileprivate(set) var blockedHost: String?
    /// Gets each finished download of the portal (file name, bytes); nil = the page's downloads
    /// are not taken, as before (#2379).
    @ObservationIgnored var onDownload: ((String, Data) -> Void)?
    @ObservationIgnored fileprivate let downloads = PortalDownloads()

    /// The page shown is the portal itself (https, one of its domains): only
    /// then are its tables read or its bookings imported.
    var onPortal: Bool {
        guard let u = currentURL else { return false }
        return u.scheme?.lowercased() == "https" && domains.allows(u.host)
    }

    /// Login / 2FA / consent pages: never auto-import while the user is on one of these.
    var onLoginPage: Bool {
        guard let u = currentURL else { return true }
        let s = (u.host ?? "") + u.path + "?" + (u.query ?? "")
        let hints = ["login", "logon", "signin", "sign-in", "sign_in", "authenticate", "auth/", "2fa", "mfa", "otp", "sso", "verify", "challenge",
                     "password", "passwort", "anmeld", "acceso", "tan", "freigabe", "consent"]
        return hints.contains { s.lowercased().contains($0) } || u.absoluteString == "about:blank"
    }

    static let hook = """
    (function(){
      if (window.__gcHooked) return; window.__gcHooked = true;
      var sendMessage = function(message) { try {
        window.webkit.messageHandlers.girocrab.postMessage(message);
      } catch (e) {} };
      var jsonBody = function(body) {
        if (typeof body !== 'string' || !body || body.length > 3000000) return '';
        var t = body.trim().charAt(0); return t === '{' || t === '[' ? body : '';
      };
      var post = function(url, body, card, method, status) {
        var b = jsonBody(body);
        if (b) sendMessage({url: String(url), body: b, card: card || '', method: method || '', status: status});
      };
      // Visa needs evidence of every requested list page, including empty,
      // non-JSON, aborted, timed-out and rejected responses.
      var seq = 0, doc = String(Date.now()) + ':' + String(Math.random());
      window.__gcVisaPending = 0;
      var visaURL = function(url) { try {
        if (!window.__gcVisaTraffic) return '';
        var u = new URL(String(url), location.href);
        return /\\/transactions$/i.test(u.pathname) ? u.href : '';
      } catch (e) { return ''; } };
      var begin = function(url, card, method) {
        var u = visaURL(url); if (!u) return null;
        var id = doc + ':' + (++seq);
        window.__gcVisaPending++;
        sendMessage({visaEvent: 'begin', requestId: id, url: u, card: card || '', method: method || ''});
        return {id: id, url: u, card: card, method: method, ended: false};
      };
      var end = function(request, body, status) {
        if (!request || request.ended) return;
        request.ended = true;
        sendMessage({visaEvent: 'end', requestId: request.id, url: request.url,
          body: jsonBody(body), card: request.card || '', method: request.method || '', status: status});
        window.__gcVisaPending--;
      };
      // Which card a request is for (Amex: an account token header, #243). The app
      // keeps only a hash of it to group the responses per card.
      var isCard = function(k) { return /account.?(token|key)/i.test(String(k)); };
      var cardOf = function(h) { var c = ''; try {
        var f = function(k, v) { if (!c && v && isCard(k)) c = String(v); };
        if (!h || typeof h !== 'object') return '';
        if (typeof Headers !== 'undefined' && h instanceof Headers) h.forEach(function(v, k) { f(k, v); });
        else if (Array.isArray(h)) h.forEach(function(p) { f(p[0], p[1]); });
        else Object.keys(h).forEach(function(k) { f(k, h[k]); });
      } catch (e) {} return c; };
      var of = window.fetch;
      if (of) { window.fetch = function() {
        var a = arguments;
        var u = (a[0] && a[0].url) || a[0];
        var c = cardOf(a[1] && a[1].headers) || cardOf(a[0] && a[0].headers);
        var m = (a[1] && a[1].method) || (a[0] && a[0].method) || 'GET';
        var request = begin(u, c, m), p;
        try { p = of.apply(this, a); } catch (e) { end(request, '', 0); throw e; }
        p.then(function(r) {
          try {
            r.clone().text().then(function(b) {
              if (request) end(request, b, r.status); else post(u, b, c, m, r.status);
            }, function() { end(request, '', 0); });
          } catch (e) { end(request, '', 0); }
        }, function() { end(request, '', 0); });
        return p; }; }
      var ox = XMLHttpRequest.prototype.open, oh = XMLHttpRequest.prototype.setRequestHeader,
          os = XMLHttpRequest.prototype.send;
      XMLHttpRequest.prototype.setRequestHeader = function(k, v) {
        try { if (isCard(k)) this.__gcc = String(v); } catch (e) {}
        return oh.apply(this, arguments); };
      XMLHttpRequest.prototype.open = function(m, u) {
        this.__gcu = u; this.__gcm = m; this.__gcc = '';
        return ox.apply(this, arguments); };
      XMLHttpRequest.prototype.send = function() {
        var xhr = this, u = xhr.__gcu, m = xhr.__gcm, c = xhr.__gcc;
        var request = begin(u, c, m);
        var complete = function() {
          var body = '', status = 0;
          try {
            status = xhr.status;
            if (xhr.responseType === '' || xhr.responseType === 'text') body = xhr.responseText;
          } catch (e) {}
          if (request) end(request, body, status); else post(u, body, c, m, status);
        };
        xhr.addEventListener('loadend', complete, {once: true});
        try { return os.apply(xhr, arguments); } catch (e) {
          xhr.removeEventListener('loadend', complete);
          end(request, '', 0); throw e;
        }
      };
    })();
    """

    static let domRows = """
    (function(){ var rows = [];
      document.querySelectorAll('tr,[role="row"]').forEach(function(r) { var cells = [];
        r.querySelectorAll('td,th,[role="cell"],[role="gridcell"]').forEach(function(c) {
          var t = (c.innerText || '').trim().replace(/\\s+/g, ' '); if (t) cells.push(t); });
        if (cells.length >= 2) rows.push(cells); });
      return JSON.stringify(rows); })()
    """

    /// `captureTraffic: false` leaves the page untouched (no injected fetch/XHR hook) and
    /// identifies as desktop Safari – used for Amazon, whose sign-in is picky about both.
    init(url: URL, domains: PortalDomains, captureTraffic: Bool = true, userScript: String? = nil,
         websiteDataStore: WKWebsiteDataStore? = nil) {
        self.domains = domains
        navigationGuard = PortalNavigationGuard()
        let cfg = WKWebViewConfiguration()
        cfg.websiteDataStore = websiteDataStore ?? .default()
        let ucc = WKUserContentController()
        if captureTraffic {
            let visa = domains.kind == .amazonVisa ? "window.__gcVisaTraffic = true;\n" : ""
            ucc.addUserScript(WKUserScript(source: visa + Self.hook, injectionTime: .atDocumentStart, forMainFrameOnly: false))
        }
        if let userScript {
            ucc.addUserScript(WKUserScript(source: userScript, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        }
        cfg.userContentController = ucc
        webView = WKWebView(frame: .zero, configuration: cfg)
        if !captureTraffic {
            webView.customUserAgent = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15"
        }
        ucc.add(WeakHandler(self, domains: domains), name: "girocrab")
        navigationGuard.browser = self
        downloads.browser = self
        webView.navigationDelegate = navigationGuard
        observation = webView.observe(\.isLoading) { [weak self] w, _ in
            Task { @MainActor in self?.loading = w.isLoading }
        }
        urlObservation = webView.observe(\.url) { [weak self] w, _ in
            Task { @MainActor in self?.currentURL = w.url }
        }
        webView.load(URLRequest(url: url))
    }

    /// URL paths that may carry bookings/balances; other JSON (config, i18n, tracking)
    /// is only kept as a path for the structure dump.
    static let relevantURLWords = ["transaction", "activity", "balance", "account", "statement", "card", "umsa", "booking",
                                   "posting", "movement", "movimiento", "operation", "history", "contract", "product", "position"]

    /// Customer profile / login endpoints: never handed to the parser or the structure dump.
    static let privateURLWords = ["customer", "profile", "personal", "authentication", "authorize", "login", "kyc"]

    /// Paths (digits masked) of every JSON response seen, for "Portal-Struktur prüfen".
    private(set) var seenPaths: [String] = []

    /// Short hash of the portal's card token: groups responses per card, the token itself is not kept.
    static func cardKey(_ token: String) -> String {
        guard !token.isEmpty else { return "" }
        return SHA256.hash(data: Data(token.utf8)).prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    /// Amex: the latest statement list (`documents/info/statements`) and the card token of
    /// its request; Amazon Visa: the last captured response that is a readable
    /// statement list and whose URL names a statement (its list page loads it;
    /// schema-agnostic, `parsePortalStatementListing`). The URL is kept because
    /// the Visa list names its PDFs only by document id: their requests go to
    /// the same API host (`documents/:id/versions/:version`). All kept in
    /// memory only, for the statement download while the session is open.
    @ObservationIgnored private(set) var statementList: (body: String, url: String, token: String)?

    private static let visaPagingKeys = ["cursor", "nextcursor", "page", "pagenumber", "offset",
                                         "continuationtoken", "pagetoken"]

    /// An absent paging parameter denotes the initial GET. Ambiguous parameters
    /// and other methods cannot prove page continuity.
    private static func visaCursor(url: String, method: String) -> (valid: Bool, cursor: String?) {
        guard method.uppercased() == "GET", let components = URLComponents(string: url) else {
            return (false, nil)
        }
        let items = (components.queryItems ?? []).filter { visaPagingKeys.contains($0.name.lowercased()) }
        guard items.count <= 1 else { return (false, nil) }
        let value = items.first?.value
        return (true, value?.isEmpty == false ? value : nil)
    }

    private static func visaRetryKey(url: String, method: String, card: String) -> Data? {
        let cursor = visaCursor(url: url, method: method)
        guard cursor.valid, cursor.cursor != nil else { return nil }
        return Data(SHA256.hash(data: Data((url + "\n" + card).utf8)))
    }

    private func truncateVisaEvidence() {
        visaCaptureTruncated = true
        visaFailedGet = nil
        visaLastSuccessfulGet = nil
        visaBookingPages.removeAll()
        visaProofBodies = Array(repeating: false, count: bodies.count)
        visaEvictionCursor = 0
        visaInFlight.removeAll()
        visaCaptureRevision += 1
        trimVisaBodies()
    }

    /// Abandon only the old document's proof. A fresh document must start its
    /// own cursor chain; late messages from the old document cannot join it.
    func visaDocumentReplaced() {
        guard domains.kind == .amazonVisa, !visaCaptureTruncated else { return }
        if let document = visaDocumentID { visaRetiredDocuments.insert(document) }
        visaDocumentID = nil
        visaInFlight.removeAll()
        visaBookingPages.removeAll()
        visaProofBodies = Array(repeating: false, count: bodies.count)
        visaEvictionCursor = 0
        visaFailedGet = nil
        visaLastSuccessfulGet = nil
        visaCaptureRevision += 1
        trimVisaBodies()
        if visaRetiredDocuments.count > 300 { truncateVisaEvidence() }
    }

    /// The hook prefixes each request id with its document id (doc:sequence).
    /// A retired document can still deliver a booking body, but not proof.
    private func visaAcceptsEvidence(id: String) -> Bool {
        guard !visaCaptureTruncated else { return false }
        guard let separator = id.lastIndex(of: ":"), separator != id.startIndex else {
            truncateVisaEvidence()
            return false
        }
        let document = String(id[..<separator])
        guard !visaRetiredDocuments.contains(document) else { return false }
        if let current = visaDocumentID, current != document {
            truncateVisaEvidence()
            return false
        }
        visaDocumentID = document
        return true
    }

    /// Keep a failed response as an unresolved gap, not as evidence of either
    /// exhaustion or a date boundary. Only an immediately repeated explicit GET
    /// for the same card may repair it.
    /// True only when the raw body itself became a page of the proof.
    @discardableResult
    private func captureVisaPage(_ body: String, url: String, card: String,
                                 method: String, httpStatus: Int?) -> Bool {
        guard !visaCaptureTruncated else { return false }
        visaCaptureRevision += 1
        let cursor = Self.visaCursor(url: url, method: method)
        let success = httpStatus.map { (200..<300).contains($0) } == true
        let failed = httpStatus != nil && !success
        let retryKey = failed || visaFailedGet != nil ? Self.visaRetryKey(url: url, method: method, card: card) : nil
        let samePage = retryKey != nil && retryKey == visaFailedGet && !visaBookingPages.isEmpty
        visaFailedGet = failed ? retryKey : nil
        let page = VisaPortalPage(body: success && cursor.valid && !body.isEmpty ? body : "{}",
                                  cursor: cursor.cursor)
        let pageKey = success && cursor.valid && !body.isEmpty
            ? Data(SHA256.hash(data: Data((url + "\n" + card).utf8))) : nil
        let repeated = pageKey != nil && pageKey == visaLastSuccessfulGet
            && visaBookingPages.last?.body == page.body
            && visaBookingPages.last?.cursor == page.cursor
        visaLastSuccessfulGet = pageKey
        if repeated { return false }
        if success && samePage {
            visaBookingPages[visaBookingPages.count - 1] = page
        } else if !failed || !samePage {
            visaBookingPages.append(page)
        }
        return pageKey != nil
    }

    /// The hook reports both ends of a request, even when it yields no JSON.
    /// Completion after a lost/unknown start cannot be used as evidence.
    func visaTraffic(event: String, id: String, body: String?, url: String, card: String,
                     method: String, httpStatus: Int?) {
        let lower = url.lowercased()
        guard domains.kind == .amazonVisa, Self.isBookingList(url),
              domains.allows(URL(string: url)?.host),
              !Self.privateURLWords.contains(where: lower.contains) else { return }
        let acceptsEvidence = visaAcceptsEvidence(id: id)
        switch event {
        case "begin":
            visaBookingRevision += 1
            guard acceptsEvidence else { return }
            visaCaptureRevision += 1
            if !visaInFlight.insert(id).inserted || visaInFlight.count > 300 {
                truncateVisaEvidence()
            }
        case "end":
            if acceptsEvidence, visaInFlight.remove(id) == nil {
                truncateVisaEvidence()
            }
            if let body, !body.isEmpty {
                captured(body, url: url, card: card, method: method, httpStatus: httpStatus,
                         visaEvidence: acceptsEvidence)
            } else {
                visaBookingRevision += 1
                if acceptsEvidence {
                    captureVisaPage("", url: url, card: Self.cardKey(card), method: method, httpStatus: httpStatus)
                }
                lastCapture = Date()
            }
        default:
            if acceptsEvidence { truncateVisaEvidence() }
        }
    }

    func captured(_ body: String, url: String, card: String = "", method: String = "",
                  httpStatus: Int? = nil, visaEvidence: Bool = true) {
        let lower = url.lowercased()
        if lower.contains("documents/info/statements") {
            statementList = (body, url, card)
        } else if domains.kind == .amazonVisa,
                  lower.contains("statement") || lower.contains("abrechnung"), !Self.isBookingList(url) {
            // only a readable statements list replaces the capture (also an
            // empty one): a later response that merely has "statement" in
            // its URL must not shove the list aside
            if parsePortalStatementListing(body: body).readable {
                statementList = (body, url, card)
            } else {
                AppModel.debugLog("portal: Visa – Kandidat nicht als Liste lesbar (\(Self.maskedPath(url)))")
            }
        }
        let path = Self.maskedPath(url)
        seenPaths.append(path)
        if seenPaths.count > 200 { seenPaths.removeFirst(seenPaths.count - 200) }
        guard Self.relevantURLWords.contains(where: lower.contains),
              !Self.privateURLWords.contains(where: lower.contains) else { return }
        let key = Self.cardKey(card)
        bodies.append(body)
        bodyCards.append(key)
        let visa = domains.kind == .amazonVisa
        let visaBooking = visa && Self.isBookingList(url)
        if visa {
            visaProofBodies.append(false)
            if visaBooking {
                visaBodySequence += 1
                visaUnstoredCount += 1
            }
            visaUnstoredBodies.append(visaBooking ? visaBodySequence : nil)
            if !key.isEmpty, visaSeenCardKeys.count < 2 { visaSeenCardKeys.insert(key) }
        }
        // room for a long history paged in with "mehr anzeigen" (≈20 bookings per page)
        if visaBooking {
            visaBookingRevision += 1
            if visaEvidence {
                let proved = captureVisaPage(body, url: url, card: key, method: method, httpStatus: httpStatus)
                visaProofBodies[visaProofBodies.count - 1] = proved
            }
        }
        if visa {
            trimVisaBodies()
        } else if bodies.count > 300 {
            let overflow = bodies.count - 300
            bodies.removeFirst(overflow)
            bodyCards.removeFirst(overflow)
        }
        if !key.isEmpty, Self.isBookingList(url) {
            listCard = key
            if let e = expectedCard, key != e.previous {
                expectedCard = nil
                if !cards.contains(where: { $0.key == key }) {
                    cards.append(PortalCard(key: key, name: e.name, number: e.number))
                }
            }
        }
        lastCapture = Date()
    }

    /// Keep the raw bodies of the current cursor chain even after a flush:
    /// the final import needs the same proof pages and their card/pending data.
    /// Only side responses and stored non-proof bodies can be evicted. The
    /// uncommitted part stays bounded by the sheet's flush/paging pause. When
    /// the document changes, its stored bodies become evictable as well.
    private func trimVisaBodies() {
        guard bodies.count > 300 else { return }
        var excess = bodies.count - 300
        var remove: [Int] = []
        while excess > 0, visaEvictionCursor < bodies.count {
            let i = visaEvictionCursor
            visaEvictionCursor += 1
            if visaUnstoredBodies[i] == nil && !visaProofBodies[i] {
                remove.append(i)
                excess -= 1
            }
        }
        guard !remove.isEmpty else { return }
        if remove.count == 1, let i = remove.first {
            // The common case is a single side response appended to a long proof.
            visaProofBodies.remove(at: i)
            visaUnstoredBodies.remove(at: i)
            bodies.remove(at: i)
            bodyCards.remove(at: i)
        } else {
            // A large retired batch can be compacted in one pass instead of
            // shifting the remaining history once for each discarded body.
            let removed = Set(remove)
            let keep = bodies.indices.filter { !removed.contains($0) }
            visaProofBodies = keep.map { visaProofBodies[$0] }
            visaUnstoredBodies = keep.map { visaUnstoredBodies[$0] }
            bodies = keep.map { bodies[$0] }
            bodyCards = keep.map { bodyCards[$0] }
        }
        visaEvictionCursor -= remove.count
    }

    func markVisaBodiesStored(through sequence: Int) {
        for i in visaUnstoredBodies.indices {
            if let id = visaUnstoredBodies[i], id <= sequence {
                visaUnstoredBodies[i] = nil
                visaUnstoredCount -= 1
                if !visaProofBodies[i] { visaEvictionCursor = min(visaEvictionCursor, i) }
            }
        }
        trimVisaBodies()
    }

    /// Card keys seen so far.
    var cardKeys: Set<String> {
        if domains.kind == .amazonVisa { return visaSeenCardKeys }
        return Set(bodyCards.filter { !$0.isEmpty })
    }

    /// The portal's booking list (not balances or summaries).
    static func isBookingList(_ url: String) -> Bool {
        let path = (URL(string: url)?.path ?? url).lowercased()
        return path.hasSuffix("/transactions")
    }

    /// Names the card the booking list shows now.
    func labelCurrentCard(name: String, number: String) {
        guard let key = listCard, !cards.contains(where: { $0.key == key }) else { return }
        cards.append(PortalCard(key: key, name: name, number: number))
    }

    /// Entries of the Amex card switcher ("American Express® Card••••12345").
    struct CardList: Decodable {
        struct Entry: Decodable { var name: String; var number: String }
        /// Last digits of the card shown now.
        var current = ""
        var cards: [Entry] = []
    }

    /// Opens the Amex card switcher, reads its entries and closes it again.
    func amexCards() async -> CardList {
        let js = Self.amexSwitcherJS + """
        if (!sw) return JSON.stringify({current: '', cards: []});
        var current = txt(sw).replace(/[^0-9]/g, '');
        sw.click(); await new Promise(function(r) { setTimeout(r, 800); });
        var seen = {}, cards = [];
        entries().forEach(function(m) { if (!seen[m[2]]) { seen[m[2]] = 1; cards.push({name: m[1].trim(), number: m[2]}); } });
        sw.click();
        return JSON.stringify({current: current, cards: cards});
        """
        guard let s = try? await webView.callAsyncJavaScript(js, contentWorld: .page) as? String,
              let list = try? JSONDecoder().decode(CardList.self, from: Data(s.utf8)) else { return CardList() }
        return list
    }

    private static let loginFieldsJS = """
        var host = location.hostname.toLowerCase().replace(/\\.$/, '');
        var allowed = domains.some(function(d) {
          d = String(d).toLowerCase().replace(/\\.$/, '');
          return host === d || host.endsWith('.' + d);
        });
        if (location.protocol !== 'https:' || !allowed) return false;
        if (onlyHost && host !== onlyHost) return false;
        var vis = function(e) {
          var r = e.getBoundingClientRect();
          return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility === 'visible';
        };
        var editable = function(i) { return !i.disabled && !i.readOnly; };
        var allPasswords = Array.from(document.querySelectorAll('input[type=password]'));
        var passwords = allPasswords.filter(function(i) { return vis(i) && editable(i); });
        var pw = passwords[0] || null;
        var texts = Array.prototype.filter.call(document.querySelectorAll('input'), function(i) {
          return vis(i) && editable(i) && /^(text|email|tel)?$/i.test(i.getAttribute('type') || ''); });
        var named = texts.find(function(i) {
          return /user|login|benutzer/i.test((i.id || '') + ' ' + (i.name || '') + ' ' + (i.getAttribute('autocomplete') || '')); });
        // A DOM-only login must be unambiguous: a named user and password in
        // the same form, or explicit login autocomplete types. A hidden password
        // can identify the first step, but is never filled until visible.
        var userLike = function(i) {
          return /user|login|benutzer|email/i.test(
            (i.id || '') + ' ' + (i.name || '') + ' ' + (i.getAttribute('autocomplete') || '')) || i.type === 'email';
        };
        var loginUser = null;
        if (pw && passwords.length === 1 && !/new-password/i.test(pw.autocomplete)) {
          loginUser = texts.find(function(i) {
            return (pw.form && i.form === pw.form && userLike(i)
                && allPasswords.filter(function(p) { return p.form === pw.form; }).length === 1)
              || (!pw.form && !i.form && i.autocomplete === 'username' && pw.autocomplete === 'current-password');
          });
        } else if (!pw) {
          loginUser = texts.find(function(i) {
            if (!i.form || !userLike(i)) return false;
            var fields = allPasswords.filter(function(p) { return p.form === i.form; });
            return (fields.length === 1 && !/new-password/i.test(fields[0].autocomplete))
              || (fields.length === 0 && i.autocomplete === 'username'
                && !!i.form.querySelector('button[type=submit], input[type=submit], button:not([type])'));
          });
        }
        """

    /// Session expiry may replace the page contents without changing its URL.
    /// No credentials are passed to this probe, only the portal's allowed domains.
    func hasLoginForm(onlyHost: String? = nil) async -> Bool? {
        guard onPortal else { return false }
        return try? await webView.callAsyncJavaScript(Self.loginFieldsJS + "\nreturn !!loginUser;",
            arguments: ["domains": domains.domains, "onlyHost": onlyHost ?? ""], contentWorld: .defaultClient) as? Bool
    }

    /// Types user name and password into the visible login form, each into an empty field
    /// only: what the user typed stays. The password value never leaves the script (only its
    /// emptiness is tested, the result is a Bool; `scripts/lint-webview-security.sh`).
    /// True also when the form already holds another user name (someone else signs in).
    /// An Amazon Visa login may show the username before its password field: keep polling
    /// until the password appears. A DOM-only login must still match in the writing document.
    /// Runs in an isolated script world; does not submit. `onlyHost` is checked there too.
    func fillLogin(user: String, password: String, onlyHost: String? = nil,
                   usernameFirst: Bool = false, requireLoginForm: Bool = false,
                   codeEntryURL: URL? = nil) async -> Bool {
        guard onPortal else { return false }
        let js = Self.loginFieldsJS + """

        var set = function(el, v) {
          Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(el, v);
          el.dispatchEvent(new Event('input', {bubbles: true}));
          el.dispatchEvent(new Event('change', {bubbles: true}));
        };
        // Amazon Visa restores the saved account on its exact login route and
        // uses four telephone inputs for the code, not a password input.
        // Never treat arbitrary digit fields (e.g. 2FA) as credential fields.
        if (usernameFirst && codeHost && host === codeHost && location.pathname === codePath && !allPasswords.length) {
          var digits = function() {
            var fields = Array.from(document.querySelectorAll('input')).filter(function(i) {
              return vis(i) && editable(i) && /^(text|email|tel|number|password|search|url)?$/i.test(i.getAttribute('type') || '');
            });
            return fields.length === 4 && fields.every(function(i) {
              return i.type === 'tel' && (i.maxLength === 1 || i.maxLength === -1) && i.form === fields[0].form
                && !/\\bone-time-code\\b/i.test(i.autocomplete);
            }) ? fields : [];
          };
          var fields = digits();
          if (fields.length === 4) {
            var pageText = document.body.innerText;
            var greeting = function() { return Array.from(document.body.innerText.matchAll(/\\b(?:Hallo|Hello)[,:!]?\\s+([^\\s@,!?]+@[^\\s@,!?]+)/gi)); };
            var greetings = greeting();
            var codeLabel = Array.from(document.querySelectorAll('*')).some(function(e) {
              return /^(Zugangscode|access code)$/i.test(e.textContent.trim()) && vis(e)
                && !e.closest('a, button, [role=button]') && /^(Zugangscode|access code)$/i.test((e.innerText || '').trim());
            });
            var action = Array.from(document.querySelectorAll('button, input[type=submit], [role=button]')).some(function(b) {
              return vis(b) && /^(anmelden|weiter|einloggen|log ?in|sign in|continue)$/i.test((b.innerText || b.getAttribute('aria-label') || b.getAttribute('value') || '').trim());
            });
            if (!/^[0-9]{4}$/.test(password) || !codeLabel || !action
                || /\\b(?:Einmalcode|Einmalpasswort|Bestätigungscode|Sicherheitscode|SMS|TAN|OTP|one-time code|verification code)\\b/i.test(pageText)) return 'code-form-not-verified';
            // Amazon Visa may display the email with different capitalization.
            // Ignore case only, never different characters or address aliases.
            var sameEmail = function(a, b) {
              return a.toLowerCase() === b.toLowerCase();
            };
            if (greetings.length !== 1) return 'code-account-not-recognized';
            if (!sameEmail(greetings[0][1], user) || fields.some(function(i) { return i.value !== ''; })) return 'code-skipped';
            for (var n = 0; n < 4; n++) {
              var current = digits();
              var identity = greeting();
              if (location.hostname.toLowerCase() !== codeHost || location.pathname !== codePath
                  || identity.length !== 1 || !sameEmail(identity[0][1], user)
                  || current.length !== 4 || current[n].value !== '') return 'code-form-changed';
              set(current[n], password[n]);
            }
            return 'code-filled';
          }
          if (texts.filter(function(i) { return i.type === 'tel'; }).length === 4) return 'code-form-not-verified';
        }
        if (requireLoginForm && !loginUser) return false;
        if (password && !pw && !usernameFirst) return false;
        // a username-only page (the password comes on the next one) names its
        // field e-mail — or none of it, and the field is just typed `email`.
        // A newsletter box elsewhere on the page must not win: candidates from
        // a form with a submit button (there the last editable e-mail); outside
        // such a form only when it is the page's single editable e-mail field
        if (!pw) {
          var mailish = function(i) {
            return /email/i.test((i.id || '') + ' ' + (i.name || '') + ' ' + (i.getAttribute('autocomplete') || ''))
              || (i.getAttribute('type') || '').toLowerCase() === 'email'; };
          var inLoginForm = function(i) {
            var f = i.closest && i.closest('form');
            return !!f && !!f.querySelector('button[type=submit], input[type=submit], button:not([type])'); };
          var mails = texts.filter(function(i) { return mailish(i) && inLoginForm(i); });
          var anyMails = texts.filter(mailish);
          named = named || mails[mails.length - 1] || (anyMails.length === 1 ? anyMails[0] : null);
        }
        var before = pw ? texts.filter(function(i) { return pw.compareDocumentPosition(i) & Node.DOCUMENT_POSITION_PRECEDING; }) : [];
        var u = requireLoginForm ? loginUser : (named || before[before.length - 1]);
        // With a stored password, only start a two-step login on an explicit
        // username field or a form that can be submitted. Do not fill loose text inputs.
        if (password && !pw && !requireLoginForm && (!u || (u.getAttribute('autocomplete') !== 'username'
            && !(u.form && u.form.querySelector('button[type=submit], input[type=submit], button:not([type])'))))) return false;
        // another user name is typed in: someone else signs in, write nothing and end
        // the autofill (false would retry this page on every poll)
        if (u && u.value && u.value !== user) return true;
        if (usernameFirst && pw && !u) return false;
        if (u && !u.value) set(u, user);
        // The username events can replace the password element in a reactive form.
        if (pw && password && (!pw.isConnected || !vis(pw) || !editable(pw))) return false;
        // a password the user already typed stays; only its emptiness is checked
        if (pw && password && pw.value === '') set(pw, password);
        return pw ? true : (!password && !!u);
        """
        let result = try? await webView.callAsyncJavaScript(js, arguments: ["user": user, "password": password,
                                                                               "domains": domains.domains,
                                                                               "onlyHost": onlyHost ?? "",
                                                                                "usernameFirst": usernameFirst,
                                                                                "requireLoginForm": requireLoginForm,
                                                                                "codeHost": codeEntryURL?.host ?? "",
                                                                                "codePath": codeEntryURL?.path ?? ""],
                                                        contentWorld: .defaultClient)
        if let status = result as? String,
           ["code-filled", "code-skipped", "code-form-not-verified", "code-account-not-recognized", "code-form-changed"].contains(status) {
            AppModel.debugLog("portal: stored login code step – \(status)")
            return status == "code-filled" || status == "code-skipped"
        }
        return result as? Bool ?? false
    }

    /// Switches the Amex portal to the card with these last digits; its responses get this label.
    @discardableResult
    func selectAmexCard(name: String, number: String) async -> Bool {
        expectedCard = (name, number, listCard)
        statementList = nil
        let js = Self.amexSwitcherJS + """
        if (!sw) return false;
        sw.click(); await new Promise(function(r) { setTimeout(r, 800); });
        var hit = entries().find(function(m) { return m[2] === number; });
        if (!hit) { sw.click(); return false; }
        hit[0].click();
        return true;
        """
        let ok = (try? await webView.callAsyncJavaScript(js, arguments: ["number": number], contentWorld: .page) as? Bool) ?? false
        if !ok { expectedCard = nil }
        return ok
    }

    /// Shared part of the switcher scripts: `sw` is the switcher button ("-12345"),
    /// `entries()` lists `[button, name, digits]` of the open menu.
    private static let amexSwitcherJS = """
    var vis = function(e) { var r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
    var txt = function(e) { return (e.innerText || '').trim().replace(/\\s+/g, ' '); };
    var buttons = function() { return Array.prototype.filter.call(document.querySelectorAll('button'), vis); };
    var sw = buttons().find(function(b) { return /^-[0-9]{4,5}$/.test(txt(b)); });
    var entries = function() { return buttons().map(function(b) {
      var m = /^(.+?)\\s*•+\\s*([0-9]{4,5})$/.exec(txt(b)); return m ? [b, m[1], m[2]] : null; }).filter(Boolean); };
    """

    /// Host + path without query, digits masked – no ids or card numbers.
    /// Amex: the statement PDFs of the card shown, newest first, whose closing date is not
    /// among `known(card, number)` and on or after `since` (ISO date), at most `limit`. The
    /// portal opens a statement as `<url>?account_key=…&client_id=OneAmex`, `account_key`
    /// being a parameter of its own page; the list is loaded by its statements page.
    /// `failed` counts statements not fetched, or 1 when the list could not be read.
    func amexStatements(known: (String, String) async -> Set<String>?, since: String, limit: Int)
        async -> (card: String, number: String, statements: [PortalStatement], listed: Int, failed: Int) {
        guard onPortal, !onLoginPage else { return ("", "", [], 0, 0) }
        // a list captured for another card than the one shown is not used (#243)
        if let list = statementList, let shown = listCard, Self.cardKey(list.token) != shown {
            statementList = nil
        }
        if statementList == nil {
            // the statements page of the card shown loads the list
            _ = try? await webView.callAsyncJavaScript(
                "location.href = location.origin + '/activity/statements' + location.search; return true;",
                contentWorld: .page)
            for _ in 0..<40 where statementList == nil { try? await Task.sleep(nanoseconds: 500_000_000) }
        }
        guard onPortal, let list = statementList,
              let items = (try? JSONSerialization.jsonObject(with: Data(list.body.utf8))) as? [[String: Any]] else {
            return ("", "", [], 0, 1)
        }
        let card = Self.cardKey(list.token)
        let number = cards.first { $0.key == card }?.number ?? ""
        guard let knownDates = await known(card, number) else { return (card, number, [], items.count, 1) }
        let wanted: [(date: String, path: String)] = items.compactMap { i in
            guard (i["available"] as? Bool) != false, (i["archived"] as? Bool) != true,
                  let date = i["end_date"] as? String, date.count == 10, date >= since, !knownDates.contains(date),
                  let path = ((i["available_formats"] as? [[String: Any]])?
                    .first { ($0["format"] as? String)?.uppercased() == "PDF" }?["url"] as? String) else { return nil }
            return (date, path)
        }
        .sorted { $0.date > $1.date }
        let todo = Array(wanted.prefix(limit))
        guard !todo.isEmpty else { return (card, number, [], items.count, 0) }
        // The key belongs to the portal page it was read from: it is only ever sent from that
        // page (same host), never from a page the window moved to meanwhile.
        guard onPortal, !onLoginPage, let keyHost = currentURL?.host else { return (card, number, [], items.count, todo.count) }
        let key = (try? await webView.callAsyncJavaScript(
            "var k = new URLSearchParams(location.search).get('account_key');"
                + " if (!k && window.qsp) k = window.qsp.account_key; return k || '';",
            contentWorld: .page) as? String) ?? ""
        guard !key.isEmpty else { return (card, number, [], items.count, todo.count) }
        // The PDF as base64; "" when the portal answers with something else or the page is
        // no longer the one the key came from.
        let download = """
        try {
          if (location.protocol !== 'https:' || location.host !== host) return '';
          var u = new URL(path, location.origin);
          if (u.host !== host) return '';
          u.searchParams.set('account_key', key); u.searchParams.set('client_id', 'OneAmex');
          var r = await fetch(u.toString(), {credentials: 'include'});
          if (!r.ok) return '';
          var blob = await r.blob();
          return await new Promise(function(done) {
            var f = new FileReader();
            f.onload = function() { done(String(f.result).split(',')[1] || ''); };
            f.onerror = function() { done(''); };
            f.readAsDataURL(blob);
          });
        } catch (e) { return ''; }
        """
        var out: [PortalStatement] = []
        var failed = 0
        for (n, s) in todo.enumerated() {
            guard onPortal, !onLoginPage, currentURL?.host == keyHost else {
                failed += todo.count - n
                break
            }
            let b64 = (try? await webView.callAsyncJavaScript(download, arguments: ["path": s.path, "key": key, "host": keyHost],
                                                             contentWorld: .page) as? String) ?? ""
            guard let data = Data(base64Encoded: b64), data.starts(with: Array("%PDF".utf8)) else {
                failed += 1
                continue
            }
            out.append(PortalStatement(date: s.date, bytes: data))
        }
        return (card, number, out, items.count, failed)
    }

    /// The statements tab of the Open-Bank portal (Amazon Visa), live-checked at
    /// the real portal: the statements list sits under
    /// `…/amazon/card-settings/card-statements` (logged-in browsing).
    static let visaStatementsPageJS =
        "location.href = location.origin + '/amazon/card-settings/card-statements'; return true;"

    /// PDF links of the visible page with a closing date from their row (`href`
    /// resolved against the document, the date out of the link's or its list
    /// entry's text). Rows where the closing date stays ambiguous (several
    /// dates, none marked as period end) come back without a date.
    static let pdfLinksJS = """
    (function(){
      var vis = function(e) { var r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
      var norm = function(s) {
        // ISO or DD.MM.YYYY, only a day that exists in its month (the core
        // checks too; 29.02.2024 passes, 29.02.2025 has no date)
        var iso = s.match(/^(\\d{4})-(\\d{2})-(\\d{2})$/), de = s.match(/^(\\d{1,2})\\.(\\d{1,2})\\.(\\d{4})$/);
        if (!iso && !de) return '';
        var y = iso ? iso[1] * 1 : de[3] * 1, mo = (iso ? iso[2] : de[2]) * 1, d = (iso ? iso[3] : de[1]) * 1;
        var t = new Date(Date.UTC(y, mo - 1, d));
        if (t.getUTCFullYear() !== y || t.getUTCMonth() !== mo - 1 || t.getUTCDate() !== d) return '';
        return y + '-' + String(mo).padStart(2, '0') + '-' + String(d).padStart(2, '0');
      };
      var date = function(t) {
        var re = /(\\d{4}-\\d{2}-\\d{2}|\\d{1,2}\\.\\d{1,2}\\.\\d{4})/g, ms = [], m;
        while ((m = re.exec(t || ''))) {
          var d = norm(m[1]);
          if (d && ms.indexOf(d) < 0) ms.push(d);
        }
        if (!ms.length) return '';
        if (ms.length === 1) return ms[0];
        // several dates: only an adjacent pair ("A – B") names the period – its
        // end closes the statement, anything else stays ambiguous
        var pair = t.match(/(\\d{4}-\\d{2}-\\d{2}|\\d{1,2}\\.\\d{1,2}\\.\\d{4})\\s*(?:–|—|-|bis)\\s*(\\d{4}-\\d{2}-\\d{2}|\\d{1,2}\\.\\d{1,2}\\.\\d{4})/i);
        return pair ? norm(pair[2]) : '';
      };
      var out = [];
      document.querySelectorAll('a[href]').forEach(function(a) {
        var href = a.href || '';
        if (/\\.pdf(\\?|#|$)/i.test(href) === false || !vis(a)) return;
        var scope = a.closest('tr, li, article') || a;
        // the row's closing date decides (its text contains the anchor's) —
        // only a link without a row of its own reads its anchor's date; an
        // unclear row stays undated, the anchor's date must not overwrite it
        out.push({ href: href, date: scope !== a ? date(scope.innerText || '') : date(a.innerText || '') });
      });
      return JSON.stringify(out);
    })()
    """

    /// Amazon Visa (Open Bank): statement PDFs of the signed-in portal. The list is
    /// schema-agnostic — a captured response whose URL names a statement (its
    /// entries either carry a PDF link or, as live-checked at the real portal,
    /// a `documentId` whose PDF answers a second request), or the visible PDF
    /// links of the page; the closing date decides, the portal's own ids change
    /// with every login. Statements that cannot be reached (foreign host, no
    /// date) are failures, like for Amex. `failed` counts them, plus 1 per lost
    /// remainder when the browser signs out meanwhile or the captured response is
    /// no readable list; only a verifiably empty statements list is no failure.
    func visaStatements(known: (String, String) async -> Set<String>?, since: String, limit: Int)
        async -> (card: String, number: String, statements: [PortalStatement], listed: Int, failed: Int) {
        guard onPortal, !onLoginPage else { return ("", "", [], 0, 0) }
        // the captured response parsed: its entries — PDF links, or document
        // ids whose PDF the download resolves in a second request — whether
        // it is a statement list at all (also an empty one) and how many
        // entries carry a PDF without a usable date — anything else (a
        // balance summary that only carries "statement" in its URL) is
        // unreadable, a failure
        func listItems() -> (entries: [(date: String, path: String, ref: PortalStatementRef?)],
                             readable: Bool, rejected: Int) {
            guard let list = statementList else { return ([], false, 0) }
            let parsed = parsePortalStatementListing(body: list.body)
            var entries = parsed.items.map { (date: $0.date, path: $0.path, ref: nil as PortalStatementRef?) }
            entries += parsePortalStatementRefs(body: list.body).map { (date: $0.date, path: "", ref: $0) }
            return (entries, parsed.readable, Int(parsed.rejected))
        }
        var parsed = listItems()
        var items = parsed.entries
        var readable = parsed.readable
        var rejected = parsed.rejected
        if items.isEmpty {
            // the statements tab loads its list (and its PDF links) — a captured
            // response that yields no entries (and is no real, empty list) does
            // not stand in for the tab's own list; even a readable empty list
            // waits for the tab's own list to arrive
            _ = try? await webView.callAsyncJavaScript(Self.visaStatementsPageJS, contentWorld: .page)
            for _ in 0..<40 where items.isEmpty {
                try? await Task.sleep(nanoseconds: 500_000_000)
                parsed = listItems()
                items = parsed.entries
                readable = parsed.readable
                rejected = parsed.rejected
            }
        }
        if items.isEmpty {
            let rows = (try? await webView.callAsyncJavaScript(Self.pdfLinksJS, contentWorld: .page) as? String) ?? "[]"
            items = (try? JSONSerialization.jsonObject(with: Data(rows.utf8)) as? [[String: Any]] ?? [])?
                .compactMap { r in
                    guard let path = r["href"] as? String, let date = r["date"] as? String else { return nil }
                    return (date, path, nil as PortalStatementRef?)
                } ?? []
        }
        if items.isEmpty {
            if statementList == nil {
                AppModel.debugLog("portal: Visa – keine Abrechnungsliste erfasst (auch nicht nach dem Laden der Tab-Seite)")
            } else {
                AppModel.debugLog("portal: Visa – Liste erfasst, aber kein Eintrag (lesbar=\(readable), rejected=\(rejected), url=\(Self.maskedPath(statementList?.url ?? "")))")
            }
        }
        // signed out while discovering (redirect to the login): the rest is lost
        guard onPortal, !onLoginPage else { return ("", "", [], items.count, 1) }
        // only a verifiably empty statement list counts as "nothing new"; neither
        // a captured response nor visible PDF links (like Amex, a failure) is one
        guard readable || !items.isEmpty else { return ("", "", [], 0, 1) }
        let card = Self.cardKey(statementList?.token ?? "")
        // visible links without a usable closing date, and captured entries
        // whose PDF has none (the parser's `rejected`): each a statement that
        // exists but cannot be identified — a failure, while known or older
        // ones count fine
        let undated = items.filter { $0.date.count != 10 }.count + rejected
        guard let knownDates = await known(card, "") else { return (card, "", [], items.count, 1 + undated) }
        let wanted = items
            .filter { $0.date.count == 10 && $0.date >= since && !knownDates.contains($0.date) }
            .map { (date: $0.date, path: $0.path, ref: $0.ref) }
            .sorted { $0.date > $1.date }
        let todo = Array(wanted.prefix(limit))
        guard !todo.isEmpty, onPortal, !onLoginPage, let keyHost = currentURL?.host else {
            return (card, "", [], items.count, undated)
        }
        let download = """
        try {
          if (location.protocol !== 'https:' || location.host !== host) return '';
          var u = new URL(path, document.baseURI);
          if (u.host !== host) return '';
          var r = await fetch(u.toString(), {credentials: 'include'});
          if (!r.ok) return '';
          var blob = await r.blob();
          return await new Promise(function(done) {
            var f = new FileReader();
            f.onload = function() { done(String(f.result).split(',')[1] || ''); };
            f.onerror = function() { done(''); };
            f.readAsDataURL(blob);
          });
        } catch (e) { return ''; }
        """
        // Open Bank: the entry names its PDF by document id. The documents
        // request goes to the API host of the captured statements list and
        // authenticates with the `accesstoken` header — the portal reads its
        // value from the `accessToken` cookie (live-checked: no cookies reach
        // the API host, the header is what decides; the request goes without
        // credentials, a credentialed one fails on a wildcard CORS answer).
        // The answer's `documentUri` is a self-authenticating signed URL
        // (S3): the app downloads it natively, the page need not read it (no
        // CORS). A failure answers a JSON object naming the step and status
        // (no secrets), so the debug log shows where the retrieval broke.
        let resolveDocumentUri = """
        try {
          if (location.protocol !== 'https:') return JSON.stringify({step: 'scheme'});
          var m = document.cookie.match(/(?:^|;\\s*)accessToken=([^;]*)/);
          if (!m) return JSON.stringify({step: 'token'});
          var r = await fetch(api + '/mb-api-documents/v2/documents/' + encodeURIComponent(id) + '/versions/' + encodeURIComponent(ver), {credentials: 'omit', headers: {'accesstoken': m[1]}});
          if (!r.ok) return JSON.stringify({step: 'documents', status: r.status});
          var j = await r.json();
          var uri = j && typeof j.documentUri === 'string' ? j.documentUri : '';
          if (!uri || uri.indexOf('https:') !== 0) return JSON.stringify({step: 'documentUri', hasUri: !!uri});
          return JSON.stringify({uri: uri});
        } catch (e) { return JSON.stringify({step: 'error', msg: String(e).slice(0, 80)}); }
        """
        // the API host the statements list came from — the document requests
        // go to the same host (live-checked at the real portal)
        let apiBase = statementList.flatMap { URL(string: $0.url) }.map { api -> String in
            "\(api.scheme ?? "https")://\(api.host ?? "")"
        } ?? ""
        var out: [PortalStatement] = []
        var failed = undated
        for (n, s) in todo.enumerated() {
            guard onPortal, !onLoginPage, currentURL?.host == keyHost else {
                failed += todo.count - n
                break
            }
            if let ref = s.ref, !apiBase.isEmpty {
                // the signed URL resolves in the page, the PDF itself loads
                // natively (the signature authenticates, no portal cookies)
                let raw = (try? await webView.callAsyncJavaScript(resolveDocumentUri,
                                                                  arguments: ["api": apiBase, "id": ref.documentId,
                                                                              "ver": ref.version.isEmpty ? "1" : ref.version],
                                                                  contentWorld: .page) as? String) ?? ""
                let info = raw.data(using: .utf8)
                    .flatMap { try? JSONSerialization.jsonObject(with: $0) } as? [String: Any]
                guard let uri = info?["uri"] as? String, let url = URL(string: uri),
                      PortalSignedURL.isAllowed(url)
                else {
                    // never log `raw` or the URI: it is the signed document URL
                    if info?["uri"] != nil {
                        AppModel.debugLog("portal: Visa-Dokument nicht auflösbar – signierte URL nicht parsbar oder Host nicht erlaubt")
                    } else {
                        let step = (info?["step"] as? String).map { String($0.prefix(40)) } ?? "?"
                        let status = info?["status"].map { String("\($0)".prefix(20)) } ?? "?"
                        AppModel.debugLog("portal: Visa-Dokument nicht auflösbar – \(raw.isEmpty ? "keine Antwort" : "step=\(step) status=\(status)")")
                    }
                    failed += 1
                    continue
                }
                var bytes: Data?
                var status = 0
                if let (data, response) = try? await URLSession.shared.data(from: url) {
                    bytes = data
                    status = (response as? HTTPURLResponse)?.statusCode ?? 0
                }
                if let bytes, bytes.starts(with: Array("%PDF".utf8)) {
                    out.append(PortalStatement(date: s.date, bytes: bytes))
                } else {
                    AppModel.debugLog("portal: Visa-PDF nicht ladbar – signierte URL (status=\(status))")
                    failed += 1
                }
                continue
            }
            if s.ref != nil {
                AppModel.debugLog("portal: Visa – documentId ohne API-Host (Liste-url=\(Self.maskedPath(statementList?.url ?? "")))")
            }
            let b64 = (try? await webView.callAsyncJavaScript(download, arguments: ["path": s.path, "host": keyHost],
                                                              contentWorld: .page) as? String) ?? ""
            guard let data = Data(base64Encoded: b64), data.starts(with: Array("%PDF".utf8)) else {
                AppModel.debugLog("portal: PDF-Link nicht ladbar – keine Antwort")
                failed += 1
                continue
            }
            out.append(PortalStatement(date: s.date, bytes: data))
        }
        return (card, "", out, items.count, failed)
    }

    /// Edenred: the transaction history page of the current card, from the card list the
    /// portal loaded; nil before it was loaded.
    func edenredHistoryURL() -> URL? {
        var cards: [[String: Any]] = []
        for b in bodies.reversed() {
            guard let v = try? JSONSerialization.jsonObject(with: Data(b.utf8)) as? [String: Any],
                  let data = v["data"] as? [[String: Any]] else { continue }
            let found = data.filter { $0["card_ref"] is String && $0["class"] is String }
            if !found.isEmpty { cards = found; break }
        }
        // the current card: not expired or blocked, the latest expiry date (a replacement
        // card expires after the card it replaces)
        let ended = ["expir", "block", "cancel", "close", "lost", "stolen", "inactive", "replaced"]
        let usable = cards.filter { c in
            let st = (c["status"] as? String ?? "").lowercased()
            return !ended.contains { st.contains($0) }
        }
        let card = (usable.isEmpty ? cards : usable)
            .max { ($0["expiration_date"] as? String ?? "") < ($1["expiration_date"] as? String ?? "") }
        guard let ref = card?["card_ref"] as? String, let cls = card?["class"] as? String,
              var c = URLComponents(string: "https://nutzer.edenred.de/page/beneficiary-wallet-transaction-history")
        else { return nil }
        c.queryItems = [URLQueryItem(name: "cardClass", value: cls), URLQueryItem(name: "cardRef", value: ref)]
        return c.url
    }

    static func maskedPath(_ url: String) -> String {
        let u = URL(string: url)
        let s = u.map { ($0.host ?? "") + $0.path } ?? String(url.prefix(120))
        return String(s.map { $0.isASCII && $0.isNumber ? "9" : $0 })
    }

    /// Keys-only DOM structure: smallest elements whose text holds a date and an amount,
    /// described by tag/class and a masked text pattern (letters → a, digits → 9).
    static let domShape = """
    (function(){
      var dre = /\\b\\d{1,2}[.\\/]\\d{1,2}[.\\/]\\d{2,4}\\b|\\b\\d{4}-\\d{2}-\\d{2}\\b|\\b\\d{1,2}\\.? ?(jan|feb|mär|mar|apr|mai|may|jun|jul|aug|sep|okt|oct|nov|dez|dec)/i;
      var are = /-?\\d{1,3}([.,\\u00a0 ]\\d{3})*[.,]\\d{2}/;
      var mask = function(t){ return t.replace(/[0-9]/g,'9').replace(/[^\\s9.,:\\/€+\\-]/g,'a').replace(/a+/g,'a'); };
      var desc = function(e){ var c = (typeof e.className === 'string' ? e.className : '').trim().split(/\\s+/).slice(0,3).join('.');
        return e.tagName.toLowerCase() + (c ? '.' + c : '') + (e.getAttribute('role') ? '[role=' + e.getAttribute('role') + ']' : ''); };
      var out = [], amountOnly = 0;
      document.querySelectorAll('body *').forEach(function(e){
        var t = (e.innerText || ''); if (!t || t.length > 400) return;
        if (!are.test(t)) return;
        if (!dre.test(t)) { if (!Array.prototype.some.call(e.children, function(c){ return are.test(c.innerText||''); })) amountOnly++; return; }
        if (Array.prototype.some.call(e.children, function(c){ var x = c.innerText||''; return are.test(x) && dre.test(x); })) return;
        var p = e.parentElement, path = [];
        for (var i = 0; i < 4 && p; i++, p = p.parentElement) path.push(desc(p));
        out.push({el: desc(e), parents: path, siblings: e.parentElement ? e.parentElement.children.length : 0,
                  lines: t.split('\\n').map(function(l){ return mask(l.trim()); }).filter(function(l){ return l; }).slice(0,8)});
      });
      var shadow = 0; document.querySelectorAll('*').forEach(function(e){ if (e.shadowRoot) shadow++; });
      var frames = Array.prototype.map.call(document.querySelectorAll('iframe'), function(f){ try { return new URL(f.src, location.href).host; } catch (e) { return '?'; } });
      return JSON.stringify({path: location.pathname.replace(/[0-9]/g,'9'), date_amount_elements: out.slice(0,40), date_amount_count: out.length,
        amount_only_leaf_count: amountOnly, shadow_roots: shadow, iframes: frames,
        tables: document.querySelectorAll('table').length, aria_rows: document.querySelectorAll('[role=row]').length});
    })()
    """

    func domShapeJSON() async -> String {
        (try? await webView.evaluateJavaScript(Self.domShape) as? String) ?? "{}"
    }

    /// Paging buttons of the Amazon Visa (Open Bank) transaction list: "mehr anzeigen"
    /// loads the next page (clicked when `clickMore`), "Umsätze anzeigen" unlocks
    /// history older than ~3 months behind an SMS code (left to the user).
    static func pagerScript(clickMore: Bool) -> String {
        """
        (function(){
          var vis = function(e) {
            var r = e.getBoundingClientRect(), style = window.getComputedStyle(e);
            return r.width > 0 && r.height > 0 && style.visibility !== 'hidden'
              && style.visibility !== 'collapse' && style.opacity !== '0'
              && !e.closest('[hidden],[aria-hidden="true"]');
          };
          var label = function(b) {
            var title = b.innerText || b.getAttribute('aria-label') || '';
            // The value attribute of a submit/button input is its label, not a credential.
            if (!title && b.matches('input[type=submit],input[type=button]')) title = b.getAttribute('value') || '';
            return title.trim().replace(/\\s+/g, ' ');
          };
          var enabled = function(b) {
            return vis(b) && !b.disabled && !b.matches(':disabled')
              && b.getAttribute('aria-disabled') !== 'true' && !b.closest('[inert]');
          };
          var candidates = Array.from(document.querySelectorAll('button,a,[role=button],input[type=submit],input[type=button]'));
          var next = candidates.filter(function(b){ return /^(weiter|continue|next)$/i.test(label(b)); });
          var confirm = candidates.filter(function(b){ return /^(bestätigen|confirm)$/i.test(label(b)); });
          // Detect interaction, not its contents. Never read or write a code-entry value,
          // or click any of the authentication controls (including disabled buttons).
          var fields = Array.from(document.querySelectorAll('input')).filter(vis);
          var codeField = fields.some(function(i) {
            var metadata = ['autocomplete', 'name', 'id', 'aria-label', 'placeholder']
              .map(function(a){ return i.getAttribute(a) || ''; }).join(' ');
            return /one-time-code|otp|sms|einmalcode|einmalpasswort|bestätigungscode|sicherheitscode|verification.?code/i.test(metadata);
          });
          var numericField = fields.some(function(i) {
            return /^(tel|number)$/.test(i.type) || /^(numeric|decimal|tel)$/.test(i.inputMode)
              || i.getAttribute('maxlength') === '1';
          });
          var modal = Array.from(document.querySelectorAll('dialog[open],[role=dialog],[role=alertdialog],[aria-modal="true"]')).some(vis);
          var interaction = {active: false, modal: modal, codeField: codeField, numericField: numericField,
            nextPresent: next.length > 0, nextVisible: next.some(vis), nextEnabled: next.some(enabled),
            confirmPresent: confirm.length > 0, confirmVisible: confirm.some(vis), confirmEnabled: confirm.some(enabled)};
          // Some portal dialogs have no ARIA role, and a disabled confirmation is
          // still an active interaction. Do not page through the list underneath it.
          interaction.active = modal || codeField || interaction.confirmVisible || (interaction.nextVisible && numericField);
          var buttons = candidates.filter(function(b) { var t = label(b); return b.matches('button,a,[role=button]') && enabled(b) && t && t.length <= 40; });
          var available = candidates.filter(function(b) { return b.matches('button,a,[role=button]') && vis(b); });
          var more = available.filter(function(b){ return /^(mehr|weitere) (anzeigen|laden)$/i.test(label(b)); });
          var older = available.filter(function(b){ return /umsätze anzeigen|ältere umsätze|alle umsätze/i.test(label(b)); });
          var nextPage = more.find(enabled);
          var trafficPending = (window.__gcVisaPending || 0) > 0;
          if (nextPage && \(clickMore) && !interaction.active && !trafficPending) nextPage.click();
          var labels = interaction.active ? [] : buttons.map(function(b){ return label(b).replace(/[0-9]/g, '9'); })
            .filter(function(t, i, a){ return a.indexOf(t) === i; }).slice(0, 25);
          return JSON.stringify({more: more.length > 0, moreEnabled: !!nextPage,
            older: older.length > 0, olderEnabled: older.some(enabled), labels: labels, interaction: interaction,
            trafficPending: trafficPending || (window.__gcVisaPending || 0) > 0});
        })()
        """
    }

    struct Pager: Decodable {
        var more = false, moreEnabled = false, older = false, olderEnabled = false
        /// A failed DOM probe is not evidence that the paging buttons have disappeared.
        var readable = false
        var interaction = Interaction()
        var trafficPending = false
        enum CodingKeys: String, CodingKey { case more, moreEnabled, older, olderEnabled, labels, interaction, trafficPending }
        /// Visible button labels (digits masked) – UI texts only, for the debug log.
        var labels: [String] = []

        struct Interaction: Decodable {
            var active = false, modal = false, codeField = false, numericField = false
            var nextPresent = false, nextVisible = false, nextEnabled = false
            var confirmPresent = false, confirmVisible = false, confirmEnabled = false
        }
    }

    func pager(clickMore: Bool) async -> Pager {
        guard onPortal,
              let s = try? await webView.evaluateJavaScript(Self.pagerScript(clickMore: clickMore)) as? String,
              var p = try? JSONDecoder().decode(Pager.self, from: Data(s.utf8)) else { return Pager() }
        p.readable = true
        return p
    }

    func domRowsJSON() async -> String {
        guard onPortal else { return "[]" }
        return (try? await webView.evaluateJavaScript(Self.domRows) as? String) ?? "[]"
    }

    func teardown() {
        webView.stopLoading()
        webView.navigationDelegate = nil
        downloads.cancelAll()
        webView.configuration.userContentController.removeScriptMessageHandler(forName: "girocrab")
        observation = nil
        urlObservation = nil
    }
}

#if os(macOS)
struct PortalWebView: NSViewRepresentable {
    let browser: PortalBrowser
    func makeNSView(context: Context) -> WKWebView { browser.webView }
    func updateNSView(_ nsView: WKWebView, context: Context) {}
}
#else
struct PortalWebView: UIViewRepresentable {
    let browser: PortalBrowser
    func makeUIView(context: Context) -> WKWebView { browser.webView }
    func updateUIView(_ uiView: WKWebView, context: Context) {}
}
#endif

// MARK: - Sheet

struct PortalWebSheet: View {
    @Environment(\.reportRedaction) private var redaction
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let connection: BankConnection
    @State private var browser: PortalBrowser
    @State private var busy = false
    @State private var importing = false
    @State private var recognized = 0
    @State private var lastChange = Date()
    @State private var lastSeenCount = 0
    /// Bookings stored so far while the sheet stays open for older history.
    @State private var importedCount = 0
    /// The portal offers older history ("Umsätze anzeigen" + SMS code).
    @State private var olderOffered = false
    @State private var visaVaultPin: VaultPin?
    @State private var visaVaultRevision: Int?
    @State private var visaHistory: VisaPortalHistory?
    @State private var visaHistoryComplete = false
    /// A later explicit range belongs to its own sheet, not this capture.
    @State private var visaChoiceSuperseded = false
    @State private var visaResumeAfterInteraction = false
    @State private var visaCompleteKey: VisaCoverageCache.Key?
    @State private var visaCoverageCache: VisaCoverageCache?
    @State private var visaRestarted = false
    @State private var visaUnacknowledgedRevision: Int?
    /// Do not keep retrying the same failed buffer flush automatically.
    @State private var visaLastFlushSequence: Int?
    /// The user browses older billing periods (#629): no automatic import, the blue button
    /// imports everything recognised and closes. Bookings are only stored on closing.
    @State private var browsingHistory = false
    /// Pending charges no longer open whose posting is not among the captured pages (#629).
    @State private var openHolds: [PortalHold] = []
    @State private var confirmDiscard = false
    /// Stored pending charges the portal no longer lists, found before importing: they are
    /// matched on the blue button, so the automatic import (which closes) stays off.
    @State private var holdsToCheck = 0
    /// The booking list was opened after sign-in (only once, so the user may browse freely).
    @State private var openedTransactions = false
    /// Labels logged once at the end of the list (to adapt to portal changes).
    @State private var loggedLabels = false
    /// Amex: cards of the switcher still to open, so every card's bookings are captured
    /// (#243); nil until the switcher was read.
    @State private var cardQueue: [PortalBrowser.CardList.Entry]?
    /// Amex: the card the portal is switching to right now.
    @State private var loadingCard: String?
    /// Amex: when the card round began waiting, for its time limit (#1010).
    @State private var cardsSince: Date?
    @State private var loginAttempt = StoredLoginAttempt()
    /// Amex: statement PDFs are being downloaded before the sheet closes.
    @State private var loadingStatements = false
    /// Do not reopen the statement tab after returning to bookings for a newer capture.
    @State private var visaStatementsCheckedOnClose = false
    /// Amex: statements were loaded with the button: the automatic import still stores
    /// recognised bookings but leaves the sheet open, the user closes it.
    @State private var statementsLoadedByHand = false
    /// Edenred: sign-in started from the start page / transaction history opened (once each).
    @State private var edenredLoginOpened = false
    @State private var edenredHistoryOpened = false

    /// Amex: not every card of the switcher has been opened yet. Importing now would
    /// take only the cards loaded so far and close the sheet, so it waits (#243).
    private var cardsPending: Bool {
        connection.connector == .americanExpress && (cardQueue.map { !$0.isEmpty } ?? true || loadingCard != nil)
    }
    /// Amex: the card round still running after this long gives up, so the page is not
    /// hidden for good and the cards loaded so far can be imported (#1010).
    static let cardRoundTimeout: TimeInterval = 90
    static func cardRoundTimedOut(since: Date?, now: Date = Date()) -> Bool {
        since.map { now.timeIntervalSince($0) > cardRoundTimeout } ?? false
    }

    /// Amex: whether to switch to the next card now. Also while older billing periods are
    /// browsed: switching cards neither imports nor closes the sheet (#1010).
    static func switchesCard(isAmex: Bool, recognized: Int, away: Bool, quietFor: TimeInterval) -> Bool {
        isAmex && recognized > 0 && !away && quietFor > 4
    }
    /// The older history (SMS code) is offered once per connection; later syncs close on their own.
    private var historyOfferedKey: String { "portal.historyOffered.\(connection.id)" }

    /// `dataStore`: the login's own (`AppModel.portalDataStore`, #3001).
    init(connection: BankConnection, dataStore: WKWebsiteDataStore) {
        self.connection = connection
        _browser = State(initialValue: PortalBrowser(url: connection.connector.portalURL ?? URL(string: "about:blank")!,
                                                     domains: PortalDomains(kind: connection.connector),
                                                     websiteDataStore: dataStore))
    }

    private var info: String {
        if let blocked = browser.blockedHost {
            return String(localized: "Unsichere Seite blockiert (\(blocked)) – nur HTTPS-Seiten werden geöffnet.")
        }
        if browser.onLoginPage { return String(localized: "Melden Sie sich wie gewohnt an (Benutzername, Passwort, 2FA) und öffnen Sie die Umsatzübersicht.") }
        if !openHolds.isEmpty && importedCount > 0 {
            return String(localized: "\(importedCount) Umsätze übernommen. \(openHolds.count) vorgemerkte Umsätze sind nicht mehr offen, ihre Buchung wurde aber noch nicht gefunden. Öffnen Sie im Portal den vorherigen Abrechnungszeitraum.")
        }
        if !openHolds.isEmpty {
            return String(localized: "\(openHolds.count) vorgemerkte Umsätze sind nicht mehr offen, ihre Buchung wurde aber noch nicht gefunden. Öffnen Sie im Portal den vorherigen Abrechnungszeitraum.")
        }
        if holdsToCheck > 0 {
            return String(localized: "\(holdsToCheck) vorgemerkte Umsätze sind nicht mehr offen. „Umsätze übernehmen“ gleicht sie mit den Buchungen ab – liegt eine Buchung in einem früheren Abrechnungszeitraum, öffnen Sie diesen vorher im Portal.")
        }
        if connection.connector == .amazonVisa
            && (visaChoiceSuperseded || browser.visaNeedsFlush
                || visaUnacknowledgedRevision == browser.visaCaptureRevision) {
            return String(localized: "Erneut versuchen") + ": "
                + String(localized: "Umsätze übernehmen (\(recognized) erkannt)")
        }
        if browsingHistory {
            return String(localized: "Öffnen Sie im Portal frühere Abrechnungszeiträume. „Umsätze übernehmen“ übernimmt alle erkannten Umsätze und schließt das Fenster.")
        }
        if importedCount > 0 && olderOffered {
            return String(localized: "\(importedCount) Umsätze übernommen. Für ältere Umsätze im Portal „Umsätze anzeigen“ wählen und den SMS-Code bestätigen – die Übernahme läuft danach automatisch weiter.")
        }
        if loadingStatements { return String(localized: "Kontoauszüge werden geladen …") }
        if let card = loadingCard { return String(localized: "Umsätze der Karte „\(card)“ werden geladen …") }
        if importedCount > 0 { return String(localized: "\(importedCount) Umsätze übernommen – weitere werden geladen …") }
        if recognized == 0 { return String(localized: "Angemeldet – öffnen Sie die Umsatzübersicht, damit das Portal die Buchungen lädt.") }
        return String(localized: "\(recognized) Umsätze erkannt – Übernahme startet automatisch, sobald die Seite fertig geladen ist.")
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                SymbolTile(symbol: "safari", tint: connection.connector.tint, size: 28)
                VStack(alignment: .leading, spacing: 1) {
                    Text("\(redaction.masking(connection.displayName)) – Direkt-Login").appFont(.headline)
                    Text(info).appFont(.caption).foregroundStyle(Theme.secondary)
                }
                Spacer()
                Label("Erkannte Umsätze: \(recognized)", systemImage: recognized > 0 ? "checkmark.circle.fill" : "circle.dashed")
                    .appFont(.caption, weight: .medium)
                    .foregroundStyle(recognized > 0 ? Theme.inflow : Theme.secondary)
                if busy || browser.loading { ProgressView().controlSize(.small) }
            }
            .padding(14)
            Divider()
            PortalWebView(browser: browser)
                .allowsHitTesting(!browser.visaNeedsFlush)
                .macFrame(minWidth: 760, minHeight: 520)
                .overlay {
                    // GiroCrab switches the cards itself: the page stays hidden meanwhile,
                    // so nobody clicks into it or imports a half-loaded card (#243).
                    if cardsPending, recognized > 0, !browser.onLoginPage {
                        VStack(spacing: 12) {
                            ProgressView()
                            Text("Karten werden geladen …").appFont(.headline)
                            if let card = loadingCard {
                                Text(card).appFont(.callout).foregroundStyle(Theme.secondary)
                            }
                        }
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .background(Theme.canvas)
                    }
                }
            Divider()
            HStack {
                Button(importedCount > 0 ? "Fertig" : "Abbrechen", role: .cancel) { requestClose() }
                    .keyboardShortcut(.cancelAction)
                    .disabled(connection.connector == .amazonVisa && busy)
                if connection.connector.portalHasBillingPeriods && !browsingHistory {
                    Button { browsingHistory = true } label: {
                        Label("Ältere Abrechnungen laden", systemImage: "clock.arrow.circlepath")
                    }
                    .help("Lässt dieses Fenster offen, damit Sie im Portal frühere Abrechnungszeiträume öffnen können.")
                }
                Button { importing = true } label: { Label("CSV- oder PDF-Kontoauszug importieren …", systemImage: "doc.badge.plus") }
                    .disabled(connection.connector == .amazonVisa && (busy || browser.visaNeedsFlush))
                if connection.connector == .americanExpress || connection.connector == .amazonVisa,
                   !browser.onLoginPage, browser.onPortal {
                    Button {
                        statementsLoadedByHand = true
                        Task { await loadStatements(all: true) }
                    } label: {
                        Label("Alle Kontoauszüge laden", systemImage: "doc.on.doc")
                    }
                    .help("Lädt alle Kontoauszüge, die das Portal anbietet und die noch nicht im Tresor sind.")
                    .disabled(busy || loadingStatements || browser.visaNeedsFlush)
                }
                // Developer tool, hidden from everyday use (--developer). Also offered on
                // the login page: the dump records `on_login_page` itself.
                if model.options.developer && recognized == 0 {
                    Button("Portal-Struktur prüfen") { Task { await dumpSchema() } }
                        .help("Speichert nur Feldnamen und Typen (keine Werte) in eine Datei im temporären Ordner der App")
                }
                Spacer()
                Button("Umsätze übernehmen (\(recognized) erkannt)") { Task { await attempt(fromButton: true) } }
                    .keyboardShortcut(.defaultAction)
                    .buttonStyle(.borderedProminent)
                    .disabled(busy || cardsPending || !Self.canImport(recognized: recognized,
                        visaComplete: visaHistoryComplete, visaNeedsFlush: browser.visaNeedsFlush))
            }
            .padding(12)
        }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.commaSeparatedText, .plainText, .pdf, .data]) { result in
            if case .success(let url) = result {
                model.importStatement(connection, url: url)
                close()
            }
        }
        .task {
            if connection.connector == .amazonVisa {
                visaVaultPin = model.pinVault()
                visaVaultRevision = model.vaultRevision
                await recoverVisaHistory()
            }
            // Billing-period portals: the first sync of a connection offers the older periods.
            if connection.connector.portalHasBillingPeriods && !AppDefaults.store.bool(forKey: historyOfferedKey) {
                browsingHistory = true
            }
            // Count recognised bookings live; auto-import when bookings or a complete Visa
            // proof are available, past login/2FA, and the count has been stable for 4 s.
            // Never while browsing older periods: the automatic import closes the sheet.
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 1_500_000_000)
                guard !busy, !loadingStatements,
                      connection.connector != .amazonVisa || !importing else { continue }
                // Never request another page while uncommitted booking bodies
                // exceed the buffer budget. Save them without acknowledging history.
                if browser.visaNeedsFlush {
                    if visaLastFlushSequence != browser.visaBodySequence {
                        visaLastFlushSequence = browser.visaBodySequence
                        _ = await attempt(closing: false, flushBuffer: true)
                    }
                    continue
                }
                let urlLogin = browser.onLoginPage
                let domLogin = connection.connector == .amazonVisa && !urlLogin && !browser.loading
                    ? await browser.hasLoginForm(onlyHost: connection.connector.portalURL?.host) : false
                let loginPage = urlLogin || domLogin == true
                if AppModel.supportsStoredPortalLogin(connection.connector),
                   loginAttempt.shouldFill(loginPage: loginPage, settled: !browser.loading && domLogin != nil),
                   browser.onPortal {
                    loginAttempt.finished = await Self.fillStoredLogin(connection, model: model, browser: browser,
                        missingTries: $loginAttempt.missingTries, requireLoginForm: !urlLogin)
                }
                let away = loginPage || domLogin == nil || browser.onLoginPage || !browser.onPortal
                if visaResumeAfterInteraction {
                    // The last close check found an active SMS interaction.
                    // Wait even off the transaction route before navigating.
                    guard !away, !browser.loading else { continue }
                    let check = await browser.pager(clickMore: false)
                    guard !Task.isCancelled, check.readable, !check.interaction.active,
                          !check.trafficPending, !browser.visaTrafficPending else { continue }
                    visaResumeAfterInteraction = false
                    if browser.currentURL?.path != connection.connector.portalTransactionsURL?.path {
                        resumeVisaTransactions()
                        continue
                    }
                }
                // Edenred: start the sign-in from the start page (an open SSO session signs in on
                // its own), then open the card's transaction history, which loads the bookings.
                if connection.connector == .edenred, !away, !browser.loading, let here = browser.currentURL {
                    if !edenredLoginOpened, here.path == "/" || here.path == "/page/home",
                       let login = URL(string: "https://nutzer.edenred.de/login") {
                        edenredLoginOpened = true
                        browser.webView.load(URLRequest(url: login))
                        continue
                    }
                    if !edenredHistoryOpened, here.path.hasPrefix("/page/dashboard"), let history = browser.edenredHistoryURL() {
                        edenredHistoryOpened = true
                        browser.webView.load(URLRequest(url: history))
                        continue
                    }
                }
                let rows = away ? "[]" : await browser.domRowsJSON()
                let n = away ? 0 : await model.previewPortalCapture(connection, bodies: browser.bodies, domRowsJSON: rows)
                if n != lastSeenCount || n != recognized { lastSeenCount = n; lastChange = Date() }
                recognized = n
                if !openedTransactions, !away, !browser.loading,
                   let list = connection.connector.portalTransactionsURL, let here = browser.currentURL,
                   here.host == list.host {
                    openedTransactions = true
                    if here.path != list.path {
                        browser.webView.load(URLRequest(url: list))
                        if connection.connector == .amazonVisa { continue }
                    }
                }
                // Visa: stop only after a proven date boundary. If the schema, ordering or
                // card ownership is unclear, keep the previous full paging behavior.
                var pager = PortalBrowser.Pager()
                if connection.connector == .amazonVisa {
                    visaHistoryComplete = false
                    visaCompleteKey = nil
                    guard !visaChoiceSuperseded, !away, !browser.loading, !browser.visaTrafficPending,
                          browser.currentURL?.path == connection.connector.portalTransactionsURL?.path else { continue }
                    if visaHistory == nil { await recoverVisaHistory() }
                    guard !busy else { continue }
                    let revision = browser.visaCaptureRevision
                    let key = visaCoverageKey
                    var coverage: VisaPortalCoverage? = nil
                    if let target = visaHistory, let key, !browser.visaCaptureTruncated,
                       browser.cardKeys.count <= 1 {
                        if let cached = visaCoverageCache?.value(for: key) {
                            coverage = cached
                        } else {
                            coverage = await model.visaPortalCoverage(target, pages: browser.visaBookingPages)
                            if let coverage, key == visaCoverageKey {
                                visaCoverageCache = VisaCoverageCache(key: key, coverage: coverage)
                            }
                        }
                    }
                    guard !Task.isCancelled, !busy, revision == browser.visaCaptureRevision,
                          key == visaCoverageKey, !browser.loading, !browser.visaTrafficPending,
                          browser.currentURL?.path == connection.connector.portalTransactionsURL?.path,
                          visaPinCurrent else { continue }
                    guard !browser.visaNeedsFlush else { continue }
                    let reached = coverage?.reached == true
                    let restart = coverage?.restartNeeded == true && !visaRestarted
                    pager = await browser.pager(clickMore: !reached && !restart)
                    guard pager.readable, !Task.isCancelled, !busy, !pager.trafficPending,
                          !browser.visaTrafficPending, revision == browser.visaCaptureRevision,
                          key == visaCoverageKey else {
                        lastChange = Date()
                        continue
                    }
                    if pager.interaction.active {
                        // A modal can cover the transaction route without changing its URL.
                        // Leave it to the user; resume only once the portal removes it.
                        lastChange = Date()
                        continue
                    }
                    // A terminal sequence followed by an unlinked cursor (e.g. after
                    // SMS unlock) is not evidence. Try one fresh document while the
                    // portal is idle; keep all recognized bookings for manual import.
                    if restart && !pager.older {
                        if Date().timeIntervalSince(lastChange) > 4,
                           browser.lastCapture.map({ Date().timeIntervalSince($0) > 4 }) == true {
                            visaRestarted = true
                            lastChange = Date()
                            browser.webView.reload()
                        }
                        continue
                    }
                    if restart && pager.moreEnabled {
                        _ = await browser.pager(clickMore: true)
                        lastChange = Date()
                        continue
                    }
                    olderOffered = pager.older
                    // The button may still be visible when enough pages were loaded.
                    visaHistoryComplete = Self.visaComplete(target: visaHistory, coverage: coverage, pager: pager)
                    visaCompleteKey = visaHistoryComplete ? key : nil
                    if reached { pager.moreEnabled = false }
                    if pager.moreEnabled { lastChange = Date() }
                    if !pager.moreEnabled, n > 0, !loggedLabels {
                        loggedLabels = true
                        AppModel.debugLog("portal pager: older=\(pager.older) buttons=\(pager.labels.joined(separator: " | "))")
                    }
                }
                // Amex: open every card of the switcher once before importing (#243).
                if cardsPending, n > 0, !away {
                    if cardsSince == nil { cardsSince = Date() }
                    if Self.cardRoundTimedOut(since: cardsSince) {
                        AppModel.debugLog("portal cards: gave up, \(cardQueue?.count ?? -1) left")
                        cardQueue = []
                        loadingCard = nil
                        model.toast = String(localized: "Nicht alle Karten ließen sich öffnen – übernommen werden die bisher geladenen Karten.")
                    }
                }
                if Self.switchesCard(isAmex: connection.connector == .americanExpress, recognized: n, away: away,
                                     quietFor: Date().timeIntervalSince(lastChange)) {
                    if await openNextCard() { lastChange = Date(); continue }
                }
                let completeVisa = connection.connector == .amazonVisa && visaHistoryComplete
                    && !statementsLoadedByHand
                    && visaUnacknowledgedRevision != browser.visaCaptureRevision
                let newVisaBookings = connection.connector == .amazonVisa && browser.hasUnstoredVisaBookings
                    && n > 0 && visaUnacknowledgedRevision != browser.visaCaptureRevision
                if !browsingHistory, n > importedCount || completeVisa || newVisaBookings, !away, !pager.moreEnabled,
                   connection.connector != .amazonVisa || visaUnacknowledgedRevision != browser.visaCaptureRevision,
                   Date().timeIntervalSince(lastChange) > 4 {
                    // The automatic import closes the sheet, so it never runs while stored pending
                    // charges are no longer listed: they are matched (or discarded) via the button.
                    let unlisted = await model.portalOpenHolds(connection, bodies: browser.bodies)
                    if !unlisted.isEmpty {
                        holdsToCheck = unlisted.count
                        browsingHistory = true
                        continue
                    }
                    // First sync with older history on offer: store what is there, but keep
                    // the sheet open so the user can unlock the rest (SMS code).
                    let firstSync = importedCount == 0 && !AppDefaults.store.bool(forKey: historyOfferedKey)
                    // An explicit longer request must offer the SMS unlock on later syncs too.
                    let keepOpen = Self.keepsPortalOpen(isVisa: connection.connector == .amazonVisa,
                        visaComplete: visaHistoryComplete, older: pager.older, firstSync: firstSync,
                        statementsLoadedByHand: statementsLoadedByHand)
                    if await attempt(closing: !keepOpen) {
                        if !keepOpen && openHolds.isEmpty { return }
                        importedCount = n
                    }
                }
            }
        }
        .interactiveDismissDisabled(!openHolds.isEmpty
            || (connection.connector == .amazonVisa && busy))
        .alert("Vorgemerkte Umsätze nicht gefunden", isPresented: $confirmDiscard) {
            Button("Weiter suchen", role: .cancel) {}
            // Holds stay pending and are checked again on the next sync.
            Button("Vorerst behalten") { close() }
            Button("Verwerfen und schließen", role: .destructive) {
                Task {
                    await model.discardPortalHolds(connection, ids: openHolds.map(\.id))
                    close()
                }
            }
        } message: {
            Text(discardMessage)
        }
        .onDisappear { browser.teardown() }
    }

    struct VisaCoverageCache {
        struct Key: Equatable {
            let sessionID: String
            let captureRevision: Int
            let vaultRevision: Int
            let totalsVersion: Int
        }
        let key: Key
        let coverage: VisaPortalCoverage

        func value(for requested: Key) -> VisaPortalCoverage? {
            key == requested ? coverage : nil
        }
    }

    private var visaPinCurrent: Bool {
        guard let pin = visaVaultPin else { return false }
        return model.isCurrent(pin) && visaVaultRevision == model.vaultRevision
    }

    private var visaCoverageKey: VisaCoverageCache.Key? {
        guard let target = visaHistory else { return nil }
        return VisaCoverageCache.Key(sessionID: target.sessionId, captureRevision: browser.visaCaptureRevision,
                                     vaultRevision: model.vaultRevision, totalsVersion: model.totalsVersion)
    }

    /// Reaching a bounded cutoff and exhausting an explicitly unbounded
    /// history are different proofs. A terminal page alone never completes
    /// a bounded request, even if the portal hides the older-history control.
    static func visaComplete(target: VisaPortalHistory?, coverage: VisaPortalCoverage?,
                             pager: PortalBrowser.Pager) -> Bool {
        guard let target, let coverage, pager.readable,
              !pager.interaction.active, !pager.trafficPending else { return false }
        let bootstrap = target.singleAccount && target.request == nil && target.knownAccount != nil
        return coverage.reached || ((target.maximum || bootstrap) && target.since == nil
            && coverage.exhausted && !pager.moreEnabled && !pager.older)
    }

    static func canImport(recognized: Int, visaComplete: Bool, visaNeedsFlush: Bool) -> Bool {
        recognized > 0 || visaComplete || visaNeedsFlush
    }

    /// A deliberate incomplete import can still close. A prepared completion
    /// (automatic or manual) must not close past newly observed booking traffic.
    static func visaNeedsFollowUp(fromButton: Bool, prepared: Bool,
                                  bookingRevision: Int, latest: Int,
                                  interactionActive: Bool = false) -> Bool {
        (prepared && interactionActive) || ((!fromButton || prepared) && bookingRevision != latest)
    }

    static func keepsPortalOpen(isVisa: Bool, visaComplete: Bool, older: Bool,
                                firstSync: Bool, statementsLoadedByHand: Bool) -> Bool {
        statementsLoadedByHand || (isVisa ? !visaComplete : older && firstSync)
    }

    private func recoverVisaHistory() async {
        guard visaHistory == nil, let pin = visaVaultPin, visaPinCurrent else { return }
        let target = await model.visaPortalHistory(connection.id, pin: pin)
        guard !Task.isCancelled, visaPinCurrent, visaHistory == nil else { return }
        visaHistory = target
    }

    enum VisaTargetRefresh: Equatable {
        case unchanged, refreshed, superseded
    }

    /// The retry marker can be renewed by another interrupted import of the
    /// same choice. A new selection (even the same range) is not ours to finish.
    static func visaTargetRefresh(cached: VisaPortalHistory, fresh: VisaPortalHistory) -> VisaTargetRefresh {
        guard cached.request == fresh.request, cached.requestInstance == fresh.requestInstance,
              cached.knownAccount == nil || cached.knownAccount == fresh.knownAccount else {
            return .superseded
        }
        // Every lookup has a new session ID. Keep the existing one when nothing
        // relevant changed, so a valid proof can survive the read-only lookup.
        return cached.retryMarker == fresh.retryMarker && cached.since == fresh.since
            && cached.maximum == fresh.maximum && cached.singleAccount == fresh.singleAccount
            && cached.knownAccount == fresh.knownAccount && cached.startedOn == fresh.startedOn
            ? .unchanged : .refreshed
    }

    private func refreshVisaTargetForImport() async -> VisaTargetRefresh? {
        guard let cached = visaHistory, let pin = visaVaultPin, visaPinCurrent else { return nil }
        if visaChoiceSuperseded { return .superseded }
        guard let fresh = await model.visaPortalHistory(connection.id, pin: pin),
              !Task.isCancelled, visaPinCurrent else { return nil }
        let refresh = Self.visaTargetRefresh(cached: cached, fresh: fresh)
        if refresh != .unchanged {
            visaHistoryComplete = false
            visaCompleteKey = nil
            visaCoverageCache = nil
            if refresh == .refreshed {
                visaHistory = fresh
            } else {
                visaChoiceSuperseded = true
            }
        }
        return refresh
    }

    /// Imports what is recognised and closes. Unresolved pending charges (#629) keep the
    /// sheet open in history mode: from the button with the discard warning right away,
    /// from the automatic import with the hint only.
    @discardableResult
    private func attempt(closing: Bool = true, fromButton: Bool = false, flushBuffer: Bool = false) async -> Bool {
        guard !busy else { return false }
        busy = true
        defer { busy = false }
        var complete = false
        let visa = connection.connector == .amazonVisa
        if visa {
            if visaHistory == nil { await recoverVisaHistory() }
            let expectedCompletion = !flushBuffer && closing && visaHistoryComplete
            guard let refresh = await refreshVisaTargetForImport() else { return false }
            // Recompute coverage before a closing import of a refreshed target.
            // A superseded sheet can still save bookings explicitly (or flush)
            // but never acknowledges the newer choice or closes automatically.
            if refresh == .refreshed && expectedCompletion { return false }
            if refresh == .superseded && !fromButton && !flushBuffer {
                visaUnacknowledgedRevision = browser.visaCaptureRevision
                return false
            }
        }
        let rows = flushBuffer ? "[]" : await browser.domRowsJSON()
        if visa && !visaChoiceSuperseded {
            if !flushBuffer {
                // Recheck the proof even if the recognized counter is unchanged.
                let expectedCompletion = closing && visaHistoryComplete
                let check = await browser.pager(clickMore: false)
                let stable = visaHistoryComplete && !browser.loading && !browser.visaCaptureTruncated
                    && !browser.visaTrafficPending && browser.cardKeys.count <= 1
                    && visaCompleteKey != nil && visaCompleteKey == visaCoverageKey
                    && browser.onPortal && browser.currentURL?.path == connection.connector.portalTransactionsURL?.path
                    && check.readable && !check.interaction.active && !check.trafficPending
                    && (visaHistory?.since != nil || (!check.moreEnabled && !check.older))
                if stable {
                    complete = closing
                } else {
                    visaHistoryComplete = false
                    visaCompleteKey = nil
                    // A completion that became stale during the probe is not
                    // a deliberate request to close an incomplete history.
                    if expectedCompletion { return false }
                }
                // Only a deliberate click can close an incomplete Visa history.
                guard fromButton || (check.readable && !check.interaction.active
                    && !check.trafficPending && !browser.visaTrafficPending && (!closing || stable)) else { return false }
            }
        }
        guard !Task.isCancelled,
              !visa || visaPinCurrent else { return false }
        let bodies = browser.bodies
        let revision = browser.visaCaptureRevision
        let bookingRevision = browser.visaBookingRevision
        let bodySequence = browser.visaBodySequence
        if visa { visaCoverageCache = nil }
        let result = await model.importPortalCapture(connection, bodies: bodies, cardKeys: browser.bodyCards,
                                                 cards: browser.cards, domRowsJSON: rows,
                                                 visaHistory: visaHistory, visaPin: visaVaultPin,
                                                 visaComplete: complete)
        guard !Task.isCancelled else { return false }
        if visa, !visaPinCurrent {
            visaUnacknowledgedRevision = revision
            return false
        }
        guard result.stored else {
            if visa { visaUnacknowledgedRevision = revision }
            return false
        }
        if visa {
            if result.allStored {
                browser.markVisaBodiesStored(through: bodySequence)
            } else {
                visaUnacknowledgedRevision = revision
            }
        }
        importedCount = max(importedCount, recognized)
        if flushBuffer { return result.allStored }
        if visa && visaChoiceSuperseded {
            visaUnacknowledgedRevision = revision
            return false
        }
        holdsToCheck = 0
        // The ordinary preview intentionally ignores a capture with no posted
        // rows. A verified empty history has its own exact Core hold result.
        let unmatchedHolds = if !result.unlistedHolds.isEmpty {
            result.unlistedHolds
        } else {
            await model.portalOpenHolds(connection, bodies: bodies)
        }
        guard !Task.isCancelled,
              !visa || visaPinCurrent else { return false }
        let automaticVisa = visa && !fromButton
        let prepared = result.completion != nil
        let lateBookings = visa && Self.visaNeedsFollowUp(fromButton: fromButton,
            prepared: prepared || complete, bookingRevision: bookingRevision, latest: browser.visaBookingRevision)
        if lateBookings || (automaticVisa && revision != browser.visaCaptureRevision) { return false }
        openHolds = unmatchedHolds
        if !openHolds.isEmpty {
            // its posting may be in an older billing period
            browsingHistory = true
            if fromButton { confirmDiscard = true }
            return true
        }
        // A stored booking list can still have an open history obligation.
        if visa && complete && !prepared {
            visaUnacknowledgedRevision = revision
            visaHistoryComplete = false
            visaCompleteKey = nil
            // Even a button-triggered completion is not a successful finish.
            // Keep the retry hint visible; the separate close button can stop.
            return false
        }
        if closing {
            if !visa || !visaStatementsCheckedOnClose {
                if visa { visaStatementsCheckedOnClose = true }
                await loadStatements()
            }
            // Statement navigation can replace the document without capturing
            // bookings. Check the last script probe and the booking revision
            // before finalising, with no suspension between commit and close.
            let finalPager = prepared ? await browser.pager(clickMore: false) : PortalBrowser.Pager()
            guard !Task.isCancelled,
                  !visa || visaPinCurrent else { return false }
            let interactionActive = prepared && finalPager.interaction.active
            let needsFollowUp = visa && (Self.visaNeedsFollowUp(fromButton: fromButton,
                prepared: prepared, bookingRevision: bookingRevision, latest: browser.visaBookingRevision,
                interactionActive: interactionActive)
                || browser.visaNeedsFlush
                || (prepared && (!finalPager.readable || finalPager.trafficPending || browser.loading
                    || browser.visaTrafficPending || browser.hasUnstoredVisaBookings)))
            if needsFollowUp {
                // Do not navigate away from an active SMS dialog, even if
                // statement navigation took it off the transaction route.
                if interactionActive {
                    visaResumeAfterInteraction = true
                } else {
                    resumeVisaTransactions()
                }
                return false
            }
            if let completion = result.completion {
                guard let target = visaHistory, let pin = visaVaultPin else { return false }
                if !model.finishVisaHistory(connection.id, target: target, completion: completion, pin: pin) {
                    visaUnacknowledgedRevision = browser.visaCaptureRevision
                    visaHistoryComplete = false
                    visaCompleteKey = nil
                    resumeVisaTransactions()
                    return false
                }
            }
            close()
        }
        return true
    }

    private func resumeVisaTransactions() {
        if browser.onPortal, !browser.onLoginPage, let list = connection.connector.portalTransactionsURL,
           let here = browser.currentURL, here.host == list.host, here.path != list.path {
            browser.webView.load(URLRequest(url: list))
        }
    }

    /// Amex / Amazon Visa: downloads the new statement PDFs while the portal session is
    /// open; `all` without the two-year limit (button), else the recent ones before
    /// closing. A download already running is waited for, so closing never cuts it off.
    private func loadStatements(all: Bool = false) async {
        guard connection.connector == .americanExpress || connection.connector == .amazonVisa else { return }
        guard !loadingStatements else {
            while loadingStatements {
                // the sheet went away: stop waiting
                do { try await Task.sleep(nanoseconds: 200_000_000) } catch { return }
            }
            return
        }
        loadingStatements = true
        defer { loadingStatements = false }
        let r = await model.importPortalStatementPDFs(connection, browser: browser, all: all)
        guard connection.connector != .amazonVisa || visaPinCurrent else { return }
        var notes: [String] = []
        if r.added > 0 { notes.append(String(localized: "\(r.added) neue Kontoauszüge")) }
        if r.failed > 0 { notes.append(String(localized: "\(r.failed) Kontoauszüge konnten nicht geladen werden – beim nächsten Abruf erneut versuchen.")) }
        if notes.isEmpty, all { notes.append(String(localized: "Keine neuen Kontoauszüge")) }
        guard !notes.isEmpty else { return }
        let note = notes.joined(separator: " · ")
        model.toast = all ? note : (model.toast.map { $0 + " · " } ?? "") + note
    }

    /// Closing with unresolved pending charges asks first: they would be discarded.
    private func requestClose() {
        guard connection.connector != .amazonVisa || !busy else { return }
        guard openHolds.isEmpty else { confirmDiscard = true; return }
        if browser.visaNeedsFlush { close(); return }
        // a running statement download finishes first
        let cardPortal = connection.connector == .americanExpress || connection.connector == .amazonVisa
        if loadingStatements || (importedCount > 0 && cardPortal) {
            Task { await loadStatements(); close() }
        } else {
            close()
        }
    }

    /// Alert text (alerts are never part of a bug report picture).
    private var discardMessage: String {
        let lines = openHolds.map { h in
            "\(DateText.medium(h.bookingDate)) · \(h.counterparty) · \(Money.format(h.amountCents))"
        }
        return String(localized: "Zu diesen Vormerkungen wurde weder ein offener noch ein gebuchter Umsatz gefunden:")
            + "\n\n" + lines.joined(separator: "\n") + "\n\n"
            + String(localized: "„Vorerst behalten“ lässt sie als Vormerkung stehen; beim nächsten Abruf wird erneut gesucht.")
    }

    /// Stop after the result for this login, not for the lifetime of the sheet.
    /// Loading or an unanswered DOM probe is not evidence that the login ended.
    struct StoredLoginAttempt {
        var finished = false
        var missingTries = 0

        mutating func shouldFill(loginPage: Bool, settled: Bool) -> Bool {
            guard settled else { return false }
            if !loginPage {
                finished = false
                missingTries = 0
            }
            return loginPage && !finished
        }
    }

    /// What to do with the stored portal login on this poll. `.retry` keeps the poll
    /// running (the vault has not answered: at app start it opens for a moment;
    /// treating that as "nothing stored" latched the autofill off for one test run
    /// and the login form stayed empty after a restart).
    enum StoredLoginStep {
        case fill(user: String, password: String)
        case retry
        case done
    }

    static func storedLoginStep(autofillDisabled: Bool, vaultAnswered: Bool,
                                storedUser: String, password: String,
                                connectionIsAmazonVisa: Bool,
                                tryCount: Int = 0) -> StoredLoginStep {
        if autofillDisabled { return .done }
        // an unanswered vault is retried (a restart catches it while opening) —
        // but a vault that stays closed (e.g. a real read error) ends the poll,
        // or every poll would read again and log for the whole session
        guard vaultAnswered else { return tryCount < 20 ? .retry : .done }
        // A card label is never a portal login. Legacy labels stored in the
        // secret are ignored; Amazon Visa needs an explicit email and access code.
        if connectionIsAmazonVisa {
            guard let email = AppModel.amazonVisaPortalEmail(storedUser), !password.isEmpty else { return .done }
            return .fill(user: email, password: password)
        }
        let user = storedUser
        // nothing stored (or only a user name that was never given): stop polling
        guard !user.isEmpty else { return .done }
        return .fill(user: user, password: password)
    }

    /// Fills the stored user name and password into the portal's login form. True once
    /// done (filled, or the form holds another user's login), or when nothing is stored;
    /// false while the form is not there yet, the vault has not answered, or privacy
    /// mode / a bug-report capture hides personal data.
    static func fillStoredLogin(_ connection: BankConnection, model: AppModel, browser: PortalBrowser,
                                missingTries: Binding<Int>, requireLoginForm: Bool = false) async -> Bool {
        // privacy mode or a running bug-report capture: nothing is read or typed now;
        // the poll goes on and fills once the redaction ends (a transient state must
        // not end the autofill for the session). The environment value in this
        // running task is a snapshot of the first render — privacy mode is re-read
        // from its defaults switch, before the vault read and after it (the read
        // can outlast the switch).
        func redactedNow() -> Bool {
            // the capture redaction live (`ReportRedactionState` mirrors it —
            // the environment value in this running task is a snapshot of the
            // first render), privacy mode fresh from its defaults switch, the
            // launch options are static
            let scope = (UserDefaults.standard.string(forKey: PrivacyMode.scopeKey))
                .flatMap(PrivacyMode.Scope.init(rawValue:)) ?? PrivacyMode.defaultScope
            return !ReportRedactionState.shared.current.isEmpty
                || !LaunchOptions.current.redaction.isEmpty
                || PrivacyMode.redaction(
                    enabled: UserDefaults.standard.bool(forKey: PrivacyMode.enabledKey),
                    scope: scope) != []
        }
        guard !redactedNow() else { return false }
        let id = connection.id
        var answered = true
        var storedUser = "", password = ""
        do {
            let stored: (String, String)? = try await model.vaultOffMain {
                (try $0.getSetting(key: AppModel.portalLoginKey(id)) ?? "", try $0.getSetting(key: "pin.conn.\(id)") ?? "")
            }
            if let stored {
                (storedUser, password) = stored
            } else {
                answered = false
            }
        } catch {
            answered = false
        }
        // privacy turned on while the read was pending: nothing is processed
        // or typed — the next poll decides fresh
        guard !redactedNow() else { return false }
        // the limit counts consecutive unanswered reads: an answered vault
        // starts fresh, recoveries must not be spent on the earlier gap
        if answered { missingTries.wrappedValue = 0 }
        let step = storedLoginStep(
            autofillDisabled: AppDefaults.store.bool(forKey: AppModel.portalLoginAutofillDisabledKey(id)),
            vaultAnswered: answered, storedUser: storedUser, password: password,
            connectionIsAmazonVisa: connection.connector == .amazonVisa,
            tryCount: missingTries.wrappedValue)
        switch step {
        case .done:
            AppModel.debugLog("portal: stored login autofill ended – \(answered ? "nothing stored or autofill off" : "vault did not answer (\(missingTries.wrappedValue) tries)")")
            return true
        case .retry:
            missingTries.wrappedValue += 1
            AppModel.debugLog("portal: stored login not readable yet – read again (\(missingTries.wrappedValue).)")
            return false
        case let .fill(user, password):
            let onlyHost = requireLoginForm ? connection.connector.portalURL?.host
                : (connection.connector == .airPlus ? AirPlusWebSheet.signInHost : nil)
            let filled = await browser.fillLogin(
                user: user, password: password,
                onlyHost: onlyHost,
                usernameFirst: connection.connector == .amazonVisa,
                requireLoginForm: requireLoginForm,
                codeEntryURL: connection.connector == .amazonVisa ? connection.connector.portalURL : nil)
            if filled { AppModel.debugLog("portal: stored login autofill finished (password \(password.isEmpty ? "no" : "yes"))") }
            return filled
        }
    }

    /// Amex: switches the portal to the next card not seen yet. Returns true while
    /// switching (the caller waits for its bookings), false once every card was opened.
    private func openNextCard() async -> Bool {
        if cardQueue == nil {
            let list = await browser.amexCards()
            var queue = list.cards
            if let current = list.cards.first(where: { $0.number == list.current }) {
                browser.labelCurrentCard(name: current.name, number: current.number)
                queue.removeAll { $0.number == current.number }
            }
            // A single card: nothing to switch to. Without a card key on the booking list
            // the cards could not be told apart, and switching would mix their bookings.
            cardQueue = list.cards.count > 1 && browser.listCard != nil ? queue : []
            AppModel.debugLog("portal cards: \(list.cards.count)")
        }
        guard var queue = cardQueue, !queue.isEmpty else {
            loadingCard = nil
            return false
        }
        let next = queue.removeFirst()
        cardQueue = queue
        loadingCard = next.name
        await browser.selectAmexCard(name: next.name, number: next.number)
        return true
    }

    /// Keys-only structure dump (all strings/numbers masked) for debugging portal changes.
    private func dumpSchema() async {
        let rows = await browser.domRowsJSON()
        let core = portalSchemaDump(jsonBodies: browser.bodies, domRowsJson: rows)
        let shape = await browser.domShapeJSON()
        let paths = (try? JSONSerialization.data(withJSONObject: browser.seenPaths)).flatMap { String(data: $0, encoding: .utf8) } ?? "[]"
        let dump = "{\n\"core\": \(core),\n\"json_paths\": \(paths),\n\"dom_shape\": \(shape),\n\"on_login_page\": \(browser.onLoginPage)\n}"
        // The user's own temporary folder, readable by the owner only: the shape of a
        // banking portal is nothing for other accounts on this Mac.
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("girocrab-portal-schema.json")
        do {
            try Data(dump.utf8).write(to: file, options: .atomic)
            try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: file.path)
            model.toast = String(localized: "Struktur gespeichert: \(file.path) (\(browser.bodies.count) Antworten, ohne Werte)")
            #if os(macOS)
            // The toast is brief and hidden in privacy mode; nobody finds this folder by hand.
            NSWorkspace.shared.activateFileViewerSelecting([file])
            #endif
        } catch {
            model.errorMessage = describe(error)
        }
    }

    private func close() {
        if importedCount > 0 { AppDefaults.store.set(true, forKey: historyOfferedKey) }
        model.webLoginConnection = nil
        dismiss()
    }
}
