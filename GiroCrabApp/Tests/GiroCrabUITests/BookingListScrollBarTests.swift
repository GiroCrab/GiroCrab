#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// Scroll bars that take up width, whatever the system setting; the result puts the setting back.
@MainActor
func alwaysShowScrollBars() throws -> () -> Void { try useScrollBars(.legacy) }

/// AppKit reads the setting once per process, so this answers in its place.
@MainActor
private func useScrollBars(_ wanted: NSScroller.Style) throws -> () -> Void {
    let style = try XCTUnwrap(class_getClassMethod(NSScroller.self, #selector(getter: NSScroller.preferredScrollerStyle)))
    let always: @convention(block) (AnyObject) -> Int = { _ in wanted.rawValue }
    let system = method_setImplementation(style, imp_implementationWithBlock(always))
    return { method_setImplementation(style, system) }
}

/// The booking list under scroll bars that are always visible and take up width.
@MainActor
final class BookingListScrollBarTests: XCTestCase {
    /// If a short list is wider than a long one, the window can lay itself out forever (#4517). The test compares the
    /// widths in a window high enough for the short list, because the loop itself would hang the run.
    func testRowsKeepTheirWidthWhetherOrNotTheListNeedsAScrollBar() throws {
        let restoreStyle = try alwaysShowScrollBars()
        defer { restoreStyle() }
        XCTAssertEqual(NSScroller.preferredScrollerStyle, .legacy, "control: scroll bars take up width")

        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = .all
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1000, height: 1100), styleMask: [.titled],
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: BookingStreamView().environment(model))
        defer { window.close() }

        func rows() throws -> (width: CGFloat, needScrolling: Bool) {
            RunLoop.main.run(until: Date().addingTimeInterval(0.8))
            func lists(_ view: NSView) -> [NSScrollView] {
                (view as? NSScrollView).map { [$0] } ?? view.subviews.flatMap(lists)
            }
            func marker(_ view: NSView) -> NSView? {
                view is BookingScrollerInsets.Probe ? view : view.subviews.lazy.compactMap(marker).first
            }
            let list = try XCTUnwrap(lists(XCTUnwrap(window.contentView)).max { $0.frame.height < $1.frame.height })
            let content = try XCTUnwrap(list.documentView)
            return (try XCTUnwrap(marker(content)).frame.width, content.frame.height > list.contentView.bounds.height)
        }
        /// The search takes longer on a busy Mac: the list is measured once it has the expected length, at the latest after 15 s.
        func rows(needScrolling: Bool) throws -> (width: CGFloat, needScrolling: Bool) {
            let deadline = Date().addingTimeInterval(15)
            var measured = try rows()
            while measured.needScrolling != needScrolling, Date() < deadline { measured = try rows() }
            return measured
        }
        let long = try rows(needScrolling: true)
        XCTAssertTrue(long.needScrolling, "control: a long list")
        model.searchText = "Netflix"
        let short = try rows(needScrolling: false)
        XCTAssertFalse(short.needScrolling, "control: a list that fits")
        XCTAssertEqual(short.width, long.width)
        XCTAssertLessThan(long.width, 1000, "room for the scroll bar")
    }

    /// The list is as wide as its column in the main window: at launch, and when the window gets wider or narrower.
    /// Scroll bars that take up width once held it open, and its right end lay under the inspector.
    func testListFollowsTheWindowWithBothKindsOfScrollBars() throws {
        func widths(_ style: NSScroller.Style) throws -> [(list: CGFloat, rows: CGFloat)] {
            let restoreStyle = try useScrollBars(style)
            defer { restoreStyle() }
            let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed", "--select", "girokonto"], environment: [:]))
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1150, height: 800), styleMask: [.titled, .resizable],
                                  backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = NSHostingView(rootView: MainSplitView().environment(model))
            defer { window.contentView = nil; window.close() }
            return try [1150, 1440, 1300, 1200, 1100, 1440].map { width in
                window.setContentSize(NSSize(width: width, height: 800))
                RunLoop.main.run(until: Date().addingTimeInterval(0.8))
                func marker(_ view: NSView) -> NSView? {
                    view is BookingScrollerInsets.Probe ? view : view.subviews.lazy.compactMap(marker).first
                }
                let rows = try XCTUnwrap(marker(XCTUnwrap(window.contentView)))
                return (try XCTUnwrap(rows.enclosingScrollView).frame.width, rows.frame.width)
            }
        }
        let overlay = try widths(.overlay), legacy = try widths(.legacy)
        XCTAssertGreaterThan(overlay[1].list, overlay[4].list + 200, "control: the column follows the window")
        XCTAssertEqual(legacy.map(\.list), overlay.map(\.list))
        // The same difference at every width: the scroll bar, or nothing on a Mac whose own scroll bars take up width under
        // `overlay` too. That the rows leave room at all is tested above.
        XCTAssertEqual(Set(zip(overlay, legacy).map { $0.rows - $1.rows }).count, 1, "\(overlay) \(legacy)")
    }
}
#endif
