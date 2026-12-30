import SwiftUI
import GiroCrabCore

/// "Sparpläne & Investitionen": savings-plan execution grid and consumption
/// vs. investment per month. Investments never count as "Konsumausgaben".
struct InvestmentDashboardView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if let d = model.dashboard {
            let totalInBand = model.shownSelection != .newBookings && model.shownSelection != .uncategorized
            VStack(alignment: .leading, spacing: 14) {
                if !totalInBand {
                    let active = d.plans.filter(\.active).count
                    Text("\(active) aktive Sparpläne").appFont(.caption).foregroundStyle(Theme.secondary)
                }
                PlanGrid(dashboard: d, showsTotal: !totalInBand)
                Text("Investment-Buchungen").appFont(.subheadline, weight: .semibold).foregroundStyle(Theme.secondary).padding(.top, 4)
            }
        }
    }
}

struct PlanGrid: View {
    let dashboard: InvestmentDashboard
    /// The currency of the amounts (the depot's for a depot's plans; the booking based grid is in euro).
    var currency = "EUR"
    /// "Ausführungen der letzten n Monate" (off when the host names the months itself).
    var showsCaption = true
    var showsTotal = true
    @Environment(\.reportRedaction) private var redaction
    @Environment(\.horizontalSizeClass) private var sizeClass

    private var compact: Bool { sizeClass == .compact }
    /// Compact screens show only the last 4 months, with short month labels.
    private var shownMonths: [String] { compact ? Array(dashboard.months.suffix(4)) : dashboard.months }
    private var cell: CGFloat { compact ? 28 : 40 }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Monatliche Sparpläne").appFont(.subheadline, weight: .semibold).lineLimit(1)
                Spacer()
                if !compact, showsCaption {
                    Text("Ausführungen der letzten \(dashboard.months.count) Monate").appFont(.caption).foregroundStyle(Theme.secondary)
                }
            }
            .padding(.bottom, 10)
            Grid(alignment: .leading, horizontalSpacing: compact ? 3 : 10, verticalSpacing: 0) {
                GridRow {
                    Text("Plan").gridColumnAlignment(.leading)
                    ForEach(shownMonths, id: \.self) { m in
                        Text(compact ? DateText.monthName(m) : DateText.monthLabel(m)).lineLimit(1).fixedSize(horizontal: true, vertical: false).frame(width: cell)
                    }
                    Text("pro Monat").lineLimit(1).fixedSize(horizontal: true, vertical: false).frame(minWidth: compact ? 64 : nil, alignment: .trailing).gridColumnAlignment(.trailing)
                }
                .appFont(.caption2)
                .foregroundStyle(Theme.tertiary)
                .padding(.bottom, 6)
                ForEach(dashboard.plans) { plan in
                    Divider().gridCellUnsizedAxes(.horizontal)
                    GridRow {
                        HStack(spacing: 8) {
                            // names and initials of securities: hidden when the report asks for labels; the ISIN is personal
                            MerchantSignet(merchant: plan.merchant, size: 28).sensitive(.labels)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(plan.merchant.name).appFont(compact ? .footnote : .callout, weight: .medium).lineLimit(compact ? 2 : 1).minimumScaleFactor(0.85)
                                    .sensitive(.labels)
                                Text(planSubtitle(plan)).appFont(.caption2, monospacedDigit: true).foregroundStyle(Theme.secondary).lineLimit(1)
                                    .sensitive([.personal, .labels])
                            }
                        }
                        ForEach(plan.executions.filter { shownMonths.contains($0.month) }, id: \.month) { e in
                            ZStack {
                                if e.amountCents > 0 {
                                    Circle().fill(Theme.invest.opacity(0.85)).frame(width: 12, height: 12)
                                } else {
                                    Circle().strokeBorder(Theme.border, lineWidth: 1.5).frame(width: 12, height: 12)
                                }
                            }
                            .frame(width: cell)
                            .help(e.amountCents > 0 ? "\(DateText.monthLabel(e.month)): \(redaction.masking(Money.format(e.amountCents, currency: currency), .amounts))" : String(localized: "nicht ausgeführt"))
                        }
                        Text(Money.format(plan.monthlyCents, currency: currency))
                            .sensitive(.amounts)
                            .appFont(.callout, monospacedDigit: true)
                            .lineLimit(1).fixedSize(horizontal: true, vertical: false)
                            .frame(minWidth: compact ? 64 : nil, alignment: .trailing)
                            .foregroundStyle(plan.active ? Theme.text : Theme.tertiary)
                    }
                    .padding(.vertical, 7)
                }
                if showsTotal {
                    Divider().gridCellUnsizedAxes(.horizontal)
                    GridRow {
                        Text("Summe aktive Pläne").appFont(.callout, weight: .semibold).lineLimit(compact ? 2 : 1)
                        ForEach(shownMonths, id: \.self) { _ in Color.clear.frame(width: cell, height: 1) }
                        Text(Money.format(dashboard.totalMonthlyCents, currency: currency)).sensitive(.amounts).appFont(.callout, weight: .semibold, monospacedDigit: true).lineLimit(1).fixedSize(horizontal: true, vertical: false).frame(minWidth: compact ? 64 : nil, alignment: .trailing)
                    }
                    .padding(.top, 8)
                }
            }
        }
        .card()
    }

    private func planSubtitle(_ p: SavingsPlan) -> String {
        var parts: [String] = []
        if !p.merchant.isin.isEmpty { parts.append(p.merchant.isin) }
        if !p.merchant.wkn.isEmpty { parts.append("WKN \(p.merchant.wkn)") }
        if parts.isEmpty { parts.append(p.merchant.assetClass.isEmpty ? String(localized: "Sparplan") : p.merchant.assetClass) }
        if p.runDays.count > 3 {
            parts.append(String(localized: "\(p.runDays.count)× im Monat", comment: "Savings plan that runs often in a month"))
        } else if p.runDays.count > 1 {
            parts.append(String(localized: "am \(p.runDays.map { "\($0)." }.joined(separator: ", "))", comment: "Savings plan execution days of the month"))
        } else {
            parts.append(String(localized: "am \(p.dayOfMonth).", comment: "Savings plan execution day of month"))
        }
        return parts.joined(separator: " · ")
    }
}

struct InvestmentFlowChart: View {
    let dashboard: InvestmentDashboard
    @State private var pointer = ColumnPointer()

    var body: some View {
        let consumption = String(localized: "Konsum"), invested = String(localized: "Investiert")
        let currency = "EUR" // the dashboard sums EUR only
        let running = String(DateText.iso(Date()).prefix(7))
        VStack(alignment: .leading, spacing: 8) {
            Text("Konsum vs. Investition").appFont(.subheadline, weight: .semibold)
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 14) {
                    ColumnLegendItem(color: Theme.tertiary) { Text(consumption) }
                    ColumnLegendItem(color: Theme.invest) { Text(invested) }
                }
                .foregroundStyle(Theme.secondary)
                .accessibilityHidden(true)   // the chart names both series
                PeriodColumns(
                    periods: dashboard.monthly.map { .init(key: $0.month, title: DateText.monthLabel($0.month), isRunning: $0.month == running) },
                    pieces: dashboard.monthly.flatMap { m -> [PeriodColumns.Piece] in
                        [.init(period: m.month, lane: 0, name: consumption, cents: m.consumptionCents, color: Theme.tertiary),
                         .init(period: m.month, lane: 1, name: invested, cents: m.investmentCents, color: Theme.invest)]
                    },
                    lanes: 2, currency: currency, pointer: pointer
                )
                .columnChartHeight()
                .accessibilityLabel("Konsum vs. Investition")
                .accessibilityChartDescriptor(BarChartDescriptor(
                    title: String(localized: "Konsum vs. Investition"),
                    summary: String(localized: "Monatliche Ausgaben für Konsum und Investitionen"),
                    categoryTitle: String(localized: "Monat"),
                    categories: dashboard.monthly.map { DateText.monthLabel($0.month) },
                    valueTitle: String(localized: "Betrag"),
                    currency: currency,
                    series: [
                        .init(name: consumption, values: dashboard.monthly.map { Double($0.consumptionCents) / 100 }),
                        .init(name: invested, values: dashboard.monthly.map { Double($0.investmentCents) / 100 }),
                    ]
                ))
            }
            .chartArea()
            // the height of the columns gives the amounts away; hidden, VoiceOver does not read them either
            .sensitive(.amounts)
        }
        .columnCard(pointer) { month in
            if let m = dashboard.monthly.first(where: { $0.month == month }) {
                DistributionHintCard(hint: .init(title: DateText.monthYear(month), lines: [
                    .init(label: consumption, value: Money.format(m.consumptionCents, currency: currency), color: Theme.tertiary),
                    .init(label: invested, value: Money.format(m.investmentCents, currency: currency), color: Theme.invest),
                ]))
            }
        }
        .card()
    }
}
