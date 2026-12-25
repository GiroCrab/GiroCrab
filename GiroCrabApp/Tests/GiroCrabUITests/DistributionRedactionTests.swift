#if os(macOS)
import AppKit
import SwiftUI
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Privacy of the drawn distributions page: with amounts hidden, no figure is drawn, nor the chart and the
/// table, whose bars and colours show amounts too; with labels hidden, no logo.
@MainActor
final class DistributionRedactionTests: XCTestCase {
    private func demo() -> AppModel { AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:])) }

    /// Shows `view` in a window, so its `.task` runs, until `done`.
    private func host(_ view: some View, until done: () -> Bool) async throws {
        let host = NSHostingView(rootView: view)
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: host.fittingSize),
                              styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { window.close() }
        for _ in 0..<500 {
            host.layoutSubtreeIfNeeded()
            if done() { return }
            try await Task.sleep(for: .milliseconds(20))
        }
        XCTFail("the view did not get ready")
    }

    func testHiddenAmountsLeaveNoTraceOnThePage() async throws {
        let model = demo()
        let depot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage })
        // chart per year and table open, whatever this Mac remembers
        let defaults = try XCTUnwrap(UserDefaults(suiteName: testDefaultsSuite("redaction")))
        let state = DistributionsState()
        let content = DistributionsView(depots: [depot], until: "2026-12-15", assets: [], state: state, wide: true, yearPick: .constant(2026))
        let page = content.environment(model).defaultAppStorage(defaults).frame(width: 1100, height: 1500, alignment: .top)
        // the page loads from the demo vault first; its figures are then replaced by these
        try await host(page) { state.loadedKey != nil }
        func amounts(_ c: Int64) -> DistributionAmounts {
            DistributionAmounts(grossCents: c, taxesCents: 0, feesCents: 0, netCents: c, count: 1)
        }
        func drawn(_ before: Int64, _ now: Int64, _ redaction: ReportRedaction) throws -> DrawnContent {
            let months = [("2025-05", before), ("2026-05", now)]
            let euro = DistributionCurrency(
                currency: "EUR", amounts: amounts(now),
                months: months.map { DistributionMonth(month: $0.0, amounts: amounts($0.1)) },
                cells: months.map { DistributionCell(month: $0.0, securityKey: "DE1", amounts: amounts($0.1)) },
                securities: [])
            state.data = DistributionData(all: [euro], period: [euro], lastYear: [euro])
            state.transactions = months.enumerated().map { i, m in
                SecurityTransaction(id: Int64(i), accountId: depot.id, externalId: "d\(i)", bookingDate: m.0 + "-02",
                                    settlementDate: "", isin: "DE1", wkn: "", name: "Aktie", direction: .dividend,
                                    quantity: 10, priceCents: 0, currency: "EUR", valueCents: m.1, feesCents: 0,
                                    taxesCents: 0, accruedInterestCents: 0, fxRate: nil, bookingText: "", cashTransactionId: nil)
            }
            state.pickedMonth = "2026-05"
            return try DrawnContent(page.disclosureGroupStyle(PlainDisclosureGroupStyle()).environment(\.reportRedaction, redaction))
        }
        let visible = try drawn(12_000, 15_000, [])
        let (bars, named) = DistributionBar.years(state.data, currentYear: 2026, chosen: 2026)
        try assertHidesColor(content.yearPlot(bars, series: named, namedCount: named.count, hasRest: false)
            .frame(width: 1000).environment(model))
        try assertHidesColor(content.yearGrid.frame(width: 1000).environment(model))
        let hidden = try drawn(12_000, 15_000, .amounts)
        for text in [Money.format(15_000), String(localized: "bis Stichtag"), String(localized: "Summe")] {
            XCTAssertTrue(visible.contains(text), text)
            XCTAssertFalse(hidden.contains(text), text)
        }
        XCTAssertTrue(hidden.contains(String(localized: "Ausschüttungen")), hidden.text)
        XCTAssertFalse(hidden.contains(Money.symbol("EUR")))
        // Same number of digits in every figure: the smudge is as wide as the text it covers.
        let high = try drawn(16_000, 19_500, .amounts)
        try hidden.assertAbsentFromPDF([Money.format(12_000), Money.format(15_000)])
        try high.assertAbsentFromPDF([Money.format(16_000), Money.format(19_500)])
        hidden.assertSameLayout(as: high)
    }

    nonisolated private static let sap = "DE0007164600"
    private let logo = Image(size: CGSize(width: 8, height: 8)) {
        $0.fill(Path(CGRect(x: 0, y: 0, width: 8, height: 8)), with: .color(MarkerColor.red))
    }

    private func tile(_ model: AppModel) -> some View {
        PaymentLogoIcon(isin: Self.sap, wkn: "", name: "", classification: nil).environment(model)
    }

    func testTheTileShowsAStoredLogoAndHidesItWithLabelsHidden() throws {
        let model = demo()
        model.logoProvider = "duckduckgo"
        XCTAssertFalse(try drawsColor(tile(model), .markerRed))
        let domain = try XCTUnwrap(PositionLogoDomain.domain(isin: Self.sap, wkn: "", name: ""))
        model.institutionLogoCache[domain] = logo
        XCTAssertTrue(try drawsColor(tile(model), .markerRed), "the stored logo is drawn")
        XCTAssertTrue(try drawsColor(tile(model), .opaqueInk))
        try assertMasked(tile(model).environment(\.reportRedaction, .labels))
    }

    /// Await both lookups against the same in-flight request. No race between two SwiftUI tasks.
    func testTheTileDoesNotTakePartInALogoRequest() async throws {
        let model = demo()
        model.logoProvider = "duckduckgo"
        let domain = try XCTUnwrap(PositionLogoDomain.domain(isin: Self.sap, wkn: "", name: ""))
        let logo = self.logo
        model.institutionLogoInflight[domain] = (try XCTUnwrap(model.vault), Task { logo })
        let payment = PaymentLogoIcon(isin: Self.sap, wkn: "", name: "", classification: nil)
            .localLogo(domain: domain, symbol: "chart.pie.fill")
        let local = await payment.load(using: model)
        XCTAssertNil(local)
        let remote = await InstitutionLogoIcon(domain: domain) { Color.clear }.load(using: model)
        XCTAssertNotNil(remote)
    }
}
#endif
