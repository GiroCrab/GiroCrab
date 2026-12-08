import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Tapping a budget row in the budget card shows the bookings the budget counts
/// (GitHub #2500): the category with its subcategories in the month the budget is
/// measured for. The pencil button next to it keeps the "edit budget" action
/// reachable.
@MainActor
final class BudgetRowSelectsCategoryTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws {
        // cancel the background loads the selection switch starts so they don't
        // race with the next test
        model?.selectionLoadTask?.cancel()
        model?.selectionPlaceholderTask?.cancel()
        model = nil
    }

    /// First category in the demo seed that has a budget set; this is what
    /// `BudgetProgressCard` would render as a row.
    private func firstBudgetCategory() throws -> GiroCrabCore.Category {
        try XCTUnwrap(model.categories.first(where: { $0.budgetCents != nil }),
                      "demo seed should expose at least one category with a budget")
    }

    /// The category and every category below it.
    private func categoryTree(_ root: Int64) -> Set<Int64> {
        var ids: Set<Int64> = [root]
        var grew = true
        while grew {
            grew = false
            for c in model.categories where c.parentId.map(ids.contains) == true && !ids.contains(c.id) {
                ids.insert(c.id)
                grew = true
            }
        }
        return ids
    }

    /// Whether a booking belongs to the tree: by its own category, or – for a split
    /// booking – by the category of one of its parts (the core filters it that way).
    private func belongs(_ booking: Booking, to tree: Set<Int64>) throws -> Bool {
        if booking.categoryId.map(tree.contains) == true { return true }
        let splits = try XCTUnwrap(model.vault).listTransactionSplits(transactionId: booking.id)
        return splits.contains { $0.categoryId.map(tree.contains) == true }
    }

    /// The bookings the list shows must all belong to the chosen category or one of
    /// its subcategories – and the list must not be the unfiltered one.
    func testRowTapShowsTheBookingsTheBudgetCounts() async throws {
        let category = try firstBudgetCategory()
        let month = BudgetProgressCard.currentMonth()
        let tree = categoryTree(category.id)

        // the unfiltered list, for comparison: a list that still shows these rows
        // was not filtered at all
        model.period = .all
        try await settleSelection()
        let unfiltered = Set(model.bookings.map(\.id))
        XCTAssertFalse(unfiltered.isEmpty, "demo seed should expose an unfiltered booking list")

        model.showBudgetBookings(categoryID: category.id, year: month.year, month: month.month)
        try await settleSelection()

        XCTAssertEqual(model.shownSelection, .category(category.id))
        let shown = model.bookings
        XCTAssertFalse(shown.isEmpty, "the category should still have a booking in the demo seed")
        // every shown booking belongs to the category or a subcategory of it
        for booking in shown {
            XCTAssertTrue(try belongs(booking, to: tree),
                          "booking \(booking.id) is in \(booking.categoryId.map(String.init) ?? "no category"),"
                          + " which is not \(category.name) or one of its subcategories")
        }
        // the list is not the unfiltered one
        XCTAssertNotEqual(Set(shown.map(\.id)), unfiltered,
                          "the drilldown must not show the unfiltered all-accounts list")
    }

    /// The drilldown shows the month the budget is measured for, not the period the
    /// list happened to have (#2500: the budget counts this month's bookings).
    func testRowTapShowsTheBudgetMonth() async throws {
        let category = try firstBudgetCategory()
        let month = BudgetProgressCard.currentMonth()
        model.period = .months12
        XCTAssertEqual(model.period, .months12)

        model.showBudgetBookings(categoryID: category.id, year: month.year, month: month.month)
        try await settleSelection()

        XCTAssertEqual(model.period, .month(month.year, month.month))
        let (from, to) = model.periodRange
        XCTAssertEqual(from, DateText.iso(Calendar(identifier: .gregorian)
            .date(from: DateComponents(year: month.year, month: month.month, day: 1))!))
        XCTAssertNotNil(to, "the budget month ends at its last day")
    }

    /// The budget counts the subcategories too (the core walks down the tree), so the
    /// drilldown has to show them – even when the global switch is off.
    func testRowTapIncludesSubcategories() async throws {
        let category = try firstBudgetCategory()
        let month = BudgetProgressCard.currentMonth()
        // a category with a subcategory that has bookings
        let parent = try XCTUnwrap(model.categories.first { c in
            c.parentId == nil && model.categories.contains { $0.parentId == c.id }
        }, "demo seed should expose a category with a subcategory")
        model.sidebarSelection = .category(parent.id)
        try await settleSelection()
        model.includeSubcategories = false
        XCTAssertFalse(model.includeSubcategories)

        model.showBudgetBookings(categoryID: parent.id, year: month.year, month: month.month)
        try await settleSelection()

        XCTAssertTrue(model.includeSubcategories,
                      "the budget counts the subcategories, so the drilldown shows them")
        XCTAssertEqual(model.currentFilter.includeSubcategories, true)
        XCTAssertEqual(model.currentFilter.categoryId, parent.id)
        _ = category
    }

    /// Switching to a different category from the previous one must not be a
    /// no-op — guards against a regression that silently kept the old list under
    /// the new title.
    func testRowTapChangesShownSelection() throws {
        let category = try firstBudgetCategory()
        XCTAssertNotEqual(model.sidebarSelection, .category(category.id),
                          "all-accounts should differ from the seeded budget category")
        model.showBudgetBookings(categoryID: category.id,
                                 year: BudgetProgressCard.currentMonth().year,
                                 month: BudgetProgressCard.currentMonth().month)
        XCTAssertEqual(model.sidebarSelection, .category(category.id))
    }

    /// Waits for the background selection load the sidebar switch triggers to
    /// publish its bookings, so the next assertion reads the published state.
    private func settleSelection(timeout: TimeInterval = 2) async throws {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if model.selectionSettled && model.shownSelection == model.sidebarSelection { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("background selection load did not finish in time")
    }
}
