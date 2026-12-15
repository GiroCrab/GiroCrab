import SwiftUI
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The savings plans tab of a depot: search, period window and figures, on the demo depot with two ETF plans.
@MainActor
final class DepotPlansTests: XCTestCase {
    private var model: AppModel!
    private var depot: Int64 = 0

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        depot = try XCTUnwrap(model.allAccounts.first { $0.name == "Welt-Depot ETF" }).id
    }

    private func plans(offset: UInt32 = 0) throws -> InvestmentDashboard {
        try XCTUnwrap(model.vault).depotSavingsPlans(accountId: depot, months: 6, endOffsetMonths: offset)
    }

    func testTheSearchKeepsTheMatchingPlansAndTheirTotals() throws {
        let all = try plans()
        XCTAssertEqual(all.plans.count, 2)
        XCTAssertEqual(DepotPlans.matching(all, query: "").plans.count, 2)
        let one = DepotPlans.matching(all, query: "vanguard")
        XCTAssertEqual(one.plans.map(\.merchant.name).count, 1)
        XCTAssertTrue(one.plans[0].merchant.name.lowercased().contains("vanguard"))
        XCTAssertEqual(one.totalMonthlyCents, one.plans.filter(\.active).reduce(0) { $0 + $1.monthlyCents })
        XCTAssertLessThan(one.totalMonthlyCents, all.totalMonthlyCents)
        // by ISIN as well
        XCTAssertEqual(DepotPlans.matching(all, query: all.plans[0].merchant.isin).plans.count, 1)
        XCTAssertTrue(DepotPlans.matching(all, query: "gibt es nicht").plans.isEmpty)
    }

    func testAnEarlierPageEndsBeforeTheNewest() throws {
        let now = try plans()
        let before = try plans(offset: 6)
        XCTAssertEqual(now.months.count, 6)
        XCTAssertEqual(before.months.count, 6)
        XCTAssertLessThan(try XCTUnwrap(before.months.last), try XCTUnwrap(now.months.first))
    }

    private func day(_ s: String) -> Date { DateText.date(s)! }

    func testTheWindowFollowsThePeriod() {
        let now = day("2026-12-11")
        // since the start of the year: January to December, ending this month
        XCTAssertTrue(DepotPlans.window(from: "2026-01-01", to: "2026-12-31", earliest: nil, now: now) == (12, 0))
        // a past year ends twelve months back
        XCTAssertTrue(DepotPlans.window(from: "2025-01-01", to: "2025-12-31", earliest: nil, now: now) == (12, 12))
        // the whole period starts at the first activity
        XCTAssertTrue(DepotPlans.window(from: nil, to: nil, earliest: "2024-03-08", now: now) == (34, 0))
        // without any activity: this month only; a very long period is capped
        XCTAssertTrue(DepotPlans.window(from: nil, to: nil, earliest: nil, now: now) == (1, 0))
        XCTAssertTrue(DepotPlans.window(from: "1990-01-01", to: nil, earliest: nil, now: now, maxMonths: 120) == (120, 0))
    }

    func testTheFiguresCountPausedMonthsOnlyBetweenRuns() throws {
        var d = try plans()
        XCTAssertEqual(d.plans.count, 2)
        // plan 1: starts in month 3 (no pause before it), skips month 5
        d.plans[0].executions = d.months.enumerated().map { i, m in PlanExecution(month: m, amountCents: [0, 0, 100, 100, 0, 100][i]) }
        d.plans[1].executions = d.months.map { PlanExecution(month: $0, amountCents: 50) }
        let f = DepotPlanFigures(d)
        XCTAssertEqual(f.investedCents, 300 + 6 * 50)
        // calendar months with a run, not plans × months
        XCTAssertEqual(f.executedMonths, 6)
        XCTAssertEqual(f.pausedMonths, 1)
        XCTAssertEqual(f.months, 6)
        XCTAssertEqual(f.averageCents, 100)
        XCTAssertEqual(f.monthlyCents, d.totalMonthlyCents)
    }

    func testTheAverageIsRoundedToTheNearestCent() throws {
        var d = try plans()
        d.plans = [d.plans[0]]
        func average(_ cents: [Int64]) -> Int64 {
            d.months = cents.indices.map { String(format: "2026-%02d", $0 + 1) }
            d.plans[0].executions = zip(d.months, cents).map { PlanExecution(month: $0, amountCents: $1) }
            return DepotPlanFigures(d).averageCents
        }
        // 7.250,00 € in 12 months is 604,1666… €: 604,17 €, not cut to 604,16 €
        XCTAssertEqual(average([725_000] + Array(repeating: 0, count: 11)), 60_417)
        XCTAssertEqual(average([1, 0]), 1)      // half a cent rounds up
        XCTAssertEqual(average([1, 0, 0]), 0)   // a third stays down
        XCTAssertEqual(average([600, 600]), 600)
    }

    func testTheGridPagesWithinThePeriodNewestFirst() {
        let months = (1...12).map { String(format: "2026-%02d", $0) }
        let newest = DepotPlans.page(months, size: 6, back: 0)
        XCTAssertEqual(newest.shown, Array(months.suffix(6)))
        XCTAssertTrue(newest.earlier)
        XCTAssertFalse(newest.later)
        let older = DepotPlans.page(months, size: 6, back: 6)
        XCTAssertEqual(older.shown, Array(months.prefix(6)))
        XCTAssertFalse(older.earlier)
        XCTAssertTrue(older.later)
        // paging past the start stops at the first full page; a period shorter than a page shows it whole
        XCTAssertEqual(DepotPlans.page(months, size: 9, back: 9).shown, Array(months.prefix(9)))
        XCTAssertEqual(DepotPlans.page(months, size: 9, back: 9).back, 3)
        let short = DepotPlans.page(Array(months.prefix(3)), size: 6, back: 0)
        XCTAssertEqual(short.shown.count, 3)
        XCTAssertFalse(short.earlier || short.later)
    }

    func testTheGridShowsTheLastMonthsOfThePeriod() throws {
        let d = try plans()
        let last = DepotPlans.matching(d, query: "", lastMonths: 4)
        XCTAssertEqual(last.months, Array(d.months.suffix(4)))
        XCTAssertEqual(last.plans.count, d.plans.count)
    }

    func testTheChartKeepsMonthsWithoutRunsInItsRange() throws {
        let d = try XCTUnwrap(DepotPlans.monthDomain(["2026-01", "2026-02", "2026-03"]))
        XCTAssertEqual(DateText.date("2026-01-01"), d.lowerBound)
        XCTAssertEqual(DateText.date("2026-04-01"), d.upperBound)
        XCTAssertNil(DepotPlans.monthDomain([]))
        XCTAssertNotEqual(DepotPlans.key(("2026-01-01", nil)), DepotPlans.key((nil, "2026-01-01")))
    }

    private func pixels(_ view: some View) throws -> Data {
        let r = ImageRenderer(content: view.frame(width: 420, height: 220).background(Color.white))
        r.scale = 1
        let image = try XCTUnwrap(r.cgImage)
        return try XCTUnwrap(image.dataProvider?.data as Data?)
    }

    /// Amounts (bar widths, shares) are hidden for `.amounts`, names only for `.labels`; with none nothing is.
    func testTheShareCardHidesAmountsAndNamesAsRequested() throws {
        let card = DepotPlanShareCard(dashboard: try plans(), currency: "EUR")
        let plain = try pixels(card)
        let amounts = try pixels(card.environment(\.reportRedaction, .amounts))
        let labels = try pixels(card.environment(\.reportRedaction, .labels))
        XCTAssertNotEqual(plain, amounts)
        XCTAssertNotEqual(plain, labels)
        XCTAssertNotEqual(amounts, labels)
    }

    func testTheHeaderChartIsHiddenWithAmountsRedaction() throws {
        let header = DepotPlansChart(dashboard: try plans(), currency: "EUR").environment(model)
        XCTAssertNotEqual(try pixels(header), try pixels(header.environment(\.reportRedaction, .amounts)))
    }
}
