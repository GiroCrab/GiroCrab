import SwiftUI
import Charts
import GiroCrabCore

/// The series of the Gesamtverlauf in `Vermögen › Alles` (`docs/DEPOT_UND_VERMOEGEN_UI.md`, "Gesamtverlauf").
/// The raw value is the id of the donut slice of the same name, so a click on a series and a click
/// into the composition set the same selection (`WealthView.SliceFilter`). Debts have no slice: their
/// id only narrows the chart and the lists to the debts.
enum WealthHistorySeries: String, CaseIterable, Identifiable {
    case cash, securities, tangibles, credit, liabilities
    var id: String { rawValue }

    var title: String {
        switch self {
        case .cash: String(localized: "Cash")
        case .securities: String(localized: "Wertpapiere")
        case .tangibles: String(localized: "Sachwerte")
        case .credit: String(localized: "Kartenguthaben")
        case .liabilities: String(localized: "Verbindlichkeiten")
        }
    }

    /// The colours of the donut slices of "Alles" (`WealthView.slices`).
    var color: Color {
        switch self {
        case .cash: WealthPalette.color(1)
        case .securities: WealthPalette.color(0)
        case .tangibles: WealthPalette.color(2)
        case .credit: WealthPalette.color(3)
        case .liabilities: Theme.negative
        }
    }

    /// The amount the core delivers for this series; nothing is added up here.
    func cents(_ point: WealthHistoryPoint) -> Int64 {
        switch self {
        case .cash: point.cashCents
        case .securities: point.securitiesCents
        case .tangibles: point.tangiblesCents
        case .credit: point.cardCreditCents
        case .liabilities: point.liabilitiesCents
        }
    }
}

/// "Nur Summe" (the default: one line of the total) or "Aufgeteilt" (the classes stacked).
enum WealthHistoryStyle: String, CaseIterable, Identifiable {
    case total, split
    var id: Self { self }
    static let defaultsKey = "wealth.historyStyle"
    var title: LocalizedStringKey { self == .total ? "Nur Summe" : "Aufgeteilt" }
    var systemImage: String { self == .total ? "chart.xyaxis.line" : "square.stack.3d.up" }
}

/// The style choice in the foot of the Gesamtverlauf, in the look of `HeaderChartControls`.
struct WealthHistoryStylePicker: View {
    @Binding var style: WealthHistoryStyle

    var body: some View {
        HStack(spacing: 8) {
            #if os(iOS)
            ForEach(WealthHistoryStyle.allCases) { choice in
                Button { withAnimation(Motion.animation(.easeInOut(duration: 0.25))) { style = choice } } label: {
                    Image(systemName: choice.systemImage).mobileTouchTarget()
                        .background(style == choice ? Theme.accent.opacity(0.16) : Color.clear, in: RoundedRectangle(cornerRadius: 8))
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text(choice.title))
                .accessibilityAddTraits(style == choice ? .isSelected : [])
            }
            #else
            Picker("Darstellung", selection: $style.animation(Motion.animation(.easeInOut(duration: 0.25)))) {
                ForEach(WealthHistoryStyle.allCases) { Image(systemName: $0.systemImage).accessibilityLabel(Text($0.title)).help($0.title).tag($0) }
            }
            .pickerStyle(.segmented).labelsHidden().controlSize(.small).fixedSize()
            .help("Darstellung")
            #endif
            Spacer(minLength: 0)
        }
        .appFont(.caption)
        .foregroundStyle(BandText.secondary)
    }
}

/// The accounts and items behind the Gesamtverlauf, chosen like the existing history cards.
struct WealthHistoryIds: Equatable {
    var cash: [Int64] = []
    var depots: [Int64] = []
    var items: [Int64] = []
    var liabilities: [Int64] = []
    var isEmpty: Bool { cash.isEmpty && depots.isEmpty && items.isEmpty && liabilities.isEmpty }

    /// `accounts`: the live and archived accounts of the selected owner. `depots`: the live depots of
    /// the owner plus the archived ones that count (#2781). `items`: the Sachwerte items of the
    /// counted Sachwerte accounts without `hiddenItems` (direct property while it is hidden); sold
    /// ones stay, their past value belongs to the history.
    /// `anyCurrency`: every currency, every counted depot (`wealthHistoryOtherCurrencies`); `depots` is unused then.
    static func make(accounts: [Account], depots: [Account], tangibleIds: Set<Int64>,
                     items: (Int64) -> [AssetItem], hiddenItems: Set<Int64>, anyCurrency: Bool = false) -> Self {
        let counted = { (bucket: WealthBucket) in
            WealthSummary.historyAccounts(in: accounts, bucket: bucket, tangibleIds: tangibleIds, anyCurrency: anyCurrency)
        }
        return Self(cash: counted(.cash).map(\.id),
                    depots: (anyCurrency ? counted(.securities) : depots + counted(.securities).filter(\.isArchived)).map(\.id),
                    items: counted(.tangibles).flatMap { items($0.id) }.map(\.id).filter { !hiddenItems.contains($0) },
                    liabilities: counted(.liabilities).map(\.id))
    }
}

/// Pure choices of the Gesamtverlauf, tested without a view (`WealthHistoryChartTests`).
enum WealthHistoryChoice {
    /// The series the chart draws, bottom to top: none for "Nur Summe" (only the line). A selection
    /// shows only that series. Without "Verbindlichkeiten abziehen" the debts are not drawn. The card
    /// credit only where there is one.
    static func series(style: WealthHistoryStyle = .split, selected: String, includeLiabilities: Bool,
                       in points: [WealthHistoryPoint]) -> [WealthHistorySeries] {
        guard style == .split else { return [] }
        return WealthHistorySeries.allCases.filter { series in
            if selected != "all" { return series.rawValue == selected }
            switch series {
            case .liabilities: return includeLiabilities
            case .credit: return points.contains { $0.cardCreditCents != 0 }
            default: return true
            }
        }
    }

    /// Clicking the shown series again lifts the selection.
    static func toggled(_ id: String, current: String) -> String { id == current ? "all" : id }

    /// The selection after a switch: "Nur Summe" has no series to pick, and without the debts
    /// their series is gone. Other selections (donut slices) stay.
    static func kept(_ id: String, style: WealthHistoryStyle, includeLiabilities: Bool) -> String {
        if style == .total && WealthHistorySeries(rawValue: id) != nil { return "all" }
        return !includeLiabilities && id == WealthHistorySeries.liabilities.rawValue ? "all" : id
    }

    /// The line: net worth, or the gross assets without the debts (label "Vermögenswerte", VER-3).
    static func lineCents(_ point: WealthHistoryPoint, includeLiabilities: Bool) -> Int64 {
        includeLiabilities ? point.netCents : point.grossCents
    }

    /// "1.200,00 $ · 300,00 CHF": per currency its value on `day` (the last point up to it; nil: the
    /// last day), net or gross like the line. A currency without a value on that day or at 0 is left out.
    static func otherCurrencies(_ histories: [CurrencyWealthHistory], on day: String?, includeLiabilities: Bool) -> [CurrencyAmount] {
        histories.compactMap { history in
            guard let cents = shownPoint(history, on: day).map({ lineCents($0, includeLiabilities: includeLiabilities) }), cents != 0 else { return nil }
            return CurrencyAmount(currency: history.currency, cents: cents)
        }
    }

    /// The point of a currency on `day` (the last one up to it; nil: the last day).
    private static func shownPoint(_ history: CurrencyWealthHistory, on day: String?) -> WealthHistoryPoint? {
        day.map { d in history.points.last { $0.date <= d } } ?? history.points.last
    }

    static func otherCurrencyText(_ amounts: [CurrencyAmount]) -> String? {
        amounts.isEmpty ? nil : amounts.map { Money.format($0.cents, currency: $0.currency) }.joined(separator: " · ")
    }

    /// The line names every foreign-currency account of the summary: each one was passed, its
    /// currency has a value on `day` and every depot of that currency has one there. Otherwise the
    /// note "… Konten in Fremdwährung …" stays (#569): a cash amount does not stand for a depot without values.
    static func covers(_ foreign: [Account], ids: WealthHistoryIds, histories: [CurrencyWealthHistory],
                       on day: String?, includeLiabilities: Bool) -> Bool {
        let passed = Set(ids.cash + ids.depots + ids.liabilities)
        return foreign.allSatisfy { account in
            guard passed.contains(account.id), let history = histories.first(where: { $0.currency == account.currency }),
                  let point = shownPoint(history, on: day) else { return false }
            return lineCents(point, includeLiabilities: includeLiabilities) != 0 && point.coveredDepots >= point.totalDepots
        }
    }

    /// The depot coverage as the depot history knows it, for its notes (`DepotValueHistory.coverageNote`).
    static func coveragePoints(_ points: [WealthHistoryPoint]) -> [DepotValuePoint] {
        points.map { DepotValuePoint(date: $0.date, valueCents: $0.securitiesCents,
                                     coveredDepots: $0.coveredDepots, totalDepots: $0.totalDepots) }
    }

    /// At most about `maxPoints` points for drawing: every n-th one, the last one and every day on
    /// which the depot coverage changes. Only drops points, never changes a value.
    static func thinned(_ points: [WealthHistoryPoint], maxPoints: Int = 400) -> [WealthHistoryPoint] {
        guard points.count > maxPoints, maxPoints > 2 else { return points }
        let step = Int((Double(points.count) / Double(maxPoints)).rounded(.up))
        return points.enumerated().filter { $0.offset % step == 0 || $0.offset == points.count - 1 || $0.element.coverageChanged }.map(\.element)
    }
}

/// Stacked areas of cash, securities and Sachwerte, the debts as an area below the zero line and the
/// net worth (or the gross assets) as a line above them (`docs/DEPOT_UND_VERMOEGEN_UI.md`, "Gesamtverlauf").
/// The amounts come from the core (`Vault.wealthHistory`). A click on a day opens the Stichtag, the
/// pointer names the day in the legend, Esc lifts the selection.
struct WealthHistoryChart: View {
    let points: [WealthHistoryPoint]
    let series: [WealthHistorySeries]
    /// The label of the line (`WealthScope.totalLabel`: net worth, or assets without the debts).
    let lineTitle: LocalizedStringKey
    let includeLiabilities: Bool
    /// Id of the selected series ("all": none); a click on a legend entry reports its id (nil: not selectable).
    var selected = "all"
    var onSelectSeries: ((String) -> Void)?
    var selectedDate: String?
    var onSelectDay: ((Date) -> Void)?
    var onEscape: (() -> Void)?
    @State private var hoveredDay: String?
    @Environment(\.textScale) private var textScale
    @Environment(\.chartAreaHeight) private var chartAreaHeight
    /// The drawn points with their day parsed once per body (not once per mark).
    private var shown: [(day: Date, point: WealthHistoryPoint)] {
        WealthHistoryChoice.thinned(points).map { (DateText.parseISODay($0.date) ?? Date(), $0) }
    }
    /// The point whose values the legend names: the hovered day, else the Stichtag, else the last day.
    private var current: WealthHistoryPoint? {
        (hoveredDay ?? selectedDate).flatMap { day in points.last { $0.date <= day } } ?? points.last
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            legend
            // the plotted values are amounts too (as in the depot chart)
            chart.frame(maxWidth: .infinity).frame(height: chartAreaHeight).sensitive(.amounts)
        }
        .accessibilityElement(children: .contain)
    }

    private func euros(_ cents: Int64) -> Double { Double(cents) / 100 }
    private func line(_ point: WealthHistoryPoint) -> Double { euros(WealthHistoryChoice.lineCents(point, includeLiabilities: includeLiabilities)) }

    private func legendEntry(_ mark: some View, _ title: Text, _ cents: Int64) -> some View {
        HStack(spacing: 6) {
            mark
            title.appFont(.caption).lineLimit(1)
            Text(Money.format(cents)).appFont(.caption, weight: .semibold, monospacedDigit: true).sensitive(.amounts)
        }
    }

    private var legend: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let current {
                Text(DateText.medium(current.date)).appFont(.caption2).foregroundStyle(Theme.secondary)
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 230 * textScale), alignment: .leading)], alignment: .leading, spacing: 6) {
                    ForEach(series) { item in
                        let entry = legendEntry(Circle().fill(item.color).frame(width: 8 * textScale, height: 8 * textScale),
                                                Text(item.title), item.cents(current))
                        if let onSelectSeries {
                            Button { onSelectSeries(item.rawValue) } label: { entry }
                                .buttonStyle(.plain)
                                .accessibilityAddTraits(selected == item.rawValue ? .isSelected : [])
                                .accessibilityHint("Zeigt nur diese Reihe und filtert die Liste")
                        } else {
                            entry
                        }
                    }
                    if selected == "all" {
                        legendEntry(Rectangle().fill(Color.primary).frame(width: 12 * textScale, height: 2), Text(lineTitle),
                                    WealthHistoryChoice.lineCents(current, includeLiabilities: includeLiabilities))
                    }
                }
            }
        }
    }

    private var chart: some View {
        let shown = shown
        let sum = String(localized: "Summe")
        return Chart {
            ForEach(series) { item in
                ForEach(shown, id: \.point.date) { day, point in
                    if item == .liabilities {
                        AreaMark(x: .value("Datum", day), yStart: .value("Null", 0), yEnd: .value(item.title, euros(item.cents(point))),
                                 series: .value("Reihe", item.title))
                            .foregroundStyle(item.color.opacity(0.55))
                    } else {
                        AreaMark(x: .value("Datum", day), y: .value(item.title, euros(item.cents(point))),
                                 series: .value("Reihe", item.title), stacking: .standard)
                            .foregroundStyle(item.color.opacity(0.7))
                    }
                }
            }
            if selected == "all" {
                ForEach(shown, id: \.point.date) { day, point in
                    // "Nur Summe": a soft area under the line, as in the cash history
                    if series.isEmpty {
                        AreaMark(x: .value("Datum", day), yStart: .value("Null", 0), yEnd: .value(sum, line(point)), series: .value("Fläche", sum))
                            .foregroundStyle(Theme.chartAreaFill)
                    }
                    LineMark(x: .value("Datum", day), y: .value(sum, line(point)), series: .value("Reihe", sum))
                        .foregroundStyle(Color.primary)
                        .lineStyle(StrokeStyle(lineWidth: 1.75, lineJoin: .round))
                }
            }
            if series.contains(.liabilities) {
                RuleMark(y: .value("Null", 0)).foregroundStyle(Theme.secondary).lineStyle(StrokeStyle(lineWidth: 0.75))
            }
            // another depot joins here: the step is its value, not growth (as in the depot chart)
            ForEach(shown.filter { $0.point.coverageChanged && $0.point.totalDepots > 1 }, id: \.point.date) { day, point in
                RuleMark(x: .value("Datum", day))
                    .foregroundStyle(Theme.secondary).lineStyle(StrokeStyle(lineWidth: 1, dash: [2, 3]))
                    .annotation(position: .top, alignment: .leading, spacing: 0,
                                overflowResolution: .init(x: .fit(to: .chart), y: .fit(to: .plot))) {
                        Text("ab hier \(Int(point.coveredDepots)) von \(Int(point.totalDepots))")
                            .appFont(.caption2).foregroundStyle(Theme.secondary).fixedSize().padding(.leading, 4)
                    }
            }
            if let selectedDate, let picked = DateText.parseISODay(selectedDate) {
                RuleMark(x: .value("Stichtag", picked)).foregroundStyle(Theme.accent).lineStyle(StrokeStyle(lineWidth: 1.5))
            }
            if let hoveredDay, let hovered = DateText.parseISODay(hoveredDay) {
                RuleMark(x: .value("Datum", hovered)).foregroundStyle(Theme.secondary).lineStyle(StrokeStyle(lineWidth: 1))
            }
        }
        .chartLegend(.hidden)
        .chartYAxis {
            AxisMarks(position: .trailing) { value in
                AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5))
                AxisValueLabel {
                    if let y = value.as(Double.self) {
                        Text(DepotValueChart.wholeAmount(y, currency: "EUR")).appFont(.caption2, monospacedDigit: true).fixedSize()
                            .sensitive(.amounts)
                    }
                }
            }
        }
        .chartXAxis {
            AxisMarks(values: .automatic(desiredCount: 4)) { value in
                AxisValueLabel {
                    if let date = value.as(Date.self) { Text(date, format: dateFormat).appFont(.caption2).fixedSize() }
                }
            }
        }
        .chartOverlay { proxy in
            GeometryReader { geo in
                Color.clear.contentShape(Rectangle())
                    #if os(macOS)
                    .onContinuousHover { phase in
                        switch phase {
                        case .active(let location): hoveredDay = dayText(at: location, proxy: proxy, geo: geo)
                        case .ended: hoveredDay = nil
                        }
                    }
                    .onTapGesture { location in pick(at: location, proxy: proxy, geo: geo) }
                    #else
                    .gesture(DragGesture(minimumDistance: 0)
                        .onChanged { hoveredDay = dayText(at: $0.location, proxy: proxy, geo: geo) }
                        .onEnded { value in
                            if hypot(value.translation.width, value.translation.height) < 8 { pick(at: value.location, proxy: proxy, geo: geo) }
                            hoveredDay = nil
                        })
                    #endif
            }
        }
        .focusable(interactions: .edit)
        #if os(macOS)
        // as in `BalanceChart`: the arrows walk the days, Return opens the Stichtag
        .onKeyPress(.leftArrow) { step(-1) }
        .onKeyPress(.rightArrow) { step(1) }
        .onKeyPress(.return) {
            guard let onSelectDay, let day = hoveredDay ?? selectedDate, let date = DateText.parseISODay(day) else { return .ignored }
            onSelectDay(date)
            return .handled
        }
        #endif
        .onKeyPress(.escape) {
            guard let onEscape else { return .ignored }
            onEscape()
            return .handled
        }
        .accessibilityLabel("Gesamtverlauf")
    }

    /// As in the depot chart: the day for short periods, the month for longer ones, the year past about a year.
    private var dateFormat: Date.FormatStyle {
        guard let first = points.first.flatMap({ DateText.parseISODay($0.date) }),
              let last = points.last.flatMap({ DateText.parseISODay($0.date) }) else { return .dateTime.day().month(.abbreviated) }
        let days = last.timeIntervalSince(first) / 86_400
        if days > 400 { return .dateTime.month(.abbreviated).year(.twoDigits) }
        if days > 100 { return .dateTime.month(.abbreviated) }
        return .dateTime.day().month(.abbreviated)
    }

    private func dayText(at location: CGPoint, proxy: ChartProxy, geo: GeometryProxy) -> String? {
        guard let plot = proxy.plotFrame, let date: Date = proxy.value(atX: location.x - geo[plot].origin.x) else { return nil }
        let iso = DateText.iso(date)
        guard let first = points.first?.date, let last = points.last?.date, iso >= first else { return nil }
        return min(iso, last)
    }

    /// The next or previous day from the marked one (else the Stichtag, else the last day).
    private func step(_ offset: Int) -> KeyPress.Result {
        guard !points.isEmpty else { return .ignored }
        let from = (hoveredDay ?? selectedDate).flatMap { day in points.lastIndex { $0.date <= day } }
        let index = from.map { $0 + offset } ?? points.count - 1
        hoveredDay = points[min(max(index, 0), points.count - 1)].date
        return .handled
    }

    private func pick(at location: CGPoint, proxy: ChartProxy, geo: GeometryProxy) {
        guard let onSelectDay, let iso = dayText(at: location, proxy: proxy, geo: geo), let date = DateText.parseISODay(iso) else { return }
        onSelectDay(date)
    }
}
