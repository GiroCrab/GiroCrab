import XCTest
import SwiftUI
import GiroCrabCore
@testable import GiroCrabUI

final class DistributionMetricsTests: XCTestCase {
    private func amounts(_ net: Int64, gross: Int64? = nil) -> DistributionAmounts {
        let g = gross ?? net
        return DistributionAmounts(grossCents: g, taxesCents: g - net, feesCents: 0, netCents: net, count: 1)
    }

    /// One euro group with net per (month, security).
    private func data(_ cells: [(String, String, Int64)]) -> DistributionData {
        var months: [String: Int64] = [:]
        for (m, _, c) in cells { months[m, default: 0] += c }
        let eur = DistributionCurrency(
            currency: "EUR", amounts: amounts(cells.reduce(0) { $0 + $1.2 }),
            months: months.keys.sorted().map { DistributionMonth(month: $0, amounts: amounts(months[$0]!)) },
            cells: cells.map { DistributionCell(month: $0.0, securityKey: $0.1, amounts: amounts($0.2)) },
            securities: [])
        return DistributionData(all: [eur], lastYear: [eur])
    }

    private func day(_ s: String) -> Date { DateText.date(s)! }

    private func currency(_ code: String, net: Int64) -> DistributionCurrency {
        DistributionCurrency(currency: code, amounts: amounts(net), months: [], cells: [], securities: [])
    }

    func testYearBarsReachFromTheFirstPaymentToTheRunningYear() {
        var d = data([("2013-05", "A", 100), ("2015-05", "A", 150), ("2025-05", "A", 200), ("2026-05", "A", 300), ("2026-05", "B", 60)])
        d.spanNow = [currency("EUR", net: 360)]
        d.spanBefore = [currency("EUR", net: 240)]
        let bars = DistributionYearBar.make(d, today: day("2026-06-15"))
        XCTAssertEqual(bars.map(\.year), Array(2013...2026), "every year, also those without a payment")
        XCTAssertEqual(bars.last?.cents, 360)
        XCTAssertEqual(bars.last?.before, 240, "the running year against the same days of the year before")
        XCTAssertEqual(bars.last?.change ?? 0, 50, accuracy: 0.001)
        XCTAssertNil(bars[0].change, "nothing before the first year")
        XCTAssertNil(bars[12].change, "2024 paid nothing")
    }

    func testLongAgoEndedPaymentsLeaveNoEmptyYearsBehind() {
        XCTAssertEqual(DistributionYears.span(data([("2015-02", "A", 1), ("2017-05", "A", 1)]), currentYear: 2026), [2015, 2016, 2017])
        XCTAssertEqual(DistributionYears.span(data([("2024-05", "A", 1)]), currentYear: 2026), [2024, 2025, 2026])
        XCTAssertEqual(DistributionYears.span(DistributionData(), currentYear: 2026), [])
    }

    func testThePageStartsWithTheRunningYearNotCompared() {
        XCTAssertFalse(DistributionSettings().compares)
        XCTAssertFalse(DistributionSettings().single, "one line per security first")
        func shown(_ paid: [String], running: Int, pick: Int? = 2026) -> (Int?, compares: Bool) {
            var d = data(paid.map { ($0, "A", 1) })
            d.running = running
            let year = d.shownYear(pick)
            return (year, d.canCompare(year))
        }
        XCTAssertTrue(shown(["2025-02", "2026-05"], running: 2026) == (2026, true))
        XCTAssertTrue(shown(["2024-02", "2025-05"], running: 2026) == (2026, true), "nothing yet, but the year before paid")
        XCTAssertTrue(shown(["2023-02", "2024-05"], running: 2026) == (2024, true), "else the last year that paid")
        XCTAssertTrue(shown(["2026-05"], running: 2026) == (2026, false), "the only year there is")
        XCTAssertTrue(shown(["2025-05"], running: 2026) == (2026, true))
        XCTAssertTrue(shown(["2024-05"], running: 2026, pick: nil) == (2024, false), "the only year there is")
        XCTAssertTrue(shown(["2022-05", "2023-05"], running: 2024) == (2024, true), "at a Stichtag its own year")
        XCTAssertTrue(shown(["2024-05", "2026-05"], running: 2026, pick: nil) == (nil, true), "every year only when chosen")
    }

    func testOnlyAYearWithPaymentsTheYearBeforeCanBeCompared() {
        let d = data([("2023-02", "A", 1), ("2025-05", "A", 1), ("2026-05", "A", 1)])
        XCTAssertTrue(d.canCompare(nil))
        XCTAssertTrue(d.canCompare(2026))
        XCTAssertFalse(d.canCompare(2025))
        XCTAssertFalse(d.canCompare(2023))
        XCTAssertFalse(data([("2026-05", "A", 1)]).canCompare(nil))
    }

    func testAComparedYearKeepsItsColourWhileOthersComeAndGo() {
        let years = Array(2013...2026)
        let start = DistributionYears.slots(nil, years: years)
        XCTAssertEqual(start, [2026, 2025, 2024, nil])
        let four = DistributionYears.toggling(2015, in: start)
        XCTAssertEqual(four, [2026, 2025, 2024, 2015])
        XCTAssertEqual(DistributionYears.toggling(2016, in: four), four, "four at once")
        XCTAssertEqual(DistributionYears.toggling(2025, in: four), [2026, nil, 2024, 2015])
        XCTAssertEqual(DistributionYears.toggling(2026, in: [2026, nil, nil, nil]), [2026, nil, nil, nil], "the last one stays")
        let offered = DistributionYears.offered(years, slots: four)
        XCTAssertEqual(offered.near, [2015, 2022, 2023, 2024, 2025, 2026])
        XCTAssertEqual(offered.more, [2021, 2020, 2019, 2018, 2017, 2016, 2014, 2013])
    }

    func testComparedYearsOfAnotherDepotFallBackToTheNewestOnes() {
        XCTAssertEqual(DistributionYears.slots([2026, nil, nil, nil], years: [2017, 2018]), [2018, 2017, nil, nil])
        XCTAssertEqual(DistributionYears.slots([2026, 2018, nil, nil], years: [2017, 2018]), [nil, 2018, nil, nil])
    }

    func testTheTableAddsUpEveryYearButNotTwoComparedOnes() {
        var d = data([("2025-02", "A", 1_200), ("2025-05", "A", 1_200), ("2026-02", "A", 600)])
        d.byYear[2026] = d.all + [currency("USD", net: 77)]
        let today = day("2026-06-15")
        let rows = DistributionMonthRow.make(d, years: [2025, 2026], total: true, today: today)
        XCTAssertEqual(rows.map(\.year), [2025, 2026, nil])
        XCTAssertEqual(rows.map(\.cents), [2_400, 600, 3_000])
        XCTAssertEqual(rows.map(\.average), [200, 100, 166], "the running year by its six months begun")
        XCTAssertEqual(rows[2].months[1], 1_800)
        XCTAssertNil(rows[2].months[0], "no payment in any January")
        XCTAssertEqual(rows.map(\.others), [[:], ["USD": 77], ["USD": 77]], "a column of its own, not in the sums")
        XCTAssertEqual(DistributionMonthRow.make(d, years: [2025, 2026], total: false, today: today).count, 2)
    }

    func testTheYearsOfTheTableStartWithTheOldestAndTurnRoundAboveTheirSum() {
        let d = data([("2024-02", "A", 1), ("2025-02", "A", 1), ("2026-02", "A", 1)])
        let today = day("2026-06-15")
        let ascending = DistributionSettings().yearsAscending
        func years(_ ascending: Bool) -> [Int?] {
            DistributionMonthRow.make(d, years: [2024, 2025, 2026], total: true, ascending: ascending, today: today).map(\.year)
        }
        XCTAssertEqual(years(ascending), [2024, 2025, 2026, nil])
        XCTAssertEqual(years(!ascending), [2026, 2025, 2024, nil], "the sum stays below")
    }

    @MainActor
    func testAMonthPaidOnlyInAnotherCurrencyIsNotEmptyInTheTable() {
        var d = data([("2025-05", "A", 100), ("2026-05", "A", 200)])
        d.all.append(DistributionCurrency(currency: "USD", amounts: amounts(300), months: [
            DistributionMonth(month: "2025-08", amounts: amounts(120)), DistributionMonth(month: "2026-05", amounts: amounts(180)),
        ], cells: [], securities: []))
        let today = day("2026-12-15")
        let rows = DistributionMonthRow.make(d, years: [2025, 2026], total: true, today: today)
        XCTAssertNil(rows[0].months[7], "never part of the euro column")
        XCTAssertEqual(rows[0].monthOthers[7], ["USD": 120])
        XCTAssertEqual(rows[1].monthOthers[4], ["USD": 180])
        let table = DistributionMonthTable(rows: rows, currency: "EUR", others: ["USD"], today: today, picked: nil, ascending: .constant(true)) { _ in }
        XCTAssertEqual(table.hint("2025-08")?.lines.map(\.value), ["+ " + Money.format(120, currency: "USD")])
        XCTAssertEqual(table.hint("2026-05")?.lines.first?.value, Money.format(200) + ", + " + Money.format(180, currency: "USD"))
        XCTAssertNil(table.hint("2025-09"), "nothing paid")
        XCTAssertEqual(DistributionMonthTable.spoken(nil, others: [:], currency: "EUR"), "")
    }

    func testARoundedMonthNeverLooksLikeNothing() {
        XCTAssertEqual(DistributionMonthTable.whole(1_249), "12")
        XCTAssertEqual(DistributionMonthTable.whole(50), Money.plain(50))
        XCTAssertEqual(DistributionMonthTable.whole(0), "0")
    }

    func testTheColumnsOfTheTableFillItsWidthButNeverCutAnAmount() {
        XCTAssertEqual(DistributionTableLayout.filled([10, 40, 10], to: 60), [10, 40, 10], "just fits")
        XCTAssertEqual(DistributionTableLayout.filled([10, 40, 20], to: 90), [25, 40, 25], "the narrow ones first")
        XCTAssertEqual(DistributionTableLayout.filled([10, 40, 10], to: 150), [50, 50, 50])
    }

    func testAMonthIsStackedByTheSecuritiesThatPaidMostOverAllYears() {
        let cells = (1...6).map { ("2024-05", "S\($0)", Int64($0) * 100) }
        let d = data(cells + [("2026-02", "S1", 5), ("2026-02", "S6", 40), ("2026-02", "S2", 9), ("2025-02", "S3", 30)])
        XCTAssertEqual(DistributionYearMonth.named(d), ["S6", "S5", "S4", "S3", "S2"], "whatever year is shown")
        let months = DistributionYearMonth.make(d, year: 2026, split: true)
        XCTAssertEqual(months.count, 12)
        XCTAssertEqual(months[1].parts, [.init(id: "S6", cents: 40), .init(id: "S2", cents: 9), .init(id: DistributionYearMonth.restKey, cents: 5)])
        XCTAssertEqual(months[1].cents, 54)
        XCTAssertEqual(months[1].before, 30)
        XCTAssertEqual(months[0].parts, [])
        let plain = DistributionYearMonth.make(d, year: 2026, split: false)
        XCTAssertEqual(plain[1].parts, [.init(id: DistributionYearMonth.wholeKey, cents: 54)], "one bar of the same height")
        XCTAssertEqual(plain.map(\.cents), months.map(\.cents))
        XCTAssertEqual(plain.map(\.before), months.map(\.before))
        XCTAssertEqual(plain[0].parts, [])
    }

    @MainActor
    func testTheHintNamesTheSecuritiesOnlyWhenSplitAndTheChangeOnlyOfAFinishedMonth() {
        let d = data([("2025-02", "S1", 100), ("2026-02", "S1", 150), ("2025-06", "S1", 100), ("2026-06", "S1", 50)])
        func labels(_ month: Int, split: Bool) -> [String] {
            let chart = DistributionYearMonthsChart(data: d, year: 2026, today: day("2026-06-15"), compares: true, split: split, wide: true, picked: nil) { _ in }
            return chart.hint(DistributionYearMonth.make(d, year: 2026, split: split)[month - 1], named: ["S1"]).lines.map(\.label)
        }
        XCTAssertEqual(labels(2, split: false), ["2026", "2025", String(localized: "Veränderung")])
        XCTAssertEqual(labels(6, split: false), ["2026", "2025"], "June is not over")
        XCTAssertEqual(labels(2, split: true), ["2026", d.name("S1"), "2025"])
    }

    func testPaymentsOfASecurityInAMonthAreOneLineAcrossDepotsAndDays() {
        var other = dividend(3, "2026-05-02", value: 300)
        other.accountId = 2
        let lines = DistributionMonthLine.make([
            dividend(1, "2026-05-20", value: 1_000, taxes: 100), dividend(2, "2026-05-06", value: -200), other,
            dividend(4, "2026-05-07", isin: "DE2", value: 5_000), dividend(5, "2026-05-08", value: 9_000, currency: "USD"),
        ])
        XCTAssertEqual(lines.map(\.id), ["EUR|DE2", "EUR|DE1", "USD|DE1"], "euro first, then by amount")
        XCTAssertEqual(lines[1].payments.map(\.id), [3, 2, 1], "by day")
        XCTAssertEqual(lines[1].cents, 1_000, "added up with their signs, net")
    }

    private func security(_ key: String, _ net: Int64, _ rhythm: DistributionRhythm) -> DistributionSecurity {
        DistributionSecurity(key: key, isin: key, name: "Name \(key)", amounts: amounts(net), rhythm: rhythm, lastDate: "", lastNetCents: 0)
    }

    func testTheSecuritiesOfAPeriodSortByEveryColumnWithGapsLast() throws {
        let list = [security("DE1", 9_960, .annual), security("DE2", 40, .unknown), security("DE3", 5_000, .monthly)]
        let euro = DistributionCurrency(currency: "EUR", amounts: amounts(15_000), months: [], cells: [], securities: list)
        let dollar = DistributionCurrency(currency: "USD", amounts: amounts(70), months: [], cells: [], securities: [security("US1", 70, .quarterly)])
        let d = DistributionData(all: [euro, dollar], byYear: [2025: [euro, dollar]], lastYear: [euro])
        let paid = [dividend(1, "2025-05-02", value: 1), dividend(2, "2025-08-02", value: 1), dividend(3, "2026-05-02", value: 1)]
        func groups(_ year: Int?, yields: Bool, keys: Set<String>? = nil) -> [(currency: String, rows: [DistributionSecurityRow])] {
            DistributionSecurityRow.groups(d, year: year, today: day("2026-06-15"), transactions: paid,
                                           positions: ["DE1": (99_600, nil)], showsYields: yields, keys: keys)
        }
        let past = groups(2025, yields: false)
        XCTAssertEqual(past.map(\.currency), ["EUR", "USD"])
        XCTAssertEqual(past[0].rows[0].last?.id, 2, "the last payment within the period")
        XCTAssertNil(past[0].rows[0].yield.current)
        XCTAssertNil(past[1].rows[0].share, "no share of a sum in another currency")
        XCTAssertEqual(past[0].rows[0].share ?? 0, 66.4, accuracy: 0.001)

        let rows = groups(nil, yields: true)[0].rows
        XCTAssertEqual(rows[0].last?.id, 3)
        XCTAssertEqual(rows[0].yield.current ?? 0, 10, accuracy: 0.001)
        func order(_ key: DistributionSortKey, _ ascending: Bool) -> [String] {
            DistributionSecurityRow.sorted(rows, by: .init(key: key, ascending: ascending)).map(\.security.key)
        }
        XCTAssertEqual(order(.net, false), ["DE1", "DE3", "DE2"])
        XCTAssertEqual(order(.rhythm, true), ["DE3", "DE1", "DE2"])
        XCTAssertEqual(order(.rhythm, false), ["DE1", "DE3", "DE2"], "a single payment has no rhythm")
        XCTAssertEqual(order(.yield, true).first, "DE1", "without a yield last in both directions")
        XCTAssertEqual(order(.yield, false).first, "DE1")
        XCTAssertEqual(groups(nil, yields: true, keys: ["USD|US1"]).map(\.currency), ["USD"], "the search")
        XCTAssertTrue(DistributionSecurityRow.shareText(rows[1].share).hasPrefix("<"), "something that paid is never 0 %")
    }

    func testSinglePaymentsAreThoseOfThePeriodUpToThePagesDay() {
        let paid = [dividend(1, "2026-05-02", value: 1), dividend(2, "2026-08-02", value: 1), dividend(3, "2025-05-02", value: 1)]
        func ids(_ year: Int?, _ today: String) -> [Int64] { DistributionPayment.paid(paid, year: year, today: day(today)).map(\.id) }
        XCTAssertEqual(ids(2026, "2026-09-01"), [1, 2], "not the year compared with")
        XCTAssertEqual(ids(2026, "2026-07-01"), [1])
        XCTAssertEqual(ids(nil, "2026-09-01"), [1, 2, 3])
    }

    func testSinglePaymentsStartWithTheNewestAndSortByEveryColumn() {
        var second = dividend(3, "2026-02-01", isin: "DE3", value: 800)
        second.accountId = 2
        let paid = [dividend(1, "2026-05-02", isin: "DE2", value: 300), dividend(2, "2026-06-02", value: 500), second,
                    dividend(4, "2026-04-02", value: 900, currency: "USD")]
        var sort = DistributionPaymentSort()
        func ids() -> [Int64] { sort.sorted(paid, currency: "EUR", depots: [1: "Welt", 2: "Aktien"]).map(\.id) }
        XCTAssertEqual(ids(), [2, 1, 4, 3])
        sort.toggle(.date)
        XCTAssertEqual(ids(), [3, 4, 1, 2])
        sort.toggle(.net)
        XCTAssertEqual(ids(), [3, 2, 1, 4], "largest first, never compared across currencies")
        sort.toggle(.net)
        XCTAssertEqual(ids(), [1, 2, 3, 4])
        sort.toggle(.depot)
        XCTAssertEqual(ids(), [3, 2, 1, 4], "within a depot the newest first")
    }

    func testAMonthCardHasALimitAndSaysWhatIsLeft() {
        let lines = DistributionMonthLine.make((1...7).map { dividend(Int64($0), "2026-05-02", isin: "DE\($0)", value: Int64($0) * 100) })
        func capped(_ n: Int) -> [Int] {
            let (shown, more) = DistributionMonthLine.capped(Array(lines.prefix(n)), most: 5)
            return [shown.count, more]
        }
        XCTAssertEqual(capped(0), [0, 0])
        XCTAssertEqual(capped(5), [5, 0], "a full card needs no way to the rest")
        XCTAssertEqual(capped(6), [4, 2], "the last line is the button")
        XCTAssertEqual(capped(7), [4, 3])
    }

    func testAClickedMonthIsThatOfTheBarElseOfTheNewestYearThatPaid() {
        let d = data([("2024-02", "A", 1), ("2025-02", "A", 1), ("2026-05", "A", 1)])
        let years = [2024, 2025, 2026]
        XCTAssertEqual(DistributionMonthBar.payingMonth(2, years: years, preferred: 2024, in: d), "2024-02")
        XCTAssertEqual(DistributionMonthBar.payingMonth(2, years: years, preferred: 2026, in: d), "2025-02")
        XCTAssertNil(DistributionMonthBar.payingMonth(3, years: years, preferred: nil, in: d))
    }

    func testMonthBarsHaveTwelveMonthsPerShownYear() {
        let d = data([("2025-02", "A", 100), ("2026-02", "A", 150), ("2026-02", "B", 50)])
        let bars = DistributionMonthBar.make(d, years: [2026, 2025])
        XCTAssertEqual(bars.count, 24)
        XCTAssertEqual(bars[1], DistributionMonthBar(year: 2025, month: 2, cents: 100))
        XCTAssertEqual(bars[13], DistributionMonthBar(year: 2026, month: 2, cents: 200))
        XCTAssertEqual(bars[12].cents, 0)
    }

    func testTheRunningYearIsComparedUpToTheSameDayOfTheYearBefore() {
        let running = DistributionGrowth.spans(year: 2026, today: day("2026-06-15"))
        XCTAssertEqual(running.now.from, "2026-01-01")
        XCTAssertEqual(running.now.to, "2026-06-15")
        XCTAssertEqual(running.before.from, "2025-01-01")
        XCTAssertEqual(running.before.to, "2025-06-15", "not the whole month: a payment on 20 June 2025 has no counterpart yet")
        XCTAssertTrue(running.toDate)
        let closed = DistributionGrowth.spans(year: 2025, today: day("2026-06-15"))
        XCTAssertEqual(closed.now.from, "2025-01-01")
        XCTAssertEqual(closed.now.to, "2025-12-31")
        XCTAssertEqual(closed.before.from, "2024-01-01")
        XCTAssertEqual(closed.before.to, "2024-12-31")
        XCTAssertFalse(closed.toDate)
        XCTAssertEqual(DistributionGrowth.spans(year: 2028, today: day("2028-02-29")).before.to, "2027-02-28")
    }

    func testTheChangeNeedsAPaymentBefore() {
        let today = day("2026-06-15")
        var d = DistributionData(all: [currency("EUR", net: 0)])
        d.spanNow = [currency("EUR", net: 150)]
        d.spanBefore = [currency("EUR", net: 100), currency("USD", net: 900)]
        XCTAssertEqual(d.growth(2026, today: today)?.now, 150)
        XCTAssertEqual(d.growth(2026, today: today)?.before, 100, "euro only")
        XCTAssertEqual(d.growth(2026, today: today)?.percent ?? 0, 50, accuracy: 0.001)
        d.spanBefore = []
        XCTAssertNil(d.growth(2026, today: today))
    }

    func testTheAveragePerMonthCountsTheMonthsBegun() {
        let today = day("2026-06-15")
        XCTAssertEqual(DistributionData.monthsCovered(year: 2026, firstYear: 2024, today: today), 6, "running year up to this month")
        XCTAssertEqual(DistributionData.monthsCovered(year: 2025, firstYear: 2024, today: today), 12)
        XCTAssertEqual(DistributionData.monthsCovered(year: nil, firstYear: 2024, today: today), 30, "every year from January of the first")
        XCTAssertEqual(DistributionData.monthsCovered(year: 2027, firstYear: 2024, today: today), 0)
        XCTAssertEqual(DistributionData.monthsCovered(year: nil, firstYear: nil, today: today), 0)
    }

    func testYieldNeedsValueOrCost() {
        let y = DistributionYield.make(grossCents: 300, valueCents: 10_000, costCents: 0)
        XCTAssertEqual(y.current ?? 0, 3, accuracy: 0.001)
        XCTAssertNil(y.onCost)
        XCTAssertEqual(DistributionYield.make(grossCents: 0, valueCents: 10_000, costCents: 5_000), DistributionYield())
    }

    private func dividend(_ id: Int64, _ date: String, isin: String = "DE1", value: Int64, quantity: Double = 10,
                          price: Int64 = 0, taxes: Int64 = 0, currency: String = "EUR", netOnly: Bool = false) -> SecurityTransaction {
        SecurityTransaction(id: id, accountId: 1, externalId: "d\(id)", bookingDate: date, settlementDate: "", isin: isin,
                            wkn: "", name: "Aktie \(isin)", direction: .dividend, quantity: quantity, priceCents: price,
                            currency: currency, valueCents: value, feesCents: 0, taxesCents: taxes, accruedInterestCents: 0,
                            fxRate: nil, bookingText: "", cashTransactionId: nil, netOnly: netOnly)
    }

    func testAnAmountKnownOnlyNetIsNotComparedWithAGrossOne() {
        let list = [
            dividend(1, "2024-05-07", value: 800, netOnly: true),
            dividend(2, "2025-05-06", value: 880, netOnly: true),
            dividend(3, "2026-05-06", value: 1_200, taxes: 200),
        ]
        XCTAssertEqual(DistributionPayment.month("2025-05", in: list)[0].changePercent ?? 0, 10, accuracy: 0.001)
        XCTAssertNil(DistributionPayment.month("2026-05", in: list)[0].changePercent)
    }

    func testNetOnlyPaymentsAreFoundInTheTwelveMonthsOfTheYield() {
        let list = [dividend(1, "2026-02-10", value: 800, netOnly: true), dividend(2, "2025-02-10", value: 900, taxes: 100)]
        let today = DateText.date("2026-06-15")!
        let (from, to) = DistributionRange.lastTwelveMonths(today: today)
        XCTAssertTrue(DistributionData.hasNetOnly(list, from: from, to: to))
        XCTAssertTrue(DistributionData.hasNetOnly(list, from: from, to: to, currency: "EUR"))
        XCTAssertFalse(DistributionData.hasNetOnly(list, from: from, to: to, currency: "USD"), "not in the yield's currency")
        let (first, last) = DistributionRange.bounds(year: 2025, today: today)
        XCTAssertFalse(DistributionData.hasNetOnly(list, from: first, to: last), "the year shown has none")
    }

    func testPaymentsOfAMonthCompareTheAmountPerShareWithTheYearBefore() {
        let list = [
            dividend(1, "2025-05-07", value: 1_000, quantity: 10),         // 1,00 € per share
            dividend(2, "2026-05-06", value: 2_200, quantity: 20, taxes: 580), // 1,10 € per share, more shares
            dividend(3, "2026-05-20", isin: "DE2", value: 500, price: 50),
            dividend(4, "2026-04-30", value: 999),
        ]
        let may = DistributionPayment.month("2026-05", in: list)
        XCTAssertEqual(may.map(\.id), [2, 3])
        XCTAssertEqual(may[0].netCents, 1_620)
        XCTAssertEqual(may[0].perShareCents, 110)
        XCTAssertEqual(may[0].changePercent ?? 0, 10, accuracy: 0.001)
        XCTAssertEqual(may[1].perShareCents, 50)
        XCTAssertNil(may[1].changePercent)
    }

    func testMonthTilesHoldTheYearsPaymentsOfEveryCurrency() {
        let list = [
            dividend(1, "2025-05-07", value: 1_000),
            dividend(2, "2026-05-06", value: 2_200, taxes: 580),
            dividend(3, "2026-05-20", isin: "US1", value: 1_700, currency: "USD"),
            dividend(4, "2026-11-30", value: 999),
        ]
        let months = DistributionPayment.byMonth(year: 2026, in: list)
        XCTAssertEqual(months.keys.sorted(), [5, 11])
        XCTAssertEqual(months[5]?.map(\.id), [2, 3])
        XCTAssertNil(months[6])
    }

    func testOtherCurrenciesStayApart() {
        let usd = DistributionCurrency(currency: "USD", amounts: amounts(498), months: [], cells: [], securities: [])
        var d = data([("2026-01", "A", 100)])
        d.byYear[2026] = d.all + [usd]
        XCTAssertEqual(d.otherCurrencies(2026).map(\.currency), ["USD"])
        XCTAssertEqual(d.primaryPeriod(2026)?.amounts.netCents, 100)
        XCTAssertEqual(d.otherCurrencies(2025).count, 0)
    }

    @MainActor
    func testAnUnfinishedYearSaysSoFarBesideTheRhythm() {
        XCTAssertEqual(DistributionRhythm.paymentsLine(3, rhythm: .quarterly, running: true), "Bisher 3 Zahlungen (quartalsweise)")
        XCTAssertEqual(DistributionRhythm.paymentsLine(4, rhythm: .quarterly, running: false), "4 Zahlungen (quartalsweise)")
        XCTAssertEqual(DistributionRhythm.paymentsLine(1, rhythm: .unknown, running: false), "1 Zahlung")
        XCTAssertEqual(DistributionRhythm.paymentsLine(2, rhythm: nil, running: false), "2 Zahlungen")
    }

    func testAStoredPriceDoesNotReplaceGrossByQuantity() {
        var t = dividend(1, "2026-05-02", value: 1000)
        t.priceCents = 80   // derived from the net amount
        XCTAssertEqual(DistributionPayment.perShare(t), 100)
        var changed = t
        changed.priceCents = 90
        XCTAssertNotEqual(DistributionData.revision(of: [t]), DistributionData.revision(of: [changed]))
    }

    func testNoYieldWhileADepotsPositionsAreUnknown() {
        let paid = [dividend(1, "2026-05-02", value: 1000)]   // of depot 1
        func cover(_ balance: Int64, _ stichtag: String?) -> Bool {
            DistributionYield.positionsCover([(1, balance)], positions: [:], transactions: paid, stichtag: stichtag)
        }
        XCTAssertFalse(cover(500, nil))
        XCTAssertTrue(cover(0, nil))              // sold out: nothing of its value is missing
        XCTAssertFalse(cover(0, "2026-06-30"))    // it paid before the Stichtag, its value then is unknown
        XCTAssertTrue(cover(0, "2028-06-30"))
        // a Stichtag whose positions do not add up to the depot's total
        XCTAssertFalse(DistributionYield.positionsCover([(1, 0)], positions: [:], transactions: [], stichtag: "2028-06-30",
                                                        incomplete: [1]))
    }

    func testTheSearchFindsPaymentsByNameAndIsin() {
        let list = [dividend(1, "2026-05-02", isin: "DE1", value: 1000), dividend(2, "2026-05-03", isin: "US2", value: 500)]
        XCTAssertEqual(DistributionData.matching(list, query: "us2").map(\.id), [2])
        XCTAssertEqual(DistributionData.matching(list, query: "Aktie DE").map(\.id), [1])
        XCTAssertEqual(DistributionData.matching(list, query: " ").map(\.id), [1, 2])
    }

    /// Found by a name only an old purchase carries, or only another year's payment: „Je Wertpapier“ and „Einzeln“ show the same.
    func testTheSearchFindsTheSameSecuritiesInBothViewsOfThePayments() {
        var bought = dividend(1, "2024-01-10", value: 1_000), old = dividend(2, "2025-05-02", isin: "DE2", value: 300)
        bought.direction = .buy
        bought.name = "Altname"
        old.name = "Vorname"
        let list = [bought, old, dividend(3, "2026-05-02", value: 200), dividend(4, "2026-05-03", value: 70, currency: "USD"),
                    dividend(5, "2026-05-04", isin: "DE2", value: 400), dividend(6, "2026-05-05", isin: "DE3", value: 500)]
        let euro = DistributionCurrency(currency: "EUR", amounts: amounts(1_100), months: [], cells: [],
                                        securities: [security("DE1", 200, .annual), security("DE2", 400, .annual), security("DE3", 500, .annual)])
        let dollar = DistributionCurrency(currency: "USD", amounts: amounts(70), months: [], cells: [], securities: [security("DE1", 70, .annual)])
        let d = DistributionData(all: [euro, dollar], byYear: [2026: [euro, dollar]], lastYear: [euro]), today = day("2026-06-15")
        for (query, ids, rows) in [("altname", [3, 4], ["EUR|DE1", "USD|DE1"]), ("vorname", [5], ["EUR|DE2"]), ("de3", [6], ["EUR|DE3"]), ("nichts", [], [])] {
            let found = DistributionData.matching(list, query: query)
            XCTAssertEqual(DistributionPayment.paid(found, year: 2026, today: today).map(\.id), ids.map(Int64.init), query)
            let table = DistributionSecurityRow.groups(d, year: 2026, today: today, transactions: list, positions: [:], showsYields: false,
                                                       keys: Set(found.map { "\($0.currency)|\(DistributionPayment.key($0))" }))
            XCTAssertEqual(table.flatMap(\.rows).map(\.id), rows, query)
        }
    }

    /// With amounts hidden the badge must not tell by its colour whether the figure rose or fell.
    @MainActor
    func testTheRedactedGrowthBadgeHasNeitherTextNorColour() throws {
        for percent in [10.0, -10] {
            let badge = DistributionGrowthBadge(percent: percent, toDate: false)
            XCTAssertTrue(try DrawnContent(badge).contains(DistributionsView.signedPercent(percent)))
            XCTAssertTrue(try drawsColor(badge))
            let hidden = badge.environment(\.reportRedaction, .amounts)
            XCTAssertTrue(try drawsColor(badge, .opaqueInk))
            try assertMasked(hidden)
        }
    }

    func testOnlyTheDistributionsTileOpensTheDistributions() {
        var opened = 0
        let tiles = DepotKPIs.securities(assets: [], transactions: [], currency: "EUR", periodTitle: "2026",
                                         from: nil, to: nil, showDistributions: { opened += 1 })
        XCTAssertEqual(tiles.map { $0.action != nil }, [false, false, true, false, false])
        tiles[2].action?()
        XCTAssertEqual(opened, 1)
        XCTAssertEqual(DepotTab.allCases, [.positions, .activities, .distributions, .plans])
        XCTAssertEqual(AccountPresentation.securities(1).shortcutCount, 4, "⌘1 to ⌘4 in a depot")
        XCTAssertEqual(AccountPresentation.bookings.shortcutCount, 3)
    }
}
