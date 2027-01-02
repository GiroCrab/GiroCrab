import SwiftUI
import XCTest
@testable import GiroCrabUI
import GiroCrabCore

/// The "Wertverlauf" card of the depot, the Sachwerte account and Vermögen › Wertpapiere.
@MainActor
final class AssetValueChartTests: XCTestCase {
    private let points = [
        DepotValuePoint(date: "2026-01-01", valueCents: 100_000, coveredDepots: 1, totalDepots: 1, coverageChanged: false),
        DepotValuePoint(date: "2026-03-01", valueCents: 123_400, coveredDepots: 1, totalDepots: 1, coverageChanged: false),
    ]
    /// The capsule's text; no axis value of this series reads like it.
    private let endLabel = DepotValueChart.wholeAmount(1_234, currency: "EUR")

    private func card(_ content: AssetValueChart.Content, hiding redaction: ReportRedaction = []) throws -> DrawnContent {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        return try DrawnContent(AssetValueChart(content: content).environment(model).frame(width: 800).environment(\.reportRedaction, redaction))
    }

    func testAPeriodUpToTodayDoesNotRepeatTheValueOfTheBand() throws {
        let open = try card(.depot(points, from: nil, to: nil))
        XCTAssertTrue(open.contains(Money.signed(23_400, currency: "EUR")), open.text)
        XCTAssertFalse(open.contains(endLabel), open.text)

        let past = try card(.depot(points, from: "2026-01-01", to: "2026-03-01"))
        XCTAssertTrue(past.contains(endLabel), "a past period names its last value: \(past.text)")
    }

    /// The width of an iPhone: the change wraps, no amount ends in "…".
    func testANarrowBarNeverCutsTheChange() throws {
        let long = [DepotValuePoint(date: "2026-01-01", valueCents: 5_000, coveredDepots: 1, totalDepots: 1, coverageChanged: false),
                    DepotValuePoint(date: "2026-03-01", valueCents: 2_287_500, coveredDepots: 1, totalDepots: 1, coverageChanged: false)]
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let card = try DrawnContent(AssetValueChart(content: .depot(long, from: nil, to: nil)).environment(model).frame(width: 340))
        XCTAssertTrue(card.contains(Money.signed(2_282_500, currency: "EUR")), card.text)
        XCTAssertTrue(card.contains(DepotFormat.percent(45_650, signed: true, digits: 1)), card.text)
    }

    func testOnlyAPastEndCountsAsPast() throws {
        let today = try XCTUnwrap(DateText.parseISODay("2026-12-29"))
        XCTAssertFalse(AssetValueChart.endsInPast(nil, today: today))
        XCTAssertFalse(AssetValueChart.endsInPast("2026-12-29", today: today))
        XCTAssertFalse(AssetValueChart.endsInPast("2026-12-31", today: today), "the running year")
        XCTAssertTrue(AssetValueChart.endsInPast("2026-12-28", today: today))
    }

    /// The chart of a depot folder in the booking list.
    func testTheChartAloneNamesItsLastValue() throws {
        let chart = try DrawnContent(DepotValueChart(points: points, currency: "EUR", period: nil).frame(width: 600, height: 140))
        XCTAssertTrue(chart.contains(endLabel), chart.text)
    }

    func testWithoutALineTheBarSaysWhy() throws {
        // names no amount: readable with hidden amounts too
        let empty = try card(.depot([], from: nil, to: nil), hiding: .amounts)
        XCTAssertTrue(empty.contains(String(localized: "Keine Bewertungen im gewählten Zeitraum")), empty.text)
        let single = try card(.depot([points[0]], from: nil, to: nil))
        XCTAssertTrue(single.contains(Money.format(100_000, currency: "EUR")), single.text)
        let hidden = try card(.depot([points[0]], from: nil, to: nil), hiding: .amounts)
        XCTAssertFalse(hidden.contains(Money.format(100_000, currency: "EUR")), hidden.text)
    }

    /// What one row frees goes to the curve: the card does not grow, and the curve never gets lower than elsewhere.
    func testTheCurveTakesOnlyTheHeightTheBarLeaves() throws {
        func size(bar: CGFloat) throws -> CGFloat {
            try DrawnContent(ValueChartLayout(chartHeight: 140, total: 193) {
                Color.clear.frame(height: bar)
                Color.clear
            }.frame(width: 400)).size.height
        }
        XCTAssertEqual(try size(bar: 24), 193, accuracy: 0.5)
        XCTAssertEqual(try size(bar: 30), 193, accuracy: 0.5)
        XCTAssertEqual(try size(bar: 60), 60 + 8 + 140, accuracy: 0.5, "two rows: the curve keeps its height")
    }
}
