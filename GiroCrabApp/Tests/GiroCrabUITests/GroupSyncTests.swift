import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// "Konten abrufen" in a group's menu: fetches the logins behind the group's
/// accounts (subgroups included) as one batch, like "Alle abrufen".
@MainActor
final class GroupSyncTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws {
        model.cancelAllSync()
        model = nil
    }

    /// Accounts of two different logins that "Alle abrufen" would fetch.
    private func twoAccountsOfDifferentLogins() throws -> (Account, Account) {
        let logins = model.connections.filter { !model.usesPortal($0) && !$0.allAccountsArchived }
        let accounts = logins.compactMap { c in
            model.allAccounts.first { $0.connectionId == c.id && !$0.isArchived }
        }
        try XCTSkipIf(accounts.count < 2, "demo vault needs accounts of two logins")
        return (accounts[0], accounts[1])
    }

    private func group(_ uuid: String?) throws -> UserGroup {
        try XCTUnwrap(model.userGroups.first { $0.uuid == uuid })
    }

    func testGroupFetchesTheLoginsOfItsAccountsAndSubgroups() throws {
        let (a, b) = try twoAccountsOfDifferentLogins()
        let top = model.createUserGroup(name: "Abruftest", moving: a.id)
        let sub = model.createUserGroup(name: "Unten", moving: b.id, parent: top)
        XCTAssertNotNil(sub)

        let ids = model.groupSyncConnections(try group(top)).map(\.id)
        XCTAssertEqual(Set(ids), [a.connectionId!, b.connectionId!])
        XCTAssertEqual(model.groupSyncConnections(try group(sub)).map(\.id), [b.connectionId!])
    }

    func testEachLoginIsFetchedOnceAndArchivedAccountsAreLeftOut() throws {
        let (a, _) = try twoAccountsOfDifferentLogins()
        let siblings = model.allAccounts.filter { $0.connectionId == a.connectionId && !$0.isArchived }
        let top = model.createUserGroup(name: "Abruftest", moving: a.id)
        for s in siblings where s.id != a.id { model.moveAccount(s.id, to: top) }
        XCTAssertEqual(model.groupSyncConnections(try group(top)).map(\.id), [a.connectionId!])

        // a group holding only archived accounts fetches nothing
        let archived = model.createUserGroup(name: "Archiv", moving: a.id)
        model.setAccountArchived(a, true)
        XCTAssertEqual(model.groupSyncConnections(try group(archived)), [])
    }

    func testGroupFetchRunsAsBatch() async throws {
        let (a, b) = try twoAccountsOfDifferentLogins()
        let top = model.createUserGroup(name: "Abruftest", moving: a.id)
        model.moveAccount(b.id, to: top)
        let logins = model.groupSyncConnections(try group(top))

        model.requestSyncGroup(try group(top))
        let end = Date().addingTimeInterval(5)
        while model.activeChallenge?.connection.id != logins[0].id {
            if Date() > end { return XCTFail("no TAN prompt for \(logins[0].displayName)") }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertEqual(model.syncBatchProgress?.total, 2)
        XCTAssertTrue(model.canSkipInSyncBatch)
    }

    func testPickedAccountsOfTwoBanksAreAllFetched() throws {
        usePolicyWithoutDownload()
        let (a, b) = try twoAccountsOfDifferentLogins()
        model.sidebarSelection = .accounts([a.id, b.id].sorted())

        XCTAssertTrue(model.canSyncSelection)
        model.requestSelectionSync()
        let run = try XCTUnwrap(model.syncRun, "the sync window opens")
        XCTAssertEqual(run.total, 2)
        XCTAssertTrue(run.contains(a.connectionId!))
        XCTAssertTrue(run.contains(b.connectionId!))
        XCTAssertFalse(model.canSyncSelection, "not a second time while it runs")
    }

    func testPickedAccountsOfOneLoginFetchItOnce() throws {
        usePolicyWithoutDownload()
        let login = try XCTUnwrap(model.connections.first { c in
            !model.usesPortal(c) && model.allAccounts.filter { $0.connectionId == c.id && !$0.isArchived }.count > 1
        })
        let accounts = model.allAccounts.filter { $0.connectionId == login.id && !$0.isArchived }
        model.sidebarSelection = .accounts(accounts.map(\.id).sorted())

        model.requestSelectionSync()
        XCTAssertNil(model.syncRun)
        XCTAssertEqual(model.syncingConnectionID, login.id)
        XCTAssertTrue(accounts.allSatisfy(model.isSyncing))
    }

    func testPickedAccountsWithoutALoginCannotBeFetched() throws {
        usePolicyWithoutDownload()
        let (a, _) = try twoAccountsOfDifferentLogins()
        let offline = model.allAccounts.filter { $0.connectionId == nil }
        try XCTSkipIf(offline.count < 2, "demo vault needs two offline accounts")
        model.sidebarSelection = .accounts(offline.prefix(2).map(\.id).sorted())
        XCTAssertFalse(model.canSyncSelection)
        // next to an online account only that one's login is fetched
        model.sidebarSelection = .accounts([a.id, offline[0].id].sorted())
        model.requestSelectionSync()
        XCTAssertEqual(model.syncingConnectionID, a.connectionId)
    }

    /// The fetch starts at once instead of after the policy check.
    private func usePolicyWithoutDownload() {
        model.bankingPolicy = BankingPolicy(publicKeys: [], store: MemoryBankingPolicyStore(),
                                            fetcher: nil, bundled: nil, distribution: .developerID,
                                            bundleVersion: "1")
    }
}
