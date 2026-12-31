import XCTest
@testable import GiroCrabUI

/// #2777: multiline editing folds lines and keeps existing text at the character limit.
@MainActor
final class LinesEditorTests: XCTestCase {
    private func edited(_ current: String, _ typed: String, lines: Int? = 4, length: Int? = 140) -> String {
        LinesEditor.edited(current: current, typed: typed, maxLines: lines, maxLength: length)
    }

    func testReturnAtCharacterLimitKeepsExistingText() {
        let tail = String(repeating: "D", count: 133) + "Z"
        let current = "A\nB\nC\n\(tail)"
        XCTAssertEqual(current.count, 140)

        // A Return at the start of line 4 becomes a space when the fifth line is folded into it.
        let typed = "A\nB\nC\n\n\(tail)"
        XCTAssertEqual(edited(current, typed), current)
    }

    func testReturnAtLineLimitAddsSpaceWhenThereIsRoom() {
        let tail = String(repeating: "D", count: 132) + "Z"
        let current = "A\nB\nC\n\(tail)"
        XCTAssertEqual(current.count, 139)

        let typed = "A\nB\nC\n\n\(tail)"
        let expected = "A\nB\nC\n \(tail)"
        XCTAssertEqual(expected.count, 140)
        XCTAssertEqual(edited(current, typed), expected)
    }

    func testNormalEditUnderLimitsIsKept() {
        XCTAssertEqual(edited("Miete", "Miete\nDezember"), "Miete\nDezember")
    }

    func testImportedOverLongValueCanBeShortenedProgressively() {
        let imported = String(repeating: "X", count: 142)
        let shortenedOnce = edited(imported, String(imported.dropLast()))
        XCTAssertEqual(shortenedOnce.count, 141)
        let shortenedTwice = edited(shortenedOnce, String(shortenedOnce.dropLast()))
        XCTAssertEqual(shortenedTwice, String(repeating: "X", count: 140))
    }

    func testImportedOverLongValueCannotGrowFurther() {
        let imported = String(repeating: "X", count: 142)
        XCTAssertEqual(edited(imported, imported + "Y"), imported)
    }

    func testOverflowLinesJoinWithSpacesIncludingEmptyLines() {
        let typed = "A\nB\nC\n\nD"
        XCTAssertEqual(LinesEditor.folded(typed, maxLines: 4), "A\nB\nC\n D")
        XCTAssertEqual(edited("", typed), "A\nB\nC\n D")
    }

    func testOneLineJoinsEveryLineBreakWithSpace() {
        XCTAssertEqual(LinesEditor.oneLine("A\r\nB\nC"), "A B C")
    }
}
