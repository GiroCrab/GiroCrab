// test: serial-defaults (hosted charts are read once they have settled)
#if os(macOS)
import AppKit
import GiroCrabCore
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// Privacy mode and the bug report hide amounts: in a chart that is also the height of its bars and what VoiceOver reads.
@MainActor
final class ChartPrivacyTests: XCTestCase {
    private var model: AppModel!
    private var defaults: UserDefaults!
    private var windows: [NSWindow] = []

    override func setUp() async throws {
        defaults = try XCTUnwrap(UserDefaults(suiteName: testDefaultsSuite("ChartPrivacy")))
        defaults.set(false, forKey: ViewLayout.cashflowCollapsedKey)
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }

    override func tearDown() async throws {
        for window in windows { window.orderOut(nil); window.contentView = nil }
        windows = []
        model = nil
        defaults = nil
    }

    private func show(_ view: some View, _ redaction: ReportRedaction) -> NSView {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 700, height: 320),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        let host = NSHostingView(rootView: view.frame(width: 700, height: 320)
            .environment(model).environment(\.reportRedaction, redaction).defaultAppStorage(defaults))
        window.contentView = host
        windows.append(window)
        window.orderFront(nil)
        return host
    }

    /// Every value and label of the accessibility tree.
    private func spoken(_ element: Any, depth: Int = 0) -> [String] {
        guard depth < 30, let element = element as? NSAccessibilityProtocol else { return [] }
        let own = [element.accessibilityValue() as? String, element.accessibilityLabel()].compactMap { $0 }
        return own + (element.accessibilityChildren() ?? []).flatMap { spoken($0, depth: depth + 1) }
    }

    private func spoken(of view: NSView, until done: ([String]) -> Bool) async throws -> [String] {
        var texts: [String] = []
        for _ in 0..<20 {
            try await Task.sleep(for: .milliseconds(150))
            texts = spoken(view)
            if done(texts) { break }
        }
        return texts
    }

    private func image(_ view: NSView) throws -> CGImage {
        let rep = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: rep)
        return try XCTUnwrap(rep.cgImage)
    }

    func testVoiceOverReadsNoAmountFromTheBalanceChart() async throws {
        let points = [DailyBalance(date: "2026-12-01", balanceCents: 1_234_56), DailyBalance(date: "2026-12-02", balanceCents: 987_65),
                      DailyBalance(date: "2026-12-03", balanceCents: 2_000_00)]
        let chart = BalanceChart(points: points)
        let visible = try await spoken(of: show(chart, []), until: { $0.contains { $0.contains("€") } })
        XCTAssertTrue(visible.contains { $0.contains("€") }, "control: \(visible)")
        let label = String(localized: "Saldoverlauf")
        let hidden = try await spoken(of: show(chart, .amounts), until: { $0.contains(label) })
        XCTAssertTrue(hidden.contains(label), "control, the chart is there: \(hidden)")
        XCTAssertFalse(hidden.contains { $0.contains("€") }, "\(hidden)")
    }

    func testTheBarsOfACategoryAreHidden() async throws {
        let sums = [CategoryPeriodSum(period: "2026-11", cents: -50_00), CategoryPeriodSum(period: "2026-12", cents: -90_00)]
        let chart = CategorySumChart(sums: sums, currency: "EUR", style: .bars).environment(model).frame(width: 420, height: 200)
        try assertHidesColor(chart)
    }

    /// The bars of the cashflow, open: only the title row keeps its colours.
    func testTheBarsOfTheCashflowAreHidden() async throws {
        let label = "Cashflow"
        let shown = show(CashflowCard(), [])
        let hidden = show(CashflowCard(), .amounts)
        var visibleInk = false
        for _ in 0..<30 where !visibleInk {
            try await Task.sleep(for: .milliseconds(150))
            visibleInk = try drawsColor(in: chartPart(shown))
        }
        XCTAssertTrue(visibleInk, "control: the bars are drawn")
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertFalse(try drawsColor(in: chartPart(hidden)))
        XCTAssertTrue(spoken(hidden).contains { $0.contains(label) }, "control, the card is there")
    }

    /// The middle of the card: below the title row, above the legend.
    private func chartPart(_ view: NSView) throws -> CGImage {
        let all = try image(view)
        let w = CGFloat(all.width), h = CGFloat(all.height)
        return try XCTUnwrap(all.cropping(to: CGRect(x: w * 0.1, y: h * 0.42, width: w * 0.8, height: h * 0.18)))
    }
}
#endif
