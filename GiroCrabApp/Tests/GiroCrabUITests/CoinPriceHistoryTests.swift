import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The price history of coins as the app reads it from the demo vault. The demo loads its own made-up prices, not from the network.
@MainActor
final class CoinPriceHistoryTests: XCTestCase {
    private let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    private let bitcoin = "crypto:BTC"

    private func coins() async throws -> [(account: Int64, position: DepotPosition)] {
        let loaded = try await model.vaultOffMain { vault in
            try vault.listAccounts().map { ($0.id, try vault.classifiedAssets(accountId: $0.id)) }
        }
        return try XCTUnwrap(loaded).flatMap { id, assets in
            DepotPosition.make(assets).filter { $0.asset.classification.securityKey?.hasPrefix("crypto:") == true }.map { (id, $0) }
        }
    }

    private func key(_ request: PriceHistoryRequest) async throws -> String? {
        let (accounts, position) = (request.accounts, request.position)
        return try await model.vaultOffMain { try $0.securityPriceKey(accountIds: accounts, position: position) } ?? nil
    }

    private func series() async throws -> PriceSeries {
        let key = bitcoin
        let loaded = try await model.vaultOffMain {
            PriceSeries(prices: try $0.securityPriceSeries(key: key), trades: try $0.securityTradeMarks(key: key))
        }
        return try XCTUnwrap(loaded)
    }

    func testEveryCoinOpensItsPricesUnderItsTicker() async throws {
        let coins = try await coins()
        XCTAssertFalse(coins.isEmpty)
        for (account, coin) in coins {
            let request = try XCTUnwrap(PriceHistoryRequest(position: coin, accounts: [account]))
            let key = try await key(request)
            XCTAssertEqual(key, coin.asset.classification.securityKey, coin.displayName)
        }
        let unknown = ValuePosition(position: "name:foo", name: "Foo", currency: "EUR", firstDate: "2026-01-02", lastDate: "2026-01-02",
                                    lastValueCents: 1, held: true)
        let none = try await key(XCTUnwrap(PriceHistoryRequest(position: unknown, account: coins[0].account)))
        XCTAssertNil(none, "a name alone is no coin")
    }

    func testMissingPricesAreLoadedOnceAndStayEditable() async throws {
        let before = try await series()
        XCTAssertTrue(PriceSeries.stored(before.prices).isEmpty)
        XCTAssertTrue(before.trades.contains(where: \.buy) && before.trades.contains { !$0.buy })
        let outcome = await model.loadMissingPrices(key: bitcoin)
        XCTAssertNotNil(outcome)
        XCTAssertFalse(model.cryptoStore.loadingPrices)
        let loaded = PriceSeries.stored(try await series().prices)
        XCTAssertGreaterThan(loaded.count, 365)
        XCTAssertEqual(Set(loaded.map(\.source)), ["service"])
        let again = await model.loadMissingPrices(key: bitcoin)
        XCTAssertEqual(again, AppModel.summary(MissingPricesLoad(loaded: 0, remaining: 0, withoutPrice: 0, error: nil)))

        // loading again keeps the user's own price and, as the delete dialog says, brings a deleted day back
        let key = bitcoin, day = loaded[10].date, gone = loaded[11].date
        try await model.vaultOffMain {
            try $0.setSecurityPrice(key: key, date: day, priceMicros: 1_000_000, currency: "EUR")
            try $0.deleteSecurityPrice(key: key, date: gone)
        }
        let deleted = PriceSeries.stored(try await series().prices)
        XCTAssertNil(deleted.first { $0.date == gone })
        _ = await model.loadMissingPrices(key: bitcoin)
        let after = PriceSeries.stored(try await series().prices)
        XCTAssertEqual(after.first { $0.date == day }?.priceMicros, 1_000_000)
        XCTAssertEqual(after.first { $0.date == gone }?.source, "service")
    }

    func testAllLoadedPricesCanBeDeletedAndLoadedAgain() async throws {
        _ = await model.loadMissingPrices(key: bitcoin)
        let key = bitcoin, stored = PriceSeries.stored(try await series().prices)
        let typed = stored[5].date, imported = stored[6].date
        let result = try await model.vaultOffMain {
            try $0.setSecurityPrice(key: key, date: typed, priceMicros: 1_000_000, currency: "EUR")
            _ = try $0.importPriceData(key: key, data: Data("Datum;Kurs;Währung\n\(imported);2,00;EUR\n".utf8), currency: nil, replacing: nil)
            let days = try $0.loadedPriceDays(key: key)
            return (days.count, try $0.deleteLoadedPrices(key: key, confirmed: days), try $0.loadedPriceDays(key: key).count)
        }
        let (asked, deleted, left) = try XCTUnwrap(result)
        XCTAssertEqual(asked, stored.count, "days under an imported or typed-in price count")
        XCTAssertEqual(Int(deleted), asked)
        XCTAssertEqual(left, 0)
        let kept = PriceSeries.stored(try await series().prices)
        XCTAssertEqual(kept.map(\.source), ["manual", "import"])
        _ = await model.loadMissingPrices(key: bitcoin)
        let again = PriceSeries.stored(try await series().prices)
        XCTAssertEqual(again.count, stored.count)
    }

    func testTheSummaryNamesWhatIsStillMissing() {
        func text(_ loaded: UInt32, _ remaining: UInt32, _ without: UInt32, _ error: String? = nil) -> String {
            AppModel.summary(MissingPricesLoad(loaded: loaded, remaining: remaining, withoutPrice: without, error: error))
        }
        XCTAssertFalse(text(5, 0, 0).contains("0"))
        XCTAssertTrue(text(40, 12, 0).contains("12"))
        XCTAssertTrue(text(40, 0, 7).contains("7"))
        XCTAssertTrue(text(0, 9, 0, "HTTP 429").contains("HTTP 429"))
    }

    func testOnlyAKnownTickerHasAPage() {
        XCTAssertEqual(PricePageLink.symbol(coin: bitcoin), "BTC-EUR")
        XCTAssertNil(PricePageLink.symbol(coin: "crypto:XYZ"), "may stand for another coin there")
        XCTAssertNil(model.ticker(for: "crypto:XYZ"))
    }

    func testTheOriginOfAPriceIsNamed() {
        let titles = ["service", "import", "manual"].compactMap { PriceSeries.title(source: $0) }
        XCTAssertEqual(Set(titles).count, 3)
    }
}
