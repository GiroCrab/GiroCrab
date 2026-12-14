import SwiftUI
import GiroCrabCore

/// The booking list's head (`docs/KOPFBAND_UI.md`): the band, and below it the lines that
/// do not belong on it, the diagram and the figure row. The filter row stays in `StreamHeaderCard`.
extension StreamHeaderCard {
    var band: some View {
        let figure = model.bookingBandFigure
        let amountHelp = model.showsInvestmentDashboard ? "" : availableHelp
        return ViewBand {
            accountTitle
        } value: {
            if let figure {
                Text(figure.value)
                    .sensitive(.amounts)
                    .foregroundStyle(account?.kind == .loan ? BandText.loan : BandText.text)
                    .help(amountHelp)
                    .contextMenu {
                        Button("\(figure.caption) kopieren", systemImage: "doc.on.doc") { copyToPasteboard(figure.value) }
                    }
            }
        } caption: {
            if let figure { Text(figure.caption).help(amountHelp) }
        } extra: {
            if let account, creditLine(account) == nil {
                accountIdentityLine(account)
            } else if let account, let line = creditLine(account) {
                line.sensitive(.amounts)
            } else if let extra = figure?.extra {
                Text(extra).sensitive(.amounts)
            } else if let overall = model.headerOverallTotal {
                OverallTotalLine(cents: overall, currency: model.balanceCurrency, stacked: false)
            }
        }
    }

    /// The credit line the issuer reports (#1143): available of the whole line; the bank's own figure
    /// when it gave one, as it also deducts pending payments (#2626).
    private func creditLine(_ a: Account) -> Text? {
        guard let available = a.availableCreditCents ?? a.creditLimitCents.map({ max(0, $0 + a.balanceCents) }) else { return nil }
        if let limit = a.creditLimitCents {
            return Text("Verfügbar \(Money.format(available, currency: a.currency)) von \(Money.format(limit, currency: a.currency))")
        }
        return Text("Verfügbar \(Money.format(available, currency: a.currency))")
    }

    /// Other currencies of the selection, never summed into the band's figure (#569).
    private var otherCurrencies: (values: [(currency: String, cents: Int64)], orders: Bool) {
        if case .category = model.shownSelection, !model.categoryOtherCurrencies.isEmpty {
            return (model.categoryOtherCurrencies.map { ($0.currency, $0.cents) }, false)
        }
        if account == nil, let split = model.headerTotalSplit { return (split.others.map { ($0.currency, $0.cents) }, false) }
        if model.isOrderSelection { return (model.orderSelectionExtraCurrencies, true) }
        return ([], false)
    }

    /// Between the band and the diagram: what the band has no room for (last update, further
    /// currencies, the loan's progress).
    @ViewBuilder
    var details: some View {
        let others = otherCurrencies
        let cardIdentity = account.flatMap { creditLine($0) == nil ? nil : $0 }
        let showsSync = account == nil && model.shownSelection != .newBookings
        if showsSync || cardIdentity != nil || !others.values.isEmpty || account?.kind == .loan {
            VStack(alignment: .leading, spacing: 4) {
                if showsSync { Text(model.lastSyncText) }
                if let cardIdentity { accountIdentityLine(cardIdentity) }
                if !others.values.isEmpty {
                    Text("Zusätzlich: \(others.values.map { Money.format($0.cents, currency: $0.currency) }.joined(separator: " · "))")
                        .sensitive(others.orders ? .personal : .amounts)
                        .monospacedDigit()
                        .help("Weitere Währungen werden nicht umgerechnet und nicht in die Summe einbezogen.")
                }
                if let account, account.kind == .loan { LoanProgressCard(account: account, compact: true) }
            }
            .appFont(.caption)
            .foregroundStyle(Theme.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, ViewLayout.sectionInset)
        }
    }

    /// The header chart with its type switch; the toolbar's „Diagramm“ hides both.
    @ViewBuilder
    var diagram: some View {
        if !diagramHidden, model.hasDiagram, model.showsInvestmentDashboard, showStatistics, let dashboard = model.dashboard {
            InvestmentFlowChart(dashboard: dashboard)
                .padding(.horizontal, ViewLayout.sectionInset)
        } else if analysisShowsChart {
            VStack(alignment: .leading, spacing: 4) {
                headerChart
                HeaderChartControls { chartUnitMenu }
            }
            .chartArea()
            .accessibilityIdentifier("bookings.diagram")
            .padding(.horizontal, ViewLayout.sectionInset)
            .transition(Motion.slide(.top))
        }
    }

    private var analysisShowsChart: Bool {
        !diagramHidden && model.hasDiagram && showStatistics && model.scope != .investments
    }

    /// Figure row at the start of the content: order evidence or the money figures.
    @ViewBuilder
    var figureRow: some View {
        if showStatistics {
            Group {
                if model.isOrderSelection {
                    OrderAccountKPIView(summary: model.orderAccountSummary,
                                        currency: model.orderSelectionCurrency ?? account?.currency ?? "EUR", period: model.periodSubtitle)
                } else {
                    kpis
                }
            }
            .padding(.horizontal, ViewLayout.sectionInset)
            .padding(.vertical, 6)
        }
    }
}
