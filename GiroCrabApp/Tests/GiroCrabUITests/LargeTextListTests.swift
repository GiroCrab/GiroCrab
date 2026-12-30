import SwiftUI
import XCTest
@testable import GiroCrabUI

/// The booking list at accessibility text sizes (#4082).
@MainActor
final class LargeTextListTests: XCTestCase {
    func testOnlyTheIPhoneAtAccessibilitySizesStacksItsBookingRows() {
        XCTAssertTrue(ViewLayout.stacksBookingRow(phone: true, typeSize: .accessibility1))
        XCTAssertTrue(ViewLayout.stacksBookingRow(phone: true, typeSize: .accessibility5))
        XCTAssertFalse(ViewLayout.stacksBookingRow(phone: true, typeSize: .xxxLarge))
        XCTAssertFalse(ViewLayout.stacksBookingRow(phone: false, typeSize: .accessibility5))
    }
}
