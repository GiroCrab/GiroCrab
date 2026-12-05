import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The direction segments of the toolbar (Golden Gate, #1866) share the filter with the header menu.
@MainActor
final class DirectionToolbarTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws {
        model = nil
    }

    func testSegmentsChangeTheDirectionFilterTheMenuShows() {
        model.interactiveDirectionFilter = .income
        XCTAssertEqual(model.directionFilter, .income)
        XCTAssertTrue(model.hasActiveListFilters)
        XCTAssertNotEqual(model.filterTitle, String(localized: "Status: \(StatusFilter.all.title)"), "the menu label follows")

        model.interactiveDirectionFilter = .expense
        XCTAssertEqual(model.directionFilter, .expense)

        model.resetListFilters()
        XCTAssertEqual(model.interactiveDirectionFilter, .all, "a reset from the header moves the segments back")
    }
}
