import CryptoKit
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// What the user asks for waits a moment while the banking policy is downloaded. A scheduled fetch
/// due in that moment lets it go first: it would clear what was asked for (statements, Postbox, one
/// account), and "Alle Konten abrufen" would not start at all.
@MainActor
final class RequestBeforeScheduledFetchTests: XCTestCase {
    private var model: AppModel!
    private var folder: URL!
    private var fetcher: HeldFetcher?
    private var scheduled: BankConnection!
    private var login: BankConnection!
    private var postboxLogin: BankConnection!
    private var account: Account!
    private let key = Curve25519.Signing.PrivateKey()

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: [], environment: [:]))
        model.bankingPolicy = BankingPolicy(publicKeys: [], store: MemoryBankingPolicyStore(),
                                            fetcher: nil, bundled: nil, distribution: .developerID,
                                            bundleVersion: "1")
        folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        let vault = try Vault.open(path: folder.appendingPathComponent("test.girocrab").path,
                                   key: Data(repeating: 0x54, count: 32))
        // The demo login routes each to the simulated connector, also outside the demo vault.
        let ids = try [
            vault.addBankConnection(connector: .hanseaticBank, displayName: "", loginName: "demo"),
            vault.addBankConnection(connector: .ffb, displayName: "", loginName: "demo"),
            vault.addFintsConnection(blz: "50010517", url: "https://bank.invalid/fints", displayName: "",
                                     loginName: "demo", tanMedium: ""),
        ]
        for id in ids { AppDefaults.store.removeObject(forKey: AutoSync.attemptKey(id)) }
        model.useVault(vault, demo: true)
        // Allow a manual tick without starting the periodic task or marking this as a personal vault.
        model.demoActive = false
        for id in ids { XCTAssertTrue(model.setConnectionPin(id, "12345")) }
        // only the first login is due
        for (id, hours) in zip(ids, [1, 0, 0]) { XCTAssertTrue(model.setSyncSchedule(id, hours)) }
        model.setComdirectPostbox(ids[2], true)
        let logins = try ids.map { id in try XCTUnwrap(model.connections.first { $0.id == id }) }
        (scheduled, login, postboxLogin) = (logins[0], logins[1], logins[2])

        // a first fetch brings the accounts of `login`
        model.requestFullSync(login)
        try await waitUntil("accounts") {
            model.syncingConnectionID == nil && model.accountsByID.values.contains { $0.connectionId == login.id }
        }
        account = try XCTUnwrap(model.accountsByID.values.filter { $0.connectionId == login.id }.min { $0.id < $1.id })
    }

    override func tearDown() async throws {
        fetcher?.release()
        model.cancelAllSync()
        model.releaseVaultState()
        for c in [scheduled, login, postboxLogin] { AppDefaults.store.removeObject(forKey: AutoSync.attemptKey(c!.id)) }
        try? FileManager.default.removeItem(at: folder)
        model = nil
    }

    private func waitUntil(_ what: String, line: UInt = #line, _ condition: () -> Bool) async throws {
        let end = Date().addingTimeInterval(5)
        while !condition() {
            if Date() > end { XCTFail("Timed out waiting for \(what)", line: line); return }
            try await Task.sleep(for: .milliseconds(10))
        }
    }

    /// Runs `click` while the policy is downloaded for a due scheduled fetch, or the other way
    /// round, and returns once a fetch has started. Which of the two goes on first after the
    /// download is not defined, so the tests try both.
    private func whileThePolicyIsChecked(tickFirst: Bool, _ click: () -> Void) async throws {
        let openPolicy = Data(#"{"schema":1,"sequence":1,"rules":[]}"#.utf8)
        let held = HeldFetcher(.success((openPolicy, try key.signature(for: openPolicy))))
        fetcher = held
        model.bankingPolicy = BankingPolicy(publicKeys: [key.publicKey.rawRepresentation.base64EncodedString()],
                                            store: MemoryBankingPolicyStore(), fetcher: held, bundled: nil,
                                            distribution: .developerID, bundleVersion: "0.7.1")
        if tickFirst { model.autoSyncTick() } else { click() }
        try await waitUntil("policy download") { held.calls == 1 }
        if tickFirst { click() } else { model.autoSyncTick() }
        XCTAssertNil(model.syncingConnectionID)
        held.release()
        try await waitUntil("a fetch") { model.syncingConnectionID != nil }
    }

    /// Ends the fetch of the click; the scheduled one is still due and comes with the next tick.
    private func nextTickFetchesTheScheduledLogin(_ what: String) async throws {
        model.cancelAllSync()
        try await waitUntil("cancelled (\(what))") { model.syncingConnectionID == nil }
        model.syncRun = nil
        model.autoSyncTick()
        try await waitUntil("scheduled fetch (\(what))") { model.syncingConnectionID != nil }
        XCTAssertEqual(model.quietSyncConnectionID, scheduled.id, what)
        model.cancelAllSync()
        AppDefaults.store.removeObject(forKey: AutoSync.attemptKey(scheduled.id))
    }

    func testStatementsAreFetchedBeforeTheScheduledLogin() async throws {
        for tickFirst in [true, false] {
            try await whileThePolicyIsChecked(tickFirst: tickFirst) { model.fetchStatements(for: account) }
            let what = "tick first: \(tickFirst)"
            XCTAssertNil(model.quietSyncConnectionID, what)
            XCTAssertEqual(model.syncingConnectionID, login.id, what)
            XCTAssertEqual(model.statementsAccountID, account.id, what)
            try await nextTickFetchesTheScheduledLogin(what)
        }
    }

    func testThePostboxIsFetchedBeforeTheScheduledLogin() async throws {
        for tickFirst in [true, false] {
            try await whileThePolicyIsChecked(tickFirst: tickFirst) { model.fetchComdirectPostbox(postboxLogin) }
            let what = "tick first: \(tickFirst)"
            XCTAssertNil(model.quietSyncConnectionID, what)
            XCTAssertEqual(model.syncingConnectionID, postboxLogin.id, what)
            XCTAssertEqual(model.postboxConnectionID, postboxLogin.id, what)
            try await nextTickFetchesTheScheduledLogin(what)
        }
    }

    func testOneAccountIsFetchedBeforeTheScheduledLogin() async throws {
        for tickFirst in [true, false] {
            try await whileThePolicyIsChecked(tickFirst: tickFirst) { model.requestSyncAccount(account) }
            let what = "tick first: \(tickFirst)"
            XCTAssertNil(model.quietSyncConnectionID, what)
            XCTAssertEqual(model.syncingConnectionID, login.id, what)
            XCTAssertEqual(model.syncingAccountID, account.id, what)
            try await nextTickFetchesTheScheduledLogin(what)
        }
    }

    #if os(macOS)
    /// The menu command for the selected account, which is off while the policy is downloaded.
    func testTheSelectedAccountIsFetchedBeforeTheScheduledLogin() async throws {
        model.sidebarSelection = .account(account.id)
        await model.selectedAccountEligibilityTask?.value
        XCTAssertEqual(model.selectedAccountForSync?.id, account.id)
        try await whileThePolicyIsChecked(tickFirst: false) { model.requestSelectedAccountSync() }
        XCTAssertNil(model.quietSyncConnectionID)
        XCTAssertEqual(model.syncingConnectionID, login.id)
        XCTAssertEqual(model.syncingAccountID, account.id)
        try await nextTickFetchesTheScheduledLogin("selected account")
    }
    #endif

    func testAllAccountsAreFetchedInsteadOfOnlyTheScheduledLogin() async throws {
        // a second login in the run, not due
        XCTAssertTrue(model.setSyncSchedule(login.id, 24))
        for tickFirst in [true, false] {
            try await whileThePolicyIsChecked(tickFirst: tickFirst) { model.requestSyncAll() }
            let what = "tick first: \(tickFirst)"
            XCTAssertNil(model.quietSyncConnectionID, what)
            XCTAssertNotNil(model.syncRun?.status(of: scheduled.id), what)
            XCTAssertNotNil(model.syncRun?.status(of: login.id), what)
            try await nextTickFetchesTheScheduledLogin(what)
        }
    }
}
