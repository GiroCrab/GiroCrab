import XCTest
import GiroCrabCore
@testable import GiroCrabUI

// test: serial-defaults
/// „Ohne Kategorie“ leaves out archived accounts while the sidebar hides them (#2317).
@MainActor
final class UncategorizedArchivedTests: XCTestCase {
    private var model: AppModel!
    private var savedShowArchived = true

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        savedShowArchived = model.showArchivedAccounts
    }

    override func tearDown() async throws {
        model.showArchivedAccounts = savedShowArchived
        model = nil
    }

    /// Archives one demo account the way switching it off in the account selection does.
    private func archiveOneAccount() throws -> Int64 {
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        try XCTUnwrap(model.vault).setAccountArchived(accountId: account.id, archived: true)
        model.reloadAccounts()
        XCTAssertTrue(model.allAccounts.contains { $0.id == account.id && $0.isArchived })
        return account.id
    }

    func testHiddenArchivedAccountIsLeftOutOfUncategorizedListAndBadge() throws {
        let archived = try archiveOneAccount()
        model.showArchivedAccounts = false
        model.sidebarSelection = .uncategorized

        let listAccounts = model.currentFilter.accountIds
        XCTAssertFalse(listAccounts.isEmpty, "empty would mean all accounts, the archived one included")
        XCTAssertFalse(listAccounts.contains(archived))
        let badgeAccounts = model.uncategorizedCountFilter(CategorySumFilter()).accountIds
        XCTAssertEqual(badgeAccounts, listAccounts, "badge counts what the list shows")

        // A loan in the active accounts may still pull in bookings of other accounts that name its IBAN
        // (loan view), so compare against the unfiltered list instead of expecting none of the archived account.
        let vault = try XCTUnwrap(model.vault)
        let hidden = try vault.listTransactions(filter: model.currentFilter).transactions
        var all = model.currentFilter
        all.accountIds = []
        let everything = try vault.listTransactions(filter: all).transactions
        let archivedInAll = everything.filter { $0.accountId == archived }.count
        XCTAssertGreaterThan(archivedInAll, 0, "demo account has uncategorized bookings")
        XCTAssertLessThan(hidden.filter { $0.accountId == archived }.count, archivedInAll)
    }

    func testShownArchivedAccountsStayInUncategorized() throws {
        _ = try archiveOneAccount()
        model.showArchivedAccounts = true
        model.sidebarSelection = .uncategorized
        XCTAssertEqual(model.currentFilter.accountIds, [], "no account filter: all accounts as before")
    }

    func testChosenAccountsAreKept() throws {
        let archived = try archiveOneAccount()
        model.showArchivedAccounts = false
        model.sidebarSelection = .uncategorized
        model.categoryAccountFilter = [archived]
        // a sidebar that hides archived accounts still respects an explicit choice
        XCTAssertEqual(model.uncategorizedCountFilter(CategorySumFilter(accounts: [archived])).accountIds, [archived])
    }
}
