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

    private func image(_ view: NSView) throws -> CGImage {
        let rep = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: rep)
        return try XCTUnwrap(rep.cgImage)
    }

    /// The line stays, but the Audio Graph behind it has no figure. (What VoiceOver reads as the chart's value is not
    /// covered: a test process builds no accessibility tree.)
    func testTheAudioGraphOfTheBalanceChartHasNoFigures() {
        let points = [(Date(timeIntervalSince1970: 0), 1_234.56), (Date(timeIntervalSince1970: 86_400), 987.65)]
        let shown = BalanceChartDescriptor(points: points).makeChartDescriptor()
        XCTAssertEqual(shown.series.first?.dataPoints.count, 2, "control")
        XCTAssertEqual((shown.yAxis as? AXNumericDataAxisDescriptor)?.range.upperBound, 1_234.56, "control")
        let hidden = BalanceChartDescriptor(points: points, hidesAmounts: true).makeChartDescriptor()
        XCTAssertEqual(hidden.series.first?.dataPoints.count, 0)
        XCTAssertEqual((hidden.yAxis as? AXNumericDataAxisDescriptor)?.range.upperBound, 1, "the scale gives nothing away either")
    }

    func testTheBarsOfACategoryAreHidden() async throws {
        let sums = [CategoryPeriodSum(period: "2026-11", cents: -50_00), CategoryPeriodSum(period: "2026-12", cents: -90_00)]
        let chart = CategorySumChart(sums: sums, currency: "EUR", style: .bars).environment(model).frame(width: 420, height: 200)
        try assertHidesColor(chart)
    }

    /// The bars of the cashflow, open: only the title row keeps its colours.
    func testTheBarsOfTheCashflowAreHidden() async throws {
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
        XCTAssertTrue(try drawsColor(in: image(hidden), .opaqueInk), "control, the card with its title row is there")
    }

    /// The middle of the card: below the title row, above the legend.
    private func chartPart(_ view: NSView) throws -> CGImage {
        let all = try image(view)
        let w = CGFloat(all.width), h = CGFloat(all.height)
        return try XCTUnwrap(all.cropping(to: CGRect(x: w * 0.1, y: h * 0.42, width: w * 0.8, height: h * 0.18)))
    }
}
#endif
