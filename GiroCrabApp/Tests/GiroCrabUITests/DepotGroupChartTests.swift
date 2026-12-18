import Testing
@testable import GiroCrabUI
import GiroCrabCore

/// Day values behind the bars of a folder of only depots (`DepotGroupChart.dailyValues`).
@Suite struct DepotGroupChartTests {
    private static func point(_ date: String, _ cents: Int64, covered: UInt32 = 1) -> DepotValuePoint {
        DepotValuePoint(date: date, valueCents: cents, coveredDepots: covered, totalDepots: 1, coverageChanged: false)
    }

    @Test func aValueHoldsUntilTheNextValuation() {
        let days = DepotGroupChart.dailyValues([Self.point("2026-03-01", 100), Self.point("2026-03-04", 160)])
        #expect(days.map(\.date) == ["2026-03-01", "2026-03-02", "2026-03-03", "2026-03-04"])
        #expect(days.map(\.balanceCents) == [100, 100, 100, 160])
    }

    @Test func daysWithoutAnyKnownValueAreLeftOutNotCountedAsZero() {
        let days = DepotGroupChart.dailyValues([
            Self.point("2026-03-01", 100),
            Self.point("2026-03-02", 0, covered: 0),
            Self.point("2026-03-04", 200),
        ])
        #expect(days.map(\.date) == ["2026-03-01", "2026-03-04"])
        #expect(!days.contains { $0.balanceCents == 0 })
    }

    @Test func noPointsGiveNoDays() {
        #expect(DepotGroupChart.dailyValues([]).isEmpty)
    }
}
