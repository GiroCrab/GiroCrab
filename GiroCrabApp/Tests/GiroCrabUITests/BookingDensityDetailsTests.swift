import XCTest
@testable import GiroCrabUI

/// Inline details of the selected booking per list density (#1748).
final class BookingDensityDetailsTests: XCTestCase {
    func testStandardKeepsSelectedRowAtTwoLines() {
        // the inspector shows the details of the selected booking
        XCTAssertFalse(BookingDensity.standard.showsDetails(isActive: true))
    }

    func testStandardKeepsUnselectedRowsCollapsed() {
        XCTAssertFalse(BookingDensity.standard.showsDetails(isActive: false))
    }

    func testCompactBehaviourUnchanged() {
        XCTAssertTrue(BookingDensity.compact.showsDetails(isActive: true))
        XCTAssertFalse(BookingDensity.compact.showsDetails(isActive: false))
    }

    func testSpaciousAlwaysShowsDetails() {
        XCTAssertTrue(BookingDensity.spacious.showsDetails(isActive: true))
        XCTAssertTrue(BookingDensity.spacious.showsDetails(isActive: false))
    }

    func testClickInStandardDoesNotPinRowToTop() {
        // A click expands the row in place instead of scrolling the list (#993).
        XCTAssertNil(SelectionScrollAnchor.anchor(density: .standard, byKeyboard: false))
    }
}
