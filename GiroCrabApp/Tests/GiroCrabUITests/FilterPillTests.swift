import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The one-click filter pills of the stream header (Golden Gate, #1866).
@MainActor
final class FilterPillTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws {
        model = nil
    }

    func testUncategorizedPillOpensTheListAndReturnsToTheAccount() throws {
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.sidebarSelection = .account(account.id)

        model.toggleUncategorizedPill()
        XCTAssertEqual(model.sidebarSelection, .uncategorized)

        model.toggleUncategorizedPill()
        XCTAssertEqual(model.sidebarSelection, .account(account.id), "a second click returns to the view it came from")
    }

    func testUncategorizedPillReturnsToAllAccountsWhenOpenedFromTheSidebar() {
        model.sidebarSelection = .uncategorized
        model.toggleUncategorizedPill()
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
    }

    func testUncheckedPillTogglesTheStatusFilterAndResetClearsIt() {
        model.toggleUncheckedPill()
        XCTAssertEqual(model.statusFilter, .new)
        XCTAssertTrue(model.hasActiveListFilters, "the reset link shows")

        model.toggleUncheckedPill()
        XCTAssertEqual(model.statusFilter, .all)

        model.toggleUncheckedPill()
        model.directionFilter = .expense
        model.resetListFilters()
        XCTAssertEqual(model.statusFilter, .all)
        XCTAssertEqual(model.directionFilter, .all)
        XCTAssertFalse(model.hasActiveListFilters, "the reset link hides again")
    }

    func testUncheckedPillTurnsACheckedFilterIntoUnchecked() {
        model.statusFilter = .checked
        model.toggleUncheckedPill()
        XCTAssertEqual(model.statusFilter, .new)
    }
}
