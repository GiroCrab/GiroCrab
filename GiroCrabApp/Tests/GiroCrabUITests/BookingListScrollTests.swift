// test: serial-defaults
// (the main window's `@AppStorage` values; and the timing needs a machine that is not busy)
#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// ↑/↓ in the booking list scroll the selected booking into view, in a real window.
@MainActor
final class BookingListScrollTests: XCTestCase {
    private var model: AppModel!
    private var window: NSWindow!

    override func setUp() async throws {
        // The CI screen is 1024×768: the window shrinks to 622 pt of content, and the full header
        // (chart, KPI tiles) leaves the list about 30 pt, less than a row (#2269). The minimised
        // header gives it room; scrolling does not depend on the header.
        UserDefaults.standard.set(true, forKey: ViewLayout.compactHeaderKey)
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1400, height: 800),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0 // nothing flashes up on the developer's screen
        window.contentView = NSHostingView(rootView: MainSplitView().environment(model).environment(\.bookingDensity, .spacious)) // rows keep their height when selected (#1748)
        window.orderFront(nil)
        try await wait(for: "list") { (try? self.list()) != nil }
    }

    override func tearDown() async throws {
        window.orderOut(nil)
        window.contentView = nil
        window = nil
        model = nil
        UserDefaults.standard.removeObject(forKey: ViewLayout.compactHeaderKey)
    }

    private func wait(for what: String, file: StaticString = #filePath, line: UInt = #line,
                      until condition: () -> Bool) async throws {
        for _ in 0..<1000 {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("timeout: \(what)", file: file, line: line)
    }

    /// The selection's data is in and its list taller than the window.
    private func show(_ item: SidebarItem, file: StaticString = #filePath, line: UInt = #line) async throws {
        model.sidebarSelection = item
        try await wait(for: "list of \(item)", file: file, line: line) {
            guard self.model.selectionSettled, let list = try? self.list(), let document = list.documentView else { return false }
            return self.model.shownSelection == item && document.frame.height > list.contentView.bounds.height
        }
        try await scrollSettles()
    }

    /// Waits until the list has stood still for 300 ms.
    private func scrollSettles(file: StaticString = #filePath, line: UInt = #line) async throws {
        var last = try offset(), unchanged = 0
        for _ in 0..<500 where unchanged < 30 {
            try await Task.sleep(for: .milliseconds(10))
            let now = try offset()
            unchanged = now == last ? unchanged + 1 : 0
            last = now
        }
        XCTAssertEqual(unchanged, 30, "the list does not stand still", file: file, line: line)
    }

    /// The main column's list is the leftmost one that scrolls vertically, whatever the window and
    /// text size: the inspector is to its right, and the filter row of the header only scrolls
    /// sideways. Not a minimum height: a tall header once left the list below it (#2269).
    private func list() throws -> NSScrollView {
        func scrollViews(_ view: NSView) -> [NSScrollView] {
            (view as? NSScrollView).map { [$0] } ?? view.subviews.flatMap(scrollViews)
        }
        func left(_ view: NSView) -> CGFloat { view.convert(view.bounds, to: nil).minX }
        let candidates = scrollViews(try XCTUnwrap(window.contentView))
            .filter { view in
                guard let document = view.documentView, !(document is NSTableView) else { return false }
                return document.frame.height > view.contentView.bounds.height
            }
        return try XCTUnwrap(candidates.min { left($0) < left($1) })
    }

    private func offset() throws -> CGFloat { try list().contentView.bounds.minY }

    /// What the list shows, as pixels.
    private func picture() throws -> Data {
        let view = try list()
        let rep = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: rep)
        return try XCTUnwrap(rep.tiffRepresentation)
    }

    /// Whether the selected row is in the viewport: without the selection the list then looks different.
    private func selectedRowIsVisible() async throws -> Bool {
        let id = try XCTUnwrap(model.selectedBookingID)
        let position = try offset(), selected = try picture()
        model.selectedBookingID = nil
        try await scrollSettles()
        XCTAssertEqual(try offset(), position)
        let unselected = try picture()
        model.jumpSelectedBookingID = id // selects again without scrolling
        model.selectedBookingID = id
        try await scrollSettles()
        XCTAssertEqual(try offset(), position)
        XCTAssertEqual(try picture(), selected) // only the selection makes the difference
        if selected == unselected { try dumpGeometry() } // DIAG (#2402/#2403), remove before merge
        return selected != unselected
    }

    /// DIAG (#2402/#2403): where the list sits in the window when the selection is not in its picture.
    private func dumpGeometry() throws {
        let view = try list()
        let content = try XCTUnwrap(window.contentView)
        func r(_ v: NSView) -> String { "\(v.convert(v.bounds, to: nil))" }
        print("DIAG window.frame=\(window.frame) screen=\(String(describing: window.screen?.visibleFrame))")
        print("DIAG content=\(r(content)) fitting=\(content.fittingSize)")
        print("DIAG list=\(r(view)) clip=\(view.contentView.bounds) doc=\(String(describing: view.documentView?.frame))")
        func scrollViews(_ v: NSView) -> [NSScrollView] { (v as? NSScrollView).map { [$0] } ?? v.subviews.flatMap(scrollViews) }
        for sv in scrollViews(content) {
            print("DIAG scroll \(type(of: sv.documentView as Any)) at \(r(sv)) clip=\(sv.contentView.bounds) doc=\(String(describing: sv.documentView?.frame.size))")
        }
        if let id = model.selectedBookingID { print("DIAG rowFrame(\\(id))=\\(String(describing: ScrollDiag.frames[id])) lastFrame=\\(String(describing: model.visibleBookings.last.flatMap { ScrollDiag.frames[$0.id] })) all=\\(model.visibleBookings.map { "\\($0.id):\\(ScrollDiag.frames[$0.id].map { Int($0.minY) } ?? -1)" })") }
        print("DIAG selected=\(String(describing: model.selectedBookingID)) last=\(String(describing: model.visibleBookings.last?.id)) count=\(model.visibleBookings.count)")
    }

    func test_new_bookings_scroll_with_selection() async throws {
        try await show(.newBookings)
        XCTAssertGreaterThan(model.visibleBookings.count, 10)
        XCTAssertEqual(try offset(), 0)
        model.moveSelection(.max)
        try await scrollSettles()
        XCTAssertGreaterThan(try offset(), 0)
        var visible = try await selectedRowIsVisible()
        XCTAssertTrue(visible, "last booking")

        // selected without scrolling: off-screen, and the check says so
        let first = try XCTUnwrap(model.visibleBookings.first).id
        model.jumpSelectedBookingID = first
        model.selectedBookingID = first
        try await scrollSettles()
        visible = try await selectedRowIsVisible()
        XCTAssertFalse(visible, "first booking before scrolling")

        model.moveSelection(-.max)
        try await scrollSettles()
        visible = try await selectedRowIsVisible()
        XCTAssertTrue(visible, "first booking")
    }

    /// Key repeat: the list is where the selection is, not only once the key is released.
    func test_list_keeps_up_with_held_arrow_key() async throws {
        try await show(.allAccounts)
        for _ in 0..<25 {
            model.moveSelection(1)
            try await Task.sleep(for: .milliseconds(35))
        }
        let held = try offset()
        try await scrollSettles()
        XCTAssertGreaterThan(try offset(), 0)
        XCTAssertEqual(held, try offset(), accuracy: 120) // about two rows
    }
}
#endif
