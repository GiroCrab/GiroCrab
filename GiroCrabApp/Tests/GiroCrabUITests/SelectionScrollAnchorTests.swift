import SwiftUI
import XCTest
@testable import GiroCrabUI

/// #993: selecting a booking in the compact list must not jump it to the top.
final class SelectionScrollAnchorTests: XCTestCase {
    func testClickInCompactListDoesNotPinRowToTop() {
        XCTAssertNil(SelectionScrollAnchor.anchor(density: .compact, byKeyboard: false))
    }

    func testKeyboardInCompactListKeepsExpandedTitleVisible() {
        XCTAssertEqual(SelectionScrollAnchor.anchor(density: .compact, byKeyboard: true), .top)
    }

    #if os(macOS)
    func testSpaciousSelectionOnlyRevealsClippedEdges() {
        XCTAssertNil(SelectionScrollAnchor.anchor(density: .spacious, byKeyboard: true))
        XCTAssertNil(SelectionScrollAnchor.anchor(density: .spacious, byKeyboard: false))
    }
    #endif

    func testStandardListScrollsMinimally() {
        XCTAssertNil(SelectionScrollAnchor.anchor(density: .standard, byKeyboard: false))
        XCTAssertNil(SelectionScrollAnchor.anchor(density: .standard, byKeyboard: true))
    }
}
