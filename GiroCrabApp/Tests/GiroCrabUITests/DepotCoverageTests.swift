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

    func testSingularGap() {
        let gap = DepotGapInfo(CoverageGap(from: "2026-09-01", to: "2026-09-01", missingDays: 1), crypto: true)
        XCTAssertTrue(DepotCoverageText.gap(gap).hasSuffix(String(localized: "1 Tag fehlt")))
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
