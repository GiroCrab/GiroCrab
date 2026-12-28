// test: serial-defaults (timing: the drag pasteboard and the mouse belong to the whole Mac, a drag next to a click would disturb it)
#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// A click on the only visible one of several selected accounts: the table's selection does not change,
/// so AppKit reports nothing. The clicks run through AppKit's own mouse tracking.
@MainActor
final class SidebarHiddenSelectionTests: XCTestCase {
    /// As in use; a test process does not get the key window reliably.
    private final class KeyWindow: NSWindow {
        override var isKeyWindow: Bool { true }
        override var isMainWindow: Bool { true }
        override var canBecomeKey: Bool { true }
    }

    private var model: AppModel!
    private var window: NSWindow!
    private var table: NSTableView!
    private var first: SidebarItem!, second: SidebarItem!, hidden: SidebarItem!
    private var both: SidebarItem!
    private var firstPoint = NSPoint.zero, secondPoint = NSPoint.zero

    /// Two accounts of one group and one of another group further down.
    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.collapsedUserGroups = []
        window = KeyWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 1100),
                           styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0 // nothing flashes up on the developer's screen
        window.contentView = NSHostingView(rootView: SidebarView().environment(model))
        window.makeKeyAndOrderFront(nil)
        settle()
        table = try XCTUnwrap(Self.table(in: try XCTUnwrap(window.contentView)))
        let groups = model.userGroups.filter { $0.accounts.count > 1 }
        first = .account(groups[0].accounts[0].id)
        second = .account(groups[0].accounts[1].id)
        hidden = .account(groups[1].accounts[0].id)
        both = .accounts([groups[0].accounts[0].id, groups[1].accounts[0].id].sorted())
        secondPoint = try point(selecting: second)
        firstPoint = try point(selecting: first)
    }

    override func tearDown() async throws {
        window.orderOut(nil)
        window.contentView = nil
        (window, table, model) = (nil, nil, nil)
    }

    private static func table(in view: NSView) -> NSTableView? {
        (view as? NSTableView) ?? view.subviews.lazy.compactMap { table(in: $0) }.first
    }

    private func settle(_ seconds: TimeInterval = 0.4) {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds))
    }

    private func point(selecting item: SidebarItem) throws -> NSPoint {
        model.selectFromSidebar(item)
        settle()
        XCTAssertEqual(table.numberOfSelectedRows, 1)
        let rect = table.rect(ofRow: table.selectedRow)
        return table.convert(NSPoint(x: rect.midX, y: rect.midY), to: nil)
    }

    private func send(_ types: [(NSEvent.EventType, NSPoint)], modifiers: NSEvent.ModifierFlags = [],
                      double: Bool = false) throws {
        let events = try types.enumerated().map { index, event in
            try XCTUnwrap(NSEvent.mouseEvent(with: event.0, location: event.1, modifierFlags: modifiers,
                                             timestamp: ProcessInfo.processInfo.systemUptime + Double(index) / 20,
                                             windowNumber: window.windowNumber, context: nil, eventNumber: index,
                                             clickCount: double && index > 1 ? 2 : 1, pressure: event.0 == .leftMouseUp ? 0 : 1))
        }
        // through the queue: ⌘ is read from the current event, and the table takes the rest while it tracks the mouse
        for event in events { NSApp.postEvent(event, atStart: false) }
        while let event = NSApp.nextEvent(matching: [.leftMouseDown, .leftMouseDragged, .leftMouseUp], until: nil,
                                          inMode: .default, dequeue: true) {
            NSApp.sendEvent(event)
        }
        // a click on a selected row counts when no second one follows (AppKit's rule for several rows)
        settle(NSEvent.doubleClickInterval + 0.4)
    }

    private func click(_ point: NSPoint, modifiers: NSEvent.ModifierFlags = []) throws {
        try send([(.leftMouseDown, point), (.leftMouseUp, point)], modifiers: modifiers)
    }

    private func selectBothAndFoldSecondGroup() {
        model.selectFromSidebar(both)
        settle()
        XCTAssertEqual(table.numberOfSelectedRows, 2)
        model.toggleCollapsed(model.userGroups.filter { $0.accounts.count > 1 }[1])
        settle()
        XCTAssertEqual(table.numberOfSelectedRows, 1)
        XCTAssertEqual(model.sidebarSelection, both, "precondition: folding keeps the selection")
    }

    func test_click_drops_account_in_folded_group() throws {
        selectBothAndFoldSecondGroup()
        try click(firstPoint)
        XCTAssertEqual(model.sidebarSelection, first)
        XCTAssertEqual(table.numberOfSelectedRows, 1)
    }

    func test_click_drops_account_hidden_by_search() throws {
        model.selectFromSidebar(both)
        guard case .account(let id) = first else { return XCTFail() }
        model.sidebarAccountSearch = try XCTUnwrap(model.allAccounts.first { $0.id == id }).name
        settle()
        XCTAssertEqual(table.numberOfSelectedRows, 1)
        XCTAssertEqual(model.sidebarSelection, both)
        let rect = table.rect(ofRow: table.selectedRow)
        try click(table.convert(NSPoint(x: rect.midX, y: rect.midY), to: nil))
        XCTAssertEqual(model.sidebarSelection, first)
    }

    func test_click_drops_archived_account() throws {
        model.showArchivedAccounts = false
        model.selectFromSidebar(both)
        guard case .account(let id) = hidden else { return XCTFail() }
        model.setAccountArchived(try XCTUnwrap(model.allAccounts.first { $0.id == id }), true)
        settle()
        XCTAssertEqual(table.numberOfSelectedRows, 1)
        XCTAssertEqual(model.sidebarSelection, both)
        try click(firstPoint)
        XCTAssertEqual(model.sidebarSelection, first)
    }

    func test_command_click_and_other_row_stay_as_they_are() throws {
        selectBothAndFoldSecondGroup()
        try click(secondPoint, modifiers: .command)
        XCTAssertEqual(model.sidebarSelection?.rows.count, 3)
        try click(secondPoint, modifiers: .command)
        XCTAssertEqual(model.sidebarSelection?.rows.count, 2)
        try click(secondPoint)
        XCTAssertEqual(model.sidebarSelection, second)
    }

    func test_modified_click_on_only_visible_account_is_no_plain_click() throws {
        selectBothAndFoldSecondGroup()
        try click(firstPoint, modifiers: .shift)
        XCTAssertEqual(model.sidebarSelection, both)
    }

    func test_click_on_one_of_two_visible_accounts() throws {
        try click(secondPoint, modifiers: .command)
        XCTAssertEqual(table.numberOfSelectedRows, 2)
        try click(firstPoint)
        XCTAssertEqual(model.sidebarSelection, first)
    }

    func test_chevron_folds_and_keeps_selection() throws {
        selectBothAndFoldSecondGroup()
        let group = model.userGroups.filter { $0.accounts.count > 1 }[0]
        let header = table.frameOfCell(atColumn: 0, row: table.selectedRow - 1)
        let x = header.minX + SidebarView.captionInsets.leading + DisclosureChevron.width / 2
        try click(table.convert(NSPoint(x: x, y: header.midY), to: nil))
        XCTAssertTrue(model.collapsedUserGroups.contains(group.uuid))
        XCTAssertEqual(model.sidebarSelection, both)
    }

    func test_double_click_keeps_selection() throws {
        selectBothAndFoldSecondGroup()
        try send([(.leftMouseDown, firstPoint), (.leftMouseUp, firstPoint),
                  (.leftMouseDown, firstPoint), (.leftMouseUp, firstPoint)], double: true)
        XCTAssertEqual(model.sidebarSelection, both)
    }

    func test_drag_keeps_selection() throws {
        selectBothAndFoldSecondGroup()
        let drags = NSPasteboard(name: .drag).changeCount
        let path = (0...10).map { NSPoint(x: firstPoint.x, y: firstPoint.y - CGFloat($0) * 3) }
        try send([(.leftMouseDown, firstPoint)] + path.map { (.leftMouseDragged, $0) } + [(.leftMouseUp, firstPoint)])
        XCTAssertGreaterThan(NSPasteboard(name: .drag).changeCount, drags, "precondition: a drag began")
        XCTAssertEqual(model.sidebarSelection, both)
    }
}
#endif
