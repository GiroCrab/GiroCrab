#if os(macOS)
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// "Ausgewähltes Konto abrufen" of a Trade Republic account whose stored session is no longer
/// accepted (#4497): the browser login opens, as for every other fetch of this login, and the
/// fetch behind it keeps to the account.
///
/// Nothing here reaches Trade Republic: the stored cookie is made up and is no `tr_session`, so
/// the core asks for the browser login before it opens a connection. The app only sees that a
/// session is stored, as with an expired one.
@MainActor
final class ExpiredSessionSingleFetchTests: XCTestCase {
    private var model: AppModel!
    private var folder: URL!
    private var login: BankConnection!
    private var account: Account!
    private var other: Account!
    private let cookie = "test_cookie=1"

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: [], environment: [:]))
        model.bankingPolicy = BankingPolicy(publicKeys: [], store: MemoryBankingPolicyStore(),
                                            fetcher: nil, bundled: nil, distribution: .developerID,
                                            bundleVersion: "1")
        folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        let vault = try Vault.open(path: folder.appendingPathComponent("test.girocrab").path,
                                   key: Data(repeating: 0x54, count: 32))
        let id = try vault.addBankConnection(connector: .tradeRepublic, displayName: "", loginName: "+4915100000000")
        // the simulated bank brings several accounts of this login
        model.useVault(vault, demo: true)
        login = try XCTUnwrap(model.connections.first { $0.id == id })
        model.requestFullSync(login)
        try await waitUntil("code prompt") { model.activeChallenge != nil }
        model.submitCode("1234")
        try await waitUntil("accounts") {
            model.syncingConnectionID == nil && model.accountsByID.values.filter { $0.connectionId == id }.count >= 2
        }
        let accounts = model.accountsByID.values.filter { $0.connectionId == id }.sorted { $0.id < $1.id }
        (account, other) = (accounts[0], accounts[1])
        // from here on a real login, with a session Trade Republic would refuse
        model.demoActive = false
        try vault.setConnectionSession(connectionId: id, cookies: cookie)
        XCTAssertEqual(model.connectionStatus(id)?.hasSession, true)
        XCTAssertEqual(model.connectionStatus(id)?.hasPin, false)
    }

    override func tearDown() async throws {
        model.cancelAllSync()
        model.releaseVaultState()
        try? FileManager.default.removeItem(at: folder)
        model = nil
    }

    private func waitUntil(_ what: String, line: UInt = #line, _ condition: () -> Bool) async throws {
        let end = Date().addingTimeInterval(10)
        while !condition() {
            if Date() > end { XCTFail("Timed out waiting for \(what)", line: line); return }
            try await Task.sleep(for: .milliseconds(10))
        }
    }

    private func select(_ account: Account) async {
        model.sidebarSelection = .account(account.id)
        model.refreshSelectedAccountEligibility()
        await model.selectedAccountEligibilityTask?.value
    }

    private func fetchEnds() async throws {
        try await waitUntil("answer to the fetch") { model.webLoginConnection != nil || model.errorMessage != nil }
        XCTAssertNil(model.syncingConnectionID)
    }

    /// The report: the action is offered, and the fetch ends in the message instead of the login.
    func testSelectedAccountOpensTheBrowserLogin() async throws {
        for account in [account!, other!] {
            await select(account)
            XCTAssertEqual(model.selectedAccountForSync?.id, account.id, "the action is offered")
            model.requestSelectedAccountSync()
            try await fetchEnds()
            XCTAssertNil(model.errorTitle ?? model.errorMessage, account.name)
            XCTAssertEqual(model.webLoginConnection?.id, login.id, account.name)
            model.errorMessage = nil
            model.cancelWebLogin()
        }
    }

    /// The reporter's log: with a stored PIN the core tries to sign in with it first, and Trade Republic
    /// refuses ("AWS WAF hat den Login abgelehnt (HTTP 405)"). The app gets the same kind of error as here,
    /// where the core stops before that request.
    func testSelectedAccountOpensTheBrowserLoginWithAStoredPin() async throws {
        XCTAssertTrue(model.setConnectionPin(login.id, "1234"))
        await select(account)
        model.requestSelectedAccountSync()
        try await fetchEnds()
        XCTAssertNil(model.errorTitle ?? model.errorMessage)
        XCTAssertEqual(model.webLoginConnection?.id, login.id)
    }

    /// After the login only the selected account is fetched, not the whole login.
    func testTheFetchAfterTheLoginKeepsToTheAccount() async throws {
        await select(account)
        model.requestSelectedAccountSync()
        try await fetchEnds()
        try XCTSkipIf(model.webLoginConnection == nil, "no browser login, see the test above")
        model.applyBrowserSession(login, cookies: cookie)
        XCTAssertEqual(model.syncingConnectionID, login.id)
        XCTAssertEqual(model.syncingAccountID, account.id)
        XCTAssertEqual(model.strictAccountSyncConnectionID, login.id)
    }

    /// Closing the window drops the request: nothing is fetched, and the action is offered again.
    func testCancellingTheLoginEndsTheFetch() async throws {
        await select(account)
        model.requestSelectedAccountSync()
        try await fetchEnds()
        try XCTSkipIf(model.webLoginConnection == nil, "no browser login, see the first test")
        model.cancelWebLogin()
        XCTAssertNil(model.syncAccountID)
        XCTAssertNil(model.strictAccountSyncConnectionID)
        XCTAssertNil(model.syncingConnectionID)
        await model.selectedAccountEligibilityTask?.value
        XCTAssertEqual(model.selectedAccountForSync?.id, account.id)
    }

    /// Controls: the same session in the other ways to fetch.
    func testSidebarMenuOpensTheBrowserLogin() async throws {
        model.requestSyncAccount(account)
        try await fetchEnds()
        XCTAssertNil(model.errorMessage)
        XCTAssertEqual(model.webLoginConnection?.id, login.id)
        model.applyBrowserSession(login, cookies: cookie)
        XCTAssertEqual(model.syncingAccountID, account.id)
    }

    /// The log names the real reason, also where the alert only says that a single fetch is impossible.
    func testTheLogKeepsTheReason() async throws {
        await select(account)
        model.requestSelectedAccountSync()
        try await fetchEnds()
        let id = login.id
        let entries = try await model.vaultOffMain { try $0.listSyncLog(filter: SyncLogFilter(connectionId: id, onlyErrors: true, search: "", limit: 10)) }
        let entry = try XCTUnwrap(entries?.first)
        XCTAssertTrue(entry.message.contains("Browser"), entry.message)
    }

    func testFullFetchOpensTheBrowserLogin() async throws {
        model.requestFullSync(login)
        try await fetchEnds()
        XCTAssertNil(model.errorMessage)
        XCTAssertEqual(model.webLoginConnection?.id, login.id)
    }
}
#endif
