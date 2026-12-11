#if os(macOS)
import XCTest
@testable import GiroCrabUI

@MainActor
final class BookingHeaderDetailsLayoutTests: XCTestCase {
    func testWidthKeepsOnlyACompletePrefixOfAccountDetails() {
        let layout = BookingHeaderDetailsLayout(spacing: 8)
        let widths: [CGFloat] = [80, 160, 50, 105]

        XCTAssertEqual(layout.visibleCount(widths: widths, availableWidth: 419), 4)
        XCTAssertEqual(layout.visibleCount(widths: widths, availableWidth: 418), 3)
        XCTAssertEqual(layout.visibleCount(widths: widths, availableWidth: 248), 2)
        XCTAssertEqual(layout.visibleCount(widths: widths, availableWidth: 247), 1)
        XCTAssertEqual(layout.visibleCount(widths: widths, availableWidth: 79), 0)
    }
}
#endif
