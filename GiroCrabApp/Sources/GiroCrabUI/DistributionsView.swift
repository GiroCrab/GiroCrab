import Charts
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
    /// `YYYY-MM` picked in a tile, the chart or the table; its payments are listed below the tiles. Nil: no list.
    var pickedMonth: String?
}

/// Year (nil: every year) and month (`YYYY-MM`) chosen in the distributions.
struct DistributionPick: Equatable {
    var year: Int?
    var month: String?
}

/// "Ausschüttungen": the booked distributions of depots over time, by year, month and security.
/// The same view in Vermögen › Wertpapiere › Ausschüttungen (all shown depots) and in a depot's
/// "Ausschüttungen" tab (that depot). Its period is its own (a year or every year), not the depot period.
/// Design: `docs/AUSSCHUETTUNGEN_UI.md`.
struct DistributionsView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.textScale) private var textScale
    @Environment(\.dynamicTypeSize) private var typeSize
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
    /// The whole view, or only the chart card (on the depot's header band, macOS) or only what follows it.
    var part = Part.all
    /// Name the depots without a single distribution (wealth view only).
    var listsSilent = false
    let wide: Bool
    /// The depot's search: narrows the payments of the months and the list by security. Figures, chart and
    /// table keep counting everything.
    var query = ""
    /// Wealth shows the main figure in its view band.
    var valueInBand = false
    /// The calendar year the user picked; nil: every year. Read it as `year`.
    @Binding var yearPick: Int?
    /// The year shown: never one after the day shown (a later pick shows that day's year). Derived, not set
    /// by a task: a change made while the load was starting left the page waiting for a load that never ran.
    private var year: Int? {
        get { yearPick.map { min($0, currentYear) } }
        nonmutating set { yearPick = newValue }
    }

    /// Years shown in the months chart; nil: the newest three.
    @State private var shownPick: Set<Int>?
    /// "Jahr" or "Monat", remembered across views and launches.
    @AppStorage("distributions.chartMode") private var mode = ChartMode.years
    /// The year × month table under the year chart: the user's choice, remembered; nil: open where its
    /// twelve columns fit (`wide`), folded on narrow widths.
    @AppStorage(ViewLayout.distributionTableKey) private var tablePick: Bool?
    /// Width of the month tiles card, for its number of columns.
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
                if part != .details { chartCard }
                if part != .chart {
                    tableCard
                    if searching {
                        Text("Die Suche filtert die Zahlungen der Monate und die Liste je Wertpapier. Kennzahlen, Diagramm und Tabelle zählen alle.")
                            .appFont(.caption).foregroundStyle(Theme.secondary)
                    }
                    monthTilesCard
                    if let month = pickedMonth { monthCard(month) }
                    securitiesCard
                    dataNote
                }
            }
        }
        // the chart part loads (it is shown first); the details only read
        .task(id: part == .details ? "" : "\(loadKey)|\(state.retries)") { if part != .details { await load() } }
        // a picked month stays only while it belongs to the chosen year (the grid and „Zurück“ pick both at once)
        .onChange(of: DistributionPick(year: year, month: pickedMonth)) { old, new in
            guard old.year != new.year else { return }
            if let m = new.month, new.year.map({ m.hasPrefix("\($0)-") }) ?? (m != old.month) { return }
            pickedMonth = nil
        }
        .onChange(of: DistributionPick(year: yearPick, month: pickedMonth)) { _, pick in
            if model.viewLocation?.item == page { model.navigationHistory.repick(pick) }
        }
        // „Zurück“ after a jump from a payment: the year and month it started from
        .onChange(of: model.arrival?.view.item == page ? model.arrival?.pick : nil, initial: true) { _, pick in
            guard let pick else { return }
            model.arrival = nil
            yearPick = pick.year
            pickedMonth = pick.month
        }
        .onChange(of: until) { pickedMonth = nil }
        // another owner: its month of the same name may hold nothing
        .onChange(of: accountIds) { pickedMonth = nil }
    }

    // MARK: loading

    private var loadKey: String { dataKey(using: model) }

    private func dataKey(using model: AppModel) -> String {
        let syncs = depots.map { d in model.connections.first { $0.id == d.connectionId }?.lastSyncUnix ?? 0 }
        return "\(accountIds)|\(year.map(String.init) ?? "all")|\(DateText.iso(today))|\(stamp)|\(syncs)|\(model.vaultRevision)"
    }

    private func load() async {
        let ids = accountIds, key = loadKey, day = today
        guard !ids.isEmpty else {
            data = DistributionData(); state.transactions = []; state.loadedKey = key
            return
        }
        let (allFrom, allTo) = DistributionRange.bounds(year: nil, today: day)
        let (from, to) = DistributionRange.bounds(year: year, today: day)
        let (lastFrom, lastTo) = DistributionRange.lastTwelveMonths(today: day)
        let spans = year.map { DistributionGrowth.spans(year: $0, today: day) }
        do {
            let result = try await model.vaultOffMain { vault in
                var d = DistributionData(all: try vault.distributionSummary(accountIds: ids, from: allFrom, to: allTo),
                                         period: try vault.distributionSummary(accountIds: ids, from: from, to: to),
                                         lastYear: try vault.distributionSummary(accountIds: ids, from: lastFrom, to: lastTo))
                if let spans {
                    d.spanNow = try vault.distributionSummary(accountIds: ids, from: spans.now.from, to: spans.now.to)
                    d.spanBefore = try vault.distributionSummary(accountIds: ids, from: spans.before.from, to: spans.before.to)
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

    private var periodTitle: String {
        year.map { String($0) } ?? String(localized: "Alle Jahre")
    }

    func bandFigure(using model: AppModel) -> BandFigure? {
        let key = dataKey(using: model)
        guard state.loadedKey == key, state.failure?.key != key else { return nil }
        return BandFigure(value: Money.format(data.primaryPeriod?.amounts.netCents ?? 0, currency: currency),
                          caption: netCaption)
    }

    private var netCaption: String {
        year.map { String(localized: "netto \(String($0))") } ?? String(localized: "netto, alle Jahre")
    }

    /// The figures of the period at the top of the card: net in euro with the change against the year before,
    /// below gross, taxes, payments, the average per month and the yield; each figure once.
    private var summaryHeader: some View {
        let a = data.primaryPeriod?.amounts
        let net = a?.netCents ?? 0
        let growth = year == nil ? nil : data.growth
        let line = HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(Money.format(net, currency: currency)).sensitive(.amounts)
                .appFont(.title2, weight: .semibold, monospacedDigit: true).fixedSize()
            Text(netCaption)
                .appFont(.callout).foregroundStyle(Theme.secondary)
        }
        return VStack(alignment: .leading, spacing: 4) {
            if valueInBand {
                growthBadge(growth)
            } else {
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .firstTextBaseline, spacing: 10) { line; growthBadge(growth) }
                    VStack(alignment: .leading, spacing: 4) { line; growthBadge(growth) }
                }
            }
            Text(summaryDetails(a)).sensitive(.amounts)
                .appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
                .help("Ø: netto geteilt durch die begonnenen Monate des Zeitraums. Rendite: Brutto-Ausschüttungen der letzten zwölf Monate geteilt durch den Wert zum Bezugstag (heute oder Stichtag) bzw. den Einstandswert der Positionen.")
            if let yield = summaryYield {
                Text(yield).sensitive(.amounts)
                    .appFont(.caption, weight: .medium, monospacedDigit: true).foregroundStyle(Theme.text)
            }
            otherCurrencyNote
            if hasNetOnly {
                Text("Bei einzelnen Zahlungen nennt die Bank nur den Nettobetrag. Er zählt hier auch als Brutto; die Steuern fehlen.")
                    .appFont(.caption).foregroundStyle(Theme.secondary)
            } else if summaryYield != nil, yieldHasNetOnly {
                // another year is shown than the one the yield is for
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

    /// "+10,7 % zum Vorjahr" (a closed year) or "+10,7 % zum Vorjahreszeitraum" (the running year up to
    /// today against the same days a year before): green or red; none without a year before or with every year.
    @ViewBuilder
    private func growthBadge(_ g: (now: Int64, before: Int64, percent: Double)?) -> some View {
        if let g, let year {
            DistributionGrowthBadge(percent: g.percent, toDate: DistributionGrowth.spans(year: year, today: today).toDate)
        }
    }

    /// Brutto · Steuern · (Gebühren) · Zahlungen · Ø pro Monat.
    private func summaryDetails(_ a: DistributionAmounts?) -> String {
        var parts = [String(localized: "Brutto \(Money.format(a?.grossCents ?? 0, currency: currency))"),
                     String(localized: "Steuern \(Money.format(a?.taxesCents ?? 0, currency: currency))")]
        if let fees = a?.feesCents, fees != 0 { parts.append(String(localized: "Gebühren \(Money.format(fees, currency: currency))")) }
        let count = Self.payments(Int(a?.count ?? 0))
        // with a second currency the count is that of the figures' currency only
        parts.append(data.otherCurrencies.isEmpty ? count : String(localized: "\(count) in \(currencyName)"))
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
        let positions = yieldPositions
        // the yield on cost only when every position has a known cost
        let cost = positions.values.reduce(Int64(0) as Int64?) { sum, p in sum.flatMap { s in p.cost.map { s + $0 } } }
        let yield = DistributionYield.make(grossCents: data.primaryLastYear?.amounts.grossCents ?? 0,
                                           valueCents: positions.values.reduce(0) { $0 + $1.value },
                                           costCents: cost ?? 0)
        switch (yield.current, yield.onCost) {
        case let (current?, onCost?):
            return String(localized: "Gesamtrendite (12 M) \(Self.percent(current)) · auf den Einstand \(Self.percent(onCost))")
        case let (current?, nil): return String(localized: "Gesamtrendite (12 M) \(Self.percent(current))")
        case let (nil, onCost?): return String(localized: "Gesamtrendite auf den Einstand (12 M) \(Self.percent(onCost))")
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
    /// columns of the table). One line per currency of the page, also when the period has none, so the
    /// card keeps its height.
    @ViewBuilder
    private var otherCurrencyNote: some View {
        ForEach(data.otherCurrencyYears, id: \.currency) { c in
            let net = data.otherCurrencies.first { $0.currency == c.currency }?.netCents ?? 0
            Text("Zusätzlich in \(c.currency): \(Money.format(net, currency: c.currency)). Nicht umgerechnet, nicht in Summe und Diagramm enthalten.")
                .sensitive(.amounts)
                .appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
        }
    }

    // MARK: the chart: per year or per month

    enum ChartMode: String { case years, months }

    /// Net per year stacked by security, or per month with one bar per year. The menu next to the
    /// switch sets the period of the figures below; it is also the keyboard path to a year.
    private var chartCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            // like the depot chart: wide, the switch left of the chips; narrow, the chips over the full width first
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) {
                    Text("Ausschüttungen").appFont(.headline)
                    Spacer(minLength: 8)
                    modePicker
                    yearChips
                }
                VStack(alignment: .leading, spacing: 8) {
                    yearChips
                    HStack(spacing: 8) {
                        Text("Ausschüttungen").appFont(.headline)
                        Spacer(minLength: 8)
                        modePicker
                    }
                }
            }
            summaryHeader
            Divider()
            if mode == .years { yearsChart } else { monthsChart }
        }
        // a card off the band; on the depot's header band (macOS) a veil of the band's tone, like the composition card
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .bandCardSurface()
    }

    private var modePicker: some View {
        Picker("Darstellung", selection: $mode) {
            Text("Jahr").tag(ChartMode.years)
            Text("Monat").tag(ChartMode.months)
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .fixedSize()
        .help("Ausschüttungen je Jahr oder je Monat")
    }

    private static func yearsHint(_ currency: String) -> LocalizedStringKey {
        #if os(macOS)
        "Gebuchte Ausschüttungen, netto in \(currency). Ein Klick auf ein Jahr zeigt seine Monate."
        #else
        "Gebuchte Ausschüttungen, netto in \(currency). Tippen auf ein Jahr zeigt seine Monate."
        #endif
    }

    private static func monthsHint(_ currency: String) -> LocalizedStringKey {
        #if os(macOS)
        "Netto je Monat in \(currency). Ein Klick auf ein Jahr blendet es ein oder aus, auf einen Monat zeigt die Zahlungen."
        #else
        "Netto je Monat in \(currency). Tippen auf ein Jahr blendet es ein oder aus, auf einen Monat zeigt die Zahlungen."
        #endif
    }

    // MARK: per year

    /// One bar per year, stacked by security, the sum above; the chosen year stands out.
    /// Selecting a year chooses it and opens its months.
    private var yearsChart: some View {
        let (bars, named) = DistributionBar.years(data, currentYear: currentYear, chosen: year)
        let hasRest = bars.contains { $0.parts.contains { $0.id == DistributionBar.restKey } }
        let series = named + (hasRest ? [DistributionBar.restKey] : [])
        return VStack(alignment: .leading, spacing: 10) {
            legendRow { evenHeight(legend(series, named: named.count, rest: hasRest), monthsLegend) }
            yearPlot(bars, series: series, namedCount: named.count, hasRest: hasRest)
            evenHeight(chartHint(Self.yearsHint(currencyName)), chartHint(Self.monthsHint(currencyName)))
        }
    }

    func yearPlot(_ bars: [DistributionBar], series: [String], namedCount: Int, hasRest: Bool) -> some View {
        let chosen: String? = year.map { String($0) }
        return Chart(bars) { bar in yearMarks(bar, chosen: chosen) }
            .chartForegroundStyleScale(domain: series, range: Self.colors(namedCount, rest: hasRest))
            .chartXScale(domain: bars.map(\.id))
            .chartLegend(.hidden)
            .chartYAxis { Self.axis(currency) }
            .chartXAxis {
                AxisMarks(values: bars.map(\.id)) { v in
                    AxisValueLabel { yearLabel(v.as(String.self) ?? "", chosen: chosen) }
                }
            }
            .chartOverlay { proxy in
                Self.tapOverlay(proxy) { id in
                    guard let y = Int(id) else { return }
                    withAnimation(Motion.animation(.easeInOut(duration: 0.2))) {
                        year = y
                        mode = .months
                    }
                }
            }
            .frame(height: (wide ? 200 : 170) * textScale)
            .accessibilityLabel("Ausschüttungen je Jahr")
            // bar heights are amounts too
            .sensitive(.amounts)
    }

    /// The legend above either chart, as tall as the row of year switches.
    private func legendRow(@ViewBuilder _ content: () -> some View) -> some View {
        content().frame(maxWidth: .infinity, minHeight: 26 * textScale, alignment: .leading)
    }

    /// The other mode's view lies invisibly under the shown one, so both modes take the same height
    /// (in narrow cards the legends and hints wrap into different numbers of lines).
    private func evenHeight(_ shown: some View, _ other: some View) -> some View {
        ZStack(alignment: .topLeading) {
            other.hidden().accessibilityHidden(true)
            shown
        }
    }

    private var securityLegend: some View {
        let (bars, named) = DistributionBar.years(data, currentYear: currentYear, chosen: year)
        let hasRest = bars.contains { $0.parts.contains { $0.id == DistributionBar.restKey } }
        return legend(named + (hasRest ? [DistributionBar.restKey] : []), named: named.count, rest: hasRest)
    }

    private var monthsLegend: some View {
        let span = DistributionYears.span(data, currentYear: currentYear, chosen: year)
        return yearLegend(span, shown: shownYears(span), newest: span.last ?? currentYear)
    }

    /// Year × month, a card of its own under the chart card: open where it fits, else folded.
    private var tableCard: some View {
        DisclosureGroup(isExpanded: Binding(get: { tablePick ?? wide }, set: { tablePick = $0 })) {
            yearTable.padding(.top, 6)
        } label: {
            Text("Tabelle: Jahre und Monate").appFont(.headline)
        }
        .card()
    }

    /// Scale on the right with dashed guide lines, shared by both charts.
    @AxisContentBuilder
    private static func axis(_ currency: String) -> some AxisContent {
        AxisMarks(position: .trailing) { v in
            AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5, dash: [2, 3])).foregroundStyle(Theme.tertiary.opacity(0.45))
            AxisValueLabel {
                if let d = v.as(Double.self) {
                    Text(d, format: .currency(code: currency).precision(.fractionLength(0)))
                        .sensitive(.amounts).appFont(.caption2, monospacedDigit: true).foregroundStyle(Theme.tertiary).fixedSize()
                }
            }
        }
    }

    /// One year: its securities stacked, the sum above; the other years pale while one is chosen.
    @ChartContentBuilder
    private func yearMarks(_ bar: DistributionBar, chosen: String?) -> some ChartContent {
        let strong: Bool = chosen == nil || chosen == bar.id
        ForEach(bar.parts) { (part: DistributionBar.Part) in
            BarMark(x: .value("Jahr", bar.id), y: .value("Netto", Double(part.cents) / 100))
                .foregroundStyle(by: .value("Wertpapier", part.id))
                .opacity(strong ? 1 : 0.35)
        }
        PointMark(x: .value("Jahr", bar.id), y: .value("Netto", Double(bar.totalCents) / 100))
            .symbolSize(0)
            .annotation(position: .top, spacing: 4) { yearSum(bar.totalCents, strong: strong) }
    }

    @ViewBuilder
    private func yearSum(_ cents: Int64, strong: Bool) -> some View {
        if cents > 0 {
            Text(whole(cents)).sensitive(.amounts)
                .appFont(.caption, weight: .semibold, monospacedDigit: true)
                .foregroundStyle(strong ? Theme.text : Theme.tertiary)
                .fixedSize()
        }
    }

    /// The year under its bar; the running year adds "bis heute".
    private func yearLabel(_ id: String, chosen: String?) -> some View {
        let isChosen: Bool = chosen == id
        return VStack(spacing: 1) {
            Text(id).appFont(.caption, weight: isChosen ? .semibold : .regular)
                .foregroundStyle(isChosen ? Theme.text : Theme.secondary)
            if id == String(currentYear) {
                Text(toDateLabel).appFont(.caption2).foregroundStyle(Theme.tertiary)
            }
        }
        .fixedSize()
    }

    /// The period of the figures, the payments and the list by security, in the look of the depot chart's
    /// period chips: the newest years with payments (five at most) and "Alle"; a year picked in the chart joins them.
    private var yearChips: some View {
        HStack(spacing: 8) {
            if !olderYears.isEmpty {
                Menu("Früher") {
                    ForEach(olderYears, id: \.self) { y in Button(String(y)) { year = y } }
                }
                .fixedSize()
                .help("Frühere Jahre")
            }
            yearPicker
        }
    }

    private var olderYears: [Int] { Array(data.years.dropLast(DistributionYears.maxShown)).filter { $0 != year } }

    private var yearPicker: some View {
        Picker("Zeitraum", selection: Binding(get: { year }, set: { year = $0 })) {
            ForEach(chipYears, id: \.self) { Text(String($0)).tag(Int?.some($0)) }
            Text("Alle").tag(Int?.none).accessibilityLabel(Text("Alle Jahre"))
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        #if os(macOS)
        .fixedSize()
        #endif
        .help("Zeitraum der Kennzahlen und Listen")
    }

    private var chipYears: [Int] {
        var years = Array(data.years.suffix(DistributionYears.maxShown))
        if let year, !years.contains(year) { years.append(year) }
        return years.sorted()
    }

    // MARK: per month

    /// The years drawn in the months chart: the user's choice, else the newest three; a chosen year always.
    private func shownYears(_ span: [Int]) -> Set<Int> {
        DistributionYears.shown(pick: shownPick, span: span, chosen: year)
    }

    /// Switches a year on or off; the last one shown stays.
    private func toggle(_ y: Int, span: [Int]) {
        var shown = shownYears(span)
        if shown.contains(y) {
            guard shown.count > 1 else { return }
            shown.remove(y)
            if year == y { year = nil }
        } else {
            shown.insert(y)
        }
        withAnimation(Motion.animation(.easeInOut(duration: 0.2))) { shownPick = shown }
    }

    /// Twelve groups, one bar per shown year in that year's colour; the year sums above switch years on and off.
    private var monthsChart: some View {
        let span = DistributionYears.span(data, currentYear: currentYear, chosen: year)
        let shown = shownYears(span)
        let visible = span.filter(shown.contains)
        let newest = span.last ?? currentYear
        let months = (1...12).map { DistributionData.monthKey(2000, $0) }
        let selected = pickedMonth.flatMap { m in Int(m.prefix(4)).map(shown.contains) == true ? "2000" + m.dropFirst(4) : nil }
        // the scrolled chart opens on the half year that holds the listed month
        let scrollStart = min(6, max(0, (Int(selected?.suffix(2) ?? "") ?? 12) - 3))
        let chart = Chart(DistributionMonthBar.make(data, years: visible)) { b in monthMarks(b) }
            .chartForegroundStyleScale(domain: visible.map(String.init), range: visible.map { DistributionYears.color($0, newest: newest) })
            .chartXScale(domain: months)
            .chartLegend(.hidden)
            .chartXAxis {
                AxisMarks(values: months) { v in
                    AxisValueLabel { monthLabel(v.as(String.self) ?? "", selected: selected) }
                }
            }
            .chartYAxis { Self.axis(currency) }
            .chartOverlay { proxy in Self.tapOverlay(proxy) { pickMonth($0, visible: visible) } }
        return VStack(alignment: .leading, spacing: 10) {
            legendRow { evenHeight(monthsLegend, securityLegend) }
            // narrow and more than three years: half a year at a time, scrolled sideways, so a group stays readable
            Group {
                if !wide && visible.count > 3 {
                    chart.chartScrollableAxes(.horizontal)
                        .chartXVisibleDomain(length: 6)
                        .chartScrollPosition(initialX: months[scrollStart])
                } else {
                    chart
                }
            }
            .frame(height: (wide ? 200 : 170) * textScale)
            .accessibilityLabel("Ausschüttungen je Monat, ein Balken je Jahr")
            .sensitive(.amounts)
            evenHeight(chartHint(Self.monthsHint(currencyName)), chartHint(Self.yearsHint(currencyName)))
        }
    }

    private func chartHint(_ text: LocalizedStringKey) -> some View {
        Text(text).appFont(.caption).foregroundStyle(Theme.tertiary)
    }

    /// One month of one year; while a year is chosen the others step back.
    @ChartContentBuilder
    private func monthMarks(_ b: DistributionMonthBar) -> some ChartContent {
        let inPickedMonth = pickedMonth.map { Int($0.suffix(2)) == b.month } ?? true
        let strong: Bool = (year == nil || year == b.year) && inPickedMonth
        BarMark(x: .value("Monat", DistributionData.monthKey(2000, b.month)), y: .value("Netto", Double(b.cents) / 100))
            .foregroundStyle(by: .value("Jahr", String(b.year)))
            .position(by: .value("Jahr", String(b.year)))
            .opacity(strong ? 1 : 0.4)
    }

    /// A month picked in the chart: of the chosen year, else of the newest shown year that paid then.
    private func pickMonth(_ id: String, visible: [Int]) {
        guard let m = Int(id.suffix(2)) else { return }
        let byMonth = data.netByMonth
        let y = year.flatMap { visible.contains($0) ? $0 : nil }
            ?? visible.last { byMonth[DistributionData.monthKey($0, m)] != nil }
            ?? visible.last
        if let y { pick(DistributionData.monthKey(y, m)) }
    }

    /// The month whose payments are listed below stands out at the axis.
    private func monthLabel(_ id: String, selected: String?) -> some View {
        let isSelected: Bool = selected == id
        return Text(DateText.monthName(id))
            .appFont(.caption2, weight: isSelected ? .bold : .regular)
            .foregroundStyle(isSelected ? Theme.text : Theme.tertiary).fixedSize()
    }

    /// The years with their net sum, oldest first; each switches its bars on or off.
    private func yearLegend(_ span: [Int], shown: Set<Int>, newest: Int) -> some View {
        TagFlow(spacing: 6) {
            ForEach(span, id: \.self) { y in
                let on: Bool = shown.contains(y)
                Button { toggle(y, span: span) } label: { yearChip(y, on: on, color: DistributionYears.color(y, newest: newest)) }
                .buttonStyle(.plain)
                .accessibilityAddTraits(on ? .isSelected : [])
                .help(on ? "Jahr im Diagramm ausblenden" : "Jahr im Diagramm einblenden")
            }
        }
    }

    /// A tap or click in the plot hands over the category (year or month) under it.
    private static func tapOverlay(_ proxy: ChartProxy, _ pick: @escaping (String) -> Void) -> some View {
        GeometryReader { geo in
            Rectangle().fill(.clear).contentShape(Rectangle())
                .onTapGesture { location in
                    guard let frame = proxy.plotFrame.map({ geo[$0] }),
                          let id: String = proxy.value(atX: location.x - frame.origin.x) else { return }
                    pick(id)
                }
        }
    }

    private static func colors(_ named: Int, rest: Bool) -> [Color] {
        (0..<named).map(WealthPalette.color) + (rest ? [WealthPalette.rest] : [])
    }

    private func legend(_ series: [String], named: Int, rest: Bool) -> some View {
        let colors = Self.colors(named, rest: rest)
        return TagFlow(spacing: 12) {
            ForEach(Array(series.enumerated()), id: \.element) { i, key in
                HStack(spacing: 5) {
                    Circle().fill(colors[i]).frame(width: 8, height: 8)
                    Text(key == DistributionBar.restKey ? String(localized: "Übrige") : data.name(key))
                        .sensitive(.labels).appFont(.caption).foregroundStyle(Theme.secondary).lineLimit(1)
                }
            }
        }
    }

    private func yearChip(_ y: Int, on: Bool, color: Color) -> some View {
        let dot: Color = on ? color : Theme.tertiary.opacity(0.4)
        let chosen: Bool = y == year
        return HStack(spacing: 5) {
            Circle().fill(dot).frame(width: 8, height: 8)
            Text(verbatim: String(y)).appFont(.caption, weight: chosen ? .semibold : .medium)
            Text(Money.format(data.net(year: y), currency: currency)).sensitive(.amounts).appFont(.caption, monospacedDigit: true)
            if y == currentYear { Text(toDateLabel).appFont(.caption2) }
        }
        .foregroundStyle(on ? Theme.text : Theme.tertiary)
        .padding(.horizontal, 9).padding(.vertical, 4)
        .background(Capsule().fill(Theme.rowAlternate).opacity(on ? 1 : 0))
        .overlay(Capsule().strokeBorder(Theme.tertiary.opacity(on ? 0 : 0.5), lineWidth: 1))
        .contentShape(Capsule())
    }

    // MARK: payments of a month

    /// Picks `month`; picking it again clears the choice and hides its payments.
    private func pick(_ month: String) {
        pickedMonth = pickedMonth == month ? nil : month
    }

    private func monthCard(_ month: String) -> some View {
        // compared over every payment, then narrowed to the search
        let shownIds = Set(found.map(\.id))
        let payments = DistributionPayment.month(month, in: transactions).filter { shownIds.contains($0.id) }
        return VStack(alignment: .leading, spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Gewählter Monat: \(DateText.monthYear(month))").appFont(.headline)
                Text("Jede Zahlung mit Stück, Brutto, Steuern und Gebühren").appFont(.caption).foregroundStyle(Theme.secondary)
            }
            if !month.hasPrefix("\(tilesYear)-"), payments.count > 1 {
                TagFlow(spacing: 8) {
                    ForEach(Self.netByCurrency(payments.map(\.transaction)), id: \.currency) { sum in
                        Text(monthSum(sum.cents, currency: sum.currency)).sensitive(.amounts)
                            .appFont(.headline, monospacedDigit: true).fixedSize()
                            .foregroundStyle(sum.currency == currency ? Theme.text : Theme.secondary)
                    }
                }
            }
            Divider()
            if payments.isEmpty, searching {
                Text("Keine Zahlung passt zur Suche.").appFont(.callout).foregroundStyle(Theme.secondary)
            } else if payments.isEmpty {
                Text("Für diesen Monat sind keine Ausschüttungen gespeichert.").appFont(.callout).foregroundStyle(Theme.secondary)
            } else if wide && !Self.isPhone {
                paymentsTable(payments)
            } else {
                VStack(spacing: 8) { ForEach(payments) { narrowPayment($0) } }
            }
        }
        .card()
    }

    /// Net per currency, euro first: amounts of different currencies are never added up.
    private static func netByCurrency(_ payments: [SecurityTransaction]) -> [(currency: String, cents: Int64)] {
        var sums: [String: Int64] = [:]
        for t in payments { sums[t.currency, default: 0] += t.valueCents - t.taxesCents - t.feesCents }
        return sums.sorted { a, b in a.key == "EUR" || (b.key != "EUR" && a.key < b.key) }.map { ($0.key, $0.value) }
    }

    /// A sum of another currency carries "+": it comes on top and is never added up with the figures.
    private func monthSum(_ cents: Int64, currency other: String) -> String {
        (other == currency ? "" : "+ ") + Money.format(cents, currency: other)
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
                Text("Je Stück zum Vorjahr")
                Text(verbatim: "")
            }
            .appFont(.caption, weight: .medium).foregroundStyle(Theme.secondary)
            ForEach(payments) { p in
                let t = p.transaction
                GridRow {
                    HStack(spacing: 6) {
                        PaymentLogoIcon(isin: t.isin, wkn: t.wkn, name: t.name, classification: classes[DistributionPayment.key(t)], size: 22)
                        Text(p.title).sensitive(.labels).lineLimit(1)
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
                    changeText(p.changePercent)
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

    /// A jump away from here: „Zurück“ finds the same year and month again.
    private func leave(_ jump: () -> Void) {
        model.navigationHistory.leavingPick = DistributionPick(year: yearPick, month: pickedMonth)
        jump()
        model.navigationHistory.leavingPick = nil
    }

    private func narrowPayment(_ p: DistributionPayment) -> some View {
        let t = p.transaction
        let details = VStack(alignment: .leading, spacing: 2) {
            HStack {
                PaymentLogoIcon(isin: t.isin, wkn: t.wkn, name: t.name, classification: classes[DistributionPayment.key(t)], size: 22)
                Text(p.title).sensitive(.labels).lineLimit(2)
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
                changeText(p.changePercent)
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

    // MARK: year × month table (under the year chart)

    private var yearTable: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Netto in \(currencyName). Je kräftiger die Farbe, desto höher der Betrag.")
                .appFont(.caption).foregroundStyle(Theme.secondary)
            yearGrid
        }
    }

    var yearGrid: some View {
        let byMonth = data.netByMonth
        let years = data.years
        let maxCell = max(byMonth.values.max() ?? 1, 1)
        // never added to the sums: a column of its own for each other currency
        let others = data.otherCurrencyYears.map { c in
            (currency: c.currency, byYear: Dictionary(c.years.map { ($0.year, $0.netCents) }, uniquingKeysWith: +))
        }
        let grid = Grid(horizontalSpacing: 3, verticalSpacing: 3) {
            GridRow {
                Text(verbatim: "")
                ForEach(1...12, id: \.self) { m in
                    Text(DateText.monthName(DistributionData.monthKey(2000, m)))
                }
                Text("Summe").gridColumnAlignment(.trailing)
                ForEach(others, id: \.currency) { o in
                    VStack(alignment: .trailing, spacing: 0) {
                        Text("Zusätzlich").fixedSize()
                        Text(verbatim: o.currency)
                    }
                    .gridColumnAlignment(.trailing).padding(.leading, 8)
                }
            }
            .appFont(.caption2, weight: .medium).foregroundStyle(Theme.secondary)
            ForEach(years, id: \.self) { y in
                GridRow {
                    Text(String(y)).appFont(.caption, weight: .semibold).monospacedDigit()
                        .foregroundStyle(y == year ? Theme.accent : Theme.text)
                    ForEach(1...12, id: \.self) { m in
                        let key = DistributionData.monthKey(y, m)
                        gridCell(key, cents: byMonth[key], ratio: Double(byMonth[key] ?? 0) / Double(maxCell))
                    }
                    Text(Money.format(data.net(year: y), currency: currency))
                        .sensitive(.amounts).appFont(.caption, weight: .semibold, monospacedDigit: true).fixedSize()
                        .foregroundStyle(y == year ? Theme.accent : Theme.text)
                    ForEach(others, id: \.currency) { o in
                        Text(o.byYear[String(y)].map { Money.format($0, currency: o.currency) } ?? "–")
                            .sensitive(.amounts).appFont(.caption, monospacedDigit: true).fixedSize()
                            .foregroundStyle(Theme.secondary).padding(.leading, 8)
                    }
                }
            }
        }
        // The cell colours show amounts too. Scroll when the twelve columns do not fit.
        return ViewThatFits(in: .horizontal) {
            grid
            ScrollView(.horizontal, showsIndicators: false) { grid }
        }
        .sensitive(.amounts)
    }

    // MARK: month tiles

    /// The year of the tiles: the chosen one; with every year that of the month in the list below, else the newest with payments.
    private var tilesYear: Int { year ?? pickedMonth.flatMap { Int($0.prefix(4)) } ?? data.years.last ?? currentYear }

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
    private var monthTilesCard: some View {
        let y = tilesYear
        let months = DistributionPayment.byMonth(year: y, in: found)
        let classes = self.classes
        let cols = tileColumns
        let rows = (0..<(12 / cols)).map { r in Array((r * cols + 1)...(r * cols + cols)) }
        return VStack(alignment: .leading, spacing: 8) {
            Text("Monate \(String(y))").appFont(.headline)
            (data.otherCurrencies.isEmpty ? Text(Self.tilesHint)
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

    /// Month names of the Gregorian booking dates, in the user's language whatever calendar the system shows.
    private static var monthSymbols: [String] {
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
        return Button { pick(key) } label: {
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
                        Text(t.name.isEmpty ? DistributionPayment.key(t) : t.name).sensitive(.labels).lineLimit(1)
                        Spacer(minLength: 4)
                        // the only payment: its amount is the month's sum above
                        if payments.count > 1 {
                            Text(Money.format(t.valueCents - t.taxesCents - t.feesCents, currency: t.currency)).sensitive(.amounts)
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

    private func gridCell(_ month: String, cents: Int64?, ratio: Double) -> some View {
        let picked = month == pickedMonth && cents != nil
        return Button {
            // the grid shows every year: a month of another year chooses that year
            if let y = Int(month.prefix(4)), year != nil, y != year { year = y }
            pick(month)
        } label: {
            // without the symbol: the caption names the currency
            Text(cents.map { (Double($0) / 100).formatted(.number.precision(.fractionLength(2))) } ?? "–")
                .sensitive(.amounts)
                .appFont(.caption2, monospacedDigit: true).lineLimit(1).fixedSize()
                .frame(minWidth: 44 * textScale, maxWidth: .infinity, minHeight: 26 * textScale)
                .background(cents == nil ? AnyShapeStyle(Theme.rowAlternate) : AnyShapeStyle(Theme.inflow.opacity(0.12 + 0.45 * max(0, ratio))),
                            in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .strokeBorder(picked ? Theme.accent : .clear, lineWidth: 1.5))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(cents == nil)
        .accessibilityLabel(Text(DateText.monthYear(month)))
    }

    /// "1.234 €": whole units for the bars of the year chart.
    private func whole(_ cents: Int64) -> String {
        (Double(cents) / 100).formatted(.currency(code: currency).precision(.fractionLength(0)))
    }

    // MARK: securities

    private var securitiesCard: some View {
        let positions = yieldPositions
        let lastYear = Dictionary((data.primaryLastYear?.securities ?? []).map { ($0.key, $0.amounts.grossCents) }, uniquingKeysWith: +)
        let foundKeys = Set(found.map { "\($0.currency)|\(DistributionPayment.key($0))" })
        let groups = data.period.map { c in
            (currency: c.currency, securities: searching ? c.securities.filter { foundKeys.contains("\(c.currency)|\($0.key)") } : c.securities)
        }.filter { !$0.securities.isEmpty }
        return VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                Text("Nach Wertpapier").appFont(.headline)
                Spacer()
                Text("Zeitraum: \(periodTitle)").appFont(.caption).foregroundStyle(Theme.secondary)
            }
            Text(yieldHasNetOnly ? "Positionsrendite: Brutto der letzten zwölf Monate, bei einzelnen Zahlungen nur das Netto."
                : "Positionsrendite: Brutto der letzten zwölf Monate.")
                .appFont(.caption).foregroundStyle(Theme.secondary)
            Divider()
            if data.period.isEmpty {
                Text("Für diesen Zeitraum sind keine Ausschüttungen gespeichert.").appFont(.callout).foregroundStyle(Theme.secondary)
            } else if searching && groups.isEmpty {
                Text("Kein Wertpapier passt zur Suche.").appFont(.callout).foregroundStyle(Theme.secondary)
            }
            ForEach(groups, id: \.currency) { c in
                if data.period.count > 1 {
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
            String(localized: "Zuletzt \(DateText.medium($0.bookingDate)): \(Money.format($0.valueCents - $0.taxesCents - $0.feesCents, currency: currency))")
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
                Text(s.name.isEmpty ? s.key : s.name).sensitive(.labels).lineLimit(2)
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

    var body: some View {
        let up = percent >= 0
        let text = DistributionsView.signedPercent(percent)
        let label: LocalizedStringKey = toDate ? "\(text) zum Vorjahreszeitraum" : "\(text) zum Vorjahr"
        Text(label)
            .appFont(.caption, weight: .semibold, monospacedDigit: true)
            .foregroundStyle(up ? Theme.inflow : Theme.charge)
            .padding(.horizontal, 8).padding(.vertical, 3)
            .background(up ? Theme.inflowBadge : Theme.outflowBadge, in: Capsule())
            // after the background: its colour alone would tell whether the figure rose or fell
            .sensitive(.amounts)
            .fixedSize()
            .help(toDate ? "Netto vom 1. Januar bis zum Bezugstag gegenüber denselben Tagen des Vorjahres" : "Netto gegenüber dem ganzen Vorjahr")
    }
}
