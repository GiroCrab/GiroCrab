#if os(macOS)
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
}
#endif
