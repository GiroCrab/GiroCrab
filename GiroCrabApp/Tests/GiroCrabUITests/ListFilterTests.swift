import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Account filter beyond the category views and amount range of the booking list (GitHub #357).
@MainActor
final class ListFilterTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        model.period = .all
    }

    override func tearDown() async throws { model = nil }

    // MARK: - Account filter

    func testAccountFilterIsOfferedWhereSeveralAccountsAreListed() throws {
        model.sidebarSelection = .allAccounts
        XCTAssertTrue(model.showsAccountFilter)
        XCTAssertEqual(model.accountFilterCandidates.map(\.id), model.allAccounts.map(\.id))
        model.sidebarSelection = .newBookings
        XCTAssertTrue(model.showsAccountFilter)
        model.sidebarSelection = .uncategorized
        XCTAssertTrue(model.showsAccountFilter)
        let id = try XCTUnwrap(model.allAccounts.first?.id)
        model.sidebarSelection = .account(id)
        XCTAssertFalse(model.showsAccountFilter)
    }

    /// #4427: the menu follows the sidebar's switch for archived accounts, but keeps a chosen one.
    func testAccountFilterHidesArchivedAccountsUnlessShownOrChosen() throws {
        let shownBefore = model.showArchivedAccounts
        defer { model.showArchivedAccounts = shownBefore }
        let archived = try XCTUnwrap(model.allAccounts.first?.id)
        try XCTUnwrap(model.vault).setAccountArchived(accountId: archived, archived: true)
        model.reloadAccounts()
        let active = model.allAccounts.filter { !$0.isArchived }.map(\.id)
        model.sidebarSelection = .allAccounts

        model.showArchivedAccounts = true
        XCTAssertEqual(model.accountFilterCandidates.map(\.id), model.allAccounts.map(\.id))

        model.showArchivedAccounts = false
        XCTAssertEqual(model.accountFilterCandidates.map(\.id), active)
        XCTAssertFalse(model.accountFilterGroups.flatMap(\.accountIDs).contains(archived))

        // every offered account chosen = no filter
        for id in active { model.toggleCategoryAccount(id) }
        XCTAssertTrue(model.categoryAccountFilter.isEmpty)

        // a chosen archived account stays offered and is not lost when all others are chosen too
        model.categoryAccountFilter = [archived]
        XCTAssertTrue(model.accountFilterCandidates.contains { $0.id == archived })
        XCTAssertEqual(model.categoryAccountIDs, [archived])
        for id in active { model.toggleCategoryAccount(id) }
        XCTAssertEqual(Set(model.categoryAccountIDs), Set(active + [archived]))

        // without it, only the regular accounts are left: no filter again
        model.toggleCategoryAccount(archived)
        XCTAssertTrue(model.categoryAccountFilter.isEmpty)
        XCTAssertEqual(model.accountFilterCandidates.map(\.id), active)
    }

    /// #4427: categories and „Neue Umsätze“ list archived accounts without a filter, so choosing all
    /// active ones there must stay a filter.
    func testChoosingAllActiveAccountsKeepsArchivedOnesOut() throws {
        let shownBefore = model.showArchivedAccounts
        defer { model.showArchivedAccounts = shownBefore }
        let archived = try XCTUnwrap(model.allAccounts.first?.id)
        try XCTUnwrap(model.vault).setAccountArchived(accountId: archived, archived: true)
        model.reloadAccounts()
        model.showArchivedAccounts = false
        let active = model.allAccounts.filter { !$0.isArchived }.map(\.id)
        let category = try XCTUnwrap(model.categories.first?.id)

        for selection in [SidebarItem.category(category), .newBookings] {
            model.sidebarSelection = selection
            model.categoryAccountFilter = []
            for id in active { model.toggleCategoryAccount(id) }
            XCTAssertEqual(Set(model.currentFilter.accountIds), Set(active), "\(selection)")
        }
    }

    /// #4427: one active account left: where "no filter" still lists the hidden ones, choosing it narrows the list.
    func testAccountMenuStaysWhereTheSoleAccountNarrowsTheList() throws {
        let shownBefore = model.showArchivedAccounts
        defer { model.showArchivedAccounts = shownBefore }
        let vault = try XCTUnwrap(model.vault)
        for id in model.allAccounts.map(\.id).dropFirst() {
            try vault.setAccountArchived(accountId: id, archived: true)
        }
        model.reloadAccounts()
        model.showArchivedAccounts = false
        let category = try XCTUnwrap(model.categories.first?.id)

        for selection in [SidebarItem.category(category), .newBookings] {
            model.sidebarSelection = selection
            model.categoryAccountFilter = []
            XCTAssertTrue(model.offersAccountMenu, "\(selection)")
        }
        // „Alle Konten“ leaves the hidden accounts out anyway: nothing to choose
        model.sidebarSelection = .allAccounts
        model.categoryAccountFilter = []
        XCTAssertFalse(model.offersAccountMenu)
    }

    /// #4427: with only archived accounts, hiding them leaves the chosen one; its filter must stay visible and clearable.
    func testAccountMenuStaysWhileAnAccountFilterIsActive() throws {
        let shownBefore = model.showArchivedAccounts
        defer { model.showArchivedAccounts = shownBefore }
        let vault = try XCTUnwrap(model.vault)
        for id in model.allAccounts.map(\.id) {
            try vault.setAccountArchived(accountId: id, archived: true)
        }
        model.reloadAccounts()
        let chosen = try XCTUnwrap(model.allAccounts.first?.id)
        model.sidebarSelection = .allAccounts

        model.showArchivedAccounts = true
        XCTAssertTrue(model.offersAccountMenu)

        model.showArchivedAccounts = false
        model.categoryAccountFilter = [chosen]
        XCTAssertEqual(model.accountFilterCandidates.map(\.id), [chosen])
        XCTAssertTrue(model.offersAccountMenu)

        // cleared: nothing left to choose from
        model.toggleCategoryAccount(chosen)
        XCTAssertTrue(model.categoryAccountFilter.isEmpty)
        XCTAssertFalse(model.offersAccountMenu)

        // a single account never offers the menu
        model.sidebarSelection = .account(chosen)
        XCTAssertFalse(model.offersAccountMenu)
    }

    func testAllAccountsListFollowsTheChosenAccounts() throws {
        model.sidebarSelection = .allAccounts
        let all = model.bookings.count
        // the account with the fewest bookings: the list is paged, so a big account fills a whole page
        let perAccount = Dictionary(grouping: model.bookings, by: \.accountId).mapValues(\.count)
        let account = try XCTUnwrap(perAccount.min { ($0.value, $0.key) < ($1.value, $1.key) }?.key)
        model.toggleCategoryAccount(account)
        XCTAssertEqual(model.currentFilter.accountIds, [account])
        XCTAssertFalse(model.bookings.isEmpty)
        XCTAssertLessThan(model.bookings.count, all)
        XCTAssertTrue(model.bookings.allSatisfy { $0.accountId == account })
        // a total of all accounts would be wrong now
        XCTAssertNil(model.headerBalance)

        model.toggleCategoryAccount(account)
        XCTAssertEqual(model.bookings.count, all)
    }

    func testGroupOffersOnlyItsAccountsAndNarrowsWithinThem() throws {
        let group = try XCTUnwrap(model.groups.first { $0.accounts.count > 1 })
        let ids = group.accounts.map(\.id)
        model.sidebarSelection = .group(group.id)
        XCTAssertEqual(model.accountFilterCandidates.map(\.id), ids)
        XCTAssertEqual(model.currentFilter.accountIds, ids)
        XCTAssertNotNil(model.headerBalance)

        let first = try XCTUnwrap(ids.first)
        model.toggleCategoryAccount(first)
        XCTAssertEqual(model.currentFilter.accountIds, [first])
        XCTAssertNil(model.headerBalance)
        XCTAssertEqual(model.categoryAccountFilterTitle, String(localized: "Konten: 1 von \(ids.count)"))

        // an account of another group is no choice here: the whole group stays
        let outsider = try XCTUnwrap(model.allAccounts.first { !ids.contains($0.id) })
        model.categoryAccountFilter = [outsider.id]
        XCTAssertEqual(model.currentFilter.accountIds, ids)
        XCTAssertEqual(model.categoryAccountFilterTitle, String(localized: "Konten: Alle"))
    }

    func testNewBookingsFollowTheAccountFilter() throws {
        model.sidebarSelection = .newBookings
        let unfiltered = model.currentFilter
        XCTAssertEqual(unfiltered.accountIds, [])
        XCTAssertEqual(unfiltered.checked, false)
        let account = try XCTUnwrap(Set(model.bookings.map(\.accountId)).min())
        model.toggleCategoryAccount(account)
        XCTAssertEqual(model.currentFilter.accountIds, [account])
        XCTAssertEqual(model.currentFilter.checked, false)
        XCTAssertTrue(model.bookings.allSatisfy { $0.accountId == account && !$0.checked })
    }

    // MARK: - Amount range

    func testAmountFilterNarrowsTheListByAbsoluteAmount() throws {
        model.sidebarSelection = .allAccounts
        // the demo has more bookings than one page of the list
        model.loadAllBookings()
        let all = model.bookings
        XCTAssertEqual(model.currentFilter.amountMinCents, nil)

        model.amountFilter = AmountFilter(minCents: 5_000, maxCents: 20_000)
        XCTAssertEqual(model.currentFilter.amountMinCents, 5_000)
        XCTAssertEqual(model.currentFilter.amountMaxCents, 20_000)
        XCTAssertFalse(model.bookings.isEmpty)
        XCTAssertTrue(model.bookings.allSatisfy { (5_000...20_000).contains(abs($0.amountCents)) })
        XCTAssertEqual(model.bookings.count, all.filter { (5_000...20_000).contains(abs($0.amountCents)) }.count)
        // income and expenses both count
        XCTAssertTrue(model.bookings.contains { $0.amountCents > 0 })
        XCTAssertTrue(model.bookings.contains { $0.amountCents < 0 })
        // the pre-summed flow of the page no longer stands for the selection
        XCTAssertFalse(model.currentFilter.listHasFlow)

        // with the direction filter
        model.directionFilter = .expense
        XCTAssertTrue(model.bookings.allSatisfy { $0.amountCents < 0 && (5_000...20_000).contains(-$0.amountCents) })

        model.directionFilter = .all
        model.amountFilter = AmountFilter()
        model.loadAllBookings() // a filter change starts at the first page again
        XCTAssertEqual(model.bookings.count, all.count)
        XCTAssertTrue(model.currentFilter.listHasFlow)
    }

    func testAmountFilterAlsoNarrowsNewBookings() throws {
        model.sidebarSelection = .newBookings
        model.amountFilter = AmountFilter(minCents: 10_000, maxCents: nil)
        XCTAssertEqual(model.currentFilter.amountMinCents, 10_000)
        XCTAssertTrue(model.bookings.allSatisfy { abs($0.amountCents) >= 10_000 && !$0.checked })
    }

    func testAmountFilterFromTheHeaderLoadsInTheBackground() async throws {
        model.sidebarSelection = .allAccounts
        let all = model.bookings.count
        model.interactiveAmountFilter = AmountFilter(minCents: 5_000, maxCents: nil)
        // the control returns at once; the old list stays until the new one is in
        XCTAssertEqual(model.bookings.count, all)
        for _ in 0..<100 where model.selectionLoadTask != nil { try await Task.sleep(for: .milliseconds(50)) }
        XCTAssertNil(model.selectionLoadTask)
        XCTAssertLessThan(model.bookings.count, all)
        XCTAssertTrue(model.bookings.allSatisfy { abs($0.amountCents) >= 5_000 })
    }

    func testAmountFilterTitleShowsTheRange() {
        XCTAssertFalse(AmountFilter().isActive)
        XCTAssertEqual(AmountFilter().title, String(localized: "Betrag"))
        let range = AmountFilter(minCents: 5_000, maxCents: 20_000)
        XCTAssertTrue(range.isActive)
        XCTAssertEqual(range.title, String(localized: "Betrag: \(Money.format(5_000)) – \(Money.format(20_000))"))
        XCTAssertEqual(AmountFilter(minCents: 10_000, maxCents: nil).title, String(localized: "Betrag: ≥ \(Money.format(10_000))"))
        XCTAssertEqual(AmountFilter(minCents: nil, maxCents: 10_000).title, String(localized: "Betrag: ≤ \(Money.format(10_000))"))
        XCTAssertEqual(AmountFilter(minCents: 10_000, maxCents: 10_000).title, String(localized: "Betrag: \(Money.format(10_000))"))
    }

    func testReversedRangeIsSwapped() {
        XCTAssertEqual(AmountFilter(minCents: 20_000, maxCents: 5_000).normalized, AmountFilter(minCents: 5_000, maxCents: 20_000))
        XCTAssertEqual(AmountFilter(minCents: 5_000, maxCents: nil).normalized, AmountFilter(minCents: 5_000, maxCents: nil))
    }
}
