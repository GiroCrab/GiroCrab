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
        var holdsBackClicks = false
        override var isKeyWindow: Bool { true }
        override var isMainWindow: Bool { true }
        override var canBecomeKey: Bool { true }

        override func sendEvent(_ event: NSEvent) {
            if !holdsBackClicks || event.type != .leftMouseDown { super.sendEvent(event) }
        }
    }

    private var model: AppModel!
    private var window: KeyWindow!
    private var systemInterval: IMP?
    private var interval: TimeInterval = 0
    private var table: NSTableView!
    private var first: SidebarItem!, second: SidebarItem!, hidden: SidebarItem!
    private var both: SidebarItem!
    private var firstPoint = NSPoint.zero, secondPoint = NSPoint.zero

    /// Two accounts of one group and one of another group further down.
    override func setUp() async throws {
        setInterval(0.1) // no half second of waiting per click
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.collapsedUserGroups = []
        window = KeyWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 1100),
                           styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0 // nothing flashes up on the developer's screen
        window.contentView = NSHostingView(rootView: SidebarView().environment(model).defaultAppStorage(AppDefaults.store))
        window.makeKeyAndOrderFront(nil)
        wait("sidebar") { (self.window.contentView.flatMap(Self.table)?.numberOfRows ?? 0) > 5 }
        table = try XCTUnwrap(window.contentView.flatMap(Self.table))
        let groups = model.userGroups.filter { $0.accounts.count > 1 }
        first = .account(groups[0].accounts[0].id)
        second = .account(groups[0].accounts[1].id)
        hidden = .account(groups[1].accounts[0].id)
        both = .accounts([groups[0].accounts[0].id, groups[1].accounts[0].id].sorted())
        secondPoint = try point(selecting: second)
        firstPoint = try point(selecting: first)
    }

    override func tearDown() async throws {
        if let systemInterval { method_setImplementation(try Self.doubleClickInterval, systemInterval) }
        window.orderOut(nil)
        window.contentView = nil
        (window, table, model) = (nil, nil, nil)
    }

    private static var doubleClickInterval: Method {
        get throws { try XCTUnwrap(class_getClassMethod(NSEvent.self, #selector(getter: NSEvent.doubleClickInterval))) }
    }

    private static func table(in view: NSView) -> NSTableView? {
        (view as? NSTableView) ?? view.subviews.lazy.compactMap { table(in: $0) }.first
    }

    private func wait(_ what: String, line: UInt = #line, until condition: () -> Bool) {
        let end = Date(timeIntervalSinceNow: 5)
        while !condition() {
            guard Date() < end else { return XCTFail("timeout: \(what)", line: line) }
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
        }
    }

    /// Long enough for a click that counts to have counted.
    private func settle() { RunLoop.main.run(until: Date(timeIntervalSinceNow: interval + 0.2)) }

    private func setInterval(_ seconds: TimeInterval) {
        interval = seconds
        let block: @convention(block) (AnyObject) -> TimeInterval = { _ in seconds }
        guard let method = try? Self.doubleClickInterval else { return XCTFail("no double-click interval") }
        let old = method_setImplementation(method, imp_implementationWithBlock(block))
        systemInterval = systemInterval ?? old
    }

    /// A click on the first account that still waits for a second one, long enough for a busy CI Mac.
    private func startWaitingClick() throws {
        setInterval(1)
        try send([(.leftMouseDown, firstPoint), (.leftMouseUp, firstPoint)])
        XCTAssertEqual(model.sidebarSelection, both, "precondition: the click is still waiting")
    }

    /// The accounts the table itself shows as selected.
    private var selectedRows: [SidebarItem] {
        table.selectedRowIndexes.compactMap {
            table.rowView(atRow: $0, makeIfNecessary: false).flatMap(SidebarHighlightOverride.item)
        }
    }

    private func point(selecting item: SidebarItem) throws -> NSPoint {
        model.selectFromSidebar(item)
        wait("selected row") { self.selectedRows == [item] }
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
    }

    private func click(_ point: NSPoint, modifiers: NSEvent.ModifierFlags = []) throws {
        try send([(.leftMouseDown, point), (.leftMouseUp, point)], modifiers: modifiers)
        settle()
    }

    private func selectBothAndFoldSecondGroup() {
        model.selectFromSidebar(both)
        wait("two rows") { self.selectedRows.count == 2 }
        model.toggleCollapsed(model.userGroups.filter { $0.accounts.count > 1 }[1])
        wait("folded group") { self.selectedRows == [self.first] }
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
        wait("two rows") { self.selectedRows.count == 2 }
        guard case .account(let id) = first else { return XCTFail() }
        let rows = table.numberOfRows
        model.sidebarAccountSearch = try XCTUnwrap(model.allAccounts.first { $0.id == id }).name
        wait("search result") { self.selectedRows == [self.first] && self.table.numberOfRows < rows }
        XCTAssertEqual(model.sidebarSelection, both)
        let rect = table.rect(ofRow: table.selectedRow)
        try click(table.convert(NSPoint(x: rect.midX, y: rect.midY), to: nil))
        XCTAssertEqual(model.sidebarSelection, first)
    }

    func test_click_drops_archived_account() throws {
        model.showArchivedAccounts = false
        model.selectFromSidebar(both)
        wait("two rows") { self.selectedRows.count == 2 }
        guard case .account(let id) = hidden else { return XCTFail() }
        model.setAccountArchived(try XCTUnwrap(model.allAccounts.first { $0.id == id }), true)
        wait("archived account gone") { self.selectedRows == [self.first] }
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
        wait("AppKit's own wait for a second click") { self.model.sidebarSelection == self.first }
    }

    /// Like the click that only activates the app: the event monitor sees it, the table does not track it.
    func test_click_the_table_does_not_take_changes_nothing() throws {
        selectBothAndFoldSecondGroup()
        window.holdsBackClicks = true
        try click(firstPoint)
        XCTAssertEqual(model.sidebarSelection, both)
        window.holdsBackClicks = false
        try click(firstPoint)
        XCTAssertEqual(model.sidebarSelection, first)
    }

    /// A quick click on something else, whose mouse up the monitor sees, does not take the first one back.
    func test_quick_click_elsewhere_keeps_the_first_click() throws {
        selectBothAndFoldSecondGroup()
        try startWaitingClick()
        window.holdsBackClicks = true
        try click(NSPoint(x: 160, y: 1))
        XCTAssertEqual(model.sidebarSelection, first)
    }

    func test_quick_double_click_elsewhere_keeps_the_first_click() throws {
        selectBothAndFoldSecondGroup()
        try startWaitingClick()
        window.holdsBackClicks = true
        let elsewhere = NSPoint(x: 160, y: 1)
        try send([(.leftMouseDown, elsewhere), (.leftMouseUp, elsewhere),
                  (.leftMouseDown, elsewhere), (.leftMouseUp, elsewhere)], double: true)
        settle()
        XCTAssertEqual(model.sidebarSelection, first)
    }

    /// The model outlives a closed window; a click that still waited there no longer counts.
    func test_waiting_click_ends_with_its_window() throws {
        selectBothAndFoldSecondGroup()
        try startWaitingClick()
        window.holdsBackClicks = true
        try send([(.leftMouseDown, NSPoint(x: 160, y: 1)), (.leftMouseUp, NSPoint(x: 160, y: 1))])
        window.close()
        XCTAssertEqual(model.sidebarSelection, both, "precondition: closed in time")
        settle()
        XCTAssertEqual(model.sidebarSelection, both)
    }

    func test_other_selection_within_double_click_interval_wins() throws {
        selectBothAndFoldSecondGroup()
        try startWaitingClick()
        model.selectFromSidebar(second)
        settle()
        XCTAssertEqual(model.sidebarSelection, second)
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
        settle()
        XCTAssertEqual(model.sidebarSelection, both)
    }

    func test_drag_keeps_selection() throws {
        selectBothAndFoldSecondGroup()
        let drags = NSPasteboard(name: .drag).changeCount
        let path = (0...10).map { NSPoint(x: firstPoint.x, y: firstPoint.y - CGFloat($0) * 3) }
        try send([(.leftMouseDown, firstPoint)] + path.map { (.leftMouseDragged, $0) } + [(.leftMouseUp, firstPoint)])
        settle()
        XCTAssertGreaterThan(NSPasteboard(name: .drag).changeCount, drags, "precondition: a drag began")
        XCTAssertEqual(model.sidebarSelection, both)
    }
}
#endif
