#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// The toolbar stays one line (#4159): switches become pop-up menus, then the buttons move into a menu.
@MainActor
final class ToolbarDensityTests: XCTestCase {
    func testSwitchesStaySegmentedWhereTheyFit() {
        let bar = toolbar(width: 1800)
        XCTAssertEqual(bar.segmented, 2)
    }

    func testSwitchesBecomePopUpMenusWhereTheLineIsNarrow() {
        let wide = toolbar(width: 1800)
        let narrow = toolbar(width: 1000)
        XCTAssertEqual(narrow.segmented, 0)
        // every button stays in the line (the search field is a button here)
        XCTAssertEqual(narrow.buttons, wide.buttons + 1)
        XCTAssertLessThanOrEqual(narrow.rightEdge, 1000)
    }

    func testButtonsMoveIntoAMenuWhereEvenThatIsTooWide() {
        let narrow = toolbar(width: 640)
        XCTAssertEqual(narrow.segmented, 0)
        XCTAssertEqual(narrow.buttons, 5) // sidebar, view switch, „Ansicht anpassen“, search, menu
        XCTAssertLessThanOrEqual(narrow.rightEdge, 640)
    }

    /// The menu entries are built like any view: they find the model.
    func testMenuListsTheButtons() {
        let items = ToolbarOverflowItems(items: [.navigation, .transfer, .sync, .palette, .settings])
        XCTAssertEqual(host(VStack { items }, size: NSSize(width: 300, height: 300)).buttons, 6)
    }

    /// Every density has a search field of its own: the focus and the cursor move along.
    func testSearchKeepsFocusWhenTheDensityChanges() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.sidebarSelection = .allAccounts
        model.searchText = "Miete"
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1800, height: 40), styleMask: [.titled],
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let bar = MacWindowToolbar(columns: .constant(.all), geometry: MacToolbarGeometry())
        let host = NSHostingView(rootView: bar.environment(model).defaultAppStorage(AppDefaults.store))
        host.sizingOptions = []
        window.contentView = host
        func settle() {
            host.layoutSubtreeIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.4))
        }
        func all(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(all) }
        func field() throws -> NSTextField {
            try XCTUnwrap(all(host).compactMap { $0 as? NSTextField }.first { $0.isEditable && !$0.isHiddenOrHasHiddenAncestor })
        }
        settle()
        let wide = try field()
        XCTAssertTrue(window.makeFirstResponder(wide))
        settle()

        window.setContentSize(NSSize(width: 1200, height: 40))
        settle()

        XCTAssertEqual(all(host).filter { $0 is NSSegmentedControl && !$0.isHiddenOrHasHiddenAncestor }.count, 0)
        let narrow = try field()
        let editor = try XCTUnwrap(narrow.currentEditor(), "the field of the new density has no focus")
        XCTAssertEqual(editor.selectedRange, NSRange(location: 5, length: 0), "typing must not replace the query")
    }

    private func toolbar(width: CGFloat) -> (segmented: Int, buttons: Int, rightEdge: CGFloat) {
        host(MacWindowToolbar(columns: .constant(.all), geometry: MacToolbarGeometry()), size: NSSize(width: width, height: 40))
    }

    /// Every button of the toolbar carries a `toolbarHelp` region, which shows up as a platform view.
    private func host(_ view: some View, size: NSSize) -> (segmented: Int, buttons: Int, rightEdge: CGFloat) {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.sidebarSelection = .allAccounts
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled],
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let host = NSHostingView(rootView: view.environment(model).defaultAppStorage(AppDefaults.store))
        host.sizingOptions = []
        host.frame = NSRect(origin: .zero, size: size)
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.4))

        func all(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(all) }
        let views = all(host).dropFirst()
        let help = views.filter { String(describing: type(of: $0)).contains("Adaptor<ToolbarHelpRegion>") }
        return (views.filter { $0 is NSSegmentedControl }.count, help.count,
                views.map { $0.convert($0.bounds, to: host).maxX }.max() ?? 0)
    }
}
#endif
