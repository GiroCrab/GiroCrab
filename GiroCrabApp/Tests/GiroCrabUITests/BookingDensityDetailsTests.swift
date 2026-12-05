import XCTest
#if os(macOS)
import AppKit
import SwiftUI
#endif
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

    #if os(macOS)
    @MainActor
    func testIBANUsesRemainingRowWidthBeforeWrapping() {
        let iban = Text("IBAN Gegenkonto: DE24 4306 0967 4011 2233 44")
            .appFont(.callout)
            .fixedSize(horizontal: false, vertical: true)
        let ideal = NSHostingView(rootView: iban).fittingSize
        func height(at width: CGFloat) -> CGFloat {
            NSHostingView(rootView: BookingDetailFlow(horizontalSpacing: 20, verticalSpacing: 4) {
                Color.clear.frame(width: 92, height: ideal.height)
                iban
            }.frame(width: width)).fittingSize.height
        }
        XCTAssertEqual(height(at: ideal.width + 113), ideal.height, accuracy: 1)
        XCTAssertEqual(height(at: ideal.width + 1), 2 * ideal.height + 4, accuracy: 1)
        XCTAssertGreaterThan(height(at: ideal.width / 2), 2 * ideal.height + 4)
    }
    #endif
}
