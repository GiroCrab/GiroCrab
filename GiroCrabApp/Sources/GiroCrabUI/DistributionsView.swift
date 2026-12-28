import SwiftUI
import GiroCrabCore

/// What `DistributionsView` loaded and picked, kept by its caller: the depot shows the chart on its header
/// band and the rest below, two views that share one load and one picked month.
@Observable @MainActor
final class DistributionsState {
    var data = DistributionData()
    /// The activities of the shown depots, read together with `data` so both always agree.
    var transactions: [SecurityTransaction] = []
    /// What `data` was loaded for (`DistributionsView.loadKey`); nothing else is shown with it.
    var loadedKey: String?
    var failure: (key: String, message: String)?
    var retries = 0
    /// `YYYY-MM` picked in a chart, the table or a tile; its payments are listed below. Nil: no list.
    var pickedMonth: String?
    var settings = DistributionSettings()
}

/// What else is set on the page beside its period.
struct DistributionSettings: Equatable {
    /// „Mit Vorjahr vergleichen“, off until asked for
    var compares = false
    /// The month was picked on its tile: its payments follow the tiles, not the table further up.
    var pickedOnTile = false
    /// The years of the chart that compares months, by colour; nil: the newest three.
    var comparedYears: [Int?]?
    /// „Monatsübersicht“: the oldest year first
    var yearsAscending = true
}

/// Year (nil: every year) and month (`YYYY-MM`) chosen in the distributions, and the settings to find again on the way back.
struct DistributionPick: Equatable {
    var year: Int?
    var month: String?
    var settings = DistributionSettings()
}

/// "Ausschüttungen": the booked distributions of depots over time, by year, month and security.
/// The same view in Vermögen › Wertpapiere › Ausschüttungen (all shown depots) and in a depot's
/// "Ausschüttungen" tab (that depot). Its period is its own (a year or every year), not the depot period,
/// and counts for everything on the page.
/// Design: `docs/AUSSCHUETTUNGEN_UI.md`.
struct DistributionsView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.textScale) private var textScale
    /// The sidebar entry this page belongs to: another page's „Zurück“ is not picked here.
    let page: SidebarItem
    /// The depots shown (empty: nothing to show).
    let depots: [Account]
    /// Changes when the caller's data does (`DistributionData.revision`): load again.
    var stamp = 0
    /// The Stichtag (ISO) the page shows; nil: today.
    var until: String?
    /// Their positions on that day, for the yields.
    let assets: [ClassifiedAsset]
    /// What the view loaded and picked; owned by the caller, so the chart and the details can be shown apart.
    let state: DistributionsState
    /// The whole view, or only the period and the first card (on the depot's header band, macOS) or only what follows.
    var part = Part.all
    /// Name the depots without a single distribution (wealth view only).
    var listsSilent = false
    let wide: Bool
    @Environment(\.dynamicTypeSize) private var typeSize
    /// The depot's search: narrows the payments of the months and the list by security. Figures, chart and
    /// table keep counting everything.
    var query = ""
    /// Wealth shows the main figure in its view band.
    var valueInBand = false
    /// The calendar year the user picked; nil: every year. Read it as `year`.
    @Binding var yearPick: Int?
    /// The year shown; nil: every year, also for a pick without payments (another depot, an earlier Stichtag).
    private var year: Int? { data.shownYear(yearPick) }
    /// The year before stands next to the figures; the switch stays on where there is none.
    private var compares: Bool { state.settings.compares && data.canCompare(year) }
    /// The years on the page: every one, or the chosen one, compared with the one before.
    private var shownYears: [Int] {
        year.map { compares ? [$0 - 1, $0] : [$0] } ?? data.years
    }

    /// Width of the month tiles.
    @State private var tilesWidth: CGFloat = 0
    /// Width of the payments table: the context menu covers the gaps between its cells too.
    @State private var paymentsWidth: CGFloat = 0

    /// The day the page shows: everything is counted up to it.
    private var today: Date { until.flatMap(DateText.date) ?? Date() }
    private var currentYear: Int { DistributionData.year(of: today) }
    private var currency: String { data.currency }
    /// "Euro", "US-Dollar": the currency in a sentence.
    private var currencyName: String { Locale.current.localizedString(forCurrencyCode: currency) ?? currency }
    private var transactions: [SecurityTransaction] { state.transactions }
    private var searching: Bool { !query.trimmingCharacters(in: .whitespaces).isEmpty }
    private var found: [SecurityTransaction] { DistributionData.matching(transactions, query: query) }
    private var accountIds: [Int64] { depots.map(\.id).sorted() }
    /// "bis heute", at a Stichtag "bis Stichtag".
    private var toDateLabel: LocalizedStringKey { until == nil ? "bis heute" : "bis Stichtag" }

    enum Part { case all, chart, details }

    private var data: DistributionData {
        get { state.data }
        nonmutating set { state.data = newValue }
    }
    private var pickedMonth: String? {
        get { state.pickedMonth }
        nonmutating set { state.pickedMonth = newValue }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if let failure = state.failure, failure.key == loadKey {
                if part != .details { failed(failure.message) }
            } else if state.loadedKey != loadKey {
                // never the figures of another year, depot or Stichtag under the new choice
                if part != .details { ProgressView().frame(maxWidth: .infinity, minHeight: 120) }
            } else if data.isEmpty {
                if part != .chart { empty }
            } else {
                if part != .details {
                    periodRow
                    chartCard
                }
                if part != .chart {
                    if year == nil, data.years.count > 1 { comparisonCard }
                    tableCard
                    if let month = pickedMonth, !(state.settings.pickedOnTile && year != nil) { monthCard(month) }
                    if searching {
                        Text("Die Suche filtert die Zahlungen der Monate und die Liste je Wertpapier. Kennzahlen, Diagramm und Tabelle zählen alle.")
                            .appFont(.caption).foregroundStyle(Theme.secondary)
                    }
                    if let year {
                        monthTilesCard(year)
                        if let month = pickedMonth, state.settings.pickedOnTile { monthCard(month) }
                    }
                    securitiesCard
                    dataNote
                }
            }
        }
        // the page may get narrower than its tables: its caller then measures that and asks for the narrow layout
        .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
        // the chart part loads (it is shown first); the details only read
        .task(id: part == .details ? "" : "\(loadKey)|\(state.retries)") { if part != .details { await load() } }
        // a picked month stays only while its year is on the page (every year: a jump back brings both at once)
        .onChange(of: DistributionPick(year: year, month: pickedMonth)) { old, new in
            guard old.year != new.year, let month = new.month else { return }
            if new.year == nil ? month == old.month : !holds(month) { pickedMonth = nil }
        }
        .onChange(of: state.settings.compares) { if let month = pickedMonth, !holds(month) { pickedMonth = nil } }
        .onChange(of: DistributionPick(year: yearPick, month: pickedMonth, settings: state.settings)) { _, pick in
            if model.viewLocation?.item == page { model.navigationHistory.repick(pick) }
        }
        // „Zurück“ after a jump from a payment: the page as it was left
        .onChange(of: model.arrival?.view.item == page ? model.arrival?.pick : nil, initial: true) { _, pick in
            guard let pick else { return }
            model.arrival = nil
            yearPick = pick.year
            state.settings = pick.settings
            pickedMonth = pick.month
        }
        .onChange(of: until) { pickedMonth = nil }
        // another owner: its month of the same name may hold nothing
        .onChange(of: accountIds) { pickedMonth = nil }
    }

    /// The month's year is on the page; so is any with every year, and before the figures are loaded.
    private func holds(_ month: String) -> Bool { year == nil || shownYears.contains { month.hasPrefix("\($0)-") } }

    /// Room for tables with many columns; the largest text sizes get the two-line rows of the iPhone.
    private var showsColumns: Bool { wide && !Self.isPhone && !typeSize.isAccessibilitySize }

    // MARK: loading

    private var loadKey: String { dataKey(using: model) }

    private func dataKey(using model: AppModel) -> String {
        let syncs = depots.map { d in model.connections.first { $0.id == d.connectionId }?.lastSyncUnix ?? 0 }
        return "\(accountIds)|\(DateText.iso(today))|\(stamp)|\(syncs)|\(model.vaultRevision)"
    }

    private func load() async {
        let ids = accountIds, key = loadKey, day = today
        guard !ids.isEmpty else {
            data = DistributionData(); state.transactions = []; state.loadedKey = key
            return
        }
        let (allFrom, allTo) = DistributionRange.bounds(year: nil, today: day)
        let (lastFrom, lastTo) = DistributionRange.lastTwelveMonths(today: day)
        let spans = DistributionGrowth.spans(year: currentYear, today: day)
        do {
            let result = try await model.vaultOffMain { vault in
                let sums = { (from: String, to: String) in try vault.distributionSummary(accountIds: ids, from: from, to: to) }
                var d = DistributionData(all: try sums(allFrom, allTo), lastYear: try sums(lastFrom, lastTo),
                                         spanNow: try sums(spans.now.from, spans.now.to),
                                         spanBefore: try sums(spans.before.from, spans.before.to),
                                         running: DistributionData.year(of: day))
                for year in d.years {
                    let (from, to) = DistributionRange.bounds(year: year, today: day)
                    d.byYear[year] = try sums(from, to)
                }
                let booked = try ids.flatMap { try vault.listSecurityTransactions(accountId: $0) }
                return (d, booked.filter { $0.bookingDate <= allTo })
            }
            guard !Task.isCancelled, let result else { return }
            data = result.0
            state.transactions = result.1
            state.failure = nil
            state.loadedKey = key
        } catch {
            guard !Task.isCancelled else { return }
            state.failure = (key, error.localizedDescription)
        }
    }

    private func failed(_ message: String) -> some View {
        ContentUnavailableView {
            Label("Ausschüttungen konnten nicht geladen werden", systemImage: "exclamationmark.triangle")
        } description: {
            Text(message)
        } actions: {
            Button("Erneut versuchen") { state.failure = nil; state.retries += 1 }
        }
        .padding(.top, 20)
    }

    // MARK: figures

    func bandFigure(using model: AppModel) -> BandFigure? {
        let key = dataKey(using: model)
        guard state.loadedKey == key, state.failure?.key != key else { return nil }
        return BandFigure(value: Money.format(data.primaryPeriod(year)?.amounts.netCents ?? 0, currency: currency),
                          caption: netCaption)
    }

    private var netCaption: String {
        year.map { String(localized: "netto \(String($0))") } ?? String(localized: "netto, alle Jahre")
    }

    /// The figures of the period at the top of the first card: net in euro (Vermögen has it in its band), compared
    /// with the change against the year before, below gross, taxes, payments, the average per month and the yield.
    private var summaryHeader: some View {
        let a = data.primaryPeriod(year)?.amounts
        let line = HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(Money.format(a?.netCents ?? 0, currency: currency)).sensitive(.amounts)
                .appFont(.title2, weight: .semibold, monospacedDigit: true).fixedSize()
            Text(netCaption)
                .appFont(.callout).foregroundStyle(Theme.secondary)
        }
        return VStack(alignment: .leading, spacing: 4) {
            if valueInBand {
                growthBadge
            } else {
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .firstTextBaseline, spacing: 10) { line.layoutPriority(1); growthBadge }
                    VStack(alignment: .leading, spacing: 4) { line; growthBadge }
                }
            }
            Text(summaryDetails(a)).sensitive(.amounts)
                .appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
                .help("Ø: netto geteilt durch die begonnenen Monate des Zeitraums.")
            if let yield = summaryYield {
                Text(yield).sensitive(.amounts)
                    .appFont(.caption, weight: .medium, monospacedDigit: true).foregroundStyle(Theme.text)
                    .help("Rendite: Brutto-Ausschüttungen der letzten zwölf Monate geteilt durch den Wert zum Bezugstag (heute oder Stichtag) bzw. den Einstandswert der Positionen.")
            }
            otherCurrencyNote
            if hasNetOnly {
                Text("Bei einzelnen Zahlungen nennt die Bank nur den Nettobetrag. Er zählt hier auch als Brutto; die Steuern fehlen.")
                    .appFont(.caption).foregroundStyle(Theme.secondary)
            } else if summaryYield != nil, yieldHasNetOnly {
                Text("Die Rendite enthält Zahlungen, von denen die Bank nur den Nettobetrag nennt.")
                    .appFont(.caption).foregroundStyle(Theme.secondary)
            }
        }
    }

    /// The shown period has a payment whose gross amount and taxes are unknown.
    private var hasNetOnly: Bool {
        let (from, to) = DistributionRange.bounds(year: year, today: today)
        return DistributionData.hasNetOnly(transactions, from: from, to: to)
    }

    /// So have the twelve months the yields are for, in the yields' own currency.
    private var yieldHasNetOnly: Bool {
        let (from, to) = DistributionRange.lastTwelveMonths(today: today)
        return DistributionData.hasNetOnly(transactions, from: from, to: to, currency: currency)
    }

    /// "+10,7 % zum Vorjahr" (a closed year) or "+10,7 % zum Vorjahreszeitraum (1.1. bis 18.09.2025)" (the running
    /// year up to today against the same days a year before); only while compared.
    @ViewBuilder
    private var growthBadge: some View {
        if compares, let year, let growth = data.growth(year, today: today) {
            let spans = DistributionGrowth.spans(year: year, today: today)
            DistributionGrowthBadge(percent: growth.percent, toDate: spans.toDate, lastDay: spans.before.to)
        }
    }

    /// The yields are those of the last twelve months: they belong to the running year and to every year.
    private var showsYields: Bool { year == nil || year == currentYear }

    /// Brutto · Steuern · (Gebühren) · Zahlungen · Ø pro Monat.
    private func summaryDetails(_ a: DistributionAmounts?) -> String {
        var parts = [String(localized: "Brutto \(Money.format(a?.grossCents ?? 0, currency: currency))"),
                     String(localized: "Steuern \(Money.format(a?.taxesCents ?? 0, currency: currency))")]
        if let fees = a?.feesCents, fees != 0 { parts.append(String(localized: "Gebühren \(Money.format(fees, currency: currency))")) }
        let count = Self.payments(Int(a?.count ?? 0))
        // with a second currency the count is that of the figures' currency only
        parts.append(data.otherCurrencies(year).isEmpty ? count : String(localized: "\(count) in \(currencyName)"))
        let months = DistributionData.monthsCovered(year: year, firstYear: data.years.first, today: today)
        if months > 0 {
            let average = Money.format((a?.netCents ?? 0) / Int64(months), currency: currency)
            parts.append(months == 1 ? String(localized: "Ø \(average) je Monat") : String(localized: "Ø \(average) je Monat (Monate: \(months))"))
        }
        // each short figure stays on one line ("Ø 13,78 € pro Monat")
        return parts.map { $0.replacingOccurrences(of: " ", with: "\u{00A0}") }.joined(separator: " · ")
    }

    /// The yield of all positions together, on a line of its own so it is not taken for the one of a position.
    private var summaryYield: String? {
        guard showsYields else { return nil }
        let positions = yieldPositions
        // the yield on cost only when every position has a known cost
        let cost = positions.values.reduce(Int64(0) as Int64?) { sum, p in sum.flatMap { s in p.cost.map { s + $0 } } }
        let yield = DistributionYield.make(grossCents: data.primaryLastYear?.amounts.grossCents ?? 0,
                                           valueCents: positions.values.reduce(0) { $0 + $1.value },
                                           costCents: cost ?? 0)
        switch (yield.current, yield.onCost) {
        case let (current?, onCost?):
            return String(localized: "Rendite der letzten 12 Monate \(Self.percent(current)) · auf den Einstand \(Self.percent(onCost))")
        case let (current?, nil): return String(localized: "Rendite der letzten 12 Monate \(Self.percent(current))")
        case let (nil, onCost?): return String(localized: "Rendite der letzten 12 Monate auf den Einstand \(Self.percent(onCost))")
        case (nil, nil): return nil
        }
    }

    /// Positions count in their account's currency: a yield only when every shown depot has the currency
    /// of the payments.
    private var yieldPositions: [String: (value: Int64, cost: Int64?)] {
        guard depots.allSatisfy({ ($0.currency.isEmpty ? "EUR" : $0.currency) == currency }) else { return [:] }
        return DistributionYield.positions(assets)
    }

    /// The one note on the other currencies: what came on top in the shown period (their years are
    /// columns of the table). One line per currency of the page, also when the period has none.
    @ViewBuilder
    private var otherCurrencyNote: some View {
        ForEach(data.otherCurrencyYears, id: \.currency) { c in
            let net = data.otherCurrencies(year).first { $0.currency == c.currency }?.netCents ?? 0
            Text("Zusätzlich in \(c.currency): \(Money.format(net, currency: c.currency)). Nicht umgerechnet, nicht in Summe und Diagramm enthalten.")
                .sensitive(.amounts)
                .appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
        }
    }

    // MARK: period

    /// The period of the whole page and next to it the comparison with the year before.
    private var periodRow: some View {
        Group {
            if data.years.count == 1, let year {
                HStack(spacing: 8) {
                    Text("Zeitraum").foregroundStyle(Theme.secondary)
                    Text("\(String(year)) (einziges Jahr mit Ausschüttungen)")
                }
                .appFont(.callout)
            } else {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 16) {
                        yearChips
                        Spacer(minLength: 0)
                        compareSwitch.fixedSize()
                    }
                    VStack(alignment: .leading, spacing: 10) {
                        yearChips
                        compareSwitch
                    }
                }
            }
        }
        .padding(.horizontal, 16).padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .bandCardSurface()
    }

    private var compareSwitch: some View {
        let possible = data.canCompare(year)
        return Toggle(isOn: Binding(get: { compares }, set: { state.settings.compares = $0 })) {
            HStack(spacing: 4) {
                Text("Mit Vorjahr vergleichen")
                if !possible { Text("(kein Vorjahr vorhanden)").foregroundStyle(Theme.tertiary) }
            }
            .appFont(.callout)
        }
        .toggleStyle(.switch)
        #if os(macOS)
        .controlSize(.small)
        #endif
        .disabled(!possible)
        .help(year == nil ? "Zeigt unter jedem Jahr die Veränderung zum Vorjahr" : "Stellt das Vorjahr neben das gewählte Jahr")
    }

    /// "Alle Jahre" and the newest years with payments, like the period chips of the depot chart; older ones in a
    /// menu, one picked there or in the chart joins the chips. Where even three years are too wide, one menu.
    private var yearChips: some View {
        let near = Array(data.years.suffix(wide ? DistributionYears.maxOffered : 3))
        let chips = (near + [year].compactMap { $0 }.filter { !near.contains($0) }).sorted()
        let older = data.years.filter { !chips.contains($0) }
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                if !older.isEmpty {
                    Menu("Früher") {
                        ForEach(older.reversed(), id: \.self) { y in Button(String(y)) { yearPick = y } }
                    }
                    .fixedSize()
                    .help("Frühere Jahre")
                }
                yearPicker(chips)
                    .pickerStyle(.segmented)
                    #if os(macOS)
                    .fixedSize()
                    #endif
            }
            #if os(iOS)
            // named and with its value on the right, like the switch below it
            HStack {
                Text("Zeitraum").appFont(.callout).accessibilityHidden(true)
                Spacer(minLength: 8)
                yearPicker(data.years).pickerStyle(.menu).fixedSize().padding(.trailing, -12)
            }
            #else
            yearPicker(data.years).pickerStyle(.menu).fixedSize()
            #endif
        }
    }

    private func yearPicker(_ years: [Int]) -> some View {
        Picker("Zeitraum", selection: Binding(get: { year }, set: { yearPick = $0 })) {
            Text("Alle Jahre").tag(Int?.none)
            ForEach(years, id: \.self) { Text(String($0)).tag(Int?.some($0)) }
        }
        .labelsHidden()
        .help("Zeitraum der ganzen Seite")
    }

    // MARK: charts

    /// The first card: the figures of the period and its chart, a bar per year or the months of the chosen one.
    private var chartCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(year == nil ? "Ausschüttungen je Jahr" : "Ausschüttungen je Monat").appFont(.headline)
            summaryHeader
            Divider()
            if let year {
                DistributionYearMonthsChart(data: data, year: year, today: today, compares: compares, wide: wide,
                                            picked: pickedMonth) { pick($0) }
                (data.years.count == 1 ? Text("Netto in \(currencyName).")
                    : Text("Netto in \(currencyName). Mehrere Jahre nebeneinander: oben „Alle Jahre“ wählen."))
                    .appFont(.caption).foregroundStyle(Theme.secondary)
            } else {
                DistributionYearsChart(data: data, today: today, toDate: toDateLabel, compares: compares, wide: wide) { y in
                    withAnimation(Motion.animation(.easeInOut(duration: 0.2))) { yearPick = y }
                }
            }
        }
        // a card off the band; on the depot's header band (macOS) a veil of the band's tone, like the composition card
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .bandCardSurface()
    }

    private var comparisonCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Jahre im Vergleich").appFont(.headline)
            Text("Netto in \(currencyName). Jahre an- und ausschalten; das wirkt nur auf dieses Diagramm.")
                .appFont(.caption).foregroundStyle(Theme.secondary)
            DistributionMonthsComparison(data: data, today: today, toDate: toDateLabel, wide: wide,
                                         slots: Bindable(state).settings.comparedYears, picked: pickedMonth) { pick($0) }
        }
        .card()
    }

    /// Year × month, always open: every year with its sum, or the chosen one, compared above it the year before.
    private var tableCard: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Monatsübersicht").appFont(.headline)
            Text(Self.tableHint(currencyName)).appFont(.caption).foregroundStyle(Theme.secondary)
            DistributionMonthTable(rows: DistributionMonthRow.make(data, years: shownYears, total: year == nil,
                                                                  ascending: state.settings.yearsAscending, today: today),
                                   currency: currency, others: data.otherCurrencyYears.map(\.currency), today: today, picked: pickedMonth,
                                   ascending: Bindable(state).settings.yearsAscending) { pick($0) }
        }
        .card()
    }

    private static func tableHint(_ currency: String) -> LocalizedStringKey {
        #if os(macOS)
        "Netto in \(currency). Je kräftiger die Farbe, desto höher der Betrag. Ein Klick zeigt die Zahlungen des Monats."
        #else
        "Netto in \(currency). Je kräftiger die Farbe, desto höher der Betrag. Tippen zeigt die Zahlungen des Monats."
        #endif
    }

    // MARK: payments of a month

    /// Picks `month`; picking it again clears the choice and hides its payments.
    private func pick(_ month: String, onTile: Bool = false) {
        pickedMonth = pickedMonth == month ? nil : month
        state.settings.pickedOnTile = onTile
    }

    private func monthCard(_ month: String) -> some View {
        let payments = foundPayments(of: month)
        return VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline, spacing: 12) {
                Text("Zahlungen im \(DateText.monthYear(month))").appFont(.headline)
                Spacer(minLength: 0)
                Button { pickedMonth = nil } label: {
                    Label("Schließen", systemImage: "xmark").appFont(.callout)
                        #if os(iOS)
                        .frame(minHeight: 44).contentShape(Rectangle())
                        #endif
                }
                .buttonStyle(.borderless)
                .help("Auswahl des Monats aufheben")
                .accessibilityHint("Auswahl des Monats aufheben")
            }
            Divider()
            if payments.isEmpty, searching {
                Text("Keine Zahlung passt zur Suche.").appFont(.callout).foregroundStyle(Theme.secondary)
            } else if payments.isEmpty {
                Text("Für diesen Monat sind keine Ausschüttungen gespeichert.").appFont(.callout).foregroundStyle(Theme.secondary)
            } else if showsColumns {
                paymentsTable(payments)
            } else {
                VStack(spacing: 8) { ForEach(payments) { narrowPayment($0) } }
            }
        }
        .card()
    }

    /// The payments of `month`, compared over every payment, then narrowed to the search.
    private func foundPayments(of month: String) -> [DistributionPayment] {
        let shownIds = Set(found.map(\.id))
        return DistributionPayment.month(month, in: transactions).filter { shownIds.contains($0.id) }
    }

    /// Net per currency, euro first: amounts of different currencies are never added up.
    static func netByCurrency(_ payments: [SecurityTransaction]) -> [(currency: String, cents: Int64)] {
        var sums: [String: Int64] = [:]
        for t in payments { sums[t.currency, default: 0] += t.netCents }
        return sums.sorted { a, b in a.key == "EUR" || (b.key != "EUR" && a.key < b.key) }.map { ($0.key, $0.value) }
    }

    /// A sum of another currency carries "+": it comes on top and is never added up with the figures.
    private func monthSum(_ cents: Int64, currency other: String) -> String {
        (other == currency ? "" : "+ ") + Money.format(cents, currency: other)
    }

    /// The payment's depot, where the page shows several.
    @ViewBuilder
    private func depotName(_ t: SecurityTransaction) -> some View {
        if let name = depotNames[t.accountId] {
            Text(name).sensitive().appFont(.caption).foregroundStyle(Theme.secondary).lineLimit(1)
        }
    }

    private func paymentsTable(_ payments: [DistributionPayment]) -> some View {
        Grid(alignment: .trailing, horizontalSpacing: 14, verticalSpacing: 6) {
            GridRow {
                Text("Wertpapier").frame(maxWidth: .infinity, alignment: .leading).gridColumnAlignment(.leading)
                Text("Zahltag")
                Text("Stück")
                Text("Je Stück")
                Text("Brutto")
                Text("Steuern")
                if payments.contains(where: { $0.transaction.feesCents != 0 }) { Text("Gebühren") }
                Text("Netto")
                if compares { Text("Je Stück zum Vorjahr") }
                Text(verbatim: "")
            }
            .appFont(.caption, weight: .medium).foregroundStyle(Theme.secondary)
            ForEach(payments) { p in
                let t = p.transaction
                GridRow {
                    HStack(spacing: 6) {
                        PaymentLogoIcon(isin: t.isin, wkn: t.wkn, name: t.name, classification: classes[DistributionPayment.key(t)], size: 22)
                        VStack(alignment: .leading, spacing: 0) {
                            Text(p.title).sensitive(.securityNames).lineLimit(1)
                            depotName(t)
                        }
                    }
                    // the menu opens anywhere on the row, also between the cells
                    .background(alignment: .leading) {
                        Color.clear.frame(width: paymentsWidth).contentShape(Rectangle())
                            .contextMenu { paymentMenu(t) }.padding(.vertical, -3)
                    }
                    Text(DateText.medium(t.bookingDate)).monospacedDigit()
                    Text(t.quantity > 0 ? t.quantity.formatted(.number.precision(.fractionLength(0...4))) : "–").sensitive(.amounts).monospacedDigit()
                    Text(p.perShareCents.map { Money.format($0, currency: t.currency) } ?? "–").sensitive(.amounts).monospacedDigit()
                    Text(t.netOnly ? "–" : Money.format(t.valueCents, currency: t.currency)).sensitive(.amounts).monospacedDigit()
                    Text(t.netOnly ? "–" : Money.format(t.taxesCents, currency: t.currency)).sensitive(.amounts).monospacedDigit()
                        .foregroundStyle(Theme.secondary)
                    if payments.contains(where: { $0.transaction.feesCents != 0 }) {
                        Text(Money.format(t.feesCents, currency: t.currency)).sensitive(.amounts).monospacedDigit()
                            .foregroundStyle(Theme.secondary)
                    }
                    Text(Money.format(p.netCents, currency: t.currency)).sensitive(.amounts).monospacedDigit().fontWeight(.semibold)
                    if compares { changeText(p.changePercent) }
                    activityJump(t)
                }
                .appFont(.callout)
                .contextMenu { paymentMenu(t) }
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { paymentsWidth = $0 }
    }

    /// The only way out of a payment by a click: the row itself does nothing.
    @ViewBuilder
    private func activityJump(_ t: SecurityTransaction) -> some View {
        if model.depotKind(of: t.accountId) == .securities {
            Button { leave { model.revealActivity(t) } } label: {
                Image(systemName: "arrow.right.circle").appFont(.body)
                    #if os(iOS)
                    .frame(width: 44, height: 44).contentShape(Rectangle())
                    #endif
            }
            .buttonStyle(.borderless)
            .help("Zur Aktivität im Depot")
            .accessibilityLabel("Zur Aktivität im Depot springen")
        } else {
            Text(verbatim: "")
        }
    }

    @ViewBuilder
    private func paymentMenu(_ t: SecurityTransaction) -> some View {
        if model.depotKind(of: t.accountId) == .securities {
            Button("Aktivität im Depot zeigen", systemImage: "list.bullet.rectangle") { leave { model.revealActivity(t) } }
        }
        if let id = t.cashTransactionId {
            Button("Buchung zeigen", systemImage: "arrow.right.circle") { leave { model.revealBooking(id) } }
        }
    }

    /// A jump away from here: „Zurück“ finds the page as it was.
    private func leave(_ jump: () -> Void) {
        model.navigationHistory.leavingPick = DistributionPick(year: yearPick, month: pickedMonth, settings: state.settings)
        jump()
        model.navigationHistory.leavingPick = nil
    }

    private func narrowPayment(_ p: DistributionPayment) -> some View {
        let t = p.transaction
        let details = VStack(alignment: .leading, spacing: 2) {
            HStack {
                PaymentLogoIcon(isin: t.isin, wkn: t.wkn, name: t.name, classification: classes[DistributionPayment.key(t)], size: 22)
                VStack(alignment: .leading, spacing: 0) {
                    Text(p.title).sensitive(.securityNames).lineLimit(2)
                    depotName(t)
                }
                Spacer()
                Text(Money.format(p.netCents, currency: t.currency)).sensitive(.amounts).monospacedDigit().fixedSize()
            }
            TagFlow(spacing: 8) {
                Text(DateText.medium(t.bookingDate))
                if t.quantity > 0 {
                    Text("Stück \(t.quantity.formatted(.number.precision(.fractionLength(0...4))))").sensitive(.amounts)
                }
                if let share = p.perShareCents {
                    Text("Je Stück \(Money.format(share, currency: t.currency))").sensitive(.amounts)
                }
                if !t.netOnly {
                    Text("Brutto \(Money.format(t.valueCents, currency: t.currency))").sensitive(.amounts)
                    Text("Steuern \(Money.format(t.taxesCents, currency: t.currency))").sensitive(.amounts)
                }
                if t.feesCents != 0 { Text("Gebühren \(Money.format(t.feesCents, currency: t.currency))").sensitive(.amounts) }
                if compares { changeText(p.changePercent) }
            }
            .appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
        }
        return HStack(spacing: 10) {
            details
            activityJump(t)
        }
        .padding(.vertical, 8).padding(.horizontal, 10)
        .frame(minHeight: 44)
        .background(Theme.rowAlternate, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        .contentShape(Rectangle())
        .contextMenu { paymentMenu(t) }
    }

    /// The iPhone lists payments also in landscape: the table's columns do not fit beside long names.
    private static var isPhone: Bool {
        #if os(iOS)
        UIDevice.current.userInterfaceIdiom == .phone
        #else
        false
        #endif
    }

    @ViewBuilder
    private func changeText(_ percent: Double?) -> some View {
        if let percent {
            Text(Self.signedPercent(percent)).sensitive(.amounts).monospacedDigit()
                .foregroundStyle(percent >= 0 ? Theme.inflow : Theme.text)
        } else {
            Text("–").foregroundStyle(Theme.tertiary)
                .help("Kein Vergleich: im Vorjahr keine Zahlung oder keine Angabe je Stück")
        }
    }

    // MARK: month tiles

    /// Asset class per security key of the held positions, for the symbol behind a missing logo.
    private var classes: [String: AssetClassification] {
        var out: [String: AssetClassification] = [:]
        for a in assets {
            let h = a.holding
            out[DistributionData.securityKey(isin: h.isin, wkn: h.wkn, name: h.name)] = a.classification
        }
        return out
    }

    /// The most columns of 6, 4, 3, 2 and 1 whose tiles stay at least 190 points wide (logo, name and amount
    /// readable): a divisor of twelve, so every row is full. A `Grid`, so the tiles of a row keep one height.
    private var tileColumns: Int {
        // the accessibility sizes of iOS would cut every name short in two columns
        if typeSize.isAccessibilitySize { return 1 }
        let minimum = 190 * textScale, spacing: CGFloat = 8
        return [6, 4, 3, 2].first { CGFloat($0) * minimum + CGFloat($0 - 1) * spacing <= tilesWidth } ?? 1
    }

    /// January to December of one year: per month its net sum and its payments with logo, name and net.
    /// Months without a payment, also those still to come, stay empty; a tile with payments lists them above.
    private func monthTilesCard(_ y: Int) -> some View {
        let months = DistributionPayment.byMonth(year: y, in: found)
        let classes = self.classes
        let cols = tileColumns
        let rows = (0..<(12 / cols)).map { r in Array((r * cols + 1)...(r * cols + cols)) }
        return VStack(alignment: .leading, spacing: 8) {
            Text("Jahreskalender").appFont(.headline)
            (data.otherCurrencies(y).isEmpty ? Text(Self.tilesHint)
                : Text(Self.tilesHint) + Text(verbatim: " ") + Text("Beträge mit + sind andere Währungen, getrennt geführt."))
                .appFont(.caption).foregroundStyle(Theme.secondary)
            Grid(horizontalSpacing: 8, verticalSpacing: 8) {
                ForEach(rows, id: \.self) { row in
                    GridRow {
                        ForEach(row, id: \.self) { m in monthTile(y, m, payments: months[m] ?? [], classes: classes) }
                    }
                }
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { tilesWidth = $0 }
        .card()
    }

    /// The depots' names where a security can have been paid into several of them.
    private var depotNames: [Int64: String] {
        depots.count > 1 ? Dictionary(depots.map { ($0.id, $0.name) }, uniquingKeysWith: { a, _ in a }) : [:]
    }

    /// Month names of the Gregorian booking dates, in the user's language whatever calendar the system shows.
    static var monthSymbols: [String] {
        var calendar = DistributionData.calendar
        calendar.locale = .autoupdatingCurrent
        return calendar.standaloneMonthSymbols
    }

    private static var tilesHint: LocalizedStringKey {
        #if os(macOS)
        "Netto je Zahlung. Ein Klick auf einen Monat zeigt seine Zahlungen."
        #else
        "Netto je Zahlung. Tippen auf einen Monat zeigt seine Zahlungen."
        #endif
    }

    private func monthTile(_ y: Int, _ m: Int, payments: [SecurityTransaction], classes: [String: AssetClassification]) -> some View {
        let key = DistributionData.monthKey(y, m)
        let paid = !payments.isEmpty
        let picked: Bool = paid && key == pickedMonth
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        // one column on narrow widths: a month without payments is only a low line, without a frame
        let quiet: Bool = !paid && !wide
        return Button { pick(key, onTile: true) } label: {
            VStack(alignment: .leading, spacing: 6) {
                let name = Text(Self.monthSymbols[m - 1])
                    .appFont(.subheadline, weight: .semibold).foregroundStyle(paid ? Theme.text : Theme.tertiary)
                let sums = ForEach(Self.netByCurrency(payments), id: \.currency) { c in
                    Text(monthSum(c.cents, currency: c.currency)).sensitive(.amounts)
                        .appFont(.subheadline, weight: .semibold, monospacedDigit: true).fixedSize()
                        .foregroundStyle(c.currency == currency ? Theme.text : Theme.secondary)
                }
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .firstTextBaseline, spacing: 6) {
                        name.fixedSize()
                        Spacer(minLength: 4)
                        sums
                        if !paid { Text(verbatim: "–").appFont(.subheadline).foregroundStyle(Theme.tertiary) }
                    }
                    VStack(alignment: .leading, spacing: 2) { name; sums }
                }
                ForEach(payments, id: \.id) { t in
                    HStack(spacing: 6) {
                        PaymentLogoIcon(isin: t.isin, wkn: t.wkn, name: t.name, classification: classes[DistributionPayment.key(t)])
                        Text(DistributionPayment.title(t)).sensitive(.securityNames).lineLimit(1)
                        Spacer(minLength: 4)
                        // the only payment: its amount is the month's sum above
                        if payments.count > 1 {
                            Text(Money.format(t.netCents, currency: t.currency)).sensitive(.amounts)
                                .monospacedDigit().fixedSize()
                        }
                    }
                    .appFont(.caption).foregroundStyle(Theme.secondary)
                }
            }
            .padding(.horizontal, 10).padding(.vertical, quiet ? 3 : 10)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            // filled months on a tinted tile, empty ones only faintly outlined
            .background(picked ? Theme.accent.opacity(0.1) : paid ? Theme.neutralTile : Color.clear, in: shape)
            .overlay(shape.strokeBorder(picked ? Theme.accent : Theme.border.opacity(paid ? 1 : quiet ? 0 : 0.2), lineWidth: picked ? 2 : 1))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .disabled(!paid)
        .accessibilityAddTraits(picked ? .isSelected : [])
    }

    // MARK: securities

    private var securitiesCard: some View {
        let positions = showsYields ? yieldPositions : [:]
        let lastYear = Dictionary((data.primaryLastYear?.securities ?? []).map { ($0.key, $0.amounts.grossCents) }, uniquingKeysWith: +)
        let foundKeys = Set(found.map { "\($0.currency)|\(DistributionPayment.key($0))" })
        let groups = data.period(year).map { c in
            (currency: c.currency, securities: searching ? c.securities.filter { foundKeys.contains("\(c.currency)|\($0.key)") } : c.securities)
        }.filter { !$0.securities.isEmpty }
        return VStack(alignment: .leading, spacing: 8) {
            Text("Zahlungen").appFont(.headline)
            if showsYields {
                Text(yieldHasNetOnly ? "Positionsrendite: Brutto der letzten zwölf Monate, bei einzelnen Zahlungen nur das Netto."
                    : "Positionsrendite: Brutto der letzten zwölf Monate.")
                    .appFont(.caption).foregroundStyle(Theme.secondary)
            }
            Divider()
            if data.period(year).isEmpty {
                Text("Für diesen Zeitraum sind keine Ausschüttungen gespeichert.").appFont(.callout).foregroundStyle(Theme.secondary)
            } else if searching && groups.isEmpty {
                Text("Kein Wertpapier passt zur Suche.").appFont(.callout).foregroundStyle(Theme.secondary)
            }
            ForEach(groups, id: \.currency) { c in
                if data.period(year).count > 1 {
                    Text(c.currency == currency ? "In \(currencyName)" : "Zusätzlich in \(c.currency)")
                        .appFont(.subheadline, weight: .semibold).foregroundStyle(Theme.secondary).padding(.top, 4)
                }
                VStack(spacing: 0) {
                    ForEach(Array(c.securities.enumerated()), id: \.element.key) { i, s in
                        let p = positions[s.key]
                        let y = c.currency == currency
                            ? DistributionYield.make(grossCents: lastYear[s.key] ?? 0, valueCents: p?.value ?? 0, costCents: p?.cost ?? 0)
                            : DistributionYield()
                        securityRow(s, currency: c.currency, yield: y)
                            .background(i % 2 == 1 ? Theme.rowAlternate : Theme.row, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    }
                }
            }
        }
        .card()
    }

    private func securityRow(_ s: DistributionSecurity, currency: String, yield: DistributionYield) -> some View {
        // from the shown activities: the core's last payment may lie after the Stichtag
        let newest = transactions.filter { $0.direction == .dividend && $0.currency == currency && DistributionPayment.key($0) == s.key }
            .max { $0.bookingDate < $1.bookingDate }
        var last = newest.map {
            String(localized: "Zuletzt \(DateText.medium($0.bookingDate)): \(Money.format($0.netCents, currency: currency))")
        } ?? ""
        if let t = newest, t.quantity > 0, let share = DistributionPayment.perShare(t) {
            let quantity = t.quantity.formatted(.number.precision(.fractionLength(0...4)))
            last += " · " + String(localized: "\(quantity) Stück je \(Money.format(share, currency: currency))")
        }
        let yields = [yield.current.map { String(localized: "Positionsrendite (12 M) \(Self.percent($0))") },
                      yield.onCost.map {
                          yield.current == nil ? String(localized: "Positionsrendite auf den Einstand (12 M) \(Self.percent($0))")
                              : String(localized: "auf den Einstand \(Self.percent($0))")
                      }].compactMap { $0 }
        // the key is the ISIN, else the WKN, else the name
        let wkn = s.isin.isEmpty && s.key != s.name ? s.key : ""
        return HStack(alignment: .top, spacing: 10) {
            PaymentLogoIcon(isin: s.isin, wkn: wkn, name: s.name, classification: classes[s.key], size: 30)
            securityText(s, currency: currency, last: last, yields: yields)
        }
        .padding(.vertical, 6).padding(.horizontal, 6)
        .frame(minHeight: 44)
    }

    private func securityText(_ s: DistributionSecurity, currency: String, last: String, yields: [String]) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(alignment: .firstTextBaseline) {
                Text(s.name.isEmpty ? s.key : s.name).sensitive(.securityNames).lineLimit(2)
                Spacer()
                Text(Money.format(s.amounts.netCents, currency: currency)).sensitive(.amounts)
                    .monospacedDigit().fontWeight(.semibold).fixedSize()
            }
            let count = DistributionRhythm.paymentsLine(Int(s.amounts.count), rhythm: until == nil ? s.rhythm : nil,
                                                        running: until == nil && (year == nil || year == currentYear))
            if wide {
                HStack(spacing: 6) {
                    Text(count)
                    Text(verbatim: "·")
                    Text(last).sensitive(.amounts)
                    if !yields.isEmpty {
                        Text(verbatim: "·")
                        Text(yields.joined(separator: ", ")).sensitive(.amounts)
                    }
                }
                .appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
            } else {
                VStack(alignment: .leading, spacing: 1) {
                    Text(count)
                    Text(last).sensitive(.amounts)
                    if !yields.isEmpty { Text(yields.joined(separator: ", ")).sensitive(.amounts) }
                }
                .appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
            }
        }
    }

    // MARK: notes

    @ViewBuilder
    private var dataNote: some View {
        let paying = Set(transactions.filter { $0.direction == .dividend }.map(\.accountId))
        let silent = listsSilent ? depots.filter { !paying.contains($0.id) }.map(\.name) : []
        if !silent.isEmpty {
            HStack(alignment: .firstTextBaseline, spacing: 4) {
                Text("Keine Ausschüttungen gespeichert:")
                Text(silent.joined(separator: ", ")).sensitive()
            }
            .appFont(.caption).foregroundStyle(Theme.secondary)
            Text("Nicht jede Bank liefert Ausschüttungen als Wertpapieraktivität.")
                .appFont(.caption).foregroundStyle(Theme.tertiary)
        }
    }

    private var empty: some View {
        ContentUnavailableView(
            "Keine Ausschüttungen gespeichert",
            systemImage: "banknote",
            description: Text("Für die gezeigten Depots sind keine Ausschüttungen gespeichert. Nicht jede Bank liefert sie als Wertpapieraktivität.")
        )
        .padding(.top, 20)
    }

    // MARK: formatting

    static func percent(_ value: Double) -> String {
        (value / 100).formatted(.percent.precision(.fractionLength(2)))
    }

    static func payments(_ n: Int) -> String {
        n == 1 ? String(localized: "1 Zahlung") : String(localized: "\(n) Zahlungen")
    }

    static func signedPercent(_ value: Double) -> String {
        (value / 100).formatted(.percent.precision(.fractionLength(1)).sign(strategy: .always(includingZero: false)))
            .replacingOccurrences(of: "-", with: "−")
    }
}

/// The change against the year before as a green or red capsule.
struct DistributionGrowthBadge: View {
    let percent: Double
    let toDate: Bool
    /// The last day (ISO) of the span compared with, named while the running year is not over.
    var lastDay: String?

    var body: some View {
        let up = percent >= 0
        let text = DistributionsView.signedPercent(percent)
        let label: LocalizedStringKey = !toDate ? "\(text) zum Vorjahr"
            : lastDay.map { "\(text) zum Vorjahreszeitraum (1.1. bis \(DateText.medium($0)))" } ?? "\(text) zum Vorjahreszeitraum"
        Text(label)
            .appFont(.caption, weight: .semibold, monospacedDigit: true)
            .foregroundStyle(up ? Theme.inflow : Theme.charge)
            .padding(.horizontal, 8).padding(.vertical, 3)
            .background(up ? Theme.inflowBadge : Theme.outflowBadge, in: Capsule())
            // after the background: its colour alone would tell whether the figure rose or fell
            .sensitive(.amounts)
            // a second line rather than a card wider than the screen
            .fixedSize(horizontal: false, vertical: true)
            .help(toDate ? "Netto vom 1. Januar bis zum Bezugstag gegenüber denselben Tagen des Vorjahres" : "Netto gegenüber dem ganzen Vorjahr")
    }
}
