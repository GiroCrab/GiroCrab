import XCTest
@testable import GiroCrabUI

final class ToolbarRowsTests: XCTestCase {
    func testEntriesThatFitStayInOneRow() {
        XCTAssertEqual(ToolbarRows.split(widths: [100, 200, 50], gap: 6, available: 362), [0..<3])
    }

    func testOverflowWrapsWithoutDroppingEntries() {
        XCTAssertEqual(ToolbarRows.split(widths: [200, 300, 40, 40], gap: 6, available: 400), [0..<1, 1..<4])
    }

    func testEntryWiderThanTheRowGetsARowOfItsOwn() {
        XCTAssertEqual(ToolbarRows.split(widths: [50, 500, 50], gap: 6, available: 400), [0..<1, 1..<2, 2..<3])
    }

    func testNoEntriesGiveNoRows() {
        XCTAssertEqual(ToolbarRows.split(widths: [], gap: 6, available: 400), [])
    }
}
