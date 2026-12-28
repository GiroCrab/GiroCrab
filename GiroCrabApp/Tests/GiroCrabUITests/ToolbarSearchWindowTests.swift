#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// ⌘F opens the search overlay only in the window it was pressed in (#3225).
@MainActor
final class ToolbarSearchWindowTests: XCTestCase {
    func testFallbackRequestCarriesTheRequestingWindow() {
        let center = NotificationCenter()
        let window = NSWindow()
        let request = XCTNSNotificationExpectation(
            name: ToolbarSearch.fallbackRequest, object: window, notificationCenter: center)

        ToolbarSearch.requestFocus(center: center, window: window)

        wait(for: [request], timeout: 1)
    }

    func testOnlyTheRequestingWindowAnswers() {
        let list = NSWindow()
        let help = NSWindow()
        let fromList = Notification(name: ToolbarSearch.fallbackRequest, object: list)
        let fromHelp = Notification(name: ToolbarSearch.fallbackRequest, object: help)

        XCTAssertTrue(ToolbarSearch.isRequest(fromList, from: list))
        XCTAssertFalse(ToolbarSearch.isRequest(fromHelp, from: list))
    }

    func testRequestWithoutWindowIsIgnored() {
        let withoutWindow = Notification(name: ToolbarSearch.fallbackRequest)

        XCTAssertFalse(ToolbarSearch.isRequest(withoutWindow, from: NSWindow()))
        XCTAssertFalse(ToolbarSearch.isRequest(withoutWindow, from: nil))
    }

    /// The title bar zooms the window on a double-click that reaches it.
    func testTitleBarGetsNoDoubleClickFromTheSearchField() throws {
        let controller = ToolbarAccessoryController()
        let field = ToolbarSearchField(text: .constant("Stadtwerke"), showsLiteralSearch: false, searchLiterally: {})
        let host = NSHostingView(rootView: field.frame(width: 600, height: 38, alignment: .leading))
        host.frame = NSRect(x: 0, y: 0, width: 600, height: 38)
        controller.view = host
        let window = NSWindow(contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView?.addSubview(host)
        host.layoutSubtreeIfNeeded()
        let titleBar = ClickCounter()
        controller.nextResponder = titleBar

        controller.mouseUp(with: try doubleClick(x: 400, in: window))
        XCTAssertEqual(titleBar.clicks, 1, "empty part of the toolbar")

        for x in [12, 60, 190] as [CGFloat] { // magnifier, text, clear button
            controller.mouseUp(with: try doubleClick(x: x, in: window))
        }
        XCTAssertEqual(titleBar.clicks, 1, "search field")
    }

    private func doubleClick(x: CGFloat, in window: NSWindow) throws -> NSEvent {
        try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseUp, location: NSPoint(x: x, y: 19), modifierFlags: [], timestamp: 0,
                                         windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 2,
                                         pressure: 0))
    }
}

private final class ClickCounter: NSResponder {
    var clicks = 0
    override func mouseUp(with event: NSEvent) { clicks += 1 }
}
#endif
