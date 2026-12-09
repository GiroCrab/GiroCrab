import XCTest
import GiroCrabCore
@testable import GiroCrabUI

#if os(macOS)

@MainActor
final class DepotCoverageTests: XCTestCase {
    private func depot(first: String, last: String, today: String) -> DepotCoverage {
        DepotCoverage(accountId: 1, name: "D", currency: "EUR", crypto: false, balanceOnly: false, today: today,
                      firstDate: first, lastDate: last, stale: false, spans: [], gaps: [], sources: [],
                      foreignCurrencies: [], positions: [], heldWithoutHistory: [])
    }

    func testAxisRunsFromTheEarliestFirstDayToToday() throws {
        let a = depot(first: "2026-01-01", last: "2026-12-06", today: "2026-12-06")
        let b = depot(first: "2026-07-01", last: "2026-12-06", today: "2026-12-06")
        let axis = try XCTUnwrap(CoverageAxis([a, b]))
        XCTAssertEqual(axis.startText, "2026-01-01")
        XCTAssertEqual(axis.endText, "2026-12-06")
        XCTAssertEqual(axis.fraction("2026-01-01"), 0, accuracy: 0.0001)
        XCTAssertEqual(axis.fraction("2026-12-06"), 1, accuracy: 0.0001)
        XCTAssertGreaterThan(axis.fraction("2026-07-01"), 0.4)
        XCTAssertLessThan(axis.fraction("2026-07-01"), 0.6)
        // outside the axis: clamped; unparsable: 0
        XCTAssertEqual(axis.fraction("2025-01-01"), 0)
        XCTAssertEqual(axis.fraction("x"), 0)
    }

    func testNoAxisWithoutAnyHistory() {
        XCTAssertNil(CoverageAxis([depot(first: "", last: "", today: "2026-12-06")]))
        XCTAssertNil(CoverageAxis([]))
    }

    func testSummaryNamesTheCasesApartFromGaps() {
        var d = depot(first: "2026-01-01", last: "2026-12-06", today: "2026-12-06")
        d.balanceOnly = true
        XCTAssertEqual(DepotCoverageText.summary(d), String(localized: "Nur der gemeldete Saldo, kein Verlauf"))
        XCTAssertEqual(DepotCoverageText.gapCount(1), String(localized: "1 Lücke"))
    }

    func testCalculatedSourceHasItsOwnTitleAndSingularGap() {
        XCTAssertEqual(DepotCoverageText.sourceTitle("prices"), String(localized: "Berechnet"))
        let gap = DepotGapInfo(CoverageGap(from: "2026-09-01", to: "2026-09-01", missingDays: 1), crypto: true)
        XCTAssertTrue(DepotCoverageText.gap(gap).hasSuffix(String(localized: "1 Tag fehlt")))
    }

    func testCalculatedSourceExplainsTheCalculationNotOverlaps() {
        let s = SourceCoverage(source: "prices", firstDate: "2026-09-01", lastDate: "2026-09-13", days: 13,
                               assumedDays: 2, overlapDays: 4, spans: [], gaps: [])
        let detail = DepotCoverageText.sourceDetail(s)
        XCTAssertEqual(detail, String(localized: "\(13) Tage · Tageskurs × heutige Menge"))
        XCTAssertFalse(detail.contains(String(localized: "\(4) auch im Abruf")))
        XCTAssertFalse(detail.contains(String(localized: "\(2) mit dem Abruftag als Datum angenommen")))
        // the same counts on a fetched source do name them
        var fetched = s
        fetched.source = "fetch"
        XCTAssertTrue(DepotCoverageText.sourceDetail(fetched).contains(String(localized: "\(4) auch im Import")))
    }

    func testAxisStartsAtAPositionThatBeginsBeforeTheFirstTotal() throws {
        var d = depot(first: "2026-07-01", last: "2026-12-06", today: "2026-12-06")
        d.positions = [PositionCoverage(position: "X", name: "X", currency: "EUR", foreignCurrency: false, held: true,
                                        sold: false, firstDate: "2026-03-01", lastDate: "2026-12-06", days: 10, stale: false,
                                        spans: [], gaps: [])]
        XCTAssertEqual(try XCTUnwrap(CoverageAxis([d])).startText, "2026-03-01")
        // a depot with positions only (no total yet) still has an axis
        var p = depot(first: "", last: "", today: "2026-12-06")
        p.positions = d.positions
        XCTAssertEqual(try XCTUnwrap(CoverageAxis([p])).startText, "2026-03-01")
    }

    func testAMarkOnTheLastAxisDayStaysInsideTheLine() {
        let end = CoverageTimeline.mark(1, 1, width: 200, minWidth: 3)
        XCTAssertEqual(end.width, 3)
        XCTAssertEqual(end.x, 197)
        // interior spans keep their place
        let inner = CoverageTimeline.mark(0.25, 0.5, width: 200, minWidth: 3)
        XCTAssertEqual(inner.x, 50)
        XCTAssertEqual(inner.width, 50)
        // a line narrower than the minimum
        XCTAssertEqual(CoverageTimeline.mark(1, 1, width: 2, minWidth: 3).x, 0)
    }

    func testCoverageDepotsIncludeForeignCurrencyDepots() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let base = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage && $0.archivedUnix == nil })
        var usd = base
        usd.id = 9_001
        usd.currency = "USD"
        var archived = base
        archived.id = 9_002
        archived.archivedUnix = 1
        let ids = WealthSummary.coverageDepotIds([base, usd, archived], tangibleIds: [])
        XCTAssertEqual(ids, [base.id, 9_001])
        // the money totals still leave the foreign currency out
        XCTAssertEqual(WealthSummary(accounts: [usd]).depots, [])
        XCTAssertEqual(WealthSummary.coverageDepotIds([base], tangibleIds: [base.id]), [])
    }

    func testDemoCoverageComesFromTheCore() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let all = try await model.vaultOffMain { try $0.depotHistoryCoverage(accountIds: []) } ?? []
        let krypto = try XCTUnwrap(all.first { $0.crypto })
        XCTAssertFalse(krypto.gaps.isEmpty)
        XCTAssertEqual(krypto.sources.map(\.source), ["fetch", "import"])
        XCTAssertTrue(all.contains { !$0.heldWithoutHistory.isEmpty })
    }
}
#endif
