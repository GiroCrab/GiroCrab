#if os(macOS)
import AppKit
import SwiftUI
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Privacy of the drawn distributions page: with amounts hidden, no figure is drawn, nor the charts and the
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

    private func amounts(_ list: [SecurityTransaction]) -> DistributionAmounts {
        DistributionAmounts(grossCents: list.reduce(0) { $0 + $1.valueCents }, taxesCents: list.reduce(0) { $0 + $1.taxesCents },
                            feesCents: list.reduce(0) { $0 + $1.feesCents }, netCents: list.reduce(0) { $0 + $1.netCents }, count: UInt32(list.count))
    }

    private func currency(_ code: String, _ list: [SecurityTransaction]) -> DistributionCurrency {
        let own = list.filter { $0.currency == code }
        let months = Dictionary(grouping: own) { String($0.bookingDate.prefix(7)) }.sorted { $0.key < $1.key }
        return DistributionCurrency(
            currency: code, amounts: amounts(own), months: months.map { DistributionMonth(month: $0.key, amounts: amounts($0.value)) },
            cells: own.map { DistributionCell(month: String($0.bookingDate.prefix(7)), securityKey: $0.name, amounts: amounts([$0])) },
            securities: Dictionary(grouping: own, by: \.name).sorted { $0.key < $1.key }.map { name, paid in
                DistributionSecurity(key: name, isin: "", name: name, amounts: amounts(paid), rhythm: .annual,
                                     lastDate: paid.last?.bookingDate ?? "", lastNetCents: paid.last?.netCents ?? 0)
            })
    }

    /// Two years with the same days: two securities in euro, one of them also in US dollars.
    private func fill(_ state: DistributionsState, depot: Int64, more: Int64 = 0) {
        func payment(_ id: Int64, _ day: String, _ name: String, _ currency: String, gross: Int64, tax: Int64, fee: Int64) -> SecurityTransaction {
            SecurityTransaction(id: id, accountId: depot, externalId: "d\(id)", bookingDate: day, settlementDate: "", isin: "", wkn: "", name: name,
                                direction: .dividend, quantity: 37.5, priceCents: 0, currency: currency, valueCents: gross + more, feesCents: fee,
                                taxesCents: tax, accruedInterestCents: 0, fxRate: nil, bookingText: "", cashTransactionId: nil)
        }
        let paid = ["2025", "2026"].enumerated().flatMap { i, year in
            let n = Int64(i) * 10, plus = Int64(i) * 1_111
            return [payment(n, "\(year)-05-02", "Musterfonds", "EUR", gross: 12_345 + plus, tax: 2_109, fee: 387),
                    payment(n + 1, "\(year)-05-03", "Beispielwerk", "EUR", gross: 6_543 + plus, tax: 1_076, fee: 0),
                    payment(n + 2, "\(year)-05-04", "Musterfonds", "USD", gross: 8_765 + plus, tax: 0, fee: 0)]
        }
        func data(_ year: String) -> [DistributionCurrency] {
            ["EUR", "USD"].map { currency($0, paid.filter { $0.bookingDate.hasPrefix(year) }) }
        }
        state.data = DistributionData(all: data("20"), byYear: [2025: data("2025"), 2026: data("2026")], lastYear: data("2026"),
                                      spanNow: data("2026"), spanBefore: data("2025"), running: 2026)
        state.transactions = paid
    }

    private func page(_ model: AppModel, _ depot: Account, _ state: DistributionsState, year: Int?, wide: Bool, split: Bool = false, query: String = "") -> some View {
        let defaults = InMemoryDefaults()
        defaults.set(split, forKey: ViewLayout.distributionsBySecurityKey)
        return DistributionsView(page: .account(depot.id), depots: [depot], until: "2026-12-15", assets: [], state: state, wide: wide, query: query, yearPick: .constant(year))
            .environment(model).defaultAppStorage(defaults)
            .frame(width: wide ? 1100 : 480, height: 3600, alignment: .top)
    }

    /// Bars and cells show amounts by their height and colour.
    func testHiddenAmountsHideTheColoursOfChartsAndTable() throws {
        let state = DistributionsState()
        fill(state, depot: 1)
        let data = state.data, day = try XCTUnwrap(DateText.date("2026-12-15"))
        // cut to the chart: its legend names the years, which stay visible
        try assertHidesColor(DistributionYearMonthsChart(data: data, year: 2026, today: day, compares: true, split: false, wide: true, picked: nil) { _ in }
            .frame(width: 1000, height: 200, alignment: .bottom).clipped())
        try assertHidesColor(DistributionYearsChart(data: data, today: day, toDate: "bis heute", compares: true, wide: true) { _ in }.frame(width: 1000))
        try assertHidesColor(DistributionMonthTable(rows: DistributionMonthRow.make(data, years: [2025, 2026], total: true, today: day), currency: "EUR",
                                                    others: ["USD"], today: day, picked: "2026-05", ascending: .constant(true)) { _ in }.frame(width: 1000))
    }

    /// Same number of digits in every figure: the smudge is as wide as the text it covers.
    func testHiddenAmountsLeaveNoTraceInTheLayout() async throws {
        let model = demo()
        let depot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage })
        let state = DistributionsState()
        // the page loads from the demo vault first; its figures are then replaced by these
        try await host(page(model, depot, state, year: 2026, wide: true)) { state.loadedKey != nil }
        for year in [nil, 2026] {
            let hidden = page(model, depot, state, year: year, wide: true).environment(\.reportRedaction, .amounts)
            fill(state, depot: depot.id)
            let low = try DrawnContent(hidden)
            fill(state, depot: depot.id, more: 1_000)
            try low.assertSameLayout(as: DrawnContent(hidden))
        }
    }

    /// One year and every year, wide and narrow, by security and one by one, compared and split: every kind of
    /// figure is drawn somewhere and never left with amounts hidden, nor is a name with labels hidden.
    func testNoFigureAndNoNameIsLeftInAnyLayoutOfThePage() async throws {
        let model = demo()
        let depot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage })
        let state = DistributionsState()
        try await host(page(model, depot, state, year: 2026, wide: true)) { state.loadedKey != nil }
        fill(state, depot: depot.id)

        let names = ["Musterfonds", "Beispielwerk"]
        // gross only of the month picked, the others are listed net
        let figures = state.transactions.map { Money.format($0.netCents, currency: $0.currency) }
            + state.transactions.filter { $0.bookingDate.hasPrefix("2026-05") }.map { Money.format($0.valueCents, currency: $0.currency) }
            + [Money.format(2_109), Money.format(387), 37.5.formatted(), Money.symbol("EUR"), Money.symbol("USD"), "%"]
        let heading = String(localized: "Monatsübersicht") // never hidden: the page is drawn at all
        var seen = Set<String>()
        for year in [nil, 2026] {
            for wide in [true, false] {
                for more in [false, true] {
                    state.pickedMonth = "2026-05"
                    state.settings.compares = more
                    state.settings.single = more
                    let layout = "\(year ?? 0) wide: \(wide) compared, split, one by one: \(more)"
                    let view = page(model, depot, state, year: year, wide: wide, split: more)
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

    /// „Einzeln“ and „Nach Wertpapier aufteilen“ show something else only once chosen.
    func testThePageStartsWithoutTheSplitAndTheSinglePayments() async throws {
        let model = demo()
        let depot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage })
        let state = DistributionsState()
        try await host(page(model, depot, state, year: 2026, wide: true)) { state.loadedKey != nil }
        fill(state, depot: depot.id)
        func names(split: Bool) throws -> Int { try DrawnContent(page(model, depot, state, year: 2026, wide: true, split: split)).occurrences(of: "Beispielwerk") }
        let start = try names(split: false)
        XCTAssertEqual(try names(split: true), start + 1, "the legend names each security")
        let rhythm = String(localized: "Anteil")
        XCTAssertTrue(try DrawnContent(page(model, depot, state, year: 2026, wide: true)).contains(rhythm))
        state.settings.single = true
        XCTAssertFalse(try DrawnContent(page(model, depot, state, year: 2026, wide: true)).contains(rhythm))
    }

    /// The depot's search narrows a month card and the year before on it alike.
    func testTheSearchNarrowsTheYearBeforeOnTheCardsToo() async throws {
        let model = demo()
        let depot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage })
        let state = DistributionsState()
        try await host(page(model, depot, state, year: 2026, wide: true)) { state.loadedKey != nil }
        fill(state, depot: depot.id)
        state.settings.compares = true
        func drawn(_ query: String) throws -> DrawnContent { try DrawnContent(page(model, depot, state, year: 2026, wide: true, query: query)) }
        let every = "2025: \(Money.format(15_316, currency: "EUR"))", one = "2025: \(Money.format(5_467, currency: "EUR"))"
        let all = try drawn(""), searched = try drawn("Beispielwerk")
        XCTAssertTrue(all.contains(every))
        XCTAssertFalse(all.contains(one))
        XCTAssertTrue(searched.contains(one), "only the payment of the security searched for")
        XCTAssertFalse(searched.contains(every))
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
