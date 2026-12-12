import Charts
import SwiftUI
import GiroCrabCore

/// What `DistributionsView` loaded and picked, kept by its caller: the depot shows the chart on its header
/// band and the rest below, two views that share one load and one picked month.
@Observable @MainActor
final class DistributionsState {
    var data = DistributionData()
    var loaded = false
    /// `YYYY-MM` picked in a tile, the chart or the table; its payments are listed below the tiles. Nil: no list.
    var pickedMonth: String?
}

/// "Ausschüttungen": the booked distributions of depots over time, by year, month and security.
/// The same view in Vermögen › Wertpapiere › Ausschüttungen (all shown depots) and in a depot's
/// "Ausschüttungen" tab (that depot). Its period is its own (a year or every year), not the depot period.
/// Design: `docs/AUSSCHUETTUNGEN_UI.md`.
struct DistributionsView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.textScale) private var textScale
    /// The depots shown (empty: nothing to show).
    let accountIds: [Int64]
    /// Their securities activities (the payments of a month come from here).
    let transactions: [SecurityTransaction]
    /// Their held positions, for the yields.
    let assets: [ClassifiedAsset]
    /// What the view loaded and picked; owned by the caller, so the chart and the details can be shown apart.
    let state: DistributionsState
    /// The whole view, or only the chart card (on the depot's header band, macOS) or only what follows it.
    var part = Part.all
    /// Depots without a single distribution (wealth view only).
    var silentDepots: [String] = []
    let wide: Bool
    /// The calendar year shown; nil: every year.
    @Binding var year: Int?

    /// Years shown in the months chart; nil: the newest three.
    @State private var shownPick: Set<Int>?
    /// "Jahr" or "Monat", remembered across views and launches.
    @AppStorage("distributions.chartMode") private var mode = ChartMode.years
    /// The year × month table under the year chart: the user's choice, remembered; nil: open where its
    /// twelve columns fit (`wide`), folded on narrow widths.
    @AppStorage("distributions.table") private var tablePick: Bool?
    /// Width of the month tiles card, for its number of columns.
    @State private var tilesWidth: CGFloat = 0

    private var currentYear: Int { Calendar.current.component(.year, from: Date()) }

    enum Part { case all, chart, details }

    private var data: DistributionData {
        get { state.data }
        nonmutating set { state.data = newValue }
    }
    private var loaded: Bool {
        get { state.loaded }
        nonmutating set { state.loaded = newValue }
    }
    private var pickedMonth: String? {
        get { state.pickedMonth }
        nonmutating set { state.pickedMonth = newValue }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if loaded && data.isEmpty {
                if part != .chart { empty }
            } else if loaded {
                if part != .details { chartCard }
                if part != .chart {
                    monthTilesCard
                    if let month = pickedMonth { monthCard(month) }
                    securitiesCard
                    dataNote
                }
            }
        }
        // the chart part loads (it is shown first); the details only read
        .task(id: part == .details ? "" : loadKey) { if part != .details { await load() } }
        // a picked month stays only while it belongs to the chosen year (the grid picks month and year at once)
        .onChange(of: year) { _, y in
            if let m = pickedMonth, let y, m.hasPrefix("\(y)-") { return }
            pickedMonth = nil
        }
    }

    // MARK: loading

    private var loadKey: String {
        "\(accountIds)|\(year.map(String.init) ?? "all")|\(transactions.count)|\(transactions.first?.bookingDate ?? "")"
    }

    private func load() async {
        let ids = accountIds
        let (from, to) = DistributionRange.bounds(year: year)
        let (lastFrom, lastTo) = DistributionRange.lastTwelveMonths()
        let spans = year.map { DistributionGrowth.spans(year: $0) }
        guard !ids.isEmpty else { data = DistributionData(); loaded = true; return }
        let result = try? await model.vaultOffMain { vault in
            var d = DistributionData(all: try vault.distributionSummary(accountIds: ids, from: "", to: ""),
                                     period: try vault.distributionSummary(accountIds: ids, from: from, to: to),
                                     lastYear: try vault.distributionSummary(accountIds: ids, from: lastFrom, to: lastTo))
            if let spans {
                d.spanNow = try vault.distributionSummary(accountIds: ids, from: spans.now.from, to: spans.now.to)
                d.spanBefore = try vault.distributionSummary(accountIds: ids, from: spans.before.from, to: spans.before.to)
            }
            return d
        }
        guard !Task.isCancelled, let result else { return }
        data = result
        loaded = true
    }

    // MARK: figures

    private var periodTitle: String {
        year.map { String($0) } ?? String(localized: "Alle Jahre")
    }

    /// The figures of the period at the top of the card: net in euro with the change against the year before,
    /// below gross, taxes, payments, the average per month and the yield; each figure once.
    private var summaryHeader: some View {
        let a = data.euroPeriod?.amounts
        let net = a?.netCents ?? 0
        let growth = year == nil ? nil : data.growth
        let line = HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(Money.format(net)).sensitive(.amounts)
                .appFont(.title2, weight: .semibold, monospacedDigit: true).fixedSize()
            Text(year.map { String(localized: "netto \(String($0))") } ?? String(localized: "netto, alle Jahre"))
                .appFont(.callout).foregroundStyle(Theme.secondary)
        }
        return VStack(alignment: .leading, spacing: 4) {
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .firstTextBaseline, spacing: 10) { line; growthBadge(growth) }
                VStack(alignment: .leading, spacing: 4) { line; growthBadge(growth) }
            }
            Text(summaryDetails(a)).sensitive(.amounts)
                .appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
                .help("Ø: netto geteilt durch die begonnenen Monate des Zeitraums. Rendite: Brutto-Ausschüttungen der letzten zwölf Monate geteilt durch den heutigen Wert bzw. den Einstandswert der Positionen.")
            otherCurrencyNote
        }
    }

    /// "+10,7 % zum Vorjahr" (a closed year) or "+10,7 % zum Vorjahreszeitraum" (the running year up to
    /// today against the same days a year before): green or red; none without a year before or with every year.
    @ViewBuilder
    private func growthBadge(_ g: (now: Int64, before: Int64, percent: Double)?) -> some View {
        if let g, let year {
            let up = g.percent >= 0
            let toDate = DistributionGrowth.spans(year: year).toDate
            let percent = Self.signedPercent(g.percent)
            let label: LocalizedStringKey = toDate ? "\(percent) zum Vorjahreszeitraum" : "\(percent) zum Vorjahr"
            Text(label).sensitive(.amounts)
                .appFont(.caption, weight: .semibold, monospacedDigit: true)
                .foregroundStyle(up ? Theme.inflow : Theme.charge)
                .padding(.horizontal, 8).padding(.vertical, 3)
                .background(up ? Theme.inflowBadge : Theme.outflowBadge, in: Capsule())
                .fixedSize()
                .help(toDate ? "Netto vom 1. Januar bis heute gegenüber denselben Tagen des Vorjahres" : "Netto gegenüber dem ganzen Vorjahr")
        }
    }

    /// Brutto · Steuern · (Gebühren) · Zahlungen · Ø pro Monat · Rendite 12 Monate (auf den Einstand).
    private func summaryDetails(_ a: DistributionAmounts?) -> String {
        var parts = [String(localized: "Brutto \(Money.format(a?.grossCents ?? 0))"),
                     String(localized: "Steuern \(Money.format(a?.taxesCents ?? 0))")]
        if let fees = a?.feesCents, fees != 0 { parts.append(String(localized: "Gebühren \(Money.format(fees))")) }
        parts.append(Self.payments(Int(a?.count ?? 0)))
        let months = DistributionData.monthsCovered(year: year, firstYear: data.years.first)
        if months > 0 { parts.append(String(localized: "Ø \(Money.format((a?.netCents ?? 0) / Int64(months))) pro Monat")) }
        // each short figure stays on one line ("Ø 13,78 € pro Monat"); the long yield below may wrap inside
        parts = parts.map { $0.replacingOccurrences(of: " ", with: "\u{00A0}") }
        let positions = DistributionYield.positions(assets)
        let yield = DistributionYield.make(grossCents: data.euroLastYear?.amounts.grossCents ?? 0,
                                           valueCents: positions.values.reduce(0) { $0 + $1.value },
                                           costCents: positions.values.reduce(0) { $0 + $1.cost })
        switch (yield.current, yield.onCost) {
        case let (current?, onCost?):
            parts.append(String(localized: "Rendite 12 Monate \(Self.percent(current)) (auf den Einstand \(Self.percent(onCost)))"))
        case let (current?, nil): parts.append(String(localized: "Rendite 12 Monate \(Self.percent(current))"))
        case let (nil, onCost?): parts.append(String(localized: "Rendite 12 Monate auf den Einstand \(Self.percent(onCost))"))
        case (nil, nil): break
        }
        return parts.joined(separator: " · ")
    }

    @ViewBuilder
    private var otherCurrencyNote: some View {
        let others = data.otherCurrencies
        if !others.isEmpty {
            let list = others.map { Money.format($0.netCents, currency: $0.currency) }.joined(separator: ", ")
            Text("Zusätzlich netto \(list): nicht in Euro umgerechnet, in Summe, Diagramm und Tabelle nicht enthalten.")
                .sensitive(.amounts)
                .appFont(.caption).foregroundStyle(Theme.secondary)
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
            Text(mode == .years ? Self.yearsHint : Self.monthsHint).appFont(.caption).foregroundStyle(Theme.secondary)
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

    private static var yearsHint: LocalizedStringKey {
        #if os(macOS)
        "Dividenden und Ausschüttungen von Fonds und ETFs, nur gebuchte, netto in Euro. Ein Klick auf ein Jahr zeigt seine Monate."
        #else
        "Dividenden und Ausschüttungen von Fonds und ETFs, nur gebuchte, netto in Euro. Tippen auf ein Jahr zeigt seine Monate."
        #endif
    }

    private static var monthsHint: LocalizedStringKey {
        #if os(macOS)
        "Netto je Monat in Euro, ein Balken je Jahr. Ein Klick auf ein Jahr darüber blendet es ein oder aus, ein Klick auf einen Monat zeigt seine Zahlungen."
        #else
        "Netto je Monat in Euro, ein Balken je Jahr. Tippen auf ein Jahr darüber blendet es ein oder aus, Tippen auf einen Monat zeigt seine Zahlungen."
        #endif
    }

    // MARK: per year

    /// One bar per year, stacked by security, the sum above; the chosen year stands out.
    /// Selecting a year chooses it and opens its months.
    private var yearsChart: some View {
        let (bars, named) = DistributionBar.years(data, currentYear: currentYear)
        let hasRest = bars.contains { $0.parts.contains { $0.id == DistributionBar.restKey } }
        let series = named + (hasRest ? [DistributionBar.restKey] : [])
        let chosen: String? = year.map { String($0) }
        return VStack(alignment: .leading, spacing: 10) {
            Chart(bars) { bar in yearMarks(bar, chosen: chosen) }
            .chartForegroundStyleScale(domain: series, range: Self.colors(named.count, rest: hasRest))
            .chartXScale(domain: bars.map(\.id))
            .chartLegend(.hidden)
            .chartYAxis { Self.euroAxis }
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
            legend(series, named: named.count, rest: hasRest)
            DisclosureGroup(isExpanded: Binding(get: { tablePick ?? wide }, set: { tablePick = $0 })) {
                yearTable.padding(.top, 6)
            } label: {
                Text("Tabelle: Jahre und Monate").appFont(.subheadline, weight: .medium)
            }
        }
    }

    /// Euro scale on the right with dashed guide lines, shared by both charts.
    @AxisContentBuilder
    private static var euroAxis: some AxisContent {
        AxisMarks(position: .trailing) { v in
            AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5, dash: [2, 3])).foregroundStyle(Theme.tertiary.opacity(0.45))
            AxisValueLabel {
                if let d = v.as(Double.self) {
                    Text(d, format: .currency(code: "EUR").precision(.fractionLength(0)))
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
            Text(Self.whole(cents)).sensitive(.amounts)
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
                Text("bis heute").appFont(.caption2).foregroundStyle(Theme.tertiary)
            }
        }
        .fixedSize()
    }

    /// The period of the figures, the payments and the list by security, in the look of the depot chart's
    /// period chips: the newest years with payments (five at most) and "Alle"; a year picked in the chart joins them.
    private var yearChips: some View {
        Picker("Zeitraum", selection: $year) {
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
        var shown = (shownPick ?? DistributionYears.defaultShown(span)).intersection(span)
        if let year, span.contains(year) { shown.insert(year) }
        return shown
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
        let span = DistributionYears.span(data, currentYear: currentYear)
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
            .chartYAxis { Self.euroAxis }
            .chartOverlay { proxy in Self.tapOverlay(proxy) { pickMonth($0, visible: visible) } }
        return VStack(alignment: .leading, spacing: 10) {
            yearLegend(span, shown: shown, newest: newest)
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
        }
    }

    /// One month of one year; while a year is chosen the others step back.
    @ChartContentBuilder
    private func monthMarks(_ b: DistributionMonthBar) -> some ChartContent {
        let strong: Bool = year == nil || year == b.year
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

    /// The years with their net sum, newest first; each switches its bars on or off.
    private func yearLegend(_ span: [Int], shown: Set<Int>, newest: Int) -> some View {
        TagFlow(spacing: 6) {
            ForEach(span.reversed(), id: \.self) { y in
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
            Text(Self.whole(data.net(year: y))).sensitive(.amounts).appFont(.caption, monospacedDigit: true)
            if y == currentYear { Text("bis heute").appFont(.caption2) }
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
        let payments = DistributionPayment.month(month, in: transactions)
        return VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Gewählter Monat: \(DateText.monthYear(month))").appFont(.headline)
                    Text("Jede Zahlung mit Stück, Brutto und Steuern").appFont(.caption).foregroundStyle(Theme.secondary)
                }
                Spacer()
                ForEach(Self.netByCurrency(payments.map(\.transaction)), id: \.currency) { c in
                    Text(Money.format(c.cents, currency: c.currency)).sensitive(.amounts)
                        .appFont(.headline, monospacedDigit: true).fixedSize()
                }
            }
            Divider()
            if payments.isEmpty {
                Text("In diesem Monat wurde nichts ausgeschüttet.").appFont(.callout).foregroundStyle(Theme.secondary)
            } else if wide {
                paymentsTable(payments)
            } else {
                VStack(spacing: 0) { ForEach(payments) { narrowPayment($0) } }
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

    private func paymentsTable(_ payments: [DistributionPayment]) -> some View {
        Grid(alignment: .trailing, horizontalSpacing: 14, verticalSpacing: 6) {
            GridRow {
                Text("Wertpapier").frame(maxWidth: .infinity, alignment: .leading).gridColumnAlignment(.leading)
                Text("Zahltag")
                Text("Stück")
                Text("Je Stück")
                Text("Brutto")
                Text("Steuern")
                Text("Netto")
                Text("Je Stück zum Vorjahr")
            }
            .appFont(.caption, weight: .medium).foregroundStyle(Theme.secondary)
            ForEach(payments) { p in
                let t = p.transaction
                GridRow {
                    HStack(spacing: 6) {
                        PaymentLogoIcon(isin: t.isin, wkn: t.wkn, name: t.name, classification: classes[DistributionPayment.key(t)], size: 22)
                        Text(p.title).sensitive(.labels).lineLimit(1)
                    }
                    Text(DateText.medium(t.bookingDate)).monospacedDigit()
                    Text(t.quantity > 0 ? t.quantity.formatted(.number.precision(.fractionLength(0...4))) : "–").sensitive(.amounts).monospacedDigit()
                    Text(p.perShareCents.map { Money.format($0, currency: t.currency) } ?? "–").sensitive(.amounts).monospacedDigit()
                    Text(Money.format(t.valueCents, currency: t.currency)).sensitive(.amounts).monospacedDigit()
                    Text(Money.format(t.taxesCents + t.feesCents, currency: t.currency)).sensitive(.amounts).monospacedDigit()
                        .foregroundStyle(Theme.secondary)
                    Text(Money.format(p.netCents, currency: t.currency)).sensitive(.amounts).monospacedDigit().fontWeight(.semibold)
                    changeText(p.changePercent)
                }
                .appFont(.callout)
            }
        }
    }

    private func narrowPayment(_ p: DistributionPayment) -> some View {
        let t = p.transaction
        return VStack(alignment: .leading, spacing: 2) {
            HStack {
                PaymentLogoIcon(isin: t.isin, wkn: t.wkn, name: t.name, classification: classes[DistributionPayment.key(t)], size: 22)
                Text(p.title).sensitive(.labels).lineLimit(2)
                Spacer()
                Text(Money.format(p.netCents, currency: t.currency)).sensitive(.amounts).monospacedDigit().fixedSize()
            }
            HStack(spacing: 6) {
                Text(DateText.medium(t.bookingDate))
                if let share = p.perShareCents {
                    Text("Je Stück \(Money.format(share, currency: t.currency))").sensitive(.amounts)
                }
                Text("Steuern \(Money.format(t.taxesCents + t.feesCents, currency: t.currency))").sensitive(.amounts)
                changeText(p.changePercent)
            }
            .appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
        }
        .padding(.vertical, 6)
        .frame(minHeight: 44)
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
        let byMonth = data.netByMonth
        let years = DistributionYears.span(data, currentYear: currentYear).reversed() as ReversedCollection<[Int]>
        let maxCell = max(byMonth.values.max() ?? 1, 1)
        let grid = Grid(horizontalSpacing: 3, verticalSpacing: 3) {
            GridRow {
                Text(verbatim: "")
                ForEach(1...12, id: \.self) { m in
                    Text(DateText.monthName(DistributionData.monthKey(2000, m)))
                }
                Text("Summe").gridColumnAlignment(.trailing)
            }
            .appFont(.caption2, weight: .medium).foregroundStyle(Theme.secondary)
            ForEach(Array(years), id: \.self) { y in
                GridRow {
                    Text(String(y)).appFont(.caption, weight: .semibold).monospacedDigit()
                    ForEach(1...12, id: \.self) { m in
                        let key = DistributionData.monthKey(y, m)
                        gridCell(key, cents: byMonth[key], ratio: Double(byMonth[key] ?? 0) / Double(maxCell))
                    }
                    Text(Self.whole(data.net(year: y)))
                        .sensitive(.amounts).appFont(.caption, weight: .semibold, monospacedDigit: true).fixedSize()
                }
            }
        }
        return VStack(alignment: .leading, spacing: 8) {
            Text("Netto in Euro. Je kräftiger die Farbe, desto höher der Betrag.")
                .appFont(.caption).foregroundStyle(Theme.secondary)
            if wide {
                grid
            } else {
                ScrollView(.horizontal, showsIndicators: false) { grid }
            }
        }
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
        let minimum = 190 * textScale, spacing: CGFloat = 8
        return [6, 4, 3, 2].first { CGFloat($0) * minimum + CGFloat($0 - 1) * spacing <= tilesWidth } ?? 1
    }

    /// January to December of one year: per month its net sum and its payments with logo, name and net.
    /// Months without a payment, also those still to come, stay empty; a tile with payments lists them above.
    private var monthTilesCard: some View {
        let y = tilesYear
        let months = DistributionPayment.byMonth(year: y, in: transactions)
        let classes = self.classes
        let cols = tileColumns
        let rows = (0..<(12 / cols)).map { r in Array((r * cols + 1)...(r * cols + cols)) }
        return VStack(alignment: .leading, spacing: 8) {
            Text("Monate \(String(y))").appFont(.headline)
            Text(Self.tilesHint).appFont(.caption).foregroundStyle(Theme.secondary)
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

    private static var tilesHint: LocalizedStringKey {
        #if os(macOS)
        "Netto je Zahlung, Beträge in fremder Währung getrennt. Ein Klick auf einen Monat zeigt darunter seine Zahlungen, ein zweiter blendet sie aus."
        #else
        "Netto je Zahlung, Beträge in fremder Währung getrennt. Tippen auf einen Monat zeigt darunter seine Zahlungen, erneutes Tippen blendet sie aus."
        #endif
    }

    private func monthTile(_ y: Int, _ m: Int, payments: [SecurityTransaction], classes: [String: AssetClassification]) -> some View {
        let key = DistributionData.monthKey(y, m)
        let paid = !payments.isEmpty
        let picked: Bool = paid && key == pickedMonth
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        return Button { pick(key) } label: {
            VStack(alignment: .leading, spacing: 6) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(Calendar.current.standaloneMonthSymbols[m - 1])
                        .appFont(.subheadline, weight: .semibold).foregroundStyle(paid ? Theme.text : Theme.tertiary)
                    Spacer(minLength: 4)
                    ForEach(Self.netByCurrency(payments), id: \.currency) { c in
                        Text(Money.format(c.cents, currency: c.currency)).sensitive(.amounts)
                            .appFont(.subheadline, weight: .semibold, monospacedDigit: true).fixedSize()
                    }
                    if !paid { Text(verbatim: "–").appFont(.subheadline).foregroundStyle(Theme.tertiary) }
                }
                ForEach(payments, id: \.id) { t in
                    HStack(spacing: 6) {
                        PaymentLogoIcon(isin: t.isin, wkn: t.wkn, name: t.name, classification: classes[DistributionPayment.key(t)])
                        Text(t.name.isEmpty ? DistributionPayment.key(t) : t.name).sensitive(.labels).lineLimit(1)
                        Spacer(minLength: 4)
                        Text(Money.format(t.valueCents - t.taxesCents - t.feesCents, currency: t.currency)).sensitive(.amounts)
                            .monospacedDigit().fixedSize()
                    }
                    .appFont(.caption).foregroundStyle(Theme.secondary)
                }
            }
            .padding(10)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            // filled months on a tinted tile, empty ones only outlined: both stand off the card, light and dark
            .background(paid ? Theme.neutralTile : Color.clear, in: shape)
            .overlay(shape.strokeBorder(picked ? Theme.accent : Theme.border, lineWidth: picked ? 2 : 1))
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
            Text(cents.map(Self.whole) ?? "–")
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

    /// "1.234 €": whole euros for the grid.
    private static func whole(_ cents: Int64) -> String {
        (Double(cents) / 100).formatted(.currency(code: "EUR").precision(.fractionLength(0)))
    }

    // MARK: securities

    private var securitiesCard: some View {
        let positions = DistributionYield.positions(assets)
        let lastYear = Dictionary((data.euroLastYear?.securities ?? []).map { ($0.key, $0.amounts.grossCents) }, uniquingKeysWith: +)
        return VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                Text("Nach Wertpapier").appFont(.headline)
                Spacer()
                Text("Zeitraum: \(periodTitle)").appFont(.caption).foregroundStyle(Theme.secondary)
            }
            Text("Der Rhythmus ergibt sich aus den bisherigen Zahlungen. Die Rendite rechnet mit den Brutto-Ausschüttungen der letzten zwölf Monate.")
                .appFont(.caption).foregroundStyle(Theme.secondary)
            Divider()
            if data.period.isEmpty {
                Text("In diesem Zeitraum wurde nichts ausgeschüttet.").appFont(.callout).foregroundStyle(Theme.secondary)
            }
            ForEach(data.period, id: \.currency) { c in
                if data.period.count > 1 {
                    Text(c.currency == "EUR" ? "In Euro" : "In \(c.currency)")
                        .appFont(.subheadline, weight: .semibold).foregroundStyle(Theme.secondary).padding(.top, 4)
                }
                VStack(spacing: 0) {
                    ForEach(Array(c.securities.enumerated()), id: \.element.key) { i, s in
                        let p = positions[s.key]
                        let y = c.currency == "EUR"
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
        let last = String(localized: "Zuletzt \(DateText.medium(s.lastDate)): \(Money.format(s.lastNetCents, currency: currency))")
        let yields = [yield.current.map { String(localized: "Rendite \(Self.percent($0))") },
                      yield.onCost.map { String(localized: "auf den Einstand \(Self.percent($0))") }].compactMap { $0 }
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
            if wide {
                HStack(spacing: 6) {
                    Text(s.rhythm.title)
                    Text(verbatim: "·")
                    Text(Self.payments(Int(s.amounts.count)))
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
                    Text(verbatim: "\(s.rhythm.title) · \(Self.payments(Int(s.amounts.count)))")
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
        if !silentDepots.isEmpty {
            HStack(alignment: .firstTextBaseline, spacing: 4) {
                Text("Keine Ausschüttungen gespeichert:")
                Text(silentDepots.joined(separator: ", ")).sensitive()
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
