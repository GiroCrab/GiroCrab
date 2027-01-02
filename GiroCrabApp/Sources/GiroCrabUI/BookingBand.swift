import SwiftUI
import GiroCrabCore

/// The booking list's head (`docs/KOPFBAND_UI.md`): the band, and below it the lines that
/// do not belong on it, the diagram and the figure row. The filter row stays in `StreamHeaderCard`.
extension StreamHeaderCard {
    var band: some View {
        let figure = model.bookingBandFigure(showUsedCredit: usedCreditIDs)
        let amountHelp = model.showsInvestmentDashboard ? "" : availableHelp
        let credit = bandCreditLine
        return ViewBand(fetch: bandFetch) {
            accountTitle
        } value: {
            if let figure {
                Text(figure.value)
                    .sensitive(.amounts)
                    .foregroundStyle(account?.kind == .loan ? BandText.loan : BandText.text)
                    .help(amountHelp)
                    .contextMenu {
                        if model.exportAllowed, redaction.allowsWholeBookingCopy,
                           figure.value != "—" {
                            Button("\(figure.caption) kopieren", systemImage: "doc.on.doc") {
                                if model.exportAllowed, redaction.allowsWholeBookingCopy { copyToPasteboard(figure.value) }
                            }
                        }
                    }
            }
        } caption: {
            if let figure { Text(figure.caption).help(amountHelp).sensitive(figure.value == "—" ? .amounts : []) }
        } extra: {
            if let credit {
                if usedCreditAmount != nil {
                    credit.appFont(.title2, weight: .regular, monospacedDigit: true)
                        .sensitive(.amounts)
                } else {
                    credit.sensitive(.amounts)
                }
            } else if let account {
                identityLine(account)
            } else if let extra = figure?.extra {
                Text(extra).sensitive(.amounts)
            } else if let overall = model.displayHeaderOverallTotal(showUsedCredit: usedCreditIDs) {
                OverallTotalLine(cents: overall.cents, currency: overall.currency, stacked: false)
            }
        }
    }

    private func identityLine(_ account: Account) -> some View {
        AccountIdentityLine(account: account, details: identity.details(account, model: model), wraps: identity.wraps)
    }

    /// „Abrufzeit“ of the account or of the accounts of the selection.
    private var bandFetch: BandFetch? {
        guard showLastFetch, !redaction.contains(.personal) else { return nil }
        let title = model.bookingBandTitle
        guard let account else {
            return BandFetch(model.headerSyncText, title: title,
                             follows: model.bookingBandFigure(showUsedCredit: usedCreditIDs)?.extra != nil
                                || model.displayHeaderOverallTotal(showUsedCredit: usedCreditIDs) != nil)
        }
        let hasCredit = bandCreditLine != nil
        return BandFetch(model.lastFetchText(for: account, absolute: true), title: title,
                         follows: hasCredit || !identity.details(account, model: model).isEmpty, wraps: !hasCredit && identity.wraps)
    }

    /// The credit line the issuer reports (#1143): available of the whole line; the bank's own figure
    /// when it gave one, as it also deducts pending payments (#2626).
    private var creditLine: Text? {
        // without a balance only the issuer's own figure says what is left, not the whole line
        guard let account, !account.balanceUnknown || account.availableCreditCents != nil,
              let credit = CardAvailability(available: account.availableCreditCents,
                                                        limit: account.creditLimitCents,
                                                        balance: account.balanceCents) else { return nil }
        let available = Money.format(credit.available, currency: account.currency)
        if let limit = credit.limit {
            let total = Money.format(limit, currency: account.currency)
            #if os(macOS)
            if credit.isEstimated { return Text("Verfügbar \(available) von \(total) (berechnet)") }
            #endif
            return Text("Verfügbar \(available) von \(total)")
        }
        return Text("Verfügbar \(available)")
    }

    private var usedCreditAmount: Int64? {
        account?.usedCreditForDisplay(enabled: usedCreditIDs)
    }

    private var bandCreditLine: Text? {
        #if os(macOS)
        return creditPlacement == .trailing ? creditLine : nil
        #else
        return creditLine
        #endif
    }

    private var belowBandCreditLine: Text? {
        #if os(macOS)
        return creditPlacement == .belowBalance ? creditLine : nil
        #else
        return nil
        #endif
    }

    /// Other currencies of the selection, never summed into the band's figure (#569).
    private var otherCurrencies: (values: [(currency: String, cents: Int64)], orders: Bool) {
        // the figure is what is invested each month, not a sum of the bookings
        if model.showsInvestmentDashboard { return ([], false) }
        if case .category = model.shownSelection, !model.categoryOtherCurrencies.isEmpty {
            return (model.categoryOtherCurrencies.map { ($0.currency, $0.cents) }, false)
        }
        switch model.shownSelection {
        case .categories, .tag: return (model.showsOpenedGroup ? [] : model.page?.netOtherCurrencies.map { ($0.currency, $0.cents) } ?? [], false)
        default: break
        }
        if model.isOrderSelection { return (model.orderSelectionExtraCurrencies, true) }
        if account == nil, let split = model.displayHeaderTotalSplit(showUsedCredit: usedCreditIDs) { return (split.others.map { ($0.currency, $0.cents) }, false) }
        return ([], false)
    }

    /// Between the band and the diagram: what the band has no room for (further
    /// currencies, the bank of a card).
    @ViewBuilder
    var details: some View {
        let others = otherCurrencies
        let cardIdentity = bandCreditLine == nil ? nil : account
        let credit = belowBandCreditLine
        if cardIdentity != nil || credit != nil || !others.values.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                if let cardIdentity { identityLine(cardIdentity) }
                if let credit {
                    credit.appFont(usedCreditAmount != nil ? .title2 : .caption, weight: .regular, monospacedDigit: true)
                        .sensitive(.amounts)
                        .frame(maxWidth: .infinity, alignment: .trailing)
                }
                if !others.values.isEmpty {
                    Text("Zusätzlich: \(others.values.map { model.headerUnknownCurrencies.contains($0.currency) ? "—" : Money.format($0.cents, currency: $0.currency) }.joined(separator: " · "))")
                        .sensitive(others.orders ? .personal : .amounts)
                        .monospacedDigit()
                        .help("Weitere Währungen werden nicht umgerechnet und nicht in die Summe einbezogen.")
                }
            }
            .appFont(.caption)
            .foregroundStyle(Theme.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, ViewLayout.sectionInset)
        }
    }

    @ViewBuilder
    var loanProgress: some View {
        if let account, account.kind == .loan {
            LoanProgressCard(account: account, compact: true)
                .padding(.horizontal, ViewLayout.sectionInset)
        } else if account == nil {
            let loans = model.accountIDs(for: model.shownSelection ?? .allAccounts)
                .compactMap { model.account(for: $0) }
                .filter { $0.kind == .loan }
            if loans.count > 1 {
                LoanTotalCard(totals: LoanTotal.totals(of: loans, isOffline: model.isOffline))
                    .padding(.horizontal, ViewLayout.sectionInset)
            }
        }
    }

    /// Automatic interest of an offline savings account (#1785).
    @ViewBuilder
    var savingsInterest: some View {
        if let account, account.kind == .savings, model.savingsInfo(account.id) != nil {
            SavingsInterestCard(account: account, compact: true)
                .padding(.horizontal, ViewLayout.sectionInset)
        }
    }

    /// The header chart with its type switch; the toolbar's „Diagramm“ hides both.
    @ViewBuilder
    var diagram: some View {
        if !diagramHidden, chartAreaFits, model.hasDiagram, model.showsInvestmentDashboard, let dashboard = model.dashboard {
            InvestmentFlowChart(dashboard: dashboard)
                .padding(.horizontal, ViewLayout.sectionInset)
        } else {
            #if os(macOS)
            if model.hasBalanceChart || model.canGroupBookings, model.scope != .investments { BookingChartRow { chartUnitMenu } }
            if model.showsGroups {
                groupDiagram
            } else {
                historyDiagram
            }
            #else
            historyDiagram
            #endif
        }
    }

    #if os(macOS)
    @ViewBuilder
    private var groupDiagram: some View {
        if !diagramHidden, chartAreaFits {
            GroupChart()
                .chartArea()
                .accessibilityIdentifier("bookings.groups")
                .padding(.horizontal, ViewLayout.sectionInset)
                .transition(Motion.slide(.top))
        } else if !model.grouping.path.isEmpty {
            // the opened group narrows the list, also while no chart shows it
            GroupingPath().frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, ViewLayout.sectionInset)
        }
    }
    #endif

    @ViewBuilder
    private var historyDiagram: some View {
        if analysisShowsChart {
            VStack(alignment: .leading, spacing: 4) {
                headerChart
                #if os(iOS)
                HeaderChartControls(styles: DepotGroupChart.chartStyles(model)) { chartUnitMenu }
                #endif
            }
            .onPreferenceChange(DepotChartDayCount.self) { depotChartDays = $0 }
            .chartArea()
            .accessibilityIdentifier("bookings.diagram")
            .padding(.horizontal, ViewLayout.sectionInset)
            .transition(Motion.slide(.top))
        }
    }

    private var analysisShowsChart: Bool {
        !diagramHidden && chartAreaFits && model.hasBalanceChart && model.scope != .investments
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
