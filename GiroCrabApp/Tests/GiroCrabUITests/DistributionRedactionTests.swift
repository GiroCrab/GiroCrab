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
        let content = DistributionsView(page: .account(depot.id), depots: [depot], until: "2026-12-15", assets: [], state: state, wide: true, yearPick: .constant(2026))
        let page = content.environment(model).defaultAppStorage(defaults).frame(width: 1100, height: 1500, alignment: .top)
        // the page loads from the demo vault first; its figures are then replaced by these
        try await host(page) { state.loadedKey != nil }
        func amounts(_ c: Int64) -> DistributionAmounts {
            DistributionAmounts(grossCents: c, taxesCents: 0, feesCents: 0, netCents: c, count: 1)
        }
        let quantity = 37.5
        func drawn(_ before: Int64, _ now: Int64, _ redaction: ReportRedaction) throws -> DrawnContent {
            let months = [("2025-05", before), ("2026-05", now)]
            let euro = DistributionCurrency(
                currency: "EUR", amounts: amounts(now),
                months: months.map { DistributionMonth(month: $0.0, amounts: amounts($0.1)) },
                cells: months.map { DistributionCell(month: $0.0, securityKey: "DE1", amounts: amounts($0.1)) },
                securities: [DistributionSecurity(key: "DE1", isin: "DE1", name: "Aktie", amounts: amounts(now), rhythm: .annual,
                                                  lastDate: "2026-05-02", lastNetCents: now)])
            state.data = DistributionData(all: [euro], period: [euro], lastYear: [euro])
            state.transactions = months.enumerated().map { i, m in
                SecurityTransaction(id: Int64(i), accountId: depot.id, externalId: "d\(i)", bookingDate: m.0 + "-02",
                                    settlementDate: "", isin: "DE1", wkn: "", name: "Aktie", direction: .dividend,
                                    quantity: quantity, priceCents: 0, currency: "EUR", valueCents: m.1, feesCents: 0,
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
        for text in [Money.format(15_000), quantity.formatted(), String(localized: "bis Stichtag"), String(localized: "Summe")] {
            XCTAssertTrue(visible.contains(text), text)
            XCTAssertFalse(hidden.contains(text), text)
        }
        XCTAssertTrue(hidden.contains(String(localized: "Ausschüttungen")), hidden.text)
        XCTAssertFalse(hidden.contains(Money.symbol("EUR")))
        // Same number of digits in every figure: the smudge is as wide as the text it covers.
        try hidden.assertSameLayout(as: drawn(16_000, 19_500, .amounts))
    }

    /// Both charts, the wide and the narrow layout, a month of the shown and of another year; with two
    /// payments in the month, fees and a second currency, so that every kind of figure is drawn somewhere.
    func testNoFigureAndNoNameIsLeftInAnyLayoutOfThePage() async throws {
        let model = demo()
        let depot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage })
        let state = DistributionsState()
        func page(_ mode: DistributionsView.ChartMode, wide: Bool) -> some View {
            let defaults = InMemoryDefaults()
            defaults.set(mode.rawValue, forKey: "distributions.chartMode")
            return DistributionsView(page: .account(depot.id), depots: [depot], until: "2026-12-15", assets: [], state: state, wide: wide, yearPick: .constant(2026))
                .environment(model).defaultAppStorage(defaults).disclosureGroupStyle(PlainDisclosureGroupStyle())
                .frame(width: wide ? 1100 : 480, height: 2400, alignment: .top)
        }
        try await host(page(.years, wide: true)) { state.loadedKey != nil }

        func payment(_ id: Int64, _ day: String, _ name: String, _ currency: String, gross: Int64, tax: Int64, fee: Int64) -> SecurityTransaction {
            SecurityTransaction(id: id, accountId: depot.id, externalId: "d\(id)", bookingDate: day, settlementDate: "", isin: "", wkn: "", name: name,
                                direction: .dividend, quantity: 37.5, priceCents: 0, currency: currency, valueCents: gross, feesCents: fee,
                                taxesCents: tax, accruedInterestCents: 0, fxRate: nil, bookingText: "", cashTransactionId: nil)
        }
        let payments = ["2025", "2026"].enumerated().flatMap { i, year in
            let n = Int64(i) * 10, more = Int64(i) * 1_111
            return [payment(n, "\(year)-05-02", "Musterfonds", "EUR", gross: 12_345 + more, tax: 2_109, fee: 387),
                    payment(n + 1, "\(year)-05-03", "Beispielwerk", "EUR", gross: 6_543 + more, tax: 1_076, fee: 0),
                    payment(n + 2, "\(year)-05-04", "Musterfonds", "USD", gross: 8_765 + more, tax: 0, fee: 0)]
        }
        func net(_ t: SecurityTransaction) -> Int64 { t.valueCents - t.taxesCents - t.feesCents }
        func amounts(_ list: [SecurityTransaction]) -> DistributionAmounts {
            DistributionAmounts(grossCents: list.reduce(0) { $0 + $1.valueCents }, taxesCents: list.reduce(0) { $0 + $1.taxesCents },
                                feesCents: list.reduce(0) { $0 + $1.feesCents }, netCents: list.reduce(0) { $0 + net($1) }, count: UInt32(list.count))
        }
        func currency(_ code: String, _ list: [SecurityTransaction]) -> DistributionCurrency {
            let own = list.filter { $0.currency == code }
            let months = Dictionary(grouping: own) { String($0.bookingDate.prefix(7)) }.sorted { $0.key < $1.key }
            return DistributionCurrency(
                currency: code, amounts: amounts(own), months: months.map { DistributionMonth(month: $0.key, amounts: amounts($0.value)) },
                cells: own.map { DistributionCell(month: String($0.bookingDate.prefix(7)), securityKey: $0.name, amounts: amounts([$0])) },
                securities: Dictionary(grouping: own, by: \.name).sorted { $0.key < $1.key }.map { name, paid in
                    DistributionSecurity(key: name, isin: "", name: name, amounts: amounts(paid), rhythm: .annual,
                                         lastDate: paid.last?.bookingDate ?? "", lastNetCents: paid.last.map(net) ?? 0)
                })
        }
        let now = payments.filter { $0.bookingDate.hasPrefix("2026") }, before = payments.filter { $0.bookingDate.hasPrefix("2025") }
        func data(_ list: [SecurityTransaction]) -> [DistributionCurrency] { ["EUR", "USD"].map { currency($0, list) } }
        state.data = DistributionData(all: data(payments), period: data(now), lastYear: data(before))
        state.transactions = payments

        let names = ["Musterfonds", "Beispielwerk"]
        let figures = payments.flatMap { [Money.format($0.valueCents, currency: $0.currency), Money.format(net($0), currency: $0.currency)] }
            + [Money.format(2_109), Money.format(387), 37.5.formatted(), Money.symbol("EUR"), Money.symbol("USD"), "%"]
        let heading = String(localized: "Ausschüttungen") // never hidden: the page is drawn at all
        var seen = Set<String>()
        for mode in [DistributionsView.ChartMode.years, .months] {
            for wide in [true, false] {
                for month in ["2026-05", "2025-05"] {
                    state.pickedMonth = month
                    let layout = "\(mode) wide: \(wide) \(month)"
                    let view = page(mode, wide: wide)
                    let visible = try DrawnContent(view)
                    seen.formUnion((figures + names).filter(visible.contains))
                    let noAmounts = try DrawnContent(view.environment(\.reportRedaction, .amounts))
                    XCTAssertTrue(noAmounts.contains(heading), layout)
                    for figure in figures { XCTAssertFalse(noAmounts.contains(figure), "\(figure) in \(layout)") }
                    let noNames = try DrawnContent(view.environment(\.reportRedaction, .labels))
                    XCTAssertTrue(noNames.contains(heading), layout)
                    for name in names { XCTAssertFalse(noNames.contains(name), "\(name) in \(layout)") }
                }
            }
        }
        XCTAssertEqual(Set(figures + names).subtracting(seen), [], "never drawn, so not tested")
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
