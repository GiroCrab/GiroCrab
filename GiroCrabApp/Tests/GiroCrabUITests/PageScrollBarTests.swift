#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// Depot and Vermögen pages under scroll bars that are always visible and take up width.
@MainActor
final class PageScrollBarTests: XCTestCase {
    /// Each page right where its scroll bar makes it too narrow for the wide layout. If the page got lower by that, it
    /// would fit again without the bar, get wide and high again, and the window would lay itself out forever.
    func testAPageNeverGetsLowerBecauseOfItsScrollBar() throws {
        let restoreStyle = try alwaysShowScrollBars()
        defer { restoreStyle() }
        var hungHeights: [(window: NSWindow, height: CGFloat)] = []
        defer { for (window, _) in hungHeights { window.contentView = nil; window.close() } }
        for (name, page, width) in try pages() {
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: 4000), styleMask: [.titled],
                                  backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = NSHostingView(rootView: page)

            let withoutBar = try settled(window)
            XCTAssertEqual(withoutBar.width, width, "control, \(name): no bar where the page fits")
            window.setContentSize(NSSize(width: width, height: withoutBar.height - 250))
            let withBar = try settled(window)
            XCTAssertLessThan(withBar.width, width, "control, \(name): the bar takes up width")
            XCTAssertGreaterThanOrEqual(withBar.height, withoutBar.height, "\(name) at \(width)")
            hungHeights.append((window, withBar.height + 8))
        }
        // just high enough for the page with its bar, where the window hung; not tried after a failure, because the hang
        // ends the whole test run (by the limit, so that it does not block)
        guard testRun?.totalFailureCount == 0 else { return }
        for (window, height) in hungHeights {
            alarm(20)
            defer { alarm(0) }
            window.setContentSize(NSSize(width: window.frame.width, height: height))
            _ = try settled(window)
        }
    }

    private func pages() throws -> [(String, AnyView, CGFloat)] {
        func page(_ view: some View, _ change: (AppModel) -> Void = { _ in }) -> AnyView {
            let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
            change(model)
            return AnyView(view.environment(model))
        }
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let depots = model.allAccounts.filter { $0.kind == .brokerage && !model.isTangible($0.id) }
        let depot = try XCTUnwrap(depots.first { $0.name == "Einzeltitel-Depot" })
        let tangible = try XCTUnwrap(model.allAccounts.first { model.isTangible($0.id) })
        return [
            ("depot, positions", page(DepotDetailView(account: depot)), 904),
            ("depot, distributions", page(DepotDetailView(account: depot)) { $0.depotTab = .distributions }, 708),
            ("account of tangibles", page(TangibleAccountDetailView(account: tangible)), 904),
            ("Vermögen, tangibles", page(WealthView()) { $0.wealthScope = .tangibles }, 900),
            ("Vermögen, distributions", page(WealthView()) { ($0.wealthScope, $0.wealthShowsDistributions) = (.securities, true) }, 754),
        ]
    }

    /// Size of the page once it has stopped changing. Throws if it never does.
    private func settled(_ window: NSWindow) throws -> CGSize {
        func scrollViews(_ view: NSView) -> [NSScrollView] {
            ((view as? NSScrollView).map { [$0] } ?? []) + view.subviews.flatMap(scrollViews)
        }
        var size = CGSize.zero, unchanged = 0
        for _ in 0..<120 where unchanged < 8 {
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
            let now = try scrollViews(XCTUnwrap(window.contentView)).compactMap(\.documentView?.frame.size).max { $0.height < $1.height } ?? .zero
            unchanged = now == size && now.height > 0 ? unchanged + 1 : 0
            size = now
        }
        return try XCTUnwrap(unchanged < 8 ? nil : size, "the page keeps changing its size")
    }
}
#endif
