import Foundation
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

    /// The bar width menu resolves „Auto“ from the same days the depot bars are drawn from
    /// (`StreamHeaderCard.barDayCount`), not from the booking balance history.
    @MainActor @Test func theMenuResolvesAutoFromTheDrawnDays() {
        // three years of weekly valuations: monthly bars
        let points = stride(from: 0, to: 3 * 365, by: 7).compactMap { offset -> DepotValuePoint? in
            guard let day = Calendar.current.date(byAdding: .day, value: offset, to: DateText.parseISODay("2023-01-02")!) else { return nil }
            return Self.point(DateText.iso(day), Int64(10_000 + offset))
        }
        let drawn = DepotGroupChart.dailyValues(points)
        let drawnUnit = BalanceBarUnit.automatic.resolved(dayCount: drawn.count) // what BalanceChart draws
        #expect(drawnUnit == .month)

        // a short, flat booking history would have said „days“
        let menu = StreamHeaderCard.barDayCount(depotFolder: true, historyCount: 30, depotDays: drawn.count)
        #expect(menu.map { BalanceBarUnit.automatic.resolved(dayCount: $0) } == drawnUnit)
    }

    /// While a depot folder draws no bars yet (loading, error) the menu names no width.
    @MainActor @Test func noBarsYetMeansNoResolvedWidth() {
        #expect(StreamHeaderCard.barDayCount(depotFolder: true, historyCount: 400, depotDays: nil) == nil)
        #expect(StreamHeaderCard.barDayCount(depotFolder: false, historyCount: 400, depotDays: nil) == 400)
    }
}
