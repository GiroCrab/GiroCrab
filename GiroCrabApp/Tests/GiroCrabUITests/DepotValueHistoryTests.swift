import Testing
@testable import GiroCrabUI
import GiroCrabCore

@Suite struct DepotValueHistoryTests {
    private static func point(_ date: String, _ cents: Int64, covered: UInt32 = 1, total: UInt32 = 1) -> DepotValuePoint {
        DepotValuePoint(date: date, valueCents: cents, coveredDepots: covered, totalDepots: total)
    }

    private static let all = [point("2026-03-01", 100), point("2026-03-05", 120), point("2026-03-09", 90), point("2026-03-12", 130)]

    @Test func anOpenPeriodKeepsEveryPointInOrder() {
        let shown = DepotValueHistory.points(Self.all, from: nil, to: nil)
        #expect(shown.map(\.date) == ["2026-03-01", "2026-03-05", "2026-03-09", "2026-03-12"])
        #expect(shown.map(\.valueCents) == [100, 120, 90, 130])
    }

    @Test func thePeriodCutsAtBothEndsInclusively() {
        let shown = DepotValueHistory.points(Self.all, from: "2026-03-05", to: "2026-03-09")
        #expect(shown.map(\.date) == ["2026-03-05", "2026-03-09"])
    }

    @Test func aPeriodBeforeTheFirstValueShowsNothingInsteadOfInventingOne() {
        #expect(DepotValueHistory.points(Self.all, from: "2026-02-01", to: "2026-02-28").isEmpty)
        #expect(DepotValueHistory.points([], from: nil, to: nil).isEmpty)
    }

    @Test func aHalfOpenPeriodWorks() {
        #expect(DepotValueHistory.points(Self.all, from: "2026-03-09", to: nil).count == 2)
        #expect(DepotValueHistory.points(Self.all, from: nil, to: "2026-03-01").count == 1)
    }

    @Test func theLineBreaksWhereAnotherDepotJoinsAndOnlyTheEarlierStretchIsPartial() {
        let points = [
            Self.point("2026-03-01", 100, covered: 1, total: 2), Self.point("2026-03-02", 110, covered: 1, total: 2),
            Self.point("2026-03-03", 250, covered: 2, total: 2), Self.point("2026-03-04", 255, covered: 2, total: 2),
        ]
        let segments = DepotValueHistory.segments(points)
        #expect(segments.count == 2)
        #expect(segments.map(\.isPartial) == [true, false])
        #expect(segments[0].points.map(\.date) == ["2026-03-01", "2026-03-02"])
        #expect(segments[1].points.map(\.date) == ["2026-03-03", "2026-03-04"])
    }

    @Test func aFullyCoveredLineIsOneSolidSegmentWithoutNote() {
        let segments = DepotValueHistory.segments(Self.all)
        #expect(segments.count == 1)
        #expect(segments[0].isPartial == false)
        #expect(DepotValueHistory.coverageNote(Self.all) == nil)
    }

    @Test func theNoteNamesTheLowestCoverageOfThePeriod() {
        let points = [
            Self.point("2026-03-01", 10, covered: 1, total: 3), Self.point("2026-03-02", 20, covered: 2, total: 3),
            Self.point("2026-03-03", 30, covered: 3, total: 3),
        ]
        let note = DepotValueHistory.coverageNote(points)
        #expect(note?.contains("1") == true && note?.contains("3") == true)
        // the partial days cut away: no note
        #expect(DepotValueHistory.coverageNote(DepotValueHistory.points(points, from: "2026-03-03", to: nil)) == nil)
    }

    @Test func theValueOnADayIsTheLastPointUpToIt() {
        #expect(DepotValueHistory.value(on: "2026-03-07", in: Self.all)?.valueCents == 120)
        #expect(DepotValueHistory.value(on: "2026-03-09", in: Self.all)?.valueCents == 90)
        #expect(DepotValueHistory.value(on: "2026-03-30", in: Self.all)?.valueCents == 130)
        #expect(DepotValueHistory.value(on: "2026-02-28", in: Self.all) == nil, "nothing before the first point")
    }

    @Test func theChangeIsSinceTheFirstPointAndOnlyWithTheSameCoverage() {
        let first = Self.point("2026-03-01", 10_000, covered: 1, total: 2)
        let same = Self.point("2026-03-02", 10_500, covered: 1, total: 2)
        #expect(DepotValueHistory.change(of: same, since: first) == .init(cents: 500, percent: 5))
        let joined = Self.point("2026-03-03", 25_000, covered: 2, total: 2)
        #expect(DepotValueHistory.change(of: joined, since: first) == nil, "a depot joining is no gain")
        let zero = Self.point("2026-03-01", 0, covered: 1, total: 1)
        #expect(DepotValueHistory.change(of: Self.point("2026-03-02", 5, covered: 1, total: 1), since: zero)?.percent == nil)
    }

    @Test func theStartNoteAppearsOnlyWhenTheFirstValueIsClearlyAfterThePeriodStart() {
        #expect(DepotValueHistory.startNote(Self.all, from: nil) == nil)
        #expect(DepotValueHistory.startNote(Self.all, from: "2026-03-01") == nil)
        #expect(DepotValueHistory.startNote(Self.all, from: "2026-02-27") == nil, "a gap of a few days is no news")
        let note = DepotValueHistory.startNote(Self.all, from: "2025-12-01")
        #expect(note != nil)
        #expect(DepotValueHistory.startNote([], from: "2025-12-01") == nil)
    }

    @Test func theDaysBeforeTheFirstHoldingAreCutAwayForOtherAssets() {
        let balances = [("2026-01-01", 0), ("2026-01-02", 0), ("2026-01-03", 500), ("2026-01-04", 0), ("2026-01-05", 700)]
            .map { DailyBalance(date: $0.0, balanceCents: Int64($0.1)) }
        let points = DepotValueHistory.assetPoints(balances)
        #expect(points.map(\.date) == ["2026-01-03", "2026-01-04", "2026-01-05"], "a later 0 (everything sold) stays")
        #expect(points.allSatisfy { $0.coveredDepots == 1 && $0.totalDepots == 1 })
        #expect(DepotValueHistory.assetPoints([]).isEmpty)
        #expect(DepotValueHistory.assetPoints(balances.prefix(2).map { $0 }).isEmpty, "never held anything")
    }

    @Test func equalValuesInARowCollapseAndTheEndsStay() {
        let points = [Self.point("2026-03-01", 10), Self.point("2026-03-02", 10), Self.point("2026-03-03", 10),
                      Self.point("2026-03-04", 20), Self.point("2026-03-05", 20), Self.point("2026-03-06", 10)]
        let drawn = DepotValueHistory.drawn(points)
        #expect(drawn.map(\.date) == ["2026-03-01", "2026-03-04", "2026-03-06"])
        // another coverage with the same value is a different stretch
        let joined = [Self.point("2026-03-01", 10, covered: 1, total: 2), Self.point("2026-03-02", 10, covered: 2, total: 2)]
        #expect(DepotValueHistory.drawn(joined).count == 2)
    }

    @Test func anUnchangedLastStretchStillReachesTheLastDay() {
        let points = [Self.point("2026-03-01", 10), Self.point("2026-03-02", 20), Self.point("2026-03-03", 20),
                      Self.point("2026-03-04", 20)]
        #expect(DepotValueHistory.drawn(points).map(\.date) == ["2026-03-01", "2026-03-02", "2026-03-04"])
        let flat = [Self.point("2026-03-01", 10), Self.point("2026-03-02", 10)]
        #expect(DepotValueHistory.drawn(flat).count == 2, "a flat series is still a line")
    }

    @Test func aSumOverDepotsIsInEuroAndSaysWhatItLeavesOut() {
        #expect(DepotValueHistory.chartCurrency(["USD"]) == "USD")
        #expect(DepotValueHistory.chartCurrency([""]) == "EUR")
        #expect(DepotValueHistory.chartCurrency(["EUR", "USD"]) == "EUR")
        #expect(DepotValueHistory.excludedNote(["USD"]) == nil, "one depot is shown in its own currency")
        #expect(DepotValueHistory.excludedNote(["EUR", ""]) == nil)
        #expect(DepotValueHistory.excludedNote(["EUR", "USD"]) != nil)
    }

    @Test func aLongSeriesIsThinnedAndKeepsItsFirstAndLastPoint() {
        let long = (0..<3_000).map { Self.point("d\($0)", Int64($0 + 1)) }
        let drawn = DepotValueHistory.drawn(long, maxPoints: 500)
        #expect(drawn.count <= 520)
        #expect(drawn.first?.date == "d0")
        #expect(drawn.last?.date == "d2999")
        #expect(drawn.map(\.date) == drawn.map(\.date).sorted { Int($0.dropFirst())! < Int($1.dropFirst())! })
    }

    // MARK: € / % switch and axis

    @Test func thePercentLineIsTheChangeSinceTheFirstValue() throws {
        let percent = try #require(DepotValueHistory.percentChange(Self.all))
        #expect(percent.map { ($0 * 10).rounded() / 10 } == [0, 20, -10, 30])
    }

    @Test func aJoiningDepotIsNoJumpInPercent() throws {
        // 100 → 110 (+10 %), then a second depot joins (250) and the sum moves on to 275 (+10 % of 250)
        let points = [
            Self.point("2026-03-01", 100, covered: 1, total: 2), Self.point("2026-03-02", 110, covered: 1, total: 2),
            Self.point("2026-03-03", 250, covered: 2, total: 2), Self.point("2026-03-04", 275, covered: 2, total: 2),
        ]
        let percent = try #require(DepotValueHistory.percentChange(points))
        #expect(percent.map { ($0 * 10).rounded() / 10 } == [0, 10, 10, 21])
        // the amount change across the join is not offered (it would be the joining depot's value)
        #expect(DepotValueHistory.change(of: points[3], since: points[0]) == nil)
    }

    @Test func withoutAPositiveStartThereIsNoPercentLine() {
        #expect(DepotValueHistory.percentChange([Self.point("2026-03-01", 0), Self.point("2026-03-02", 50)]) == nil)
        #expect(DepotValueHistory.percentChange([Self.point("2026-03-01", -10), Self.point("2026-03-02", 50)]) == nil)
    }

    @Test func theAxisGetsAFewRoundValuesInsideTheRange() {
        #expect(DepotValueHistory.axisTicks(14_800, 17_400) == [15_000, 16_000, 17_000])
        #expect(DepotValueHistory.axisTicks(-5.4, 16) == [-5, 0, 5, 10, 15])
        #expect(DepotValueHistory.axisTicks(5, 5).isEmpty)
        #expect(DepotValueHistory.axisTicks(-0.3, 0.3).contains(0))
    }

    @Test func theChipsNameTheirPeriodsAndADepotShowsSinceSalaryAsMax() throws {
        let now = try #require(DateText.parseISODay("2026-12-09"))
        #expect(ChartPeriodChips.chips(now: now).map(\.period) == [.days(30), .days(90), .year(2026), .months12, .days(1095), .all])
        #expect(ChartPeriodChips.selected(.months12, forDepot: false, now: now)?.id == "1y")
        #expect(ChartPeriodChips.selected(.sinceSalary, forDepot: true, now: now)?.id == "max")
        #expect(ChartPeriodChips.selected(.sinceSalary, forDepot: false, now: now) == nil)
        #expect(ChartPeriodChips.selected(.quarter(2026, 3), forDepot: true, now: now) == nil)
        #expect(Period.days(1095).title == String(localized: "3 Jahre"))
    }

    @Test func noAmountChangeOnceTheSetOfDepotsChanged() {
        // 1 of 2 at both ends, but a different depot in between: the difference is no change of value
        let points = [
            Self.point("2026-03-01", 100, covered: 1, total: 2), Self.point("2026-03-02", 300, covered: 2, total: 2),
            Self.point("2026-03-03", 200, covered: 1, total: 2),
        ]
        #expect(DepotValueHistory.periodChange(points, upTo: 2) == nil)
        #expect(DepotValueHistory.periodChange(Self.all, upTo: 3)?.cents == 30)
        #expect(DepotValueHistory.periodChange(Self.all, upTo: 9) == nil)
    }

    @Test func thinnedPointsKeepThePercentagesOfTheFullSeries() {
        let points = [
            Self.point("2026-03-01", 100, covered: 1, total: 2), Self.point("2026-03-02", 150, covered: 1, total: 2),
            Self.point("2026-03-03", 400, covered: 2, total: 2), Self.point("2026-03-04", 500, covered: 2, total: 2),
        ]
        // thinning dropped the end of the first stretch: the second still continues from +50 %
        let drawn = [points[0], points[2], points[3]]
        let percents = DepotValueHistory.percentChange(of: drawn, in: points) ?? []
        #expect(percents.map { ($0 * 10).rounded() / 10 } == [0, 50, 87.5])
    }

    @Test func percentLabelsGetAsManyDigitsAsTheStepNeeds() {
        #expect(DepotValueHistory.axisDigits([-5, 0, 5, 10]) == 0)
        #expect(DepotValueHistory.axisDigits([0.5, 1, 1.5]) == 1)
        #expect(DepotValueHistory.axisDigits([0.25, 0.5, 0.75]) == 2)
        #expect(DepotValueHistory.axisDigits([3]) == 0)
    }
}
