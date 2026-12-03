// test: serial-defaults
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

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
        let account = try XCTUnwrap(model.allAccounts.first { $0.name == "Musterbank Girokonto" })
        try XCTUnwrap(model.vault).setAccountArchived(accountId: account.id, archived: true)
        model.reloadAccounts()
        XCTAssertTrue(model.allAccounts.contains { $0.id == account.id && $0.isArchived })
        return account.id
    }

    func testHiddenArchivedAccountIsLeftOutOfUncategorizedListAndBadge() throws {
        let archived = try archiveOneAccount()
        let vault = try XCTUnwrap(model.vault)
        var owned = model.currentFilter
        owned.accountIds = [archived]
        let installment = try XCTUnwrap(vault.listTransactions(filter: owned).transactions.first {
            $0.purpose.contains("4009988")
        })
        try vault.setTransactionCategory(transactionId: installment.id, categoryId: nil)
        model.showArchivedAccounts = true
        model.sidebarSelection = .uncategorized
        XCTAssertTrue(model.bookings.contains { $0.id == installment.id })
        model.reloadCategories()
        let shownCount = try XCTUnwrap(model.uncategorizedFilteredCount)

        // Toggle without reselecting the sidebar row. The category sums request itself doesn't change.
        let request = model.categorySumsRequest
        model.stickyBooking = installment
        model.lingeringBookingID = installment.id
        model.showArchivedAccounts = false
        XCTAssertEqual(model.categorySumsRequest, request)
        XCTAssertFalse(model.bookings.contains { $0.accountId == archived })

        var includingLoanMatches = model.currentFilter
        includingLoanMatches.excludeArchivedAccounts = false
        let leaked = try vault.listTransactions(filter: includingLoanMatches).transactions
        XCTAssertTrue(leaked.contains { $0.id == installment.id }, "the active demo loan matches archived bookings")

        let page = try vault.listTransactions(filter: model.currentFilter)
        XCTAssertFalse(page.transactions.contains { $0.accountId == archived })
        XCTAssertEqual(model.uncategorizedFilteredCount, Int(page.totalCount))
        XCTAssertLessThan(Int(page.totalCount), shownCount)

        model.showArchivedAccounts = true
        XCTAssertTrue(model.bookings.contains { $0.accountId == archived })
        XCTAssertEqual(model.uncategorizedFilteredCount, shownCount)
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
        let badgeFilter = model.uncategorizedCountFilter(CategorySumFilter(accounts: [archived]))
        XCTAssertEqual(badgeFilter.accountIds, [archived])
        XCTAssertFalse(badgeFilter.excludeArchivedAccounts)
        XCTAssertTrue(model.bookings.contains { $0.accountId == archived })
    }
}
