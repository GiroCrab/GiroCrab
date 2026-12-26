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
        return DistributionData(all: [eur], period: [eur], lastYear: [eur])
    }

    private func day(_ s: String) -> Date { DateText.date(s)! }

    private func currency(_ code: String, net: Int64) -> DistributionCurrency {
        DistributionCurrency(currency: code, amounts: amounts(net), months: [], cells: [], securities: [])
    }

    func testYearBarsReachTheRunningYearAndFoldTheSmallestSecurities() {
        let cells = (1...7).map { ("202\($0 % 3 + 3)-05", "S\($0)", Int64($0) * 100) }
        let (bars, named) = DistributionBar.years(data(cells), currentYear: 2026)
        XCTAssertEqual(bars.map(\.id), ["2023", "2024", "2025", "2026"])
        XCTAssertEqual(named, ["S7", "S6", "S5", "S4", "S3"])
        XCTAssertEqual(bars.map(\.totalCents), [Int64(900), 1200, 700, 0])
        XCTAssertEqual(bars[0].parts, [.init(id: "S6", cents: 600), .init(id: "S3", cents: 300)])
        XCTAssertEqual(bars[1].parts.last, .init(id: DistributionBar.restKey, cents: 100))
    }

    func testYearBarsShowTheNewestFiveYearsOnly() {
        let (five, fiveNamed) = DistributionBar.years(data([("2019-03", "Old", 9_000), ("2025-05", "A", 100)]), currentYear: 2026)
        XCTAssertEqual(five.map(\.id), ["2022", "2023", "2024", "2025", "2026"])
        XCTAssertEqual(fiveNamed, ["A"], "a security only paid in older years gets no colour")
        XCTAssertEqual(five.map(\.totalCents), [Int64(0), 0, 0, 100, 0])
    }

    func testMonthBarsHaveTwelveMonthsPerShownYear() {
        let d = data([("2025-02", "A", 100), ("2026-02", "A", 150), ("2026-02", "B", 50)])
        let bars = DistributionMonthBar.make(d, years: [2026, 2025])
        XCTAssertEqual(bars.count, 24)
        XCTAssertEqual(bars[1], DistributionMonthBar(year: 2025, month: 2, cents: 100))
        XCTAssertEqual(bars[13], DistributionMonthBar(year: 2026, month: 2, cents: 200))
        XCTAssertEqual(bars[12].cents, 0)
    }

    func testTheNewestThreeYearsAreShownFirst() {
        let span = DistributionYears.span(data([("2021-02", "A", 1), ("2024-05", "A", 1)]), currentYear: 2026)
        XCTAssertEqual(span, [2022, 2023, 2024, 2025, 2026], "the newest five, years without payments up to the running year count")
        XCTAssertEqual(DistributionYears.defaultShown(span), [2024, 2025, 2026])
        XCTAssertEqual(DistributionYears.span(DistributionData(), currentYear: 2026), [])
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
        var d = DistributionData()
        d.spanNow = [currency("EUR", net: 150)]
        d.spanBefore = [currency("EUR", net: 100), currency("USD", net: 900)]
        XCTAssertEqual(d.growth?.now, 150)
        XCTAssertEqual(d.growth?.before, 100, "euro only")
        XCTAssertEqual(d.growth?.percent ?? 0, 50, accuracy: 0.001)
        d.spanBefore = []
        XCTAssertNil(d.growth)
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
        XCTAssertEqual(months[5]?.map(\.id), [3, 2]) // largest net first, the dollar payment kept apart by its currency
        XCTAssertNil(months[6])
    }

    func testOtherCurrenciesStayApart() {
        let usd = DistributionCurrency(currency: "USD", amounts: amounts(498), months: [], cells: [], securities: [])
        var d = data([("2026-01", "A", 100)])
        d.period.append(usd)
        XCTAssertEqual(d.otherCurrencies.map(\.currency), ["USD"])
        XCTAssertEqual(d.primaryPeriod?.amounts.netCents, 100)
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

    func testSavedYearsOutsideTheSpanFallBackToTheNewestOnes() {
        XCTAssertEqual(DistributionYears.shown(pick: [2026], span: [2017, 2018, 2019], chosen: nil), [2017, 2018, 2019])
        XCTAssertEqual(DistributionYears.shown(pick: [2018, 2026], span: [2017, 2018, 2019], chosen: nil), [2018])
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

    /// With amounts hidden the badge must not tell by its colour whether the figure rose or fell.
    @MainActor
    func testTheRedactedGrowthBadgeLooksTheSameForARiseAndAFall() throws {
        func pixels(_ percent: Double, _ redaction: ReportRedaction) throws -> Data {
            let badge = DistributionGrowthBadge(percent: percent, toDate: false)
                .environment(\.reportRedaction, redaction).frame(width: 260, height: 60).background(Color.white)
            let renderer = ImageRenderer(content: badge)
            renderer.scale = 1
            return try XCTUnwrap(XCTUnwrap(renderer.cgImage).dataProvider?.data as Data?)
        }
        XCTAssertEqual(try pixels(10, .amounts), try pixels(-10, .amounts))
        XCTAssertNotEqual(try pixels(10, []), try pixels(-10, []))
    }

    func testOnlyTheDistributionsTileOpensTheDistributions() {
        var opened = 0
        let tiles = DepotKPIs.securities(assets: [], transactions: [], currency: "EUR", periodTitle: "2026",
                                         from: nil, to: nil, showDistributions: { opened += 1 })
        XCTAssertEqual(tiles.map { $0.action != nil }, [false, false, true, false])
        tiles[2].action?()
        XCTAssertEqual(opened, 1)
        XCTAssertEqual(DepotTab.allCases, [.positions, .activities, .distributions, .plans])
        XCTAssertEqual(AccountPresentation.securities(1).shortcutCount, 4, "⌘1 to ⌘4 in a depot")
        XCTAssertEqual(AccountPresentation.bookings.shortcutCount, 3)
    }
}
