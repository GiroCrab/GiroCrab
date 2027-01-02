import SwiftUI
import XCTest
@testable import GiroCrabUI
import GiroCrabCore

/// The figures beside the value chart of the depot, the Sachwerte account and Vermögen › Wertpapiere.
@MainActor
final class DepotFigureRowTests: XCTestCase {
    private func asset(_ name: String, cost: Int64) -> ClassifiedAsset {
        let holding = Holding(isin: name, wkn: "", name: name, quantity: 10, currentPriceCents: 10_000, purchasePriceCents: cost,
                              valueCents: 100_000, prevDayValueCents: nil, profitLossPurchaseCents: nil)
        return ClassifiedAsset(holding: holding, classification: AssetClassification(
            securityKey: name, assetClass: .equity, assetClassSource: .rule, instrument: .unclassified, instrumentSource: .unknown),
            assetItemId: nil)
    }

    private func activity(_ id: Int64, _ direction: SecurityDirection, value: Int64, fees: Int64 = 0, taxes: Int64 = 0,
                          currency: String = "EUR") -> SecurityTransaction {
        SecurityTransaction(id: id, accountId: 1, externalId: "e\(id)", bookingDate: "2026-03-01", settlementDate: "", isin: "IE0001",
                            wkn: "", name: "Test ETF", direction: direction, quantity: 1, priceCents: value, currency: currency,
                            valueCents: value, feesCents: fees, taxesCents: taxes, accruedInterestCents: 0, fxRate: nil,
                            bookingText: "", cashTransactionId: nil)
    }

    private func figures(_ transactions: [SecurityTransaction]) -> [DepotMetricTile] {
        DepotKPIs.securities(assets: [asset("A", cost: 8_000), asset("B", cost: 0)], transactions: transactions, currency: "EUR",
                             periodTitle: "2026", from: nil, to: nil)
    }

    private var full: [DepotMetricTile] {
        figures([activity(1, .dividend, value: 45_500, taxes: 1_200), activity(2, .buy, value: 9_000, fees: 700),
                 activity(3, .dividend, value: 100, currency: "USD")])
    }

    func testFeesAndTaxesStandBehindTheInfoButtonNotInTheRow() throws {
        XCTAssertEqual(full[3].value, Money.format(-700, currency: "EUR"))
        XCTAssertEqual(full[4].value, Money.format(-1_200, currency: "EUR"))
        let row = try DrawnContent(DepotFigureRow(figures: full).frame(width: 900))
        let info = DepotFigureInfo(figures: full)
        let shown = try DrawnContent(info)
        let hidden = try DrawnContent(info.environment(\.reportRedaction, .amounts))
        for figure in full[3...4] {
            let value = try XCTUnwrap(figure.value)
            XCTAssertFalse(row.contains(value), row.text)
            XCTAssertTrue(shown.contains(value), shown.text)
            XCTAssertFalse(hidden.contains(value), hidden.text)
        }
    }

    func testDistributionsAreNetAsInTheirTabAndTheDeductionIsExplained() {
        let deducted = String(localized: "Abzüge der Ausschüttungen sind bei Gebühren und Steuern mitgezählt")
        XCTAssertEqual(full[2].value, Money.format(45_500 - 1_200, currency: "EUR"))
        XCTAssertTrue(full[4].note?.contains(deducted) == true)
        let untaxed = figures([activity(1, .dividend, value: 45_500), activity(2, .buy, value: 9_000, fees: 700)])
        XCTAssertFalse(untaxed[4].note?.contains(deducted) == true, "nothing was deducted")
    }

    func testOneLineSaysWhatTheFiguresLeaveOut() throws {
        let note = try XCTUnwrap(DepotFigures.note(full))
        for part in [String(localized: "für \(1) von \(2) Positionen"), String(localized: "Keine Vortagswerte geliefert"),
                     String(localized: "\(1) in Fremdwährung nicht enthalten")] {
            XCTAssertTrue(note.contains(part), note)
        }
        XCTAssertFalse(note.contains(String(localized: "Gebühren")), "fees and taxes are explained behind the info button")
        XCTAssertNil(DepotFigures.note([DepotMetricTile(title: "Ausschüttungen", value: "1 €", detail: nil, tint: .text, help: "")]))
    }

    func testDistributionsAreAColumnLikeTheOthersWithTheirPaymentsAndExplainThePeriod() throws {
        let row = try DrawnContent(DepotFigureRow(figures: full).frame(width: 900))
        XCTAssertEqual(full[2].detail, "\(String(localized: "netto")) · \(DistributionsView.payments(1))", "the payment in dollars is not in the sum")
        let value = try row.frame(of: try XCTUnwrap(full[2].value)), first = try row.frame(of: try XCTUnwrap(full[0].value))
        XCTAssertEqual(value.midY, first.midY, accuracy: 1)
        XCTAssertEqual(value.minX, try row.frame(of: String(localized: full[2].title)).minX, accuracy: 3, "title above its value")
        XCTAssertFalse(row.contains("2026"), row.text)
        XCTAssertTrue(full[2].help.contains("2026"), full[2].help)
    }

    func testTheSachwerteShowTheirFourFiguresInTheSameRow() throws {
        let gain = HoldingFigures.Gain(cents: 2_000, costCents: 8_000, reported: false)
        let tangibles = DepotKPIs.tangibles(valueCents: 510_000, count: 2, gains: [nil, gain],
                                            days: [HoldingFigures.Day(cents: 100, previousValueCents: 9_900)], automaticCount: 1,
                                            largest: ("Haus", 500_000), currency: "EUR")
        let row = try DrawnContent(DepotFigureRow(figures: tangibles).frame(width: 900))
        let info = try DrawnContent(DepotFigureInfo(figures: tangibles))
        let first = try row.frame(of: try XCTUnwrap(tangibles[0].value))
        for figure in tangibles {
            XCTAssertEqual(try row.frame(of: try XCTUnwrap(figure.value)).midY, first.midY, accuracy: 1)
            XCTAssertTrue(row.contains(String(localized: figure.title)), row.text)
            XCTAssertTrue(DepotFigures.help(tangibles).contains(figure.help))
        }
        XCTAssertTrue(row.contains("Haus"), row.text)
        XCTAssertTrue(info.contains(String(localized: "Aktueller Bestand zum Vortag")), info.text)
    }

    func testControlsNeedNoRowOfTheirOwn() throws {
        let row = DepotFigureRow(figures: full) { Text(verbatim: "Knopf") }
        let wide = try DrawnContent(row.frame(width: 1000))
        let button = try wide.frame(of: "Knopf"), title = try wide.frame(of: String(localized: full[0].title))
        XCTAssertEqual(button.midY, title.midY, accuracy: 6)
        XCTAssertTrue(try DrawnContent(row.frame(width: 330)).contains("Knopf"), "never lost in a narrow window")
    }

    func testAForeignPurchaseIsNoMissingDistribution() {
        let bought = figures([activity(1, .dividend, value: 45_500), activity(2, .buy, value: 9_000, currency: "USD")])
        XCTAssertNil(bought[2].note)
        XCTAssertTrue(bought[3].note?.contains(String(localized: "\(1) in Fremdwährung nicht enthalten")) == true, "its fees are left out")
    }

    func testWithoutActivitiesThePeriodFiguresAreMissingNotZero() throws {
        let none = figures([])
        XCTAssertTrue(none.filter(\.ofPeriod).allSatisfy { $0.value == nil })
        XCTAssertTrue(try XCTUnwrap(DepotFigures.note(none)).contains(String(localized: "Keine Aktivitäten im Zeitraum erfasst")))
    }

    func testANarrowRowWrapsInsteadOfCuttingAmounts() throws {
        for width in [330.0, 480, 640] {
            let drawn = try DrawnContent(DepotFigureRow(figures: full).frame(width: width))
            for figure in full.prefix(3) { XCTAssertTrue(drawn.contains(figure.value ?? "–"), "\(width): \(drawn.text)") }
        }
    }

    func testHiddenAmountsAreNotDrawn() throws {
        let amount = try XCTUnwrap(full[2].value)
        let hidden = try DrawnContent(DepotFigureRow(figures: full).frame(width: 900).environment(\.reportRedaction, .amounts))
        XCTAssertFalse(hidden.contains(amount), hidden.text)
        XCTAssertTrue(hidden.contains(String(localized: full[2].title)), hidden.text)
    }
}
