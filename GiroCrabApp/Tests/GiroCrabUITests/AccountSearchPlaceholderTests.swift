#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// The sidebar field says that it searches accounts, unlike the booking search next to it (#4160).
@MainActor
final class AccountSearchPlaceholderTests: XCTestCase {
    func testSidebarSearchFieldNamesAccounts() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        // typed text keeps the field shown, whatever the stored sidebar settings are
        model.sidebarAccountSearch = "a"
        let size = NSSize(width: 300, height: 120)
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled],
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let header = AccountsSectionHeader(open: true, toggle: {}).environment(model)
        window.contentView = NSHostingView(rootView: header.defaultAppStorage(AppDefaults.store))
        window.contentView?.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.4))

        func all(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(all) }
        let fields = all(try XCTUnwrap(window.contentView)).compactMap { $0 as? NSTextField }.filter(\.isEditable)
        XCTAssertEqual(fields.map { $0.placeholderAttributedString?.string ?? $0.placeholderString }, ["Konten suchen"])
    }
}
#endif
