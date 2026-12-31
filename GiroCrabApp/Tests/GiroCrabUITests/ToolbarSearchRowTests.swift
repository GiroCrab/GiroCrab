#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

@MainActor
final class ToolbarSearchRowTests: XCTestCase {
    func testSearchRowMovesTheContentDownInsteadOfCoveringIt() throws {
        let hidden = try contentTop(shown: false)
        let shown = try contentTop(shown: true)

        // 30 pt bar plus 8 pt padding above and below
        XCTAssertEqual(shown - hidden, 46, accuracy: 0.5)
    }

    private func contentTop(shown: Bool) throws -> CGFloat {
        var top: CGFloat?
        let view = Color.clear
            .background(GeometryReader { proxy in
                Color.clear.onAppear { top = proxy.frame(in: .named("host")).minY }
            })
            .modifier(ToolbarSearchRow(shown: shown) { Color.clear.frame(height: 30) })
            .coordinateSpace(name: "host")
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: view)
        defer { window.close() }
        window.contentView?.layoutSubtreeIfNeeded()
        let deadline = Date().addingTimeInterval(2)
        while top == nil, Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        }
        return try XCTUnwrap(top)
    }
}
#endif
