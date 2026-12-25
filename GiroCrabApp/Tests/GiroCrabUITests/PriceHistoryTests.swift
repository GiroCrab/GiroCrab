import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The price history of depot positions as the depot view reads it from the demo vault.
@MainActor
final class PriceHistoryTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws { model = nil }

    private func depotData(_ name: String) async throws -> DepotData {
        let depot = try XCTUnwrap(model.allAccounts.first { $0.name == name })
        let id = depot.id
        let loaded = try await model.vaultOffMain { vault in
            (try vault.classifiedAssets(accountId: id), try vault.depotValuePositions(accountId: id))
        }
        let (assets, positions) = try XCTUnwrap(loaded)
        return DepotData(accountId: id, revision: model.vaultRevision, assets: assets, transactions: [],
                         valuePoints: [], valuePositions: positions)
    }

    func testEveryHeldPositionOpensItsHistoryAndTheSoldOneIsListedApart() async throws {
        let data = try await depotData("Welt-Depot ETF")
        let held = DepotPosition.make(data.assets)
        XCTAssertFalse(held.isEmpty)
        for p in held {
            XCTAssertEqual(PriceHistoryRequest(position: p)?.key, p.holding.isin, "history of \(p.holding.isin)")
        }
        // the sold ETF and the demo's imported USD series of a security no longer held
        XCTAssertEqual(Set(data.soldPositions.map(\.position)), ["IE00BKM4GZ66", "IE00B0M62Q58"])
        XCTAssertEqual(data.soldPositions.first { $0.position == "IE00BKM4GZ66" }?.lastValueCents, 0)
    }

    func testTheDemoShowsPricesOfTheBankAndMarksItsTrades() async throws {
        let data = try await depotData("Welt-Depot ETF")
        let key = try XCTUnwrap(DepotPosition.make(data.assets).lazy.compactMap { PriceHistoryRequest(position: $0) }.first).key
        let loaded = try await model.vaultOffMain {
            PriceSeries(prices: try $0.securityPriceSeries(key: key), trades: try $0.securityTradeMarks(key: key))
        }
        let series = try XCTUnwrap(loaded)
        XCTAssertEqual(series.currencies, ["EUR"])
        XCTAssertGreaterThan(series.prices(in: "EUR").count, 200)
        XCTAssertTrue(series.prices.allSatisfy { $0.source == "bank" })
        XCTAssertTrue(series.trades.contains(where: \.buy))
    }

    func testTheCashOfADepotHasNoPriceHistory() {
        func position(_ key: String) -> ValuePosition {
            ValuePosition(position: key, name: key, currency: "EUR", firstDate: "2026-01-02", lastDate: "2026-01-02", lastValueCents: 1, held: true)
        }
        XCTAssertNil(PriceHistoryRequest(position: position("cash")))
        XCTAssertEqual(PriceHistoryRequest(position: position("name:foo"))?.key, "name:foo")
        XCTAssertNil(PriceHistoryRequest(position: position("name:foo"))?.isin, "no ISIN, no trades and no import")
        XCTAssertEqual(PriceHistoryRequest(position: position("IE00B4L5Y983"))?.isin, "IE00B4L5Y983")
    }

    func testATinyPriceIsNotShownAsZero() {
        XCTAssertEqual([10, 98_000, 980_000, 1_230_000].map { PriceSeries.format($0, "EUR").filter(\.isNumber) },
                       ["0000010", "00980", "09800", "123"])
    }

    @MainActor func testSoldPositionsLeaveOutCash() {
        let positions = ["cash", "name:foo", "IE00B4L5Y983"].map {
            ValuePosition(position: $0, name: $0, currency: "EUR", firstDate: "2026-01-02", lastDate: "2026-01-02", lastValueCents: 1, held: false)
        }
        let data = DepotData(accountId: 1, revision: 0, assets: [], transactions: [], valuePoints: [], valuePositions: positions)
        XCTAssertEqual(Set(data.soldPositions.map(\.position)), ["name:foo", "IE00B4L5Y983"], "every sold row can open its prices")
    }

    func testThinningKeepsAShortSlumpAndTheEndsOfAStretch() throws {
        let start = try XCTUnwrap(DateText.parseISODay("2016-01-01"))
        let prices = (0..<2500).map { n in
            SecurityPricePoint(key: "X", date: DateText.iso(start.addingTimeInterval(Double(n) * 86_400 + 43_200)),
                               priceMicros: n == 901 ? 50 : 100 + Int64(n % 2), currency: "EUR", source: "import")
        }
        let drawn = PriceSeries(prices: prices, trades: []).drawnSegments(in: "EUR")
        XCTAssertEqual(drawn.count, 1)
        XCTAssertLessThanOrEqual(drawn[0].count, 902)
        XCTAssertTrue(drawn[0].contains { $0.priceMicros == 50 })
        XCTAssertEqual([drawn[0].first, drawn[0].last], [prices.first, prices.last])
        XCTAssertEqual(drawn[0].map(\.date), drawn[0].map(\.date).sorted())
        let short = PriceSeries(prices: Array(prices.prefix(900)), trades: [])
        XCTAssertEqual(short.drawnSegments(in: "EUR")[0].count, 900, "nothing to thin")
    }

    func testThePreselectedCurrencyHasPricesInThePeriod() {
        let all = PriceSeries(prices: [price("2025-01-02"), price("2025-01-03"), price("2026-01-02", "USD")], trades: [])
        XCTAssertEqual(all.preselectedCurrency(in: all), "EUR")
        XCTAssertEqual(all.preselectedCurrency(in: all.cut(from: "2026-01-01", to: nil)), "USD")
        XCTAssertEqual(all.preselectedCurrency(in: all.cut(from: "2027-01-01", to: nil)), "EUR", "none in the period")
    }

    func testATradeIsDescribedWithDirectionDayAndItsOwnCurrency() {
        let text = PriceSeries.description(SecurityTradeMark(date: "2026-01-05", priceMicros: 118_450_000, currency: "USD", buy: false))
        XCTAssertTrue(text.hasPrefix("Verkauf"), text)
        XCTAssertTrue(text.contains(DateText.medium("2026-01-05")), text)
        XCTAssertTrue(text.contains(PriceSeries.format(118_450_000, "USD")), text)
    }

    private func price(_ day: String, _ currency: String = "EUR") -> SecurityPricePoint {
        SecurityPricePoint(key: "X", date: day, priceMicros: 1_000_000, currency: currency, source: "import")
    }

    private func buy(_ day: String, _ currency: String) -> SecurityTradeMark {
        SecurityTradeMark(date: day, priceMicros: 1_000_000, currency: currency, buy: true)
    }

    func testAGapOfMoreThanAWeekBreaksTheLine() {
        // a week with the clock change (29 March) is still joined, eight days are not
        let days = ["2026-03-20", "2026-03-23", "2026-03-30", "2026-04-07", "2026-04-20"]
        let series = PriceSeries(prices: days.map { price($0) } + [price("2026-04-10", "USD")], trades: [])
        XCTAssertEqual(series.segments(in: "EUR").map { $0.map(\.date) },
                       [["2026-03-20", "2026-03-23", "2026-03-30"], ["2026-04-07"], ["2026-04-20"]])
    }

    func testCurrenciesNeverShareAnAxisAndThePeriodCutsBoth() {
        let series = PriceSeries(prices: [price("2026-01-02"), price("2026-01-02", "USD"), price("2026-01-05", "USD")],
                                 trades: [buy("2026-01-01", "CHF"), buy("2026-01-05", "CHF")])
        XCTAssertEqual(series.currencies, ["USD", "EUR"], "the one with the most prices first, trades do not count")
        XCTAssertEqual(PriceSeries(prices: [], trades: series.trades).currencies, ["CHF"])
        let cut = series.cut(from: "2026-01-02", to: "2026-01-04")
        XCTAssertEqual(cut.prices.map(\.currency), ["EUR", "USD"])
        XCTAssertTrue(cut.trades.isEmpty)
        XCTAssertEqual(series.cut(from: nil, to: nil).prices.count, 3)
    }

    func testWithoutAStartTheChartBeginsWithTheFirstPriceOfItsCurrency() {
        let trades = [buy("2023-03-03", "EUR"), buy("2025-01-02", "USD"), buy("2026-01-02", "EUR")]
        let series = PriceSeries(prices: [price("2024-01-02", "USD"), price("2026-01-02"), price("2026-01-03")], trades: trades)
        let (shown, older) = series.fromFirstPrice(in: "EUR")
        XCTAssertEqual(older.map(\.date), ["2023-03-03", "2025-01-02"])
        XCTAssertEqual(shown.trades.map(\.date), ["2026-01-02"], "a trade on the first day stays")
        XCTAssertEqual(shown.prices(in: "EUR").count, 2)
        let unpriced = PriceSeries(prices: [], trades: trades).fromFirstPrice(in: "EUR")
        XCTAssertEqual(unpriced.shown.trades.count, 3, "without any price the trades stay")
        XCTAssertTrue(unpriced.older.isEmpty)
    }

    func testTradesInAnotherCurrencyAreShownWithoutAPrice() {
        let all = PriceSeries(prices: [price("2025-01-02")], trades: [buy("2026-01-05", "USD")])
        let shown = all.cut(from: "2026-01-01", to: nil)
        XCTAssertEqual(all.preselectedCurrency(in: shown), "EUR")
        XCTAssertFalse(shown.isEmpty(in: "EUR"))
        XCTAssertTrue(all.cut(from: "2026-02-01", to: nil).isEmpty(in: "EUR"))
    }

    func testHidingADirectionLeavesPricesAndTheOtherTrades() {
        let sale = SecurityTradeMark(date: "2026-01-03", priceMicros: 1_000_000, currency: "EUR", buy: false)
        let series = PriceSeries(prices: [price("2026-01-02")], trades: [buy("2026-01-05", "EUR"), sale])
        XCTAssertEqual(series.hiding([]).trades.count, 2)
        XCTAssertEqual(series.hiding([true]).trades, [sale])
        XCTAssertEqual(series.hiding([true]).nearestDay(to: Date(), currency: "EUR"), "2026-01-03", "no readout of a hidden trade")
        XCTAssertTrue(series.hiding([true, false]).trades.isEmpty)
        XCTAssertEqual(series.hiding([true, false]).prices.count, 1)
    }

    func testThePointerFindsTheNearestDayWithAPriceOrATrade() throws {
        let series = PriceSeries(prices: [price("2026-01-02"), price("2026-01-20"), price("2026-01-10", "USD")], trades: [buy("2026-01-12", "USD")])
        func nearest(_ day: String) throws -> String? { series.nearestDay(to: try XCTUnwrap(DateText.parseISODay(day)), currency: "EUR") }
        XCTAssertEqual(try nearest("2025-12-01"), "2026-01-02")
        XCTAssertEqual(try nearest("2026-01-10"), "2026-01-12")
        XCTAssertEqual(try nearest("2026-01-17"), "2026-01-20")
        XCTAssertNil(PriceSeries(prices: [], trades: []).nearestDay(to: Date(), currency: "EUR"))
    }
}
