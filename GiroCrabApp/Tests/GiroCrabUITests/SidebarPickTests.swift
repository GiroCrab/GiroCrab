import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Several categories picked together in the sidebar (docs/BUCHUNGSLISTE_UI.md).
@MainActor
final class SidebarPickTests: XCTestCase {
    private func demo() -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = .all
        return model
    }

    private func picked(_ categories: [Int64]) -> SidebarItem { .categories(categories.sorted()) }

    // MARK: clicks

    func testCategoriesCombineAndAnyOtherRowReplacesThem() {
        let food = SidebarItem.category(1), fun = SidebarItem.category(2), giro = SidebarItem.account(1)
        XCTAssertEqual(SidebarItem.combining([fun, food], previous: food), picked([1, 2]))
        XCTAssertEqual(SidebarItem.combining([food], previous: picked([1, 2])), food, "⌘ click takes one away again")
        XCTAssertEqual(SidebarItem.combining([giro, food], previous: giro), food)
        XCTAssertEqual(SidebarItem.combining([food, fun, giro], previous: picked([1, 2])), giro)
        XCTAssertEqual(SidebarItem.combining([giro, .account(2), food], previous: .accounts([1, 2])), food)
        XCTAssertEqual(SidebarItem.combining([giro, .account(2)], previous: giro), .accounts([1, 2]))
        XCTAssertEqual(SidebarItem.combining([food, fun, .uncategorized], previous: picked([1, 2])), .uncategorized)
        XCTAssertEqual(SidebarItem.combining([.wealth, food], previous: .wealth), food)
    }

    func testARangeStaysInTheKindItStartedWith() {
        let rows: Set<SidebarItem> = [.account(1), .category(1), .category(2), .uncategorized]
        XCTAssertEqual(SidebarItem.combining(rows, previous: .category(2)), picked([1, 2]))
        XCTAssertEqual(SidebarItem.combining(rows, previous: .account(1)), .account(1))
        XCTAssertEqual(SidebarItem.combining(rows.union([.account(2)]), previous: .account(1)), .accounts([1, 2]))
    }

    /// The list reports a selected row that is folded away as deselected; that is no click.
    func testFoldedRowsStayPicked() throws {
        let food = SidebarItem.category(1), fun = SidebarItem.category(2), car = SidebarItem.category(3), both = picked([1, 2])
        XCTAssertNil(SidebarItem.combining([fun], previous: both, hidden: [food]))
        XCTAssertNil(SidebarItem.combining([], previous: both, hidden: [food, fun]))
        XCTAssertEqual(SidebarItem.combining([fun, car], previous: both, hidden: [food], extends: true), picked([1, 2, 3]))
        XCTAssertEqual(SidebarItem.combining([fun, car], previous: both, hidden: [food]), picked([2, 3]), "dragged over without a key")
        XCTAssertEqual(SidebarItem.combining([car], previous: both, hidden: [food]), car, "a plain click replaces everything")

        let model = demo()
        let child = try XCTUnwrap(model.categories.first { $0.parentId != nil })
        model.expandedCategories = []
        XCTAssertFalse(model.isShownInSidebar(category: child.id))
        model.expandedCategories = [try XCTUnwrap(child.parentId)]
        XCTAssertTrue(model.isShownInSidebar(category: child.id))
        model.categoriesCollapsed = true
        XCTAssertFalse(model.isShownInSidebar(category: child.id))
    }

    // MARK: bookings and sums

    func testAParentAndItsSubcategoryCountOnce() throws {
        let model = demo()
        let child = try XCTUnwrap(model.categories.first { $0.parentId != nil && $0.totalCents != 0 })
        let parent = try XCTUnwrap(model.categories.first { $0.id == child.parentId })
        let other = try XCTUnwrap(model.categories.first { $0.depth == 0 && $0.id != parent.id && $0.totalCents != 0 })

        model.sidebarSelection = picked([parent.id, child.id])
        XCTAssertEqual(model.headerBalance?.cents, parent.totalCents)
        model.sidebarSelection = picked([child.id, other.id])
        XCTAssertEqual(model.headerBalance?.cents, child.totalCents + other.totalCents)
        XCTAssertTrue([child.id, other.id].allSatisfy { model.sidebarRowSelection(for: .category($0)).isSelected })
        XCTAssertFalse(model.sidebarRowSelection(for: .category(parent.id)).isSelected)
        XCTAssertTrue(model.showsSubcategoryFilter)
    }

    /// Dollars stand beside the euros, never in the same sum (#569).
    func testOtherCurrenciesStandBesideTheSum() throws {
        let model = demo()
        let ids = model.categories.filter { $0.depth == 0 && $0.totalCents < 0 }.prefix(2).map(\.id)
        model.sidebarSelection = picked(ids)
        let euros = try XCTUnwrap(model.headerBalance?.cents)
        XCTAssertEqual(model.page?.netOtherCurrencies.count, 0)
        let vault = try XCTUnwrap(model.vault)
        let usd = try vault.createOfflineAccount(name: "Dollar", kind: .cash, currency: "USD", openingCents: 0)
        _ = try vault.saveManualBooking(accountId: usd, bookingId: nil, setup: ManualBookingSetup(
            bookingDate: "2026-01-05", amountCents: -12_00, counterparty: "Shop", purpose: "", categoryId: ids[1], note: ""))
        model.reloadAll()
        XCTAssertEqual(model.headerBalance?.cents, euros)
        XCTAssertEqual(model.page?.netOtherCurrencies.map(\.currency), ["USD"])
        XCTAssertEqual(model.page?.netOtherCurrencies.map(\.cents), [-12_00])
        let header = try DrawnContent(StreamHeaderCard(part: .band).environment(model).frame(width: 900))
        XCTAssertTrue(header.contains(Money.format(euros, currency: "EUR")), header.text)
        let below = try DrawnContent(StreamHeaderCard(part: .diagram).environment(model).frame(width: 900))
        XCTAssertTrue(below.contains(Money.format(-12_00, currency: "USD")), below.text)
    }

    /// Until the next list is in, the band shows the old sum: in the currency it was summed in.
    func testTheSumKeepsItsCurrencyWhileTheNextListLoads() async throws {
        let model = demo()
        let ids = model.categories.filter { $0.depth == 0 && $0.totalCents < 0 }.prefix(2).map(\.id)
        let vault = try XCTUnwrap(model.vault)
        let usd = try vault.createOfflineAccount(name: "Dollar", kind: .cash, currency: "USD", openingCents: 0)
        _ = try vault.saveManualBooking(accountId: usd, bookingId: nil, setup: ManualBookingSetup(
            bookingDate: "2026-01-05", amountCents: -12_00, counterparty: "Shop", purpose: "", categoryId: ids[1], note: ""))
        model.reloadAll()
        model.sidebarSelection = picked(ids)
        model.categoryAccountFilter = [usd]
        let dollars = Money.format(-12_00, currency: "USD")
        XCTAssertEqual(model.bookingBandFigure?.value, dollars)
        let tiles = { try DrawnContent(StreamHeaderCard(part: .figureRow).environment(model).frame(width: 900)) }
        XCTAssertTrue(try tiles().contains(Money.format(12_00, currency: "USD")))

        model.selectionPlaceholderDelay = .seconds(60) // the old list stays
        model.interactiveSidebarSelection = .allAccounts
        XCTAssertFalse(model.selectionSettled)
        XCTAssertEqual(model.balanceCurrency, "EUR")
        XCTAssertEqual(model.bookingBandFigure?.value, dollars)
        XCTAssertTrue(try tiles().contains(Money.format(12_00, currency: "USD")))
        await model.selectionLoadTask?.value
        XCTAssertNotEqual(model.bookingBandFigure?.value, dollars)
    }

    /// The total of a group is read from its accounts: a sync that adds one changes its currency before the list is in.
    func testAGroupTotalFollowsItsAccountsWhileTheListReloads() async throws {
        let model = demo()
        let vault = try XCTUnwrap(model.vault)
        let usd = try vault.createOfflineAccount(name: "Dollar", kind: .cash, currency: "USD", openingCents: 700_00)
        model.reloadAll()
        let uuid = try XCTUnwrap(model.createUserGroup(name: "Reise", moving: usd))
        model.sidebarSelection = .userGroup(uuid)
        XCTAssertEqual(model.headerCurrency, "USD")

        let eur = try vault.createOfflineAccount(name: "Euro", kind: .cash, currency: "EUR", openingCents: 500_00)
        try vault.moveAccountToGroup(accountId: eur, groupUuid: uuid, index: nil)
        model.selectionPlaceholderDelay = .seconds(60)
        model.reloadAllInBackground()
        XCTAssertFalse(model.selectionSettled)
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(500_00, currency: "EUR"))
        await model.selectionLoadTask?.value
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(500_00, currency: "EUR"))
    }

    /// The figure of the investment dashboard is no sum of bookings: no other currencies beside it.
    func testNoOtherCurrenciesBesideTheMonthlyInvestment() throws {
        let model = demo()
        let ids = model.categories.filter { $0.depth == 0 && $0.totalCents < 0 }.prefix(2).map(\.id)
        let vault = try XCTUnwrap(model.vault)
        let usd = try vault.createOfflineAccount(name: "Dollar", kind: .cash, currency: "USD", openingCents: 0)
        let invest = try XCTUnwrap(model.categories.first { $0.path.contains("ETF") }?.id)
        _ = try vault.saveManualBooking(accountId: usd, bookingId: nil, setup: ManualBookingSetup(
            bookingDate: "2026-01-05", amountCents: -12_00, counterparty: "Broker", purpose: "", categoryId: invest, note: ""))
        model.reloadAll()
        model.sidebarSelection = picked([ids[0], invest])
        let dollars = Money.format(-12_00, currency: "USD")
        let details = { try DrawnContent(StreamHeaderCard(part: .diagram).environment(model).frame(width: 900)) }
        XCTAssertTrue(try details().contains(dollars))
        model.scope = .investments
        XCTAssertTrue(model.showsInvestmentDashboard)
        XCTAssertEqual(model.page?.netOtherCurrencies.map(\.cents), [-12_00], "still in the list")
        XCTAssertFalse(try details().contains(dollars))
    }

    /// Printing right after a click: rows, title and notes belong to the same selection.
    func testAReportPrintedWhileTheListLoadsNamesItsOwnCategories() async throws {
        let model = demo()
        let tops = model.categories.filter { $0.depth == 0 && $0.totalCents < 0 }
        let old = tops.prefix(2), new = tops.dropFirst(2).prefix(2)
        XCTAssertEqual(new.count, 2)
        model.sidebarSelection = picked(old.map(\.id))
        model.selectionPlaceholderDelay = .seconds(60)
        model.interactiveSidebarSelection = picked(new.map(\.id))
        XCTAssertFalse(model.selectionSettled)
        let printed = await model.loadPrintSource()
        let report = try XCTUnwrap(printed)
        XCTAssertEqual(report.filter?.categoryIds, new.map(\.id).sorted())
        let notes = report.filterNotes.joined()
        XCTAssertTrue(new.allSatisfy { notes.contains($0.name) && report.title.contains($0.name) }, "\(report.title) | \(notes)")
        XCTAssertFalse(old.contains { notes.contains($0.name) }, notes)
        XCTAssertFalse(report.rows.isEmpty)
    }

    /// Closing the print dialog while it still waits for the list is no error.
    func testAPrintDialogClosedWhileTheListLoadsReportsNoError() async throws {
        let model = demo()
        let tops = model.categories.filter { $0.depth == 0 }
        model.interactiveSidebarSelection = picked(tops.prefix(2).map(\.id))
        XCTAssertFalse(model.selectionSettled)
        let dialog = Task { await model.loadPrintSource() }
        await Task.yield()
        dialog.cancel()
        let report = await dialog.value
        XCTAssertNil(report)
        XCTAssertNil(model.errorMessage)
    }

    /// The filters are those all categories share, and nothing is saved for a selection of several rows.
    func testAPickSharesTheFiltersOfTheCategories() {
        let model = demo()
        let ids = model.categories.filter { $0.depth == 0 }.prefix(2).map(\.id)
        model.sidebarSelection = .category(ids[0])
        model.directionFilter = .expense
        model.sidebarSelection = picked(ids)
        XCTAssertEqual(model.directionFilter, .expense)
        #if os(macOS)
        XCTAssertFalse(model.offersHeaderItem(.categorySums), "no pin for several")
        #endif
        let pinned = model.pinnedCategoryKeys
        model.toggleCategoryPin()
        XCTAssertEqual(model.pinnedCategoryKeys, pinned)
        model.sidebarSelection = .allAccounts
        XCTAssertEqual(model.directionFilter, .all)
    }

    func testADeletedCategoryEndsTheSelection() throws {
        let model = demo()
        let last = try XCTUnwrap(model.categories.last?.id), first = try XCTUnwrap(model.categories.first?.id)
        model.sidebarSelection = picked([first, last])
        model.deleteCategory(last)
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
    }

    /// The deletion worked, reading afterwards does not: neither the category nor its figures stay.
    func testADeletedCategoryEndsTheSelectionWhenReadingFails() throws {
        for several in [false, true] {
            let model = demo()
            let vault = UnreadableVault(copying: try XCTUnwrap(model.vault))
            model.useVault(vault, demo: true)
            model.period = .all
            let all = try XCTUnwrap(model.selectionFlow)
            let spent = try XCTUnwrap(model.categories.first { $0.depth == 0 && $0.totalCents < 0 }).id
            let other = try XCTUnwrap(model.categories.first { $0.depth == 0 && $0.id != spent }).id
            model.sidebarSelection = several ? picked([spent, other]) : .category(spent)
            XCTAssertFalse(model.bookings.isEmpty)
            model.otherCurrencyFlows = [CurrencyFlow(currency: "USD", consumptionCents: 2_000, investedCents: 0, incomeCents: 0)]
            vault.fails = true
            model.deleteCategory(spent)
            XCTAssertTrue(model.otherCurrencyFlows.isEmpty)
            XCTAssertEqual(model.sidebarSelection, .allAccounts, "several: \(several)")
            XCTAssertEqual(model.shownSelection, .allAccounts)
            XCTAssertNil(model.page)
            XCTAssertTrue(model.bookings.isEmpty)
            XCTAssertNotNil(model.errorMessage)
            let shown = try XCTUnwrap(model.selectionFlow)
            XCTAssertEqual(shown.income, all.income, "the figures of all accounts, not of the category")
        }
    }

    /// Deleted on another device: the categories can be read, the list of all accounts cannot.
    func testACategoryDeletedBySyncLeavesNoListWhenReadingFails() throws {
        let model = demo()
        let vault = UnreadableVault(copying: try XCTUnwrap(model.vault))
        model.useVault(vault, demo: true)
        let tops = model.categories.filter { $0.depth == 0 && $0.totalCents < 0 }.map(\.id)
        model.sidebarSelection = picked(Array(tops.prefix(2)))
        XCTAssertFalse(model.bookings.isEmpty)
        try vault.deleteCategory(id: tops[0])
        vault.failsList = true
        model.reloadCategories()
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
        XCTAssertEqual(model.shownSelection, .allAccounts)
        XCTAssertNil(model.page)
        XCTAssertTrue(model.bookings.isEmpty)
        XCTAssertNotNil(model.errorMessage)
        vault.failsList = false
        model.reloadAll()
        XCTAssertFalse(model.bookings.isEmpty)
    }

    /// Its subcategories go with a deleted category, and another device may have deleted one.
    func testACategoryDeletedWithItsParentOrBySyncEndsTheSelection() throws {
        let model = demo()
        let child = try XCTUnwrap(model.categories.first { $0.parentId != nil })
        let parent = try XCTUnwrap(child.parentId)
        let others = model.categories.filter { $0.depth == 0 && $0.id != parent }.map(\.id)
        model.sidebarSelection = picked([child.id, others[0]])
        model.deleteCategory(others[1])
        XCTAssertEqual(model.sidebarSelection, picked([child.id, others[0]]), "another category")
        model.deleteCategory(parent)
        XCTAssertEqual(model.sidebarSelection, .allAccounts)

        model.sidebarSelection = picked([others[0], others[2]])
        try XCTUnwrap(model.vault).deleteCategory(id: others[2])
        model.reloadAll()
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
    }

    func testASingleSubcategoryGoesWithItsParent() throws {
        let model = demo()
        let child = try XCTUnwrap(model.categories.first { $0.parentId != nil })
        model.sidebarSelection = .category(child.id)
        model.deleteCategory(try XCTUnwrap(child.parentId))
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
    }

    /// An iCloud merge reloads in the background.
    func testACategoryDeletedOnAnotherDeviceEndsTheSelection() async throws {
        for several in [false, true] {
            let model = demo()
            let tops = model.categories.filter { $0.depth == 0 }.map(\.id)
            model.sidebarSelection = several ? picked([tops[0], tops[1]]) : .category(tops[1])
            try XCTUnwrap(model.vault).deleteCategory(id: tops[1])
            model.reloadAllInBackground()
            for _ in 0..<1500 where model.sidebarSelection != .allAccounts { try await Task.sleep(for: .milliseconds(2)) }
            XCTAssertEqual(model.sidebarSelection, .allAccounts, "several: \(several)")
        }
    }

    /// The closing balance of a bank statement file covers every booking of the account.
    func testAStatementExportIgnoresThePickedCategories() throws {
        let model = demo()
        model.sidebarSelection = picked(model.categories.prefix(2).map(\.id))
        let account = try XCTUnwrap(model.allAccounts.first?.id)
        let filter = model.exportFilter(accountIDs: [account], period: .all, options: nil, ignoreListFilters: true)
        XCTAssertEqual(filter.accountIds, [account])
        XCTAssertTrue(filter.categoryIds.isEmpty)
    }

    // MARK: title

    func testTheTitleNamesTwoAndTheReportAll() throws {
        let model = demo()
        let tops = model.categories.filter { $0.depth == 0 }.prefix(3)
        model.sidebarSelection = picked(tops.prefix(2).map(\.id))
        XCTAssertTrue(tops.prefix(2).allSatisfy { model.title.contains($0.name) }, model.title)
        model.sidebarSelection = picked(tops.map(\.id))
        XCTAssertEqual(model.title, String(localized: "\(3) Kategorien"))
        let names = try XCTUnwrap(model.pickedCategoryNames)
        XCTAssertTrue(tops.allSatisfy { names.contains($0.name) }, names)
        let report = model.exportReport(bookings: [], accountIDs: nil, period: .all, bookingIDs: nil, options: nil)
        XCTAssertTrue(tops.allSatisfy { top in report.filterNotes.contains { $0.contains(top.name) } }, "\(report.filterNotes)")
    }
}

/// A second object for the same vault that can be written but not read.
private final class UnreadableVault: Vault, @unchecked Sendable {
    struct Failure: Error {}
    var fails = false, failsList = false

    convenience init(copying vault: Vault) { self.init(unsafeFromHandle: vault.uniffiCloneHandle()) }

    override func listCategoriesFilteredAmount(
        dateFrom: String?, dateTo: String?, accountIds: [Int64], checked: Bool?, direction: BookingDirection,
        amountMinCents: Int64?, amountMaxCents: Int64?, tagIds: [Int64], untaggedOnly: Bool
    ) throws -> [GiroCrabCore.Category] {
        if fails { throw Failure() }
        return try super.listCategoriesFilteredAmount(
            dateFrom: dateFrom, dateTo: dateTo, accountIds: accountIds, checked: checked, direction: direction,
            amountMinCents: amountMinCents, amountMaxCents: amountMaxCents, tagIds: tagIds, untaggedOnly: untaggedOnly)
    }

    override func listTransactions(filter: BookingFilter) throws -> BookingPage {
        if fails || failsList { throw Failure() }
        return try super.listTransactions(filter: filter)
    }
}
