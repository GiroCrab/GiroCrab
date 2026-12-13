import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// "<Konto> abrufen" shows the sidebar spinner on that account only, not on
/// every account of its login (#1572).
@MainActor
final class SyncAccountIndicatorTests: XCTestCase {
    #if os(macOS)
    func testSelectedAccountSyncFollowsSidebarAndRejectsUnsupportedSelections() async throws {
        model.bankingPolicy = BankingPolicy(publicKeys: [], store: MemoryBankingPolicyStore(),
                                            fetcher: nil, bundled: nil, distribution: .developerID,
                                            bundleVersion: "1")
        let giro = try XCTUnwrap(model.allAccounts.first { $0.name == "Musterbank Girokonto" })
        let savings = try XCTUnwrap(model.allAccounts.first { $0.name == "Tagesgeld Plus" })
        let offline = try XCTUnwrap(model.allAccounts.first { $0.connectionId == nil })
        model.sidebarSelection = .allAccounts
        XCTAssertNil(model.selectedAccountForSync)
        model.sidebarSelection = .account(giro.id)
        XCTAssertNil(model.selectedAccountForSync)
        await model.selectedAccountEligibilityTask?.value
        XCTAssertEqual(model.selectedAccountForSync?.id, giro.id)
        model.interactiveSidebarSelection = .account(savings.id)
        await model.selectedAccountEligibilityTask?.value
        XCTAssertEqual(model.selectedAccountForSync?.id, savings.id)
        model.requestSelectedAccountSync(expectedAccountID: giro.id)
        XCTAssertNil(model.syncingConnectionID)
        model.requestSelectedAccountSync(expectedAccountID: savings.id)
        XCTAssertTrue(model.isSyncing(savings))
        XCTAssertFalse(model.isSyncing(giro))
        XCTAssertNil(model.selectedAccountForSync)
        model.cancelAllSync()
        model.sidebarSelection = .account(offline.id)
        XCTAssertNil(model.selectedAccountForSync)
    }
    func testPortalCardIsIneligibleWithoutEnableBankingCredentials() async throws {
        let card = try XCTUnwrap(model.allAccounts.first { $0.connector == .americanExpress && $0.kind == .creditCard })
        model.demoActive = false
        model.sidebarSelection = .account(card.id)
        await model.selectedAccountEligibilityTask?.value
        XCTAssertNil(model.selectedAccountForSync)
        model.saveSetting(AppModel.enableBankingOptInKey(.americanExpress), "1")
        await model.selectedAccountEligibilityTask?.value
        XCTAssertNil(model.selectedAccountForSync)
    }
    #endif

    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws {
        model.cancelAllSync()
        model = nil
    }

    /// A login with at least two active accounts that can fetch one of them.
    private func loginWithTwoAccounts() throws -> (BankConnection, Account, Account) {
        for c in model.connections where model.supportsAccountSync(c) {
            let accounts = model.accountsByID.values.filter { $0.connectionId == c.id && !$0.isArchived }.sorted { $0.id < $1.id }
            if accounts.count >= 2 { return (c, accounts[0], accounts[1]) }
        }
        throw XCTSkip("demo vault needs a login with two active accounts")
    }

    func testAccountSyncMarksOnlyThatAccount() throws {
        let (connection, first, second) = try loginWithTwoAccounts()
        model.syncAccountID = second.id   // as `requestSyncAccount` leaves it
        model.startSync(connection, secret: "demo")
        XCTAssertTrue(model.isSyncing(second))
        XCTAssertFalse(model.isSyncing(first))
    }

    func testFullSyncMarksEveryAccountOfTheLogin() throws {
        let (connection, first, second) = try loginWithTwoAccounts()
        model.syncAccountID = second.id
        model.startSync(connection, secret: "demo")
        model.cancelAllSync()
        XCTAssertFalse(model.isSyncing(second))

        model.syncAccountID = nil   // as `requestFullSync` leaves it
        model.startSync(connection, secret: "demo")
        XCTAssertTrue(model.isSyncing(first))
        XCTAssertTrue(model.isSyncing(second))
        let other = model.accountsByID.values.first { $0.connectionId != connection.id }
        if let other { XCTAssertFalse(model.isSyncing(other)) }
    }
}
