import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Importing and correcting the prices of a security (made-up prices, public ISIN).
@MainActor
final class PriceImportTests: XCTestCase {
    private let isin = "DE0007164600"
    private let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))

    private func preview(_ csv: String) async throws -> PriceImportPreview {
        let isin = isin
        let loaded = try await model.vaultOffMain { try $0.previewPriceImport(key: isin, data: Data(csv.utf8), currency: nil) }
        return try XCTUnwrap(loaded)
    }

    private func importing(_ csv: String, replace: Bool = false) async throws -> PriceImportResult {
        let isin = isin
        let loaded = try await model.vaultOffMain {
            let data = Data(csv.utf8), removed = try $0.previewPriceImport(key: isin, data: data, currency: nil).notInFile
            return try $0.importPriceData(key: isin, data: data, currency: nil, replacing: replace ? removed : nil)
        }
        return try XCTUnwrap(loaded)
    }

    private func stored() async throws -> [SecurityPricePoint] {
        let isin = isin
        let loaded = try await model.vaultOffMain { PriceSeries.stored(try $0.securityPriceSeries(key: isin)) }
        return try XCTUnwrap(loaded)
    }

    private func summary() async throws -> String? {
        let isin = isin
        let loaded = try await model.vaultOffMain { try $0.importedPriceCoverage(key: isin) }
        return PriceSeries.importSummary(try XCTUnwrap(loaded))
    }

    private func draft(_ csv: String) async -> PriceImportDraft {
        let draft = PriceImportDraft()
        draft.open(isin, in: model.pinVault())
        await draft.show(.init(name: "kurse.csv", data: Data(csv.utf8))).value
        return draft
    }

    private let three = "Datum;Kurs;Währung\n02.01.2023;100,00;EUR\n03.01.2023;101,00;EUR\n04.01.2023;102,00;EUR\n"

    func testAFileIsAddedUnlessTheUserReplacesTheSeries() async throws {
        let first = PriceImportChoice(preview: try await preview(three))
        XCTAssertFalse(first.hasStored, "nothing imported yet: no question")
        XCTAssertTrue(first.canImport)
        let result = try await importing(three)
        XCTAssertTrue(PriceImportSheet.summary(result).contains("3"))

        let again = PriceImportChoice(preview: try await preview(three))
        XCTAssertTrue(again.changesNothing)
        XCTAssertFalse(again.canImport)

        // one day less, one price corrected
        let shorter = "Datum;Kurs;Währung\n02.01.2023;100,00;EUR\n03.01.2023;101,50;EUR\n"
        var choice = PriceImportChoice(preview: try await preview(shorter))
        XCTAssertTrue(choice.hasStored)
        XCTAssertFalse(choice.replaces)
        XCTAssertEqual(choice.removed, 0)
        choice.wantsReplace = true
        XCTAssertEqual(choice.removed, 1, "named before anything is deleted")
        XCTAssertTrue(choice.canImport)
        let replaced = try await importing(shorter, replace: choice.replaces)
        XCTAssertEqual(Int(replaced.removed), choice.removed)
        let days = try await stored().map(\.date)
        XCTAssertEqual(days, ["2023-01-02", "2023-01-03"])
    }

    func testFaultyRowsAreSkippedButCannotReplaceTheSeries() async throws {
        _ = try await importing(three)
        let faulty = "Datum;Kurs;Währung\n02.01.2023;100,00;EUR\n03.01.2023;abc;EUR\n05.01.2023;103,00;EUR\n"
        var choice = PriceImportChoice(preview: try await preview(faulty))
        XCTAssertEqual(choice.preview.issues.map(\.line), [3])
        XCTAssertTrue(choice.canImport)
        choice.wantsReplace = true
        XCTAssertTrue(choice.blockedByFaultyRows)
        XCTAssertFalse(choice.canImport)
    }

    func testPricesAfterASplitOnlyReplaceTheSeries() async throws {
        _ = try await importing(three)
        let split = "Datum;Kurs;Währung\n02.01.2023;25,00;EUR\n03.01.2023;25,25;EUR\n04.01.2023;25,50;EUR\n"
        let choice = PriceImportChoice(preview: try await preview(split))
        XCTAssertTrue(choice.mustReplace)
        XCTAssertTrue(choice.replaces, "without asking the user to pick it")
        XCTAssertTrue(choice.canImport)
    }

    func testAFileWithoutCurrencyOrPricesImportsNothing() async throws {
        let open = PriceImportChoice(preview: try await preview("Datum;Kurs\n02.01.2023;100,00\n"))
        XCTAssertTrue(open.preview.needsCurrency)
        XCTAssertFalse(open.canImport)
        XCTAssertFalse(open.isEmpty)
        let empty = PriceImportChoice(preview: try await preview("Datum;Kurs;Währung\n02.01.2023;;EUR\n"), wantsReplace: true)
        XCTAssertTrue(empty.isEmpty)
        XCTAssertFalse(empty.canImport)
    }

    func testAStoredPriceCanBeOverwrittenAndDeleted() async throws {
        _ = try await importing(three)
        let isin = isin
        try await model.vaultOffMain {
            try $0.setSecurityPrice(key: isin, date: "2023-01-03", priceMicros: 99_000_000, currency: "EUR")
            try $0.deleteSecurityPrice(key: isin, date: "2023-01-04")
        }
        let prices = try await stored()
        XCTAssertEqual(prices.map(\.priceMicros), [100_000_000, 99_000_000])
        XCTAssertEqual(prices.map(\.source), ["import", "manual"])
        let line = try await summary(), shown = try XCTUnwrap(line)
        XCTAssertTrue(shown.contains("2 ") && shown.contains(DateText.medium("2023-01-02")) && shown.contains("EUR"), shown)
        XCTAssertTrue(shown.contains(DateText.medium("2023-01-03")), "still imported under the typed-in price")
        XCTAssertEqual(StoredPricesSheet.matching(prices, "2023-01-03").count, 1)
        XCTAssertEqual(StoredPricesSheet.matching(prices, " ").count, 2)
    }

    func testTypedPrices() {
        let de = Locale(identifier: "de_DE"), en = Locale(identifier: "en_US")
        for (text, micros) in [("100", 100_000_000), ("100,5", 100_500_000), ("100.5", 100_500_000), ("1.234,56", 1_234_560_000),
                               ("1,234.56", 1_234_560_000), ("0,000012", 12), ("0.123", 123_000), ("1.234.567", 1_234_567_000_000)] as [(String, Int64)] {
            XCTAssertEqual(PriceSeries.parse(text, locale: de), micros, text)
        }
        XCTAssertEqual(PriceSeries.parse("1.234", locale: de), 1_234_000_000)
        XCTAssertEqual(PriceSeries.parse("1.234", locale: en), 1_234_000)
        for bad in ["", "0", "-5", "abc", "1,2,3", "1.23.456", "1,1234567", ",", ",5", "99999999999999"] { XCTAssertNil(PriceSeries.parse(bad, locale: de), bad) }
        for locale in [de, en, Locale(identifier: "ar_EG"), Locale(identifier: "de_CH")] {
            for micros in [12, 1_234_000, 1_234_560_000, 100_000_000, 1_000_000_000_000_000] as [Int64] {
                XCTAssertEqual(PriceSeries.parse(PriceSeries.editable(micros, locale: locale), locale: locale), micros)
            }
        }
    }

    func testSwissThousandsSeparators() {
        let ch = Locale(identifier: "de_CH")
        for (text, micros) in [("1'234.56", 1_234_560_000), ("1’234.56", 1_234_560_000), ("1'234", 1_234_000_000), ("1'234.567", 1_234_567_000),
                               ("1'234,5", 1_234_500_000), ("12'345'678.9", 12_345_678_900_000)] as [(String, Int64)] {
            XCTAssertEqual(PriceSeries.parse(text, locale: ch), micros, text)
        }
        XCTAssertEqual(PriceSeries.parse(Decimal(1234.5).formatted(.number.locale(ch)), locale: ch), 1_234_500_000, "as the system writes it")
        for bad in ["1'23", "1'23.45", "12'34.56", "1234'567", "1'234'56", "'234", "1'", "0'123", "1.234'567", "1'234.567.890", "1'234.5'6"] {
            XCTAssertNil(PriceSeries.parse(bad, locale: ch), bad)
        }
    }

    func testOnlyKnownCurrencyCodesCanBeTyped() {
        XCTAssertEqual(PriceImportDraft.currencyCode(typed: " cad "), "CAD")
        for unknown in ["ZZZ", "UER", "XXX", "GBX", "", "CA", "12x"] { XCTAssertNil(PriceImportDraft.currencyCode(typed: unknown), unknown) }
        XCTAssertEqual(OfflineAccountOptions.currency(picked: OfflineAccountOptions.otherTag, typed: "zzz"), "ZZZ", "offline accounts are unchanged")
    }

    #if os(macOS)
    /// A pasteboard of its own: the tests never touch the user's clipboard.
    private func pasting(_ text: String?) -> Data? {
        let board = NSPasteboard(name: .init("de.girocrab.tests.\(UUID().uuidString)"))
        defer { board.releaseGlobally() }
        board.clearContents()
        if let text { board.setString(text, forType: .string) }
        return PriceImportSheet.pasted(PriceImportSheet.clipboardText(board))
    }

    func testPastedTextIsReadLikeAFile() async throws {
        let csv = String(decoding: try XCTUnwrap(pasting(three)), as: UTF8.self)
        let fromCSV = try await preview(csv)
        XCTAssertEqual(fromCSV.newPrices, 3)
        XCTAssertFalse(fromCSV.isJson)

        // as the browser shows it: one line, or indented by its JSON view
        let answer = #"{"chart":{"result":[{"meta":{"currency":"EUR","symbol":"SAP.DE","exchangeTimezoneName":"Europe/Berlin","dataGranularity":"1d"},"timestamp":[1672646400,1672732800],"indicators":{"quote":[{"close":[100.0,101.5]}]}}],"error":null}}"#
        let indented = try JSONSerialization.data(withJSONObject: JSONSerialization.jsonObject(with: Data(answer.utf8)), options: .prettyPrinted)
        for text in [answer, "\n" + String(decoding: indented, as: UTF8.self) + "\n"] {
            let p = try await preview(String(decoding: try XCTUnwrap(pasting(text)), as: UTF8.self))
            XCTAssertTrue(p.isJson)
            XCTAssertEqual(p.newPrices, 2)
            XCTAssertEqual(p.fileSymbol, "SAP.DE")
        }
    }

    func testAnEmptyOrUnusableClipboardImportsNothing() async throws {
        XCTAssertNil(pasting(nil))
        XCTAssertNil(pasting(" \n\t"))
        for text in ["Nur ein Satz.", #"{"a":1}"#, #"{"chart":"#] {
            let pasted = String(decoding: try XCTUnwrap(pasting(text)), as: UTF8.self)
            do {
                _ = try await preview(pasted)
                XCTFail("accepted: \(text)")
            } catch CoreError.InvalidInput(let reason) {
                XCTAssertFalse(reason.isEmpty)
            }
        }
    }
    #endif

    func testThePageOfASecurityIsOfferedOnceItHasASymbol() async throws {
        let assets = try await model.vaultOffMain { vault in try vault.listAccounts().flatMap { try vault.classifiedAssets(accountId: $0.id) } }
        let positions = DepotPosition.make(try XCTUnwrap(assets))
        let sap = try XCTUnwrap(positions.first { $0.holding.isin == isin })
        XCTAssertEqual(SecurityPageMenuItem.url(sap, model: model)?.absoluteString, "https://finance.yahoo.com/quote/SAP.DE/",
                       "the demo has one to try")
        let other = try XCTUnwrap(positions.first { !$0.holding.isin.isEmpty && model.ticker(for: $0.holding.isin) == nil })
        XCTAssertNil(SecurityPageMenuItem.url(other, model: model))
        let otherIsin = other.holding.isin
        try await model.vaultOffMain { _ = try $0.setSecuritySymbol(isin: otherIsin, symbol: "AAPL") }
        model.reloadSecuritySymbols()
        XCTAssertEqual(SecurityPageMenuItem.url(other, model: model)?.absoluteString, "https://finance.yahoo.com/quote/AAPL/")
        // a coin has no ISIN: its ticker is enough
        let bitcoin = try XCTUnwrap(positions.first { $0.asset.classification.securityKey == "crypto:BTC" })
        XCTAssertEqual(SecurityPageMenuItem.url(bitcoin, model: model)?.absoluteString, "https://finance.yahoo.com/quote/BTC-EUR/")
    }

    func testThePricePageCoversThePositionWithTheShortestRange() async throws {
        func years(_ start: String?, _ today: String = "2026-12-20") throws -> Int {
            PricePageLink.years(since: start, today: try XCTUnwrap(DateText.parseISODay(today)))
        }
        for (start, expected) in [("2026-12-20", 1), ("2027-01-01", 1), ("2026-06-01", 1), ("2025-12-20", 1), ("2025-12-19", 2), ("2024-12-20", 2),
                                  ("2024-05-20", 5), ("2021-12-20", 5), ("2021-12-19", 10), ("2016-12-20", 10), ("2016-12-19", 30), ("1980-01-01", 30)] {
            XCTAssertEqual(try years(start), expected, start)
        }
        XCTAssertEqual(try years(nil), 1)
        XCTAssertEqual(try years("kein Datum"), 1)
        // a leap day: bought on it, and looked at on it
        XCTAssertEqual(try years("2024-02-29", "2025-02-28"), 1)
        XCTAssertEqual(try years("2024-02-29", "2025-03-01"), 2)
        XCTAssertEqual(try years("2027-02-28", "2028-02-29"), 1)
        XCTAssertEqual(try years("2027-02-27", "2028-02-29"), 2)
    }

    func testTheUserMayAskForTheMostYearsInstead() async throws {
        let isin = isin
        let start = try await model.vaultOffMain { try $0.securityHistoryStart(key: isin) }
        XCTAssertNotNil(start ?? nil, "the demo bought it")
        let today = try XCTUnwrap(DateText.parseISODay("2026-12-20"))
        var range = PricePageRange(start: "2023-03-03", today: today)
        XCTAssertTrue(range.offersChoice)
        XCTAssertEqual(PricePageLink.dailyPrices(symbol: "SAP.DE", years: range.years)?.query(), "range=5y&interval=1d")
        range.most = true
        XCTAssertEqual(PricePageLink.dailyPrices(symbol: "SAP.DE", years: range.years)?.query(), "range=30y&interval=1d")
        XCTAssertFalse(PricePageRange(start: "2010-01-01", today: today).offersChoice, "both would be the same")
        XCTAssertEqual(PricePageRange(start: nil, today: today).years, 1)
    }

    func testAllImportedPricesCanBeDeletedAtOnce() async throws {
        _ = try await importing(three)
        let isin = isin
        let days = try await model.vaultOffMain {
            try $0.setSecurityPrice(key: isin, date: "2023-01-03", priceMicros: 99_000_000, currency: "EUR")
            let before = try $0.importedPriceDays(key: isin)
            return try (before.count, $0.deleteImportedPrices(key: isin, confirmed: before), $0.importedPriceDays(key: isin).count)
        }
        XCTAssertEqual(days?.0, 3, "the day under the typed-in price counts")
        XCTAssertEqual(days?.1, 3)
        XCTAssertEqual(days?.2, 0)
        let left = try await stored()
        XCTAssertEqual(left.map(\.source), ["manual"])
        let line = try await summary()
        XCTAssertNil(line)
    }

    func testOnlyTheNewestCurrencyGetsAPreview() async throws {
        let draft = await draft("Datum;Kurs\n02.01.2023;100,00\n")
        XCTAssertTrue(draft.asksCurrency)
        await draft.pick(currency: "EUR").value
        XCTAssertEqual(draft.choice?.canImport, true)
        let first = draft.pick(currency: "USD"), second = draft.pick(currency: "CHF")
        XCTAssertNil(draft.choice, "the preview in EUR is gone at once")
        XCTAssertTrue(draft.loading)
        let early = await draft.save()
        XCTAssertNil(early, "nothing to import while the preview is read")
        await first.value
        XCTAssertNotEqual(draft.choice?.preview.currencies, ["USD"])
        await second.value
        XCTAssertFalse(draft.busy)
        XCTAssertEqual(draft.choice?.preview.currencies, ["CHF"])
        let saved = await draft.save()
        XCTAssertEqual(saved?.imported, 1)
        let currencies = try await stored().map(\.currency)
        XCTAssertEqual(currencies, ["CHF"])
        // one the list does not offer
        await draft.pick(currency: "CAD").value
        XCTAssertEqual(draft.choice?.preview.currencies, ["CAD"])
        XCTAssertEqual(draft.choice?.canImport, true)
    }

    func testAReplacementOfOtherDaysThanConfirmedShowsANewPreview() async throws {
        _ = try await importing(three)
        let draft = await draft("Datum;Kurs;Währung\n02.01.2023;100,00;EUR\n03.01.2023;101,00;EUR\n")
        draft.choice?.wantsReplace = true
        XCTAssertEqual(draft.choice?.removed, 1)
        // meanwhile another day is imported
        _ = try await importing("Datum;Kurs;Währung\n05.01.2023;103,00;EUR\n")
        let refused = await draft.save()
        XCTAssertNil(refused)
        XCTAssertNotNil(draft.error)
        XCTAssertEqual(draft.choice?.removed, 2, "the new number, still to be confirmed")
        let kept = try await stored().count
        XCTAssertEqual(kept, 4, "nothing written")
        let saved = await draft.save()
        XCTAssertEqual(saved?.removed, 2)
        XCTAssertNil(draft.error)
    }

    func testOtherDataDropsThePreviewAndARunningRequest() async {
        let draft = await draft(three)
        XCTAssertNotNil(draft.choice)
        let running = draft.show(.init(name: "a.csv", data: Data(three.utf8)))
        draft.show(nil)
        await running.value
        XCTAssertNil(draft.choice)
        XCTAssertFalse(draft.busy)
    }

    func testThePricePageLinkCarriesOnlyASymbol() {
        XCTAssertEqual(PricePageLink.dailyPrices(symbol: "4I1.DE", years: 5)?.absoluteString,
                       "https://query1.finance.yahoo.com/v8/finance/chart/4I1.DE?range=5y&interval=1d")
        XCTAssertEqual(PricePageLink.dailyPrices(symbol: "^GDAXI", years: 1)?.path(percentEncoded: true), "/v8/finance/chart/%5EGDAXI")
        for bad in ["", "a b", "X?y=1", "A/../B", "sap.de"] {
            XCTAssertNil(PricePageLink.dailyPrices(symbol: bad, years: 1), bad)
            XCTAssertNil(PricePageLink.security(symbol: bad), bad)
        }
    }

    func testEverySecurityOpensThePriceHistoryAlsoWithoutAnyPrice() async throws {
        let assets = try await model.vaultOffMain { vault in try vault.listAccounts().flatMap { try vault.classifiedAssets(accountId: $0.id) } }
        let positions = DepotPosition.make(try XCTUnwrap(assets))
        XCTAssertTrue(positions.contains { $0.holding.isin.isEmpty && !$0.isOwnItem }, "the demo holds crypto without an ISIN")
        for p in positions {
            XCTAssertEqual(PriceHistoryRequest(position: p, accounts: []) == nil, p.isOwnItem, p.displayName)
        }
    }
}
