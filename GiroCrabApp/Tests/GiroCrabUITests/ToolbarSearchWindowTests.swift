#if os(macOS)
import AppKit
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
}
#endif
