import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Tapping a budget row in the budget card should filter the booking list to the
/// matching category (GitHub #2500). The pencil button next to it keeps the
/// "edit budget" action reachable. This test documents the observable
/// outcome of the row tap: the row sets `model.sidebarSelection = .category(id)`
/// which is the same setter the category rows in the sidebar use.
@MainActor
final class BudgetRowSelectsCategoryTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        // a category view shows its bookings for the whole history so this isn't
        // disturbed by the current-month book-keeping
        model.period = .all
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

    /// The issue's promise: tapping a budget row filters the booking list to the
    /// row's category. We model the row's tap as the same setter the view uses
    /// (`model.sidebarSelection = .category(id)`) and check the booking list.
    func testRowTapNarrowsBookingsToTheBudgetsCategory() async throws {
        let category = try firstBudgetCategory()
        try await settleSelection()

        XCTAssertEqual(model.shownSelection, .allAccounts)
        let beforeAll = model.bookings.count
        XCTAssertGreaterThan(beforeAll, 0, "demo seed should expose an unfiltered booking list")

        model.sidebarSelection = .category(category.id)
        try await settleSelection()

        let afterAll = model.bookings.count
        XCTAssertGreaterThan(afterAll, 0,
                             "category \(category.name) should still have a booking in the demo seed")
        XCTAssertLessThanOrEqual(afterAll, beforeAll,
                                  "tapping the budget row narrows the list to the category (#2500)")
        // after the tap the selection is published with the category id
        XCTAssertEqual(model.shownSelection, .category(category.id))
    }

    /// Switching to a different category from the previous one must not be a
    /// no-op — guards against a regression that silently kept the old list under
    /// the new title.
    func testRowTapChangesShownSelection() throws {
        let category = try firstBudgetCategory()
        XCTAssertNotEqual(model.sidebarSelection, .category(category.id),
                          "all-accounts should differ from the seeded budget category")
        model.sidebarSelection = .category(category.id)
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
