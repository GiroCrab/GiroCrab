import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Assigning a category shows on the row at once; totals, counters and KPIs
/// follow from a background refresh and end up as a synchronous reload would.
@MainActor
final class CategoryAssignTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertNil(model.errorMessage)
    }

    override func tearDown() async throws { model = nil }

    /// An uncategorised booking of a non-loan account and a category to give it.
    private func uncategorizedBooking() throws -> (Booking, GiroCrabCore.Category) {
        let loans = Set(model.allAccounts.filter { $0.kind == .loan }.map(\.id))
        let b = try XCTUnwrap(model.bookings.first { $0.categoryId == nil && $0.splitCount == 0 && !loans.contains($0.accountId) })
        let c = try XCTUnwrap(model.categories.first { $0.depth > 0 })
        return (b, c)
    }

    /// Category totals, counters and KPIs as the vault has them now.
    private struct Derived: Equatable {
        var totals: [Int64]
        var uncategorized: Int
        var flow: [Int64]
    }

    private func derived() -> Derived {
        Derived(
            totals: model.categories.map(\.totalCents),
            uncategorized: model.uncategorizedCount,
            flow: [model.selectionFlow?.consumption, model.selectionFlow?.invested, model.selectionFlow?.income].map { $0 ?? 0 }
        )
    }

    /// What synchronous reloads produce, without changing the model.
    private func expected() throws -> Derived {
        let vault = try XCTUnwrap(model.vault)
        let (from, to) = model.periodRange
        let filter = model.currentFilter
        let flow = try filter.respectInTotal
            ? vault.selectionFlowForTotals(accountIds: filter.accountIds, dateFrom: from, dateTo: to)
            : vault.selectionFlow(accountIds: filter.accountIds, dateFrom: from, dateTo: to)
        return Derived(
            totals: try vault.listCategories(dateFrom: from, dateTo: to).map(\.totalCents),
            uncategorized: Int(try vault.countTransactions(filter: model.uncategorizedCountFilter(model.categorySumFilter))),
            flow: [flow.consumptionCents, flow.investedCents, flow.incomeCents]
        )
    }

    private func awaitDerived(_ want: Derived, file: StaticString = #filePath, line: UInt = #line) async throws {
        for _ in 0..<300 {
            if derived() == want { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertEqual(derived(), want, "the background refresh did not publish", file: file, line: line)
    }

    /// The tiles' figures for the list as it is filtered now, as the vault has them.
    private func expectedTiles() throws -> [Int64] {
        let vault = try XCTUnwrap(model.vault)
        let (from, to) = model.periodRange
        let filter = model.currentFilter
        let flow = try model.kpiFollowsList
            ? vault.listTransactions(filter: filter).flow
            : filter.respectInTotal
                ? vault.selectionFlowForTotals(accountIds: filter.accountIds, dateFrom: from, dateTo: to)
                : vault.selectionFlow(accountIds: filter.accountIds, dateFrom: from, dateTo: to)
        return [flow.consumptionCents, flow.investedCents, flow.incomeCents]
    }

    /// The bars of the category chart as the vault has them now; empty outside the category views.
    private func expectedChart() throws -> [CategoryPeriodSum] {
        guard let r = model.categoryHistoryRequest else { return [] }
        return try XCTUnwrap(model.vault).categoryHistoryByUnit(
            categoryId: r.id, accountIds: r.accounts, dateFrom: r.from, dateTo: r.to, keyLength: r.keyLength)
    }

    /// The bars above a category's bookings show an edit made in that list.
    func testCategoryChartShowsTheEdit() async throws {
        let (refresh, _) = try editInCategoryView()
        let before = model.categoryHistory
        XCTAssertFalse(before.isEmpty)
        XCTAssertNotEqual(try expectedChart(), before, "the edit moves a bar")
        await refresh.value
        XCTAssertEqual(model.categoryHistory, try expectedChart())
    }

    /// The chart loaded newer figures while an edit's refresh had already read its own: the older ones are dropped.
    func testRefreshAfterEditKeepsANewerCategoryChart() async throws {
        let (refresh, other) = try editInCategoryView()
        await Task.yield() // the refresh starts and reads off the main thread
        usleep(500_000) // … to the end; it cannot publish while the main thread is held
        let next = try XCTUnwrap(model.bookings.first { $0.splitCount == 0 && !$0.isPending && $0.categoryId != other.id })
        let read = try expectedChart()
        try XCTUnwrap(model.vault).setTransactionCategory(transactionId: next.id, categoryId: other.id)
        model.reloadCategoryHistory()
        XCTAssertNotEqual(model.categoryHistory, read, "the second change moves a bar")
        await refresh.value
        XCTAssertEqual(model.categoryHistory, try expectedChart())
    }

    /// An edit in "Alle Konten", a click on an account, and an edit before its list is in: the refresh of the first
    /// edit has read the category sums without the second one and must not put them over the newer ones.
    func testSecondEditDuringALoadKeepsItsCategorySums() async throws {
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        let category = try XCTUnwrap(model.categories.first { $0.depth > 0 })
        let bookings = model.bookings.filter {
            $0.splitCount == 0 && !$0.isPending && $0.amountCents < 0 && $0.categoryId != category.id && $0.flow == .consumption
        }
        let (one, two) = (try XCTUnwrap(bookings.first), try XCTUnwrap(bookings.last))
        XCTAssertNotEqual(one.id, two.id)
        model.setCategory(category.id, for: one)
        let first = try XCTUnwrap(model.categoryRefreshTask)
        await Task.yield() // the first refresh starts and reads off the main thread
        usleep(500_000) // … to the end; it cannot publish while the main thread is held
        let read = try expected()
        model.interactiveSidebarSelection = .account(account.id)
        XCTAssertNotNil(model.selectionLoadTask)
        model.setCategory(category.id, for: two)
        await first.value
        XCTAssertNotEqual(try expected().totals, read.totals, "the second edit moves the sums")
        XCTAssertEqual(derived(), try expected())
        XCTAssertEqual(model.categoryTree, AppModel.buildTree(model.categories))
    }

    /// A booking added by hand while an edit's refresh had already read: balances, counters and category sums
    /// from before must not come back.
    func testRefreshAfterEditKeepsWhatAManualBookingChanged() async throws {
        let cash = try XCTUnwrap(model.offlineAccounts.first { $0.currency == "EUR" }).id
        let (booking, category) = try uncategorizedBooking()
        model.setCategory(category.id, for: booking)
        let refresh = try XCTUnwrap(model.categoryRefreshTask)
        await Task.yield() // the refresh starts and reads off the main thread
        usleep(500_000) // … to the end; it cannot publish while the main thread is held
        let (before, balance) = (try expected(), try XCTUnwrap(model.account(for: cash)?.balanceCents))
        try model.saveManualBooking(accountId: cash, bookingId: nil, setup: ManualBookingSetup(
            bookingDate: DateText.iso(Date()), amountCents: -12_34, counterparty: "Kiosk", purpose: "", categoryId: category.id, note: ""))
        XCTAssertNotEqual(try expected().totals, before.totals, "the booking moves the sums")
        await refresh.value
        XCTAssertEqual(derived(), try expected())
        XCTAssertEqual(model.account(for: cash)?.balanceCents, balance - 12_34)
        XCTAssertEqual(model.groups, try XCTUnwrap(model.vault).listAccountGroups())
    }

    /// Opens the category that spent most, gives one of its bookings another category and returns the refresh
    /// under way (it cannot publish before the next `await`) with a category whose tiles show other figures.
    private func editInCategoryView() throws -> (refresh: Task<Void, Never>, other: GiroCrabCore.Category) {
        let shown = try XCTUnwrap(model.categories.filter { $0.depth > 0 }.min { $0.totalCents < $1.totalCents })
        let other = try XCTUnwrap(model.categories.first { $0.depth > 0 && $0.parentId != shown.parentId && $0.totalCents < 0 })
        model.sidebarSelection = .category(shown.id)
        let booking = try XCTUnwrap(model.bookings.first { $0.splitCount == 0 && !$0.isPending && $0.amountCents < 0 })
        model.setCategory(other.id, for: booking)
        return (try XCTUnwrap(model.categoryRefreshTask), other)
    }

    /// A click on a slice of the category pie switches at once: the refresh of an edit in the category
    /// left behind must not put that one's figures under the new title.
    func testRefreshAfterEditKeepsTheTilesOfTheCategoryOpenedMeanwhile() async throws {
        let (refresh, other) = try editInCategoryView()
        let left = try expectedTiles()
        model.sidebarSelection = .category(other.id)
        XCTAssertNotEqual(try expectedTiles(), left, "the two views need different figures")

        let chart = model.categoryHistory
        await refresh.value
        XCTAssertEqual(derived().flow, try expectedTiles())
        XCTAssertEqual(model.categoryHistory, chart, "the chart of the category opened meanwhile stays, too")
        XCTAssertEqual(model.bookings.map(\.id), try XCTUnwrap(model.vault).listTransactions(filter: model.currentFilter).transactions.map(\.id))
    }

    /// Whatever follows an edit before its refresh is through, the tiles end up with the figures after the edit.
    func testTilesAreFreshWhateverFollowsAnEdit() async throws {
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        let inCategory: [(String, () -> Void)] = [
            ("nothing", {}),
            ("status", { self.model.interactiveStatusFilter = .new }),
            ("period", { self.model.interactivePeriod = .days(90) }),
            ("account", { self.model.interactiveSidebarSelection = .account(account.id) }),
            ("planned and back", {
                let shown = self.model.sidebarSelection
                self.model.interactiveSidebarSelection = .planned
                self.model.interactiveSidebarSelection = shown
            })
        ]
        for (name, follow) in inCategory {
            let (refresh, _) = try editInCategoryView()
            follow()
            try await assertFreshTiles(after: refresh, name)
        }
        let inAllAccounts: [(String, () -> Void)] = [
            ("nothing", {}),
            ("search", { self.model.searchText = "e"; self.model.reloadListInBackground() }),
            ("scope", { self.model.scope = .everyday }),
            ("status", { self.model.interactiveStatusFilter = .new })
        ]
        for (name, follow) in inAllAccounts {
            model.sidebarSelection = .allAccounts
            // an investment counts in another tile, so the edit moves the figures
            let investments = model.categories.filter { $0.effectiveRole == .investment }.map(\.id)
            let booking = try XCTUnwrap(model.bookings.first {
                $0.splitCount == 0 && !$0.isPending && $0.flow == .consumption && !investments.contains($0.categoryId ?? 0)
            })
            let before = derived().flow
            model.setCategory(try XCTUnwrap(investments.last), for: booking)
            XCTAssertNotEqual(try expectedTiles(), before, "the edit moves the figures")
            let refresh = try XCTUnwrap(model.categoryRefreshTask)
            follow()
            try await assertFreshTiles(after: refresh, "all accounts: " + name)
        }
    }

    /// The tiles of a category view count the list, so a search narrows them, too.
    func testASearchNarrowsTheTilesOfACategory() async throws {
        let used = Array(Set(model.bookings.filter { $0.splitCount == 0 && $0.flow == .consumption }.compactMap(\.categoryId))).sorted()
        XCTAssertGreaterThan(used.count, 1)
        for selection in [SidebarItem.category(used[0]), .categories(Array(used.prefix(2)))] {
            model.sidebarSelection = selection
            let before = derived().flow
            XCTAssertNotEqual(before, [0, 0, 0], "\(selection)")
            model.searchText = "no such booking"
            model.searchTask?.cancel() // its own reload after a pause would replace this one
            model.reloadListInBackground()
            await model.scopeLoadTask?.value
            XCTAssertEqual(model.bookings, [])
            XCTAssertEqual(derived().flow, [0, 0, 0], "\(selection)")
            model.searchText = ""
            model.searchTask?.cancel() // its own reload after a pause would replace this one
            model.reloadListInBackground()
            await model.scopeLoadTask?.value
            XCTAssertEqual(derived().flow, before, "\(selection)")
        }
    }

    private func assertFreshTiles(after refresh: Task<Void, Never>, _ name: String) async throws {
        await refresh.value
        await model.selectionLoadTask?.value
        await model.scopeLoadTask?.value
        XCTAssertFalse(model.selectionFiguresMissing, name)
        XCTAssertEqual(derived().flow, try expectedTiles(), name)
        XCTAssertEqual(model.categoryHistory, try expectedChart(), name)
        model.searchText = ""
        model.searchTask?.cancel()
        model.scope = .all
        model.statusFilter = .all
        model.period = .all
    }

    #if os(macOS)
    func testCategorizerArrowsAndReturnFollowVisibleChoices() {
        typealias Choice = CategorizerSheet.Choice
        let choices: [Choice] = [.category(9), .category(3), .create]
        let first = Choice.target(from: nil, by: 1, in: choices)
        XCTAssertEqual(first, .category(9))
        let second = Choice.target(from: first, by: 1, in: choices)
        XCTAssertEqual(second, .category(3))
        XCTAssertEqual(Choice.target(from: second, in: choices), second, "Return keeps the highlighted category")
        XCTAssertEqual(Choice.target(from: second, by: -1, in: choices), first)
        XCTAssertEqual(Choice.target(from: first, by: -1, in: choices), first)
        XCTAssertEqual(Choice.target(from: second, by: 1, in: choices), .create)
        XCTAssertEqual(Choice.target(from: .create, by: 1, in: choices), .create)
    }

    func testCategorizerReturnRespectsFilteredResults() {
        typealias Choice = CategorizerSheet.Choice
        XCTAssertEqual(Choice.target(from: nil, in: [.category(9), .create]), .category(9))
        XCTAssertEqual(Choice.target(from: .category(9), in: [.category(3)]), .category(3))
        XCTAssertEqual(Choice.target(from: nil, in: [.create]), .create)
        XCTAssertNil(Choice.target(from: .create, in: []))
        XCTAssertNil(Choice.target(from: nil, by: -1, in: []))
    }

    func testDropUsesTheSelectionAtDragStart() throws {
        let rows = Array(model.bookings.filter { $0.splitCount == 0 }.prefix(3))
        try XCTSkipUnless(rows.count == 3, "The demo needs three bookings")
        let parents = Set(model.categories.compactMap(\.parentId))
        let leaf = try XCTUnwrap(model.categories.first { c in
            !parents.contains(c.id) && !rows.contains { $0.categoryId == c.id }
        })
        model.selectedBookingIDs = [rows[0].id, rows[1].id]
        let payload = BookingDrag.payload(model.dragItem(for: rows[1]).ids)
        model.selectBooking(rows[2].id)
        XCTAssertTrue(model.dropBookings([payload], onCategory: leaf.id))
        XCTAssertEqual(model.booking(withID: rows[0].id)?.categoryId, leaf.id)
        XCTAssertEqual(model.booking(withID: rows[1].id)?.categoryId, leaf.id)
        XCTAssertEqual(model.booking(withID: rows[2].id)?.categoryId, rows[2].categoryId)
    }

    func testInlinePickerShowsAllLevelsInSidebarOrder() throws {
        let categories = Array(model.categories.prefix(4))
        try XCTSkipUnless(categories.count == 4, "The demo needs four categories")
        let leaf = CategoryNode(category: categories[2])
        let child = CategoryNode(category: categories[1], children: [leaf])
        let root = CategoryNode(category: categories[0], children: [child])
        let sibling = CategoryNode(category: categories[3])

        let rows = BookingCategoryPicker.rows(for: [root, sibling])
        XCTAssertEqual(rows.map(\.id), categories.map(\.id))
        XCTAssertEqual(rows.map(\.depth), [0, 1, 2, 0])
        XCTAssertEqual(rows.map(\.isGroup), [true, true, false, false])
    }

    func testInlinePickerSearchKeepsTheOrderAndPrefersNamesThatStartWithTheText() throws {
        let category = try XCTUnwrap(model.categories.first)
        let names = ["Wohnen & Energie", "Miete", "Möbel", "Energie", "Ohrringe"]
        let rows = names.enumerated().map { i, name in
            var c = category
            (c.id, c.name, c.path) = (Int64(i + 1), name, i == 0 ? name : "\(names[0]) › \(name)")
            return BookingCategoryPicker.Row(category: c, depth: min(i, 1), isGroup: i == 0)
        }
        let none = BookingCategorySearch.uncategorized
        let cases: [(String, [Int64], Int64?)] = [
            ("oh", [none, 2, 3, 4, 5], 5), ("energie", [2, 3, 4, 5], 4), ("MOBEL", [3], 3), ("ohne", [none, 2, 3, 4, 5], none),
            ("e", [none, 2, 3, 4, 5], 4), ("wohnen", [2, 3, 4, 5], 2), ("kat", [none], none), ("xyz", [], nil), (" ", [none, 1, 2, 3, 4, 5], nil),
        ]
        for (query, entries, best) in cases {
            let search = BookingCategorySearch(query: query)
            XCTAssertEqual(search.entries(rows, uncategorized: "Ohne Kategorie", hasSuggestion: false), entries, query)
            XCTAssertEqual(search.best(rows, uncategorized: "Ohne Kategorie"), best, query)
        }
    }

    func testListPassesKeysOnOnlyWhileAnEditableTextHasTheCursor() {
        let text = NSTextView()
        XCTAssertTrue(BookingStreamView.isTypingText(in: text))
        text.isEditable = false
        XCTAssertFalse(BookingStreamView.isTypingText(in: text), "text selected in a row")
    }

    func testInlinePickerReturnTakesTheHighlightedOrBestHit() {
        let none = BookingCategorySearch.uncategorized
        var search = BookingCategorySearch()
        XCTAssertNil(search.target(in: [none, 2, 3], best: nil), "Return in the untouched tree must not remove the category")
        search.move(by: 1, in: [none, 2, 3, 4], best: nil, assigned: 3)
        XCTAssertEqual(search.target(in: [none, 2, 3, 4, 5], best: nil), 4, "the arrows start at the assigned category")

        search.query = "wohnen"
        XCTAssertEqual(search.target(in: [2, 3, 4], best: 3), 3, "typing drops the old highlight")
        search.move(by: 1, in: [2, 3, 4], best: 3, assigned: nil)
        XCTAssertEqual(search.target(in: [2, 3, 4], best: 3), 4, "the arrows start at the best hit")
        search.move(by: 1, in: [2, 3, 4], best: 3, assigned: nil)
        XCTAssertEqual(search.target(in: [2, 3, 4], best: 3), 4, "the last hit is the end")
        XCTAssertEqual(search.target(in: [2, 3], best: 3), 3, "highlighted category deleted meanwhile")
        search.query = "xyz"
        search.move(by: 1, in: [], best: nil, assigned: nil)
        XCTAssertNil(search.target(in: [], best: nil))
    }

    func testInlinePickerEscapeClearsTheTextBeforeItCloses() {
        var search = BookingCategorySearch(query: "strom")
        XCTAssertFalse(search.escape())
        XCTAssertEqual(search.query, "")
        XCTAssertTrue(search.escape())
    }
    #endif

    func testPickerAppliesCategoryToSelectionWhenClickedBookingAlreadyHasIt() throws {
        let clicked = try XCTUnwrap(model.bookings.first { $0.categoryId != nil })
        let category = try XCTUnwrap(clicked.categoryId)
        let others = model.bookings.filter { $0.categoryId == nil && $0.splitCount == 0 }
        let selected = try XCTUnwrap(others.first)
        let outside = try XCTUnwrap(others.dropFirst().first)
        model.selectedBookingID = clicked.id
        model.selectedBookingIDs = [clicked.id, selected.id]

        model.setCategoryFromPicker(category, for: clicked)

        XCTAssertEqual(model.bookings.first { $0.id == clicked.id }?.categorySource, clicked.categorySource)
        XCTAssertEqual(model.bookings.first { $0.id == selected.id }?.categoryId, category)
        XCTAssertNil(model.bookings.first { $0.id == outside.id }?.categoryId)
        XCTAssertEqual(model.selectedBookingIDs, [clicked.id, selected.id])
    }

    func testAssignmentShowsAtOnceAndRefreshesInBackground() async throws {
        let (b, c) = try uncategorizedBooking()
        let before = derived()

        model.setCategory(c.id, for: b)
        let row = try XCTUnwrap(model.bookings.first { $0.id == b.id })
        XCTAssertEqual(row.categoryId, c.id, "the row shows the new category before the refresh")
        XCTAssertEqual(row.categoryName, c.name)
        XCTAssertEqual(row.categorySource, .manual)

        let want = try expected()
        XCTAssertNotEqual(want, before, "the assignment changes totals and counters")
        try await awaitDerived(want)
        XCTAssertEqual(model.bookings.first { $0.id == b.id }?.categoryId, c.id)
        XCTAssertNil(model.errorMessage)
    }

    /// A scope switch right after the assignment cancels the scope load it
    /// started; the category totals and counters must still arrive.
    func testScopeSwitchDuringRefreshKeepsTotals() async throws {
        let (b, c) = try uncategorizedBooking()
        model.setCategory(c.id, for: b)
        model.scope = .everyday
        try await awaitDerived(try expected())
        XCTAssertNil(model.errorMessage)
    }

    /// Quick successive assignments: the last one wins everywhere.
    func testRapidAssignmentsPublishTheLastState() async throws {
        let (b, c) = try uncategorizedBooking()
        let other = try XCTUnwrap(model.categories.first { $0.depth > 0 && $0.id != c.id })
        model.setCategory(c.id, for: b)
        model.setCategory(other.id, for: b)
        model.setCategory(nil, for: b)
        XCTAssertNil(model.bookings.first { $0.id == b.id }?.categoryId)
        try await awaitDerived(try expected())
        XCTAssertNil(model.bookings.first { $0.id == b.id }?.categoryId)
    }

    func testDragPayloadRoundTrips() {
        XCTAssertEqual(BookingDrag.ids(BookingDrag.payload([3, 14, 15])), [3, 14, 15])
        XCTAssertEqual(BookingDrag.ids(GroupDrag.account(3)), [], "an account drag carries no bookings")
        XCTAssertEqual(BookingDrag.ids("3,14"), [])
    }

    /// The row menu and the drag act on the multiple selection only when the
    /// row is part of it.
    func testTargetsFollowTheMultipleSelection() {
        let rows = Array(model.bookings.filter { $0.splitCount == 0 }.prefix(3))
        XCTAssertEqual(rows.count, 3)
        model.selectedBookingIDs = Set(rows.prefix(2).map(\.id))
        XCTAssertEqual(Set(model.categorizeTargets(for: rows[1]).map(\.id)), model.selectedBookingIDs)
        XCTAssertEqual(model.categorizeTargets(for: rows[2]).map(\.id), [rows[2].id])
    }

    func testNewSubcategoryIsAssignedToTheBookingsFromTheMenu() throws {
        let rows = Array(model.bookings.filter { $0.splitCount == 0 }.prefix(3))
        XCTAssertEqual(rows.count, 3)
        let parent = try XCTUnwrap(model.categoryTree.first)
        let targets = Set(rows.prefix(2).map(\.id))
        model.selectedBookingIDs = targets
        let request = NewCategoryRequest(parent: parent.id, bookings: model.categorizeTargets(for: rows[0]))
        // The request still targets the original rows if the selection changes.
        model.selectedBookingIDs = [rows[2].id]
        model.createCategory(name: "New menu category", parent: request.parent, symbol: "tag", color: "#123456",
                             assigning: request.bookings)
        let new = try XCTUnwrap(model.categories.first { $0.name == "New menu category" })
        XCTAssertEqual(new.parentId, parent.id)
        for id in targets {
            XCTAssertEqual(model.bookings.first { $0.id == id }?.categoryId, new.id)
        }
        XCTAssertEqual(model.bookings.first { $0.id == rows[2].id }?.categoryId, rows[2].categoryId)
        XCTAssertEqual(model.selectedBookingIDs, [rows[2].id])
        XCTAssertNil(model.errorMessage)
    }

    /// The categorizer offers a new category only for a name no category has yet (#3053).
    func testCategorizerOffersANewCategoryForAnUnknownName() throws {
        let sub = try XCTUnwrap(model.categories.first { $0.parentId != nil })
        let cats = model.categories
        XCTAssertNil(CategorizerSheet.newCategoryName(for: "  ", among: cats))
        XCTAssertNil(CategorizerSheet.newCategoryName(for: sub.editName.uppercased(), among: cats))
        XCTAssertNil(CategorizerSheet.newCategoryName(for: sub.path, among: cats))
        XCTAssertEqual(CategorizerSheet.newCategoryName(for: " Haustier ", among: cats), "Haustier")
        XCTAssertEqual(CategorizerSheet.newCategoryName(for: String(sub.editName.dropLast()), among: cats),
                       String(sub.editName.dropLast()), "a partial match is no existing category")
    }

    /// A category created from the categorizer under a chosen parent goes to every selected booking (#3053).
    func testCategoryFromTheCategorizerIsAssignedToTheSelection() throws {
        let rows = Array(model.bookings.filter { $0.splitCount == 0 }.prefix(2))
        XCTAssertEqual(rows.count, 2)
        let parent = try XCTUnwrap(model.categoryTree.first)
        model.selectedBookingIDs = Set(rows.map(\.id))
        let request = NewCategoryRequest(parent: nil, bookings: model.selectedBookings, name: "Haustier", choosesParent: true)
        let id = model.createCategory(name: request.name, parent: parent.id, symbol: "tag", color: "#123456",
                                      assigning: request.bookings)
        let new = try XCTUnwrap(model.categories.first { $0.editName == "Haustier" })
        XCTAssertEqual(id, new.id)
        XCTAssertEqual(new.parentId, parent.id)
        for b in rows { XCTAssertEqual(model.bookings.first { $0.id == b.id }?.categoryId, new.id) }
        XCTAssertEqual(model.selectedBookingIDs, Set(rows.map(\.id)), "the selection stays")
        XCTAssertNil(CategorizerSheet.newCategoryName(for: "haustier", among: model.categories))
        XCTAssertNil(model.errorMessage)
    }

    /// A refused insert reports nil, so the categorizer stays open (#3053), and assigns nothing.
    func testFailedCategoryCreationReportsNil() throws {
        let row = try XCTUnwrap(model.bookings.first { $0.splitCount == 0 })
        XCTAssertNil(model.createCategory(name: " ", parent: nil, symbol: "tag", color: "#123456", assigning: [row]))
        XCTAssertNotNil(model.errorMessage)
        XCTAssertEqual(model.bookings.first { $0.id == row.id }?.categoryId, row.categoryId)
    }

    /// Bookings dropped onto a sidebar category get it; foreign drags change nothing.
    func testDroppedBookingsGetTheCategory() async throws {
        let (b, c) = try uncategorizedBooking()
        XCTAssertFalse(model.dropBookings([GroupDrag.account(b.accountId)], onCategory: c.id))
        XCTAssertFalse(model.dropBookings([BookingDrag.payload([-1])], onCategory: c.id), "not a loaded booking")
        XCTAssertNil(model.bookings.first { $0.id == b.id }?.categoryId)

        XCTAssertTrue(model.dropBookings([BookingDrag.payload([b.id])], onCategory: c.id))
        XCTAssertEqual(model.bookings.first { $0.id == b.id }?.categoryId, c.id)
        try await awaitDerived(try expected())
        XCTAssertNil(model.errorMessage)
    }

    /// A booking dropped onto the list also arrives as a URL; like a web link
    /// it is no receipt to attach or match.
    func testDraggedBookingIsNoReceipt() throws {
        let b = try XCTUnwrap(model.bookings.first)
        let urls = try [BookingDrag.payload([b.id]), "https://example.com/beleg.pdf"].map { try XCTUnwrap(URL(string: $0)) }
        XCTAssertFalse(model.attach(urls, to: b))
        XCTAssertFalse(model.dropAnywhere(urls))
    }

    /// Rule counts are reloaded right away while the rule editor is open.
    func testOpenRuleEditorRefreshesRuleCounts() async throws {
        let vault = try XCTUnwrap(model.vault)
        let ruled = try XCTUnwrap(vault.listTransactions(filter: BookingFilter(
            accountIds: [], categoryId: nil, includeSubcategories: true, uncategorizedOnly: false,
            search: nil, dateFrom: nil, dateTo: nil, limit: 0, offset: 0,
            scope: .all, merchantKey: nil, direction: .all, checked: nil, wholeDays: false
        )).transactions.first { $0.ruleId != nil })
        let rule = try XCTUnwrap(ruled.ruleId)
        model.showRuleEditor = true
        let before = try XCTUnwrap(model.rules.first { $0.id == rule }?.matchCount)

        model.setCategory(nil, for: ruled)
        XCTAssertEqual(model.rules.first { $0.id == rule }?.matchCount, before - 1)
    }
}
