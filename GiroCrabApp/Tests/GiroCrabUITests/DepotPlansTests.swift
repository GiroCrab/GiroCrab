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

    func testThePeriodsKeyTellsOpenEndsApart() {
        XCTAssertNotEqual(DepotPlans.key(("2026-01-01", nil)), DepotPlans.key((nil, "2026-01-01")))
    }

    /// A long name wraps beside its amount, so that the amount stays on an iPhone's screen, and pushes the next line down.
    func testALongNameWrapsBesideItsAmount() throws {
        let card = { (name: String) in
            try DrawnContent(DistributionHintCard(hint: .init(title: "August", lines: [
                .init(label: name, value: "12.345,67 €", color: .red), .init(label: "Next", value: "1,00 €", color: .blue),
            ])).fixedSize())
        }
        let short = try card("World"), long = try card("Emerging Markets World Climate Paris Aligned UCITS ETF USD (Acc)")
        XCTAssertLessThan(long.size.width, 340)
        XCTAssertGreaterThan(long.size.height, short.size.height + 10)
        for text in ["12.345,67 €", "Next", "1,00 €", "(Acc)"] { XCTAssertTrue(long.contains(text), "\(text): \(long.text)") }
    }

    func testPlansOfOneNameAreToldApart() throws {
        var d = try plans()
        XCTAssertEqual(DepotPlansChart.names(d.plans), d.plans.map(\.merchant.name), "different names stay as they are")
        // both known as the same fund, or only by their issuer: the ISIN of that entry says nothing about them
        for known in ["IE00BK5BQT80", ""] {
            for (i, key) in ["security:IE00BK5BQT80", "security:IE00B3RBWM25"].enumerated() {
                d.plans[i].merchant.name = "Vanguard"
                d.plans[i].merchant.isin = known
                d.plans[i].merchant.key = key
            }
            XCTAssertEqual(DepotPlansChart.names(d.plans), ["Vanguard IE00BK5BQT80", "Vanguard IE00B3RBWM25"])
        }
        // the bank gave no ISIN
        d.plans[1].merchant.key = "security:vanguard ftse japan"
        XCTAssertEqual(DepotPlansChart.names(d.plans)[1], "Vanguard (vanguard ftse japan)")
        d.plans[1].merchant.key = "security:ie00b3rbwm25"
        XCTAssertEqual(DepotPlansChart.names(d.plans)[1], "Vanguard IE00B3RBWM25")
    }

    /// Which plan paid how much stands nowhere else in the chart.
    func testTheCardOfAMonthNamesWhatEachPlanPaid() throws {
        var d = try plans()
        let month = try XCTUnwrap(d.months.first), other = try XCTUnwrap(d.months.last)
        d.plans[0].executions = [PlanExecution(month: month, amountCents: 50_00), PlanExecution(month: other, amountCents: 50_00)]
        d.plans[1].executions = [PlanExecution(month: month, amountCents: 25_00), PlanExecution(month: other, amountCents: 0)]
        let both = try XCTUnwrap(DepotPlansChart.hint(d, month: month, currency: "USD"))
        XCTAssertEqual(both.lines.map(\.value), [50_00, 25_00, 75_00].map { Money.format($0, currency: "USD") })
        XCTAssertEqual(both.lines.prefix(2).map(\.label), d.plans.map(\.merchant.name))
        XCTAssertEqual(DepotPlansChart.hint(d, month: other, currency: "USD")?.lines.count, 1, "one plan needs no sum")
        XCTAssertNil(DepotPlansChart.hint(d, month: "1999-01", currency: "USD"), "nothing paid, no card")
        let hidden = try DrawnContent(DistributionHintCard(hint: both).environment(\.reportRedaction, .labels))
        for plan in d.plans { XCTAssertFalse(hidden.contains(plan.merchant.name), hidden.text) }

        // names told apart by their ISIN hide it as personal, plain names stay
        let personal = { (d: InvestmentDashboard) in
            try DrawnContent(DistributionHintCard(hint: XCTUnwrap(DepotPlansChart.hint(d, month: month, currency: "USD")))
                .environment(\.reportRedaction, .personal)).text
        }
        let plain = try personal(d)
        for plan in d.plans { XCTAssertTrue(plain.contains(plan.merchant.name), plain) }
        let isins = ["IE00BK5BQT80", "IE00B3RBWM25"]
        for (i, isin) in isins.enumerated() {
            d.plans[i].merchant.name = "Vanguard"
            d.plans[i].merchant.key = "security:\(isin)"
        }
        XCTAssertEqual(DepotPlansChart.hint(d, month: month, currency: "USD")?.lines.prefix(2).map(\.label), isins.map { "Vanguard \($0)" })
        let twins = try personal(d)
        for isin in isins { XCTAssertFalse(twins.contains(isin), twins) }
    }

    /// The ISIN is the security's own, as in the list of positions, and personal like there.
    func testThePlanListShowsTheIsinOfTheSecurityAndHidesItAsPersonal() throws {
        let dashboard = try plans()
        let isins = dashboard.plans.map(\.merchant.isin)
        let held = Set(try XCTUnwrap(model.vault).listHoldings(accountId: depot).map(\.isin))
        XCTAssertTrue(isins.allSatisfy { !$0.isEmpty && held.contains($0) }, "\(isins) \(held)")
        let grid = PlanGrid(dashboard: dashboard).environment(model).frame(width: 900)
        let visible = try DrawnContent(grid), hidden = try DrawnContent(grid.environment(\.reportRedaction, .personal))
        for plan in dashboard.plans {
            XCTAssertTrue(visible.contains(plan.merchant.isin), visible.text)
            XCTAssertFalse(hidden.contains(plan.merchant.isin), hidden.text)
            XCTAssertTrue(hidden.contains(plan.merchant.name), hidden.text)
        }
    }

    /// Amounts and shares are hidden for `.amounts`, names only for `.labels`; with none nothing is.
    func testTheShareCardHidesAmountsAndNamesAsRequested() throws {
        let dashboard = try plans()
        let active = dashboard.plans.enumerated().filter { $0.element.active && $0.element.monthlyCents > 0 }
        XCTAssertEqual(active.count, 2)
        let total = max(active.reduce(Int64(0)) { $0 + $1.element.monthlyCents }, 1)
        let card = DepotPlanShareCard(dashboard: dashboard, currency: "EUR")
        try assertHidesColor(card.shareBar(active, total: total).frame(width: 420))
        // The demo plans can have equal rates. A single visible row must not satisfy both checks.
        let figures = active.flatMap { _, plan in
            [Money.format(plan.monthlyCents), DepotFormat.percent(Double(plan.monthlyCents) * 100 / Double(total), digits: 0)]
        }
        for mode: ReportRedaction in [[], .amounts, .labels] {
            let drawn = try DrawnContent(card.environment(\.reportRedaction, mode).frame(width: 900))
            XCTAssertTrue(drawn.contains(String(localized: "Anteil an der Sparrate")), drawn.text)
            for (_, plan) in active {
                XCTAssertEqual(drawn.contains(plan.merchant.name), mode != .labels, drawn.text)
            }
            for (figure, matches) in Dictionary(grouping: figures, by: { $0 }) {
                XCTAssertEqual(drawn.occurrences(of: figure), mode == .amounts ? 0 : matches.count, drawn.text)
            }
        }
    }

    func testTheHeaderChartIsHiddenWithAmountsRedaction() throws {
        let dashboard = try plans()
        let chart = DepotPlansChart(dashboard: dashboard, currency: "EUR")
        try assertHidesColor(chart.chart(dashboard).frame(width: 420))
        let header = chart.environment(model).frame(width: 420, height: 220)
        let visible = try DrawnContent(header), hidden = try DrawnContent(header.environment(\.reportRedaction, .amounts))
        XCTAssertTrue(visible.contains(Money.symbol("EUR")))
        XCTAssertTrue(visible.contains(model.depotPeriodTitle))
        XCTAssertEqual(hidden.text.trimmingCharacters(in: .whitespacesAndNewlines), model.depotPeriodTitle)
    }
    /// „Konsum vs. Investition“: the height of a column gives its amount away, so the whole chart is hidden.
    func testTheConsumptionChartIsHiddenWithAmountsRedaction() throws {
        let dashboard = try XCTUnwrap(model.vault).investmentDashboard(months: 6)
        XCTAssertTrue(dashboard.monthly.contains { $0.investmentCents > 0 }, "control: there is a column")
        let chart = InvestmentFlowChart(dashboard: dashboard).frame(width: 420)
        let hidden = chart.environment(\.reportRedaction, .amounts)
        XCTAssertTrue(try drawsColor(chart))
        XCTAssertFalse(try drawsColor(hidden))
        let title = String(localized: "Konsum vs. Investition")
        XCTAssertTrue(try DrawnContent(chart).contains(title))
        XCTAssertEqual(try DrawnContent(hidden).text.trimmingCharacters(in: .whitespacesAndNewlines), title)
    }
}
