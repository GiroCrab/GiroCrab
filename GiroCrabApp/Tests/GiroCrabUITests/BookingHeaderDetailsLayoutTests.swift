#if os(macOS)
import XCTest
@testable import GiroCrabUI

@MainActor
final class BookingHeaderDetailsLayoutTests: XCTestCase {
    func testWidthKeepsOnlyACompletePrefixOfAccountDetails() {
        let layout = BookingHeaderDetailsLayout(spacing: 8)
        let widths: [CGFloat] = [80, 160, 50, 105]

        XCTAssertEqual(layout.slots(widths: widths, availableWidth: 419).count, 4)
        XCTAssertEqual(layout.slots(widths: widths, availableWidth: 418).count, 3)
        XCTAssertEqual(layout.slots(widths: widths, availableWidth: 248).count, 2)
        XCTAssertEqual(layout.slots(widths: widths, availableWidth: 247).count, 1)
        XCTAssertEqual(layout.slots(widths: widths, availableWidth: 79).count, 0)
    }

    func testCompactWidthWrapsDetailsAndHidesTheDividerAtALineStart() {
        let layout = BookingHeaderDetailsLayout(spacing: 8, maxLines: 3, dividerInset: 9)

        let slots = layout.slots(widths: [80, 160, 50, 105], availableWidth: 250)

        XCTAssertEqual(slots.map(\.line), [0, 0, 1, 1])
        XCTAssertEqual(slots.map(\.x), [0, 88, -9, 49])
    }

    func testDetailWiderThanALineIsTruncatedAndLaterLinesAreLimited() {
        let layout = BookingHeaderDetailsLayout(spacing: 8, maxLines: 2, dividerInset: 9)

        let slots = layout.slots(widths: [80, 400, 100], availableWidth: 250)

        XCTAssertEqual(slots.map(\.line), [0, 1])
        XCTAssertEqual(slots.last, .init(line: 1, x: -9, width: 259))
    }
}
#endif
