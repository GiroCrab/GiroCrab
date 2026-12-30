import SwiftUI
import GiroCrabCore

/// The months the "Sparpläne" tab of a depot covers and its figures. The tab follows the app's period (the
/// chart chips): no paging of its own. Layout: `docs/DEPOT_UND_VERMOEGEN_UI.md`.
extension DepotPlans {
    /// The months for `depotSavingsPlans`: from the period's first to its last month (open start: the month
    /// of the first activity, open or future end: this month), at most `maxMonths`, and how many months
    /// before this month the window ends.
    static func window(from: String?, to: String?, earliest: String?, now: Date = Date(),
                       maxMonths: Int = 120) -> (months: Int, endOffset: Int) {
        let cal = Calendar(identifier: .gregorian)
        let current = cal.component(.year, from: now) * 12 + cal.component(.month, from: now) - 1
        func index(_ s: String?) -> Int? {
            guard let s, s.count >= 7, let y = Int(s.prefix(4)), let m = Int(s.dropFirst(5).prefix(2)) else { return nil }
            return y * 12 + m - 1
        }
        let end = min(index(to) ?? current, current)
        let start = min(max(index(from) ?? index(earliest) ?? end, end - maxMonths + 1), end)
        return (end - start + 1, current - end)
    }

    /// Identifies a period (`depotPeriodRange`) for comparing.
    static func key(_ period: (String?, String?)) -> String { (period.0 ?? "") + "…" + (period.1 ?? "") }

    /// One page of the plans grid: `size` months ending `back` months before the period's last month
    /// (clamped to the period, returned as `back`), and whether there are earlier or later months to page to.
    static func page(_ months: [String], size: Int, back: Int) -> (shown: [String], back: Int, earlier: Bool, later: Bool) {
        let size = max(min(size, months.count), 0)
        let back = min(max(back, 0), months.count - size)
        let end = months.count - back
        return (Array(months[(end - size)..<end]), back, end - size > 0, back > 0)
    }
}

/// What the plans of the shown months add up to: one value each, for the header line.
struct DepotPlanFigures: Equatable {
    var investedCents: Int64 = 0
    var months = 0
    /// Calendar months with at least one run of any plan.
    var executedMonths = 0
    /// Skipped runs: months a plan did not run between its first and its last run in the window (each plan
    /// counts on its own; not before a plan started).
    var pausedMonths = 0
    var activePlans = 0
    var monthlyCents: Int64 = 0

    /// Paid in ÷ months of the period (months without a run count too).
    /// Rounded half away from zero to the cent (7.250,00 € in 12 months: 604,17 €).
    var averageCents: Int64 {
        guard months > 0 else { return 0 }
        let m = Int64(months)
        let (q, r) = investedCents.quotientAndRemainder(dividingBy: m)
        return 2 * abs(r) >= m ? q + investedCents.signum() : q
    }

    init(_ d: InvestmentDashboard) {
        months = d.months.count
        activePlans = d.plans.filter(\.active).count
        monthlyCents = d.totalMonthlyCents
        var ran = Set<String>()
        for plan in d.plans {
            let amounts = plan.executions.map(\.amountCents)
            investedCents += amounts.reduce(0, +)
            ran.formUnion(plan.executions.filter { $0.amountCents > 0 }.map(\.month))
            if let first = amounts.firstIndex(where: { $0 > 0 }), let last = amounts.lastIndex(where: { $0 > 0 }) {
                pausedMonths += amounts[first...last].filter { $0 <= 0 }.count
            }
        }
        executedMonths = ran.count
    }
}

/// The plans' colour: by their place in the depot's list, the same in the chart and the share card.
private func planColor(_ index: Int) -> Color { WealthPalette.color(index) }

/// Header of the "Sparpläne" tab, below the depot's name and value: what was paid in over the period,
/// the period chips and the paid-in amount of each month, stacked by plan.
struct DepotPlansChart: View {
    @Environment(AppModel.self) private var model
    @Environment(\.reportRedaction) private var redaction
    let dashboard: InvestmentDashboard?
    let currency: String

    @State private var pointer = ColumnPointer()

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .center, spacing: 12) {
                    summary
                    Spacer(minLength: 8)
                    ChartPeriodChips(forDepot: true)
                }
                VStack(alignment: .leading, spacing: 8) {
                    ChartPeriodChips(forDepot: true)
                    summary
                }
            }
            if let dashboard, !dashboard.plans.isEmpty {
                chart(dashboard).chartArea()
            }
        }
        .columnCard(pointer) { month in
            if let hint = dashboard.flatMap({ Self.hint($0, month: month, currency: currency) }) { DistributionHintCard(hint: hint) }
        }
    }

    @ViewBuilder
    private var summary: some View {
        if let dashboard {
            let f = DepotPlanFigures(dashboard)
            VStack(alignment: .leading, spacing: 3) {
                let invested = Text("\(Money.format(f.investedCents, currency: currency)) eingezahlt").sensitive(.amounts)
                    .appFont(.title3, weight: .semibold, monospacedDigit: true).foregroundStyle(Theme.invest).fixedSize()
                let period = Text(model.depotPeriodTitle).appFont(.callout).foregroundStyle(BandText.secondary)
                // narrow (iPhone): the period below the amount instead of breaking the amount
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .firstTextBaseline, spacing: 6) { invested; period }
                    VStack(alignment: .leading, spacing: 2) { invested; period }
                }
                Text(detail(f)).sensitive(.amounts)
                    .appFont(.caption, monospacedDigit: true).foregroundStyle(BandText.secondary)
            }
        }
    }

    /// "1.250,00 € monatlich · Ø 604,16 € je Monat im Zeitraum · 12 Monate mit Ausführung · 1× ausgesetzt · 2 aktive Pläne"
    private func detail(_ f: DepotPlanFigures) -> String {
        var executed = f.months == 1
            ? String(localized: "\(f.executedMonths) von 1 Monat mit Ausführung")
            : String(localized: "\(f.executedMonths) von \(f.months) Monaten mit Ausführung")
        if f.pausedMonths > 0 { executed += " · " + String(localized: "\(f.pausedMonths)× ausgesetzt") }
        return [String(localized: "\(Money.format(f.monthlyCents, currency: currency)) monatlich"),
                String(localized: "Ø \(Money.format(f.averageCents, currency: currency)) je Monat im Zeitraum"),
                executed,
                String(localized: "\(f.activePlans) aktive Pläne")].joined(separator: " · ")
    }

    /// Without a legend: the card names the plans of a month, the card "Anteil an der Sparrate" the colours of the active ones.
    func chart(_ d: InvestmentDashboard) -> some View {
        let running = String(DateText.iso(Date()).prefix(7)), names = Self.names(d.plans)
        return PeriodColumns(
            periods: d.months.map { .init(key: $0, title: DateText.monthLabel($0), isRunning: $0 == running) },
            pieces: d.plans.enumerated().flatMap { i, plan in
                plan.executions.filter { $0.amountCents > 0 }.map {
                    .init(period: $0.month, name: names[i], cents: $0.amountCents, color: planColor(i))
                }
            },
            currency: currency, pointer: pointer
        )
        .columnChartHeight()
        .accessibilityLabel("Eingezahlt je Monat")
        .accessibilityChartDescriptor(BarChartDescriptor(
            title: String(localized: "Eingezahlt je Monat"),
            categoryTitle: String(localized: "Monat"),
            categories: d.months.map(DateText.monthLabel),
            valueTitle: String(localized: "Betrag"),
            currency: currency,
            series: zip(names, d.plans).map { name, plan in
                let paid = Dictionary(plan.executions.map { ($0.month, $0.amountCents) }, uniquingKeysWith: +)
                return .init(name: name, values: d.months.map { Double(paid[$0] ?? 0) / 100 })
            }
        ))
        .sensitive(.amounts)
    }

    /// Funds the app knows only by their issuer, or as one fund in two share classes, have the same name: then the key tells them
    /// apart, "security:<ISIN>" or, where the bank gives none, its own name in lower case. `merchant.isin` belongs to the app's name.
    static func names(_ plans: [SavingsPlan]) -> [String] {
        let count = Dictionary(plans.map { ($0.merchant.name, 1) }, uniquingKeysWith: +)
        return plans.map { plan in
            let name = plan.merchant.name, security = plan.merchant.key.replacingOccurrences(of: "security:", with: "")
            guard count[name, default: 0] > 1, !security.isEmpty else { return name }
            let isISIN = security.range(of: "^[A-Za-z]{2}[A-Za-z0-9]{9}[0-9]$", options: .regularExpression) != nil
            return "\(name) \(isISIN ? security.uppercased() : "(\(security))")"
        }
    }

    /// What each plan paid in that month, in the order of the grid below.
    static func hint(_ d: InvestmentDashboard, month: String, currency: String) -> DistributionHint? {
        let names = names(d.plans)
        let paid = d.plans.enumerated().compactMap { i, plan -> (cents: Int64, line: DistributionHint.Line)? in
            let cents = plan.executions.filter { $0.month == month }.reduce(0) { $0 + $1.amountCents }
            guard cents > 0 else { return nil }
            // a name told apart by its ISIN is personal like the ISIN
            let kind: ReportRedaction = names[i] == plan.merchant.name ? .labels : [.personal, .labels]
            return (cents, .init(label: names[i], value: Money.format(cents, currency: currency), color: planColor(i), kind: kind))
        }
        guard !paid.isEmpty else { return nil }
        let sum = DistributionHint.Line(label: String(localized: "Summe"), value: Money.format(paid.reduce(0) { $0 + $1.cents }, currency: currency), strong: true)
        return DistributionHint(title: DateText.monthYear(month), lines: paid.map(\.line) + (paid.count > 1 ? [sum] : []))
    }
}

/// Beside the plans grid: how the monthly rate splits over the active plans (a bar and a list).
struct DepotPlanShareCard: View {
    let dashboard: InvestmentDashboard
    let currency: String

    var body: some View {
        let active = dashboard.plans.enumerated().filter { $0.element.active && $0.element.monthlyCents > 0 }
        let total = max(active.reduce(Int64(0)) { $0 + $1.element.monthlyCents }, 1)
        VStack(alignment: .leading, spacing: 10) {
            Text("Anteil an der Sparrate").appFont(.subheadline, weight: .semibold)
            shareBar(active, total: total)
            ForEach(active, id: \.offset) { i, plan in
                HStack(spacing: 8) {
                    RoundedRectangle(cornerRadius: 2).fill(planColor(i)).frame(width: 10, height: 10)
                    Text(plan.merchant.name).appFont(.callout).lineLimit(1).sensitive(.labels)
                    Spacer(minLength: 8)
                    Text("\(Money.format(plan.monthlyCents, currency: currency)) · \(DepotFormat.percent(Double(plan.monthlyCents) * 100 / Double(total), digits: 0))")
                        .appFont(.callout, monospacedDigit: true).fixedSize().sensitive(.amounts)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .card()
    }

    func shareBar(_ active: [(offset: Int, element: SavingsPlan)], total: Int64) -> some View {
        GeometryReader { geo in
            HStack(spacing: 2) {
                ForEach(active, id: \.offset) { i, plan in
                    planColor(i).frame(width: max(geo.size.width * CGFloat(plan.monthlyCents) / CGFloat(total) - 2, 2))
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
        }
        .frame(height: 18)
        .sensitive(.amounts)
    }
}
