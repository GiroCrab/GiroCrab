import SwiftUI
import XCTest
@testable import GiroCrabUI

/// #993: selecting a booking in the compact list must not jump it to the top.
final class SelectionScrollAnchorTests: XCTestCase {
    func testClickInCompactListDoesNotPinRowToTop() {
        XCTAssertNil(SelectionScrollAnchor.anchor(density: .compact, byKeyboard: false))
    }

    func testKeyboardInCompactListKeepsExpandedTitleVisible() {
        #if os(macOS)
        XCTAssertNil(SelectionScrollAnchor.anchor(density: .compact, byKeyboard: true))
        XCTAssertEqual(SelectionScrollAnchor.anchor(density: .compact, byKeyboard: true, exceedsViewport: true), .top)
        XCTAssertNil(SelectionScrollAnchor.anchor(density: .compact, byKeyboard: false, exceedsViewport: true))
        #else
        XCTAssertEqual(SelectionScrollAnchor.anchor(density: .compact, byKeyboard: true), .top)
        #endif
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
