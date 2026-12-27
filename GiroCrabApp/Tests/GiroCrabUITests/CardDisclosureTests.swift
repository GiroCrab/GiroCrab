#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// Header of a collapsible card above the booking list: arrow, title and the empty space toggle, as in the sidebar.
@MainActor
final class CardDisclosureTests: XCTestCase {
    func testArrowTitleAndEmptySpaceToggleAndTheStateIsSaved() async throws {
        let store = InMemoryDefaults()
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 700, height: 400),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0 // nothing flashes up on the developer's screen
        window.contentView = NSHostingView(rootView: BudgetProgressCard()
            .frame(width: 700, height: 400, alignment: .top)
            .environment(model)
            .defaultAppStorage(store))
        window.orderFront(nil)
        defer { window.orderOut(nil); window.contentView = nil }

        var expected = true
        for (part, x) in [("arrow", 23.0), ("title", 70), ("empty space", 300)] {
            for _ in 0..<2 { // open, then closed again
                window.contentView?.layoutSubtreeIfNeeded()
                try click(window, x: x, fromTop: 15)
                expected.toggle()
                for _ in 0..<200 where store.object(forKey: ViewLayout.budgetsCollapsedKey) as? Bool != expected {
                    try await Task.sleep(for: .milliseconds(10))
                }
                XCTAssertEqual(store.object(forKey: ViewLayout.budgetsCollapsedKey) as? Bool, expected, part)
            }
        }
    }

    private func click(_ window: NSWindow, x: CGFloat, fromTop y: CGFloat) throws {
        let height = try XCTUnwrap(window.contentView).bounds.height
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            window.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(
                with: type, location: NSPoint(x: x, y: height - y), modifierFlags: [], timestamp: 0,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)))
        }
    }
}
#endif
