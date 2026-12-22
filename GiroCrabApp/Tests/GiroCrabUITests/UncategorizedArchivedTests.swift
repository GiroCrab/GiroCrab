// test: serial-defaults
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// „Ohne Kategorie“ and „Alle Konten“ leave out archived accounts while the sidebar hides them (#2317, #3378).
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

    /// Takes the category off a booking of the archived account, so the badge counts it only while the account is shown.
    private func uncategorizeInstallment(of archived: Int64) throws -> Booking {
        let vault = try XCTUnwrap(model.vault)
        var owned = model.currentFilter
        owned.accountIds = [archived]
        let installment = try XCTUnwrap(vault.listTransactions(filter: owned).transactions.first {
            $0.purpose.contains("4009988")
        })
        try vault.setTransactionCategory(transactionId: installment.id, categoryId: nil)
        return installment
    }

    func testHiddenArchivedAccountIsLeftOutOfUncategorizedListAndBadge() throws {
        let archived = try archiveOneAccount()
        let vault = try XCTUnwrap(model.vault)
        let installment = try uncategorizeInstallment(of: archived)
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

    /// The sidebar shows the badge in every view: toggling the archived accounts elsewhere reloads it, too (#2431).
    func testBadgeFollowsTheToggleOutsideTheCategoryViews() async throws {
        let archived = try archiveOneAccount()
        _ = try uncategorizeInstallment(of: archived)
        model.showArchivedAccounts = true
        model.sidebarSelection = .allAccounts
        model.reloadCategories()
        let shownCount = model.uncategorizedCount

        model.showArchivedAccounts = false
        let hiddenCount = Int(try XCTUnwrap(model.vault).countTransactions(
            filter: model.uncategorizedCountFilter(model.categorySumsRequest)))
        XCTAssertLessThan(hiddenCount, shownCount)
        try await waitForBadge(hiddenCount)

        model.showArchivedAccounts = true
        try await waitForBadge(shownCount)
    }

    /// A count published while the toggle's background count still runs is newer (e.g. `reloadCategories()` right
    /// after a write): the background count must not replace it when it comes back (#2479).
    func testBackgroundCountKeepsANewerPublishedCount() async throws {
        _ = try archiveOneAccount()
        model.showArchivedAccounts = true
        model.sidebarSelection = .allAccounts
        model.reloadCategories()

        model.showArchivedAccounts = false
        // the count starts off the main thread; holding the main thread lets it read first, so its result waits for
        // the main actor like a count that finished just before a write (a count stopped before reading proves less)
        await Task.yield()
        Thread.sleep(forTimeInterval: 0.2)
        // stands in for the newer count: any value the background count cannot produce
        let newer = model.uncategorizedCount + 1000
        model.uncategorizedFilteredCount = newer
        await model.uncategorizedCountTask?.value
        XCTAssertEqual(model.uncategorizedCount, newer)
    }

    /// The badge's count loads in the background.
    private func waitForBadge(_ want: Int, line: UInt = #line) async throws {
        for _ in 0..<300 where model.uncategorizedCount != want {
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertEqual(model.uncategorizedCount, want, line: line)
    }

    /// The booking list of „Alle Konten“ follows the sidebar's archive switch like „Ohne Kategorie“ (#3378).
    func testHiddenArchivedAccountIsLeftOutOfAllAccountsList() throws {
        let archived = try archiveOneAccount()
        let vault = try XCTUnwrap(model.vault)
        model.showArchivedAccounts = true
        model.sidebarSelection = .allAccounts
        XCTAssertTrue(model.bookings.contains { $0.accountId == archived })
        XCTAssertFalse(model.currentFilter.excludeArchivedAccounts)

        model.showArchivedAccounts = false
        XCTAssertTrue(model.currentFilter.excludeArchivedAccounts)
        XCTAssertFalse(model.bookings.contains { $0.accountId == archived })
        let page = try vault.listTransactions(filter: model.currentFilter)
        XCTAssertFalse(page.transactions.contains { $0.accountId == archived })
        XCTAssertEqual(model.bookingCountLabel, Int(page.totalCount))

        model.showArchivedAccounts = true
        XCTAssertTrue(model.bookings.contains { $0.accountId == archived })
    }

    func testHidingEveryAccountEmptiesTheListAndShowingThemRestoresIt() throws {
        let vault = try XCTUnwrap(model.vault)
        model.showArchivedAccounts = true
        model.sidebarSelection = .allAccounts
        for account in model.allAccounts where !account.isArchived {
            try vault.setAccountArchived(accountId: account.id, archived: true)
        }
        model.reloadAccounts()
        model.reloadBookings()
        let shown = model.bookingCountLabel
        XCTAssertGreaterThan(shown, 0)

        model.showArchivedAccounts = false
        XCTAssertTrue(model.bookings.isEmpty)
        XCTAssertEqual(model.bookingCountLabel, 0)
        XCTAssertEqual(try vault.countTransactions(filter: model.currentFilter), 0)
        XCTAssertEqual(model.uncategorizedCount, 0)

        model.showArchivedAccounts = true
        XCTAssertEqual(model.bookingCountLabel, shown)
    }

    func testExportCanSelectAnArchivedAccountWithoutShowingItInTheList() async throws {
        let archived = try archiveOneAccount()
        model.showArchivedAccounts = false
        model.sidebarSelection = .allAccounts
        let exported = try await model.loadExportPage(
            accountIDs: [archived], period: .all, bookingIDs: nil, options: nil, withKpi: false)
        let rows = try XCTUnwrap(exported?.bookings)
        XCTAssertFalse(rows.isEmpty)
        XCTAssertTrue(rows.allSatisfy { $0.accountId == archived })
        XCTAssertFalse(model.bookings.contains { $0.accountId == archived })

        // An active loan can match instalments owned by the hidden account (#2317).
        let active = model.allAccounts.filter { !$0.isArchived }.map(\.id)
        let activeOnly = try await model.loadExportPage(
            accountIDs: active, period: .all, bookingIDs: nil, options: nil, withKpi: false)
        let visible = try XCTUnwrap(activeOnly?.bookings)
        XCTAssertFalse(visible.isEmpty)
        XCTAssertFalse(visible.contains { $0.accountId == archived })
    }

    func testMixedExportDoesNotIncludeAnotherArchivedAccountsInstalments() async throws {
        let checking = try archiveOneAccount()
        let card = try XCTUnwrap(model.allAccounts.first { $0.name == "Visa Gold Kreditkarte" })
        let loan = try XCTUnwrap(model.allAccounts.first { $0.name == "Immobilien-Darlehen" })
        try XCTUnwrap(model.vault).setAccountArchived(accountId: card.id, archived: true)
        model.reloadAccounts()
        model.showArchivedAccounts = false
        model.sidebarSelection = .allAccounts

        let export = try await model.loadExportPage(
            accountIDs: [card.id, loan.id], period: .all, bookingIDs: nil, options: nil, withKpi: false)
        let rows = try XCTUnwrap(export?.bookings)
        XCTAssertTrue(rows.contains { $0.accountId == card.id })
        XCTAssertFalse(rows.contains { $0.accountId == checking })
    }

    func testChosenAccountsStayInAllAccountsWhileArchivedAreHidden() throws {
        let archived = try archiveOneAccount()
        model.showArchivedAccounts = false
        model.sidebarSelection = .allAccounts
        model.categoryAccountFilter = [archived]
        XCTAssertEqual(model.currentFilter.accountIds, [archived])
        XCTAssertFalse(model.currentFilter.excludeArchivedAccounts)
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
