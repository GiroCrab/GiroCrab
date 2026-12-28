#if os(macOS)
import SwiftUI
import XCTest
@testable import GiroCrabUI

private final class Counter: @unchecked Sendable {
    var value = 0
}

@MainActor
final class ToolbarSearchTests: XCTestCase {
    /// ⌘F while no search field is rendered (toolbar overflow, #3225) must open the fallback.
    func testNoRenderedFieldRequestsFallback() {
        let center = NotificationCenter()
        let fallback = Counter()
        let token = center.addObserver(forName: ToolbarSearch.fallbackRequest, object: nil, queue: nil) { _ in
            fallback.value += 1
        }
        defer { center.removeObserver(token) }

        ToolbarSearch.requestFocus(center: center)

        XCTAssertEqual(fallback.value, 1)
    }

    /// A rendered field takes the request itself: no second search field pops up.
    func testRenderedFieldSuppressesFallback() {
        let center = NotificationCenter()
        let fallback = Counter()
        let fieldToken = center.addObserver(forName: ToolbarSearch.focusRequest, object: nil, queue: nil) { _ in
            MainActor.assumeIsolated { ToolbarSearch.fieldHandled = true }
        }
        let fallbackToken = center.addObserver(forName: ToolbarSearch.fallbackRequest, object: nil, queue: nil) { _ in
            fallback.value += 1
        }
        defer {
            center.removeObserver(fieldToken)
            center.removeObserver(fallbackToken)
        }

        ToolbarSearch.requestFocus(center: center)

        XCTAssertEqual(fallback.value, 0)
    }

    /// The toolbar offers the field through `ViewThatFits`: where only the button fits, the field it
    /// keeps alive must not claim ⌘F.
    func testFieldThatDoesNotFitLeavesTheRequestToTheFallback() {
        XCTAssertFalse(fieldTakesRequest(width: 40))
        XCTAssertTrue(fieldTakesRequest(width: 400))
    }

    private func fieldTakesRequest(width: CGFloat) -> Bool {
        let view = ViewThatFits(in: .horizontal) {
            ToolbarSearchField(text: .constant(""), showsLiteralSearch: false, searchLiterally: {})
            Image(systemName: "magnifyingglass")
        }
        .frame(width: width)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: 60),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: view)
        window.orderBack(nil)
        defer { window.close() }
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        ToolbarSearch.requestFocus()
        return ToolbarSearch.fieldHandled
    }
}
#endif
