import Charts
import SwiftUI
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

final class ColumnChartTests: XCTestCase {
    func testTheNewestPeriodAlwaysHasItsName() {
        XCTAssertEqual(ColumnChart.labelled(Array(1...12), slot: 50, textScale: 1), Array(1...12))
        XCTAssertEqual(ColumnChart.labelled(Array(1...12), slot: 30, textScale: 1), [2, 4, 6, 8, 10, 12])
        XCTAssertEqual(ColumnChart.labelled(Array(1...5), slot: 15, textScale: 1), [2, 5])
        XCTAssertEqual(ColumnChart.labelled(Array(1...7), slot: 15, textScale: 1), [4, 7], "the first name would be cut off")
    }

    /// Four and a half years of months: the years, not every n-th month.
    func testALongTimeNamesItsYears() {
        let months = (5..<60).map { (i: Int) -> String in
            let year = 2022 + i / 12, month = i % 12 + 1
            return String(format: "%d-%02d", year, month)
        }
        XCTAssertEqual([months.first, months.last], ["2022-06", "2026-12"])
        let starts = { (keys: [String], slot: CGFloat, textScale: CGFloat) in ColumnChart.yearStarts(keys, slot: slot, textScale: textScale) }
        XCTAssertEqual(starts(months, 14, 1).map(\.key), ["2023-01", "2024-01", "2025-01", "2026-01"])
        XCTAssertTrue(starts(months, 14, 1).allSatisfy(\.isNamed))
        XCTAssertEqual(starts(months, 50, 1), [], "every month has its name")
        XCTAssertEqual(starts(Array(months.suffix(13)), 20, 1), [], "one year begins: months")
        XCTAssertEqual(starts(["2024-Q1", "2024-Q2", "2024-Q3", "2024-Q4", "2025-Q1"], 20, 1).map(\.key), ["2024-Q1", "2025-Q1"])
        XCTAssertEqual(starts(["2024", "2025", "2026"], 20, 1), [])
    }

    /// Without a line at 2025 its columns would read as 2024.
    func testAYearWithoutRoomForItsNumberKeepsItsLine() {
        let months = (0..<48).map { (i: Int) -> String in String(format: "%d-%02d", 2023 + i / 12, i % 12 + 1) }
        let starts = ColumnChart.yearStarts(months, slot: 2.4, textScale: 1)
        XCTAssertEqual(starts.map(\.key), ["2023-01", "2024-01", "2025-01", "2026-01"])
        XCTAssertEqual(starts.filter(\.isNamed).map(\.key), ["2024-01", "2026-01"])
    }

    func testAYearBeginsLeftOfItsFirstColumn() throws {
        let layout = PeriodColumns.Layout(plot: CGRect(x: 10, y: 0, width: 300, height: 100), zero: 100, unit: 1,
                                          periods: ["2025-12", "2026-01", "2026-02"], lanes: 1)
        XCTAssertEqual(try XCTUnwrap(layout.start(of: "2026-01")), 110, accuracy: 0.01)
    }

    @MainActor func testTheYearsAreDrawnAtTheirBeginning() throws {
        let months = (5..<60).map { (i: Int) -> String in String(format: "%d-%02d", 2022 + i / 12, i % 12 + 1) }
        for textScale: CGFloat in [1, 1.3] {
            let drawn = try DrawnContent(PeriodColumns(periods: months.map { .init(key: $0, title: "M" + $0) },
                                                       pieces: [.init(period: "2024-05", name: "", cents: 500_00, color: .red)],
                                                       currency: "EUR", pointer: ColumnPointer())
                .environment(\.textScale, textScale).frame(width: 700, height: 150))
            for year in ["2023", "2024", "2025", "2026"] { XCTAssertTrue(drawn.contains(year), "\(year) \(textScale)") }
            XCTAssertFalse(drawn.contains("M2"), "years instead of months")
            XCTAssertLessThan(try drawn.frame(of: "2023").maxX, try drawn.frame(of: "2024").minX)
        }
    }

    func testFewAmountsAreRound() {
        let few = { (least: Double, most: Double) in ColumnChart.fewAmounts(from: least, to: most, height: 100, sums: 0, textScale: 2) }
        XCTAssertEqual(few(0, 4_321), [0, 4_000])
        XCTAssertEqual(few(0, 1_730), [0, 1_500])
        XCTAssertEqual(few(0, 600), [0, 600])
        XCTAssertEqual(few(-250, 100), [0, -200])
        XCTAssertEqual(few(0, 1.73), [0, 1], "no 1,50 that would read as 2 €")
        XCTAssertEqual(few(0, 0.7), [0])
        XCTAssertEqual(few(0, 0), [0])
        XCTAssertNil(ColumnChart.fewAmounts(from: 0, to: 600, height: 92, sums: 0, textScale: 1), "the iPhone's chart at its standard text")
        for (height, sides) in [(84, 1), (92, 1), (102, 2)] as [(CGFloat, CGFloat)] {
            XCTAssertNotNil(ColumnChart.fewAmounts(from: 0, to: 600, height: height, sums: sides * ColumnChart.sumRoom, textScale: 1), "\(height)")
        }
        XCTAssertNil(ColumnChart.fewAmounts(from: 0, to: 600, height: 140, sums: 0, textScale: 1.3), "the Mac's largest text has room")
    }

    /// Low charts, with and without amounts at the columns, which take height from the scale.
    @MainActor func testTheAmountsOfTheScaleDoNotOverlap() throws {
        let ranges: [(least: Int64, most: Int64)] = [(0, 5), (0, 47), (0, 99), (0, 310), (0, 500), (0, 999), (0, 4_321), (0, 7_100), (-900, 2_300), (-2_000, 4_000)]
        for (textScale, extra) in [(1, 0), (1, 8), (1, 18), (1, 40), (1.3, 0), (1.3, 47.6), (2, 0), (2, 40), (3.5, 0), (3.5, 60)] as [(CGFloat, CGFloat)] {
            for (least, most) in ranges {
                let height = ColumnChart.leastHeight(textScale) + extra, sides: CGFloat = least < 0 ? 2 : 1
                for sumRoom in ColumnChart.hasRoomForSums(height: height, sides: sides, textScale: textScale) ? [0, ColumnChart.sumRoom * textScale] : [0] {
                    let message = "\(textScale), \(height) pt, \(sumRoom): \(least) \(most)"
                    let few = ColumnChart.fewAmounts(from: Double(least), to: Double(most), height: height, sums: sides * sumRoom, textScale: textScale)
                    // not `PeriodColumns`: it learns its height only after the first frame, which may be the one drawn here
                    let drawn = try DrawnContent(Chart {
                        BarMark(x: .value("", ""), y: .value("", most))
                        BarMark(x: .value("", ""), y: .value("", least))
                    }
                    .chartYScale(range: .plotDimension(startPadding: (sides - 1) * sumRoom, endPadding: sumRoom))
                    .chartXAxis { AxisMarks { _ in AxisValueLabel { ColumnLabel(title: " ", isRunning: true).opacity(0) } } }
                    .chartYAxis { DistributionChart.axis("EUR", values: few, textScale: textScale) }
                    .environment(\.textScale, textScale).frame(width: 700, height: height).padding(40))
                    let amounts = drawn.lines.filter { $0.text.contains("€") }.map(\.frame).sorted { $0.minY < $1.minY }
                    XCTAssertGreaterThan(amounts.count, 1, message)
                    for (upper, lower) in zip(amounts, amounts.dropFirst()) { XCTAssertLessThanOrEqual(upper.maxY, lower.minY + 1, message) }
                }
            }
        }
    }

    func testAmountsShowOnlyWhenTheWidestFits() {
        XCTAssertTrue(ColumnChart.showsSums([90_00, 4_567_00], currency: "EUR", room: 45, textScale: 1))
        XCTAssertFalse(ColumnChart.showsSums([90_00, 1_234_567_00], currency: "EUR", room: 45, textScale: 1))
        XCTAssertFalse(ColumnChart.showsSums([4_567_00], currency: "EUR", room: 45, textScale: 1.3))
    }

    // two months of 100 pt each, base line at 100, one point per euro
    private let layout = PeriodColumns.Layout(plot: CGRect(x: 0, y: 0, width: 200, height: 150), zero: 100, unit: 1, periods: ["a", "b"], lanes: 1)

    private func piece(_ period: String, _ euros: Int64, lane: Int = 0) -> PeriodColumns.Piece {
        .init(period: period, lane: lane, name: "", cents: euros * 100, color: .red)
    }

    /// The pieces stand on each other in one column, which alone is rounded: however thin the last piece is.
    func testPiecesOfAPeriodFormOneColumn() throws {
        let columns = PeriodColumns.Column.columns([piece("b", 60), piece("b", 0), piece("b", 1)]).compactMap(layout.place)
        let column = try XCTUnwrap(columns.first)
        XCTAssertEqual(columns.count, 1)
        XCTAssertEqual(column.cents, 61_00)
        XCTAssertEqual(column.frame, CGRect(x: 117, y: 39, width: 66, height: 61))
        XCTAssertEqual(column.pieces.map(\.frame), [CGRect(x: 117, y: 40, width: 66, height: 60), CGRect(x: 117, y: 39, width: 66, height: 1)])
    }

    func testColumnsSideBySideAndBelowZero() throws {
        let layout = PeriodColumns.Layout(plot: layout.plot, zero: 100, unit: 1, periods: ["a", "b"], lanes: 2)
        let columns = PeriodColumns.Column.columns([piece("a", 30, lane: 0), piece("a", -20, lane: 1)]).compactMap(layout.place)
        XCTAssertEqual(columns.map(\.frame.minY), [70, 100], "a refund larger than the expenses goes down from the base line")
        XCTAssertLessThan(columns[0].frame.maxX, 50)
        XCTAssertGreaterThan(columns[1].frame.minX, 50)
    }

    /// A low column is a target as large as a high one, and what lights up is what a click opens.
    func testSideBySideTheNearestColumnIsMeant() {
        let layout = PeriodColumns.Layout(plot: layout.plot, zero: 100, unit: 1, periods: ["a", "b", "c"], lanes: 2)
        let columns = PeriodColumns.Column.columns([piece("a", 1, lane: 0), piece("a", 60, lane: 1), piece("b", 60, lane: 1)]).compactMap(layout.place)
        let meant = { (x: CGFloat, period: String) in PeriodColumns.Placed.nearest(to: x, in: period, of: columns)?.lane }
        XCTAssertEqual(meant(columns[0].frame.midX, "a"), 0)
        XCTAssertEqual(meant(columns[1].frame.midX, "a"), 1)
        XCTAssertEqual(meant(columns[2].frame.minX - 5, "b"), 1, "the only one of its period")
        XCTAssertNil(meant(150, "c"))
    }

    /// What lights up is the column a click opens; without a click the whole period.
    @MainActor func testThePointerLightsTheColumnAClickOpens() throws {
        let pieces = [PeriodColumns.Piece(period: "a", lane: 0, name: "in", cents: 60_00, color: .red),
                      .init(period: "a", lane: 1, name: "out", cents: 40_00, color: .blue)]
        let layout = PeriodColumns.Layout(plot: layout.plot, zero: 100, unit: 1, periods: ["a", "b"], lanes: 2)
        let placed = PeriodColumns.Column.columns(pieces).compactMap(layout.place)
        for (tap, lanes) in [({ _ in }, [0, 1]), (nil, [nil, nil])] as [(((PeriodColumns.Piece) -> Void)?, [Int?])] {
            let pointer = ColumnPointer()
            let chart = PeriodColumns(periods: [.init(key: "a", title: "Jan"), .init(key: "b", title: "Feb")], pieces: pieces, lanes: 2,
                                      currency: "EUR", pointer: pointer, tap: tap)
            for (column, lane) in zip(placed, lanes) {
                chart.follow(CGPoint(x: column.frame.midX, y: 5), layout, placed, card: .zero)
                XCTAssertEqual(pointer.period, "a")
                XCTAssertEqual(pointer.lane, lane)
                XCTAssertEqual(placed.map(pointer.isFaded), lane.map { lane in [0, 1].map { $0 != lane } } ?? [false, false])
            }
            chart.follow(CGPoint(x: 150, y: 5), layout, placed, card: .zero)
            XCTAssertNil(pointer.period, "nothing to show or to open")
        }
    }

    /// VoiceOver has no place to click at: it is offered every column that is there.
    @MainActor func testVoiceOverCanChooseTheColumn() {
        let chart = PeriodColumns(periods: [.init(key: "a", title: "Jan"), .init(key: "b", title: "Feb")],
                                  pieces: [piece("a", 60, lane: 0), piece("a", 40, lane: 1), piece("b", 0, lane: 0), piece("b", 5, lane: 1)],
                                  lanes: 2, currency: "EUR", pointer: ColumnPointer(), tap: { _ in })
        XCTAssertEqual(chart.choices("a").map(\.lane), [0, 1])
        XCTAssertEqual(chart.choices("b").map(\.lane), [1])
    }

    #if os(macOS)
    /// A click on a chart that opens nothing belongs to what is behind it.
    @MainActor func testOnlyAChartThatOpensSomethingTakesClicks() {
        for (tap, takes) in [({ _ in }, true), (nil, false)] as [(((PeriodColumns.Piece) -> Void)?, Bool)] {
            let chart = PeriodColumns(periods: [.init(key: "a", title: "Jan")], pieces: [piece("a", 60, lane: 0)], currency: "EUR",
                                      pointer: ColumnPointer(), tap: tap)
            XCTAssertEqual(chart.takesClicks, takes)
        }
    }
    #endif

    func testThePeriodUnderThePointer() {
        XCTAssertEqual(layout.period(at: CGPoint(x: 99, y: 5)), "a")
        XCTAssertEqual(layout.period(at: CGPoint(x: 101, y: 5)), "b")
        XCTAssertNil(layout.period(at: CGPoint(x: 210, y: 5)))
    }

    func testTheTurnOfTheYearIsMarkedBetweenMonths() {
        let starts = { (periods: [String]) in
            PeriodColumns.Layout(plot: CGRect(x: 10, y: 0, width: 300, height: 150), zero: 100, unit: 1, periods: periods, lanes: 1).yearStarts
        }
        XCTAssertEqual(starts(["2025-11", "2025-12", "2026-01"]), [210])
        XCTAssertEqual(starts(["2025-Q4", "2026-Q1", "2026-Q2"]), [110])
        XCTAssertEqual(starts(["2024", "2025", "2026"]), [], "between years every gap is one")
    }

    /// A month without a payment keeps its place.
    func testAPeriodWithoutAColumnLeavesAGap() {
        let layout = PeriodColumns.Layout(plot: layout.plot, zero: 100, unit: 1, periods: ["a", "gap", "b", "c"], lanes: 1)
        let columns = PeriodColumns.Column.columns([piece("a", 10), piece("b", 10)]).compactMap(layout.place)
        XCTAssertEqual(columns.map(\.frame.midX), [25, 125])
    }

    /// „laufend“ goes before the columns do.
    @MainActor func testTheRunningPeriodSaysSoWhereThereIsRoom() throws {
        let chart = { (height: CGFloat) in
            PeriodColumns(periods: [.init(key: "a", title: "Jan"), .init(key: "b", title: "Feb", isRunning: true)],
                          pieces: [self.piece("a", 10), self.piece("b", 20)], currency: "EUR", pointer: ColumnPointer())
                .frame(width: 300, height: height)
        }
        let running = String(localized: "laufend")
        XCTAssertEqual(try DrawnContent(chart(140)).occurrences(of: running), 1)
        let low = try DrawnContent(chart(60))
        XCTAssertFalse(low.contains(running), low.text)
        XCTAssertTrue(low.contains("Feb"), low.text)
    }

    /// The amounts go before the columns do; amounts on both sides of the base line need more height.
    @MainActor func testTheAmountsLeaveRoomForTheColumns() throws {
        let chart = { (height: CGFloat, second: Int64) in
            PeriodColumns(periods: [.init(key: "a", title: "Jan"), .init(key: "b", title: "Feb")],
                          pieces: [self.piece("a", 17), self.piece("b", second)], currency: "EUR", pointer: ColumnPointer())
                .frame(width: 300, height: height)
        }
        let sum = DistributionChart.whole(1700, "EUR") // no amount of the scale
        let shown = { (height: CGFloat, second: Int64) in try DrawnContent(chart(height, second)).contains(sum) }
        XCTAssertTrue(try shown(90, 3))
        XCTAssertFalse(try shown(80, 3))
        XCTAssertTrue(try shown(105, -3))
        XCTAssertFalse(try shown(90, -3))
    }

    /// The least height of the iPhone's chart grows with the text, but only for the names.
    @MainActor func testLargeTextLeavesTheAmountsOutBeforeTheColumns() throws {
        let sum = DistributionChart.whole(1700, "EUR")
        for textScale in [1, 1.35, 2.2, 3.1] {
            let chart = { (height: CGFloat) in
                PeriodColumns(periods: [.init(key: "a", title: "Jan", isRunning: true)], pieces: [self.piece("a", 17)], currency: "EUR", pointer: ColumnPointer())
                    .environment(\.textScale, textScale).frame(width: 360, height: height)
            }
            let least = ColumnChart.leastHeight(textScale)
            XCTAssertFalse(try DrawnContent(chart(least - 1)).contains(sum), "\(textScale)")
            if textScale > 1 { XCTAssertFalse(try DrawnContent(chart(least)).contains(sum), "\(textScale)") }
            XCTAssertTrue(try drawsColor(chart(least)), "\(textScale)")
            XCTAssertTrue(try DrawnContent(chart(least + 20 * textScale)).contains(sum), "\(textScale)")
        }
    }

    /// The cashflow on the iPhone and iPad: larger names make the chart higher, not the columns lower.
    @MainActor func testLargeTextKeepsTheHeightOfTheColumns() throws {
        for (textScale, width) in [(1, 340), (1.9, 340), (2.6, 340), (3.6, 340), (2.6, 700), (3.6, 700)] as [(CGFloat, CGFloat)] {
            let height = ColumnChart.height(area: 92, least: 124, textScale: textScale)
            let periods = (7...12).map { PeriodColumns.Period(key: "2026-\($0)", title: "Sept. 26", isRunning: $0 == 12) }
            let drawn = try DrawnContent(PeriodColumns(periods: periods, pieces: periods.map { self.piece($0.key, 7_000) }, lanes: 2, currency: "EUR", pointer: ColumnPointer())
                .environment(\.textScale, textScale).frame(width: width, height: height).padding(40))
            // the amounts of the scale stand in the middle of their lines; two columns side by side leave no room for others
            let lines = drawn.lines.filter { $0.text.contains("€") }.map(\.frame.midY)
            let columns = try XCTUnwrap(lines.max()) - (try XCTUnwrap(lines.min()))
            XCTAssertGreaterThan(columns, 70, "\(textScale), \(width) pt wide, \(height) pt high")
        }
        XCTAssertEqual(ColumnChart.height(area: 92, least: 124, textScale: 1), 124)
        XCTAssertEqual(ColumnChart.height(area: 92, least: 0, textScale: 1), 92, "a chart above the list leaves it its room")
    }

    @MainActor func testVoiceOverReadsEveryPeriod() {
        let chart = PeriodColumns(periods: [.init(key: "a", title: "Jan"), .init(key: "b", title: "Feb", isRunning: true)],
                                  pieces: [.init(period: "b", name: "World", cents: 5000, color: .red), .init(period: "b", name: "Japan", cents: 2500, color: .blue)],
                                  currency: "EUR", pointer: ColumnPointer())
        XCTAssertEqual(chart.spokenName(chart.periods[0]), "Jan")
        XCTAssertEqual(chart.spoken("a"), Money.format(0, currency: "EUR"), "nothing paid")
        XCTAssertTrue(chart.spokenName(chart.periods[1]).contains(String(localized: "laufend")))
        for part in ["World \(Money.format(5000, currency: "EUR"))", "Japan \(Money.format(2500, currency: "EUR"))"] {
            XCTAssertTrue(chart.spoken("b").contains(part), chart.spoken("b"))
        }
    }

    @MainActor func testASecondTapPutsTheCardAway() {
        let pointer = ColumnPointer(), point = CGPoint(x: 5, y: 5)
        pointer.toggle("a", at: point)
        XCTAssertEqual(pointer.period, "a")
        pointer.toggle("b", at: point)
        XCTAssertEqual(pointer.period, "b")
        pointer.toggle("b", at: point)
        XCTAssertNil(pointer.period)
        pointer.toggle(nil, at: point)
        XCTAssertNil(pointer.period, "a period without a column")
        // a trackpad on the iPad opens the card before the click
        pointer.isHovering = true
        pointer.move(to: "a", at: point)
        pointer.toggle("a", at: point)
        XCTAssertEqual(pointer.period, "a")
    }

    /// The longest column fills the chart, also where the shortest is almost as long.
    @MainActor func testColumnsOfSimilarLengthFillTheChart() throws {
        for (amounts, side) in [([100, 90], Alignment.top), ([-100, -90], .bottom)] as [([Int64], Alignment)] {
            let chart = PeriodColumns(periods: [.init(key: "a", title: "Jan"), .init(key: "b", title: "Feb")],
                                      pieces: [.init(period: "a", name: "", cents: amounts[0] * 100, color: MarkerColor.red), .init(period: "b", name: "", cents: amounts[1] * 100, color: MarkerColor.red)],
                                      currency: "EUR", pointer: ColumnPointer())
            // the third of the chart at the end of the columns
            XCTAssertTrue(try drawsColor(chart.frame(width: 300, height: 210).frame(height: 70, alignment: side).clipped(), .markerRed), "\(amounts)")
        }
    }

    /// A month in which more was sold than bought goes below the base line; the amounts go with the redaction.
    @MainActor func testConsumptionAndInvestmentShowTheirAmounts() throws {
        let dashboard = InvestmentDashboard(months: ["2026-01", "2026-02"], plans: [], totalMonthlyCents: 0, monthly: [
            MonthFlow(month: "2026-01", consumptionCents: 1_200_00, investmentCents: 300_00, incomeCents: 0),
            MonthFlow(month: "2026-02", consumptionCents: 800_00, investmentCents: -450_00, incomeCents: 0),
        ])
        let chart = InvestmentFlowChart(dashboard: dashboard).environment(\.chartAreaHeight, 200).frame(width: 700)
        let visible = try DrawnContent(chart), hidden = try DrawnContent(chart.environment(\.reportRedaction, .amounts))
        for cents: Int64 in [1_200_00, 300_00, 800_00, -450_00] {
            let amount = DistributionChart.whole(cents, "EUR")
            XCTAssertTrue(visible.contains(amount), "\(amount) in \(visible.text)")
            XCTAssertFalse(hidden.contains(amount), hidden.text)
        }
    }

    /// Moving on within the same period must not redraw the highlight.
    @MainActor func testThePointerReportsAPeriodOnce() {
        let pointer = ColumnPointer()
        pointer.move(to: "a", at: CGPoint(x: 1, y: 1))
        nonisolated(unsafe) var redraws = 0
        withObservationTracking { _ = pointer.period } onChange: { redraws += 1 }
        pointer.move(to: "a", at: CGPoint(x: 2, y: 1))
        XCTAssertEqual(redraws, 0)
        XCTAssertEqual(pointer.point, CGPoint(x: 2, y: 1))
        pointer.move(to: "b", at: CGPoint(x: 3, y: 1))
        XCTAssertEqual(redraws, 1)
    }
}
