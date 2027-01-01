import Charts
import SwiftUI
import GiroCrabCore

/// The charts of the distributions page (`DistributionsView`, design: `docs/AUSSCHUETTUNGEN_UI.md`). They draw what
/// `DistributionMetrics.swift` computed, in the page's one currency, and report what was picked.
enum DistributionChart {
    /// "1.234 €": whole units above the bars.
    static func whole(_ cents: Int64, _ currency: String) -> String {
        (Double(cents) / 100).formatted(.currency(code: currency).precision(.fractionLength(0)))
            .replacingOccurrences(of: "-", with: "−")
    }

    /// How much room the texts of a chart need: the app's text size on the Mac, the largest system sizes on iPhone and iPad.
    static func scale(_ textScale: CGFloat, _ typeSize: DynamicTypeSize) -> CGFloat {
        typeSize.isAccessibilitySize ? textScale * 2 : textScale
    }

    /// Room the scale on the right takes from the bars.
    static func plotWidth(_ width: CGFloat, textScale: CGFloat) -> CGFloat { max(0, width - 50 * textScale) }

    /// Scale on the right with dashed guide lines. `textScale`: the Mac's text size; Charts does not know it when it measures
    /// the room for the amounts.
    @AxisContentBuilder
    static func axis(_ currency: String, values: [Double]? = nil, textScale: CGFloat? = nil) -> some AxisContent {
        if let values {
            AxisMarks(position: .trailing, values: values) { axisMark($0, currency, textScale) }
        } else {
            AxisMarks(position: .trailing, values: .automatic(desiredCount: 4)) { axisMark($0, currency, textScale) }
        }
    }

    @AxisMarkBuilder
    private static func axisMark(_ v: AxisValue, _ currency: String, _ textScale: CGFloat?) -> some AxisMark {
        AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5, dash: [2, 3])).foregroundStyle(Theme.tertiary.opacity(0.45))
        AxisValueLabel {
            if let d = v.as(Double.self) {
                Text(d, format: .currency(code: currency).precision(.fractionLength(0)))
                    .sensitive(.amounts).appFont(.caption2, monospacedDigit: true).foregroundStyle(Theme.tertiary).fixedSize()
                    .transformEnvironment(\.textScale) { $0 = textScale ?? $0 }
            }
        }
    }

    /// January to December as categories, whatever year they are drawn for.
    static let months = (1...12).map { DistributionData.monthKey(2000, $0) }

    /// The month whose payments are listed stands out at the axis. `sparse`: only every third month has room.
    @ViewBuilder
    static func monthLabel(_ id: String, picked: Bool, sparse: Bool) -> some View {
        if !sparse || (Int(id.suffix(2)) ?? 1) % 3 == 1 {
            Text(DateText.monthName(id))
                .appFont(.caption2, weight: picked ? .bold : .regular)
                .foregroundStyle(picked ? Theme.text : Theme.tertiary).fixedSize()
        }
    }

    /// A month of the page's day that has not begun.
    static func isOpen(_ month: String, today: Date) -> Bool { month > DateText.iso(today).prefix(7) }
}

/// What the pointer shows over a bar, a table cell or a line of a month card; where nothing hovers (iPhone,
/// iPad) the charts show the same lines below for the picked month.
struct DistributionHint: Equatable {
    struct Line: Equatable {
        var label: String
        var value = ""
        var color: Color?
        var strong = false
        /// What the label is, for reports and privacy mode; the value always is an amount.
        var kind: ReportRedaction = []
    }
    var title: String
    var titleKind: ReportRedaction = []
    var lines: [Line]
}

struct DistributionHintLines: View {
    let hint: DistributionHint
    /// In the card at the pointer the labels keep their full width; the grid alone measures their column too narrow.
    /// A long name wraps, so that the amount beside it stays on an iPhone's screen.
    var card = false
    @Environment(\.textScale) private var textScale
    private static let longestLabel: CGFloat = 180

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(hint.title).sensitive(hint.titleKind).appFont(.caption, weight: .semibold)
            Grid(alignment: .leading, horizontalSpacing: 10, verticalSpacing: 2) {
                ForEach(Array(hint.lines.enumerated()), id: \.offset) { _, line in
                    GridRow {
                        HStack(spacing: 5) {
                            if let color = line.color { Circle().fill(color).frame(width: 7, height: 7) }
                            if card {
                                WidthLimit(width: Self.longestLabel * textScale) { Text(line.label).lineLimit(3) }.sensitive(line.kind)
                            } else {
                                Text(line.label).sensitive(line.kind).lineLimit(1)
                            }
                        }
                        Text(line.value).sensitive(.amounts).monospacedDigit().fixedSize().gridColumnAlignment(.trailing)
                    }
                    .appFont(.caption, weight: line.strong ? .semibold : .regular)
                }
            }
        }
        .foregroundStyle(Theme.text)
    }
}

/// The hint as a card at the pointer, in the look of the pies' card.
struct DistributionHintCard: View {
    let hint: DistributionHint

    var body: some View {
        DistributionHintLines(hint: hint, card: true)
            // larger text would not fit on the screen
            .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
            .hoverCard()
    }
}

/// Where the pointer is. A class, so that moving it redraws only the card, not the chart or the tiles below it.
@Observable @MainActor
final class DistributionPointer {
    var spot: HoverCardSpot?
}

private struct DistributionHintHost: ViewModifier {
    let pointer: DistributionPointer
    let hint: (String) -> DistributionHint?

    func body(content: Content) -> some View {
        content.hoverCardHost(pointer.spot) { id in
            if let hint = hint(id) { DistributionHintCard(hint: hint) }
        }
    }
}

extension View {
    /// Shows the hint of what lies under the pointer, over this view and those after it.
    func distributionHints(_ pointer: DistributionPointer, _ hint: @escaping (String) -> DistributionHint?) -> some View {
        modifier(DistributionHintHost(pointer: pointer, hint: hint))
    }

    /// Reports the category under the pointer to `pointer`, and a click or tap with its place within the category's
    /// bars (0…1, to tell bars side by side apart). Inside `distributionHints`.
    func distributionPointer(_ pointer: DistributionPointer, tap: @escaping (String, CGFloat) -> Void) -> some View {
        chartOverlay { proxy in
            GeometryReader { geo in
                let hit: (CGPoint) -> (id: String, place: CGFloat)? = { location in
                    guard let plot = proxy.plotFrame.map({ geo[$0] }) else { return nil }
                    let x = location.x - plot.minX
                    guard x >= 0, x <= plot.width, let id: String = proxy.value(atX: x) else { return nil }
                    guard let bars = proxy.positionRange(forX: id), bars.upperBound > bars.lowerBound else { return (id, 0.5) }
                    return (id, min(max((x - bars.lowerBound) / (bars.upperBound - bars.lowerBound), 0), 0.999))
                }
                Color.clear.contentShape(Rectangle())
                    .onContinuousHover(coordinateSpace: .named(HoverCardSpace.name)) { phase in
                        switch phase {
                        case .active(let point):
                            let origin = geo.frame(in: .named(HoverCardSpace.name)).origin
                            pointer.spot = hit(CGPoint(x: point.x - origin.x, y: point.y - origin.y))
                                .map { HoverCardSpot(id: $0.id, point: point) }
                        case .ended:
                            if pointer.spot != nil { pointer.spot = nil }
                        }
                    }
                    .onTapGesture { point in
                        if let found = hit(point) { tap(found.id, found.place) }
                    }
            }
        }
    }
}

// MARK: every year

/// One bar per year, all in one colour: here only the height counts, who paid stands in the table by security.
struct DistributionYearsChart: View {
    @Environment(\.textScale) private var textScale
    @Environment(\.dynamicTypeSize) private var typeSize
    private var scale: CGFloat { DistributionChart.scale(textScale, typeSize) }
    let data: DistributionData
    let today: Date
    /// "bis heute", at a Stichtag "bis Stichtag".
    let toDate: LocalizedStringKey
    /// The change against the year before under each year.
    let compares: Bool
    let wide: Bool
    let pick: (Int) -> Void
    @State private var width: CGFloat = 0
    @State private var pointer = DistributionPointer()

    private var currentYear: Int { DistributionData.year(of: today) }

    var body: some View {
        let bars = DistributionYearBar.make(data, today: today)
        let plot = DistributionChart.plotWidth(width, textScale: scale)
        // with percentages below, a year needs room for them; then many years scroll, starting at the newest
        let least = (compares ? 46 : 18) * scale
        let fitting = max(1, Int(plot / least))
        let group = max(least, plot / CGFloat(max(bars.count, 1)))
        let chart = chart(bars, group: group)
        Group {
            if width > 0, bars.count > fitting {
                chart.chartScrollableAxes(.horizontal)
                    .chartXVisibleDomain(length: fitting)
                    .chartScrollPosition(initialX: bars[bars.count - fitting].id)
            } else {
                chart
            }
        }
        .frame(height: ((wide ? 150 : 140) + (compares ? 14 : 0)) * scale)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .accessibilityLabel("Ausschüttungen je Jahr")
        // bar heights are amounts too
        .sensitive(.amounts)
        .distributionHints(pointer) { id in bars.first { $0.id == id }.map(hint) }
    }

    private func chart(_ bars: [DistributionYearBar], group: CGFloat) -> some View {
        Chart(bars) { bar in
            BarMark(x: .value("Jahr", bar.id), y: .value("Netto", Double(bar.cents) / 100), width: .ratio(0.66))
                .foregroundStyle(WealthPalette.color(0))
                .annotation(position: .top, spacing: 3) {
                    if bar.cents != 0, group >= 42 * scale {
                        Text(DistributionChart.whole(bar.cents, data.currency)).sensitive(.amounts)
                            .appFont(.caption, weight: .semibold, monospacedDigit: true).foregroundStyle(Theme.text).fixedSize()
                    }
                }
        }
        .chartXScale(domain: bars.map(\.id))
        .chartYAxis { DistributionChart.axis(data.currency) }
        .chartYScale(range: .plotDimension(endPadding: 18 * scale))
        .chartXAxis {
            AxisMarks(values: bars.map(\.id)) { v in
                AxisValueLabel {
                    if let bar = bars.first(where: { $0.id == v.as(String.self) }) { label(bar, group: group) }
                }
            }
        }
        .distributionPointer(pointer) { id, _ in
            if let y = Int(id), data.years.contains(y) { pick(y) }
        }
    }

    /// The year, short and only every other one where it is tight; below it the change, and for the running year "bis heute".
    private func label(_ bar: DistributionYearBar, group: CGFloat) -> some View {
        let tight = group < 30 * scale
        return VStack(spacing: 1) {
            if !tight {
                Text(verbatim: bar.id).appFont(.caption).foregroundStyle(Theme.secondary)
            } else if (currentYear - bar.year).isMultiple(of: 2) {
                Text(verbatim: "’" + bar.id.suffix(2)).appFont(.caption2).foregroundStyle(Theme.secondary)
            }
            if compares {
                Text(bar.change.map(Self.short) ?? "–").sensitive(.amounts)
                    .appFont(.caption2, weight: .semibold, monospacedDigit: true)
                    .foregroundStyle(bar.change.map { $0 >= 0 ? Theme.inflow : Theme.charge } ?? Theme.tertiary)
            }
            if bar.year == currentYear, group >= 44 * scale {
                Text(toDate).appFont(.caption2).foregroundStyle(Theme.tertiary)
            }
        }
        .fixedSize()
    }

    /// "+12,3 %", from a hundred percent on without decimals.
    static func short(_ percent: Double) -> String {
        guard abs(percent) >= 100 else { return DistributionsView.signedPercent(percent) }
        return (percent / 100).formatted(.percent.precision(.fractionLength(0)).sign(strategy: .always(includingZero: false)))
            .replacingOccurrences(of: "-", with: "−")
    }

    private func hint(_ bar: DistributionYearBar) -> DistributionHint {
        var lines = [DistributionHint.Line(label: String(localized: "Netto"), value: Money.format(bar.cents, currency: data.currency), strong: true)]
        if let before = bar.before, let change = bar.change {
            let spans = DistributionGrowth.spans(year: bar.year, today: today)
            lines.append(.init(label: spans.toDate ? String(localized: "Vorjahr bis \(DateText.medium(spans.before.to))") : String(bar.year - 1),
                               value: Money.format(before, currency: data.currency)))
            lines.append(.init(label: String(localized: "Veränderung"), value: DistributionsView.signedPercent(change)))
        }
        return DistributionHint(title: bar.id, lines: lines)
    }
}

// MARK: months of several years

/// Twelve groups with one bar per year. Which years stand there is chosen above the chart and changes nothing else.
struct DistributionMonthsComparison: View {
    @Environment(\.textScale) private var textScale
    @Environment(\.dynamicTypeSize) private var typeSize
    private var scale: CGFloat { DistributionChart.scale(textScale, typeSize) }
    let data: DistributionData
    let today: Date
    let toDate: LocalizedStringKey
    let wide: Bool
    /// The years by colour; nil: the newest three.
    @Binding var slots: [Int?]?
    let picked: String?
    let pick: (String) -> Void
    @State private var pointer = DistributionPointer()

    var body: some View {
        let slots = DistributionYears.slots(self.slots, years: data.years)
        let years = slots.compactMap { $0 }.sorted()
        VStack(alignment: .leading, spacing: 10) {
            legend(slots)
            chart(years, slots: slots)
                .frame(height: (wide ? 200 : 170) * scale)
                .accessibilityLabel("Ausschüttungen je Monat, ein Balken je Jahr")
                .sensitive(.amounts)
                .distributionHints(pointer) { hint($0, years: years, slots: slots) }
            #if os(iOS)
            if let picked { DistributionHintLines(hint: hint(picked, years: years, slots: slots)) }
            #endif
        }
    }

    private func color(_ year: Int, _ slots: [Int?]) -> Color {
        DistributionYears.color(slot: slots.firstIndex(of: year) ?? 0)
    }

    private func chart(_ years: [Int], slots: [Int?]) -> some View {
        let pickedMonth = picked.map { DistributionChart.months[(Int($0.suffix(2)) ?? 1) - 1] }
        return Chart(DistributionMonthBar.make(data, years: years)) { bar in
            let id = DistributionData.monthKey(2000, bar.month)
            BarMark(x: .value("Monat", id), y: .value("Netto", Double(bar.cents) / 100))
                .foregroundStyle(by: .value("Jahr", String(bar.year)))
                .position(by: .value("Jahr", String(bar.year)), span: .ratio(0.8))
                .opacity(pickedMonth == nil || pickedMonth == id ? 1 : 0.4)
        }
        .chartForegroundStyleScale(domain: years.map(String.init), range: years.map { color($0, slots) })
        .chartXScale(domain: DistributionChart.months)
        .chartLegend(.hidden)
        .chartYAxis { DistributionChart.axis(data.currency) }
        .chartXAxis {
            AxisMarks(values: DistributionChart.months) { v in
                AxisValueLabel { let id = v.as(String.self) ?? ""; DistributionChart.monthLabel(id, picked: id == pickedMonth, sparse: !wide && typeSize.isAccessibilitySize) }
            }
        }
        .distributionPointer(pointer) { id, place in
            // a bar is wide enough for the pointer, not for a finger: there the newest year that paid
            let year = wide ? years[min(Int(place * CGFloat(years.count)), years.count - 1)] : nil
            if let month = DistributionMonthBar.payingMonth(Int(id.suffix(2)) ?? 0, years: years, preferred: year, in: data) { pick(month) }
        }
    }

    private func hint(_ month: String, years: [Int], slots: [Int?]) -> DistributionHint {
        let m = Int(month.suffix(2)) ?? 1, net = data.netByMonth
        return DistributionHint(title: DistributionsView.monthSymbols[m - 1], lines: years.map { y in
            let key = DistributionData.monthKey(y, m)
            return .init(label: String(y), value: DistributionChart.isOpen(key, today: today) ? String(localized: "noch offen")
                : Money.format(net[key] ?? 0, currency: data.currency), color: color(y, slots))
        })
    }

    // MARK: years

    /// The newest years with their sum, each a switch for its bars; older ones wait in a menu.
    private func legend(_ slots: [Int?]) -> some View {
        let (near, more) = DistributionYears.offered(data.years, slots: slots)
        let full = !slots.contains(nil)
        return VStack(alignment: .leading, spacing: 6) {
            TagFlow(spacing: 6) {
                if !more.isEmpty {
                    Menu("Weitere Jahre") {
                        ForEach(more, id: \.self) { y in Button(String(y)) { toggle(y) } }
                    }
                    .fixedSize()
                    .disabled(full)
                }
                ForEach(near, id: \.self) { y in
                    let on = slots.contains(y)
                    Button { toggle(y) } label: { chip(y, color: on ? color(y, slots) : nil) }
                        .buttonStyle(.plain)
                        .disabled(!on && full)
                        .accessibilityAddTraits(on ? .isSelected : [])
                        .help(on ? "Jahr im Diagramm ausblenden" : "Jahr im Diagramm einblenden")
                }
            }
            if full, data.years.count > DistributionYears.maxCompared {
                Text("Höchstens vier Jahre gleichzeitig. Erst ein anderes ausschalten.")
                    .appFont(.caption).foregroundStyle(Theme.secondary)
            }
        }
    }

    private func toggle(_ year: Int) {
        let now = DistributionYears.slots(slots, years: data.years)
        withAnimation(Motion.animation(.easeInOut(duration: 0.2))) { slots = DistributionYears.toggling(year, in: now) }
    }

    private func chip(_ year: Int, color: Color?) -> some View {
        let on = color != nil
        return HStack(spacing: 5) {
            Circle().fill(color ?? Theme.tertiary.opacity(0.4)).frame(width: 8, height: 8)
            Text(verbatim: String(year)).appFont(.caption, weight: .medium)
            Text(Money.format(data.net(year: year), currency: data.currency)).sensitive(.amounts).appFont(.caption, monospacedDigit: true)
            if year == DistributionData.year(of: today) { Text(toDate).appFont(.caption2) }
        }
        .foregroundStyle(on ? Theme.text : Theme.tertiary)
        .padding(.horizontal, 9).padding(.vertical, Self.chipPadding)
        .background(Capsule().fill(Theme.rowAlternate).opacity(on ? 1 : 0))
        .overlay(Capsule().strokeBorder(Theme.tertiary.opacity(on ? 0 : 0.5), lineWidth: 1))
        .contentShape(Capsule())
    }

    /// Tall enough for a finger where there is no pointer.
    private static var chipPadding: CGFloat {
        #if os(iOS)
        10
        #else
        4
        #endif
    }
}

// MARK: months of one year

/// The months of the chosen year, one bar each or (`split`) stacked by security, with the average as a line; compared, the year before stands
/// left of each as a pale outlined bar, not stacked: two stacks side by side could not be read.
struct DistributionYearMonthsChart: View {
    @Environment(\.textScale) private var textScale
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.reportRedaction) private var redaction
    private var scale: CGFloat { DistributionChart.scale(textScale, typeSize) }
    let data: DistributionData
    let year: Int
    let today: Date
    let compares: Bool
    let split: Bool
    let wide: Bool
    let picked: String?
    let pick: (String) -> Void
    @State private var width: CGFloat = 0
    @State private var pointer = DistributionPointer()

    var body: some View {
        let stacks = DistributionYearMonth.make(data, year: year, split: split)
        let named = DistributionYearMonth.named(data)
        let begun = DistributionData.monthsCovered(year: year, firstYear: nil, today: today)
        let average = begun > 0 ? data.net(year: year) / Int64(begun) : nil
        VStack(alignment: .leading, spacing: 10) {
            legend(average: average)
            chart(stacks, named: named, average: average, group: DistributionChart.plotWidth(width, textScale: scale) / 12)
                .frame(height: (wide ? 230 : 180) * scale)
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
                .accessibilityLabel("Ausschüttungen je Monat")
                .sensitive(.amounts)
                .distributionHints(pointer) { hint(stacks[(Int($0.suffix(2)) ?? 1) - 1], named: named) }
            // below the bars, so that they stay in place when it comes and goes
            if split { securitiesLegend(stacks, named: named) }
            #if os(iOS)
            if let picked, let month = Int(picked.suffix(2)) { DistributionHintLines(hint: hint(stacks[month - 1], named: named)) }
            #endif
        }
    }

    private static func color(_ key: String, _ named: [String]) -> Color {
        // a month that is not split has the colour of the bars per year
        key == DistributionYearMonth.wholeKey ? WealthPalette.color(0) : named.firstIndex(of: key).map(WealthPalette.color) ?? WealthPalette.rest
    }

    private func name(_ key: String) -> String {
        key == DistributionYearMonth.restKey ? String(localized: "Übrige") : data.name(key)
    }

    private func securitiesLegend(_ stacks: [DistributionYearMonth], named: [String]) -> some View {
        let used = Set(stacks.flatMap(\.parts).map(\.id))
        return TagFlow(spacing: 12) {
            ForEach((named + [DistributionYearMonth.restKey]).filter(used.contains), id: \.self) { key in
                HStack(spacing: 5) {
                    Circle().fill(Self.color(key, named)).frame(width: 8, height: 8)
                    Text(name(key)).sensitive(.securityNames).lineLimit(1)
                }
            }
        }
        .appFont(.caption).foregroundStyle(Theme.secondary)
    }

    private func legend(average: Int64?) -> some View {
        TagFlow(spacing: 12) {
            if compares {
                HStack(spacing: 5) {
                    Circle().strokeBorder(Theme.secondary, lineWidth: 1).frame(width: 8, height: 8)
                    Text("\(String(year - 1)) gesamt")
                }
            }
            if let average {
                HStack(spacing: 5) {
                    Line().stroke(Theme.secondary, style: Self.dash).frame(width: 16, height: 1.5)
                    Text("Ø \(Money.format(average, currency: data.currency)) je Monat").sensitive(.amounts).monospacedDigit()
                }
            }
        }
        .appFont(.caption).foregroundStyle(Theme.secondary)
    }

    private static let dash = StrokeStyle(lineWidth: 1.5, dash: [4, 3])

    private struct Line: Shape {
        func path(in rect: CGRect) -> Path {
            Path { $0.move(to: CGPoint(x: 0, y: rect.midY)); $0.addLine(to: CGPoint(x: rect.maxX, y: rect.midY)) }
        }
    }

    private func chart(_ stacks: [DistributionYearMonth], named: [String], average: Int64?, group: CGFloat) -> some View {
        let pickedMonth = picked.map { DistributionChart.months[(Int($0.suffix(2)) ?? 1) - 1] }
        return Chart {
            // first, so it runs behind the amounts over low bars instead of striking them out
            if let average, average > 0 {
                RuleMark(y: .value("Ø", Double(average) / 100)).lineStyle(Self.dash).foregroundStyle(Theme.secondary)
            }
            ForEach(stacks) { stack in marks(stack, named: named, group: group) }
        }
        .chartBackground { proxy in if compares { outlines(stacks, proxy: proxy, group: group) } }
        .chartXScale(domain: DistributionChart.months)
        .chartLegend(.hidden)
        .chartYAxis { DistributionChart.axis(data.currency) }
        .chartYScale(range: .plotDimension(endPadding: 18 * scale))
        .chartXAxis {
            AxisMarks(values: DistributionChart.months) { v in
                AxisValueLabel { let id = v.as(String.self) ?? ""; DistributionChart.monthLabel(id, picked: id == pickedMonth, sparse: !wide && typeSize.isAccessibilitySize) }
            }
        }
        .distributionPointer(pointer) { id, place in
            // the left half of a compared month is the year before
            let years = compares ? [year - 1, year] : [year]
            let bar = compares && wide && place < 0.5 ? year - 1 : year
            if let month = DistributionMonthBar.payingMonth(Int(id.suffix(2)) ?? 0, years: years, preferred: bar, in: data) { pick(month) }
        }
    }

    /// The year before, pale with an outline: a bar mark has no stroke, and a grey one would read as "Übrige".
    private func outlines(_ stacks: [DistributionYearMonth], proxy: ChartProxy, group: CGFloat) -> some View {
        GeometryReader { geo in
            if let plot = proxy.plotFrame.map({ geo[$0] }), let zero = proxy.position(forY: 0.0) {
                ForEach(stacks.filter { $0.before != 0 }) { stack in
                    if let place = proxy.positionRange(forX: DistributionChart.months[stack.month - 1]),
                       let top = proxy.position(forY: Double(stack.before) / 100) {
                        let width = group * 0.38
                        RoundedRectangle(cornerRadius: 2, style: .continuous)
                            .fill(Theme.secondary.opacity(0.1))
                            .strokeBorder(Theme.secondary.opacity(0.8), lineWidth: 1)
                            .frame(width: width, height: max(abs(zero - top), 1))
                            .position(x: plot.minX + (place.lowerBound + place.upperBound) / 2 - group * 0.21, y: plot.minY + (zero + top) / 2)
                    }
                }
            }
        }
    }

    @ChartContentBuilder
    private func marks(_ stack: DistributionYearMonth, named: [String], group: CGFloat) -> some ChartContent {
        let id = DistributionData.monthKey(2000, stack.month)
        if compares {
            // drawn by `outlines`: the mark only makes room for it on the scale
            PointMark(x: .value("Monat", id), y: .value("Netto", Double(stack.before) / 100)).symbolSize(0)
        }
        ForEach(stack.parts) { (part: DistributionYearMonth.Part) in
            BarMark(x: .value("Monat", id), y: .value("Netto", Double(part.cents) / 100), width: .fixed(group * (compares ? 0.38 : 0.66)))
                .offset(x: compares ? group * 0.21 : 0)
                .foregroundStyle(Self.color(part.id, named))
                .accessibilityLabel(DateText.monthYear(DistributionData.monthKey(year, stack.month))
                    + (split ? ", " + redaction.masking(name(part.id), .securityNames) : ""))
                .accessibilityValue(redaction.masking(Money.format(part.cents, currency: data.currency), .amounts))
                .annotation(position: .top, spacing: 3) {
                    if group >= 44 * scale, part.id == stack.parts.last?.id, stack.cents != 0 {
                        Text(DistributionChart.whole(stack.cents, data.currency)).sensitive(.amounts)
                            .appFont(.caption2, weight: .semibold, monospacedDigit: true).foregroundStyle(Theme.text).fixedSize()
                            .padding(.horizontal, 2).background(Theme.card)
                    }
                }
        }
    }

    func hint(_ stack: DistributionYearMonth, named: [String]) -> DistributionHint {
        let money = { (cents: Int64) in Money.format(cents, currency: data.currency) }
        let open = DistributionChart.isOpen(DistributionData.monthKey(year, stack.month), today: today)
        var lines = [DistributionHint.Line(label: String(year), value: open ? String(localized: "noch offen") : money(stack.cents), strong: true)]
        if split { lines += stack.parts.map { .init(label: name($0.id), value: money($0.cents), color: Self.color($0.id, named), kind: .securityNames) } }
        if compares {
            lines.append(.init(label: String(year - 1), value: money(stack.before)))
            // a month that is not over yet has nothing to be measured against
            if !split, stack.before > 0, DistributionData.monthKey(year, stack.month) < DateText.iso(today).prefix(7) {
                let percent = Double(stack.cents - stack.before) / Double(stack.before) * 100
                lines.append(.init(label: String(localized: "Veränderung"), value: DistributionYearsChart.short(percent)))
            }
        }
        return DistributionHint(title: DistributionsView.monthSymbols[stack.month - 1], lines: lines)
    }
}

// MARK: year × month

/// Every shown year with its twelve months, always open, as a table; the colour of a cell follows its amount.
struct DistributionMonthTable: View {
    @Environment(\.textScale) private var textScale
    @Environment(\.reportRedaction) private var redaction
    let rows: [DistributionMonthRow]
    let currency: String
    /// The other currencies, each a column of its own.
    let others: [String]
    let today: Date
    let picked: String?
    /// The oldest year first; the header of the years turns it round.
    @Binding var ascending: Bool
    let pick: (String) -> Void
    @State private var pointer = DistributionPointer()

    var body: some View {
        ViewThatFits(in: .horizontal) {
            framed(grid(whole: false))
            VStack(alignment: .leading, spacing: 6) {
                framed(grid(whole: true))
                Text("Auf ganze Beträge gerundet.").appFont(.caption).foregroundStyle(Theme.secondary)
            }
            // where the twelve months do not fit, only the table scrolls
            framed(ScrollView(.horizontal) { grid(whole: false) })
        }
        // the cell colours show the amounts too
        .sensitive(.amounts)
        .distributionHints(pointer, hint)
    }

    private func framed(_ table: some View) -> some View {
        let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        return table.clipShape(shape).overlay(shape.strokeBorder(Theme.border, lineWidth: 1))
    }

    private func grid(whole: Bool) -> some View {
        // the months alone set the scale, not the sums
        let most = max(rows.filter { $0.year != nil }.flatMap(\.months).compactMap { $0 }.max() ?? 1, 1)
        return DistributionTableLayout(columns: 15 + others.count) {
            Group {
                yearColumn(SortHeaderButton(title: "Jahr", active: true, ascending: ascending) { ascending.toggle() }.fixedSize()
                    // the whole head can be tapped, not only its text
                    .frame(minHeight: Self.headerHeight * textScale)
                    .contentShape(Rectangle()).onTapGesture { ascending.toggle() },
                           minHeight: Self.headerHeight, ground: Theme.rowAlternate)
                ForEach(DistributionChart.months, id: \.self) { header(Text(DateText.monthName($0))) }
                header(Text("Gesamt")).overlay(alignment: .leading) { line.frame(width: 1) }
                header(Text("Ø Monat"))
                ForEach(others, id: \.self) { header(Text(verbatim: "+ " + $0)) }
            }
            ForEach(rows) { row in
                Group {
                    yearColumn(Group { if let year = row.year { Text(verbatim: String(year)) } else { Text("Alle") } }
                        .appFont(.caption, weight: row.year == nil ? .semibold : .medium, monospacedDigit: true).fixedSize(),
                               minHeight: Self.cellHeight, ground: row.year == nil ? Theme.rowAlternate : nil, topLine: true)
                    ForEach(0..<12, id: \.self) { m in
                        if let year = row.year {
                            month(DistributionData.monthKey(year, m + 1), row.months[m], others: row.monthOthers[m], share: Double(row.months[m] ?? 0) / Double(most), whole: whole)
                        } else {
                            sum(row.months[m], row, strong: true, whole: whole)
                        }
                    }
                    sum(row.cents, row, strong: true, whole: whole).overlay(alignment: .leading) { line.frame(width: 1) }
                    sum(row.average, row, strong: false, whole: whole)
                    ForEach(others, id: \.self) { sum(row.others[$0], row, strong: false, whole: whole) }
                }
            }
        }
    }

    private var line: some View { Rectangle().fill(Theme.border) }

    // MARK: cells

    private func sized(_ content: some View, minWidth: CGFloat = 0, minHeight: CGFloat, alignment: Alignment = .trailing) -> some View {
        content.padding(.horizontal, 5)
            .frame(minWidth: minWidth * textScale, maxWidth: .infinity, minHeight: minHeight * textScale, maxHeight: .infinity, alignment: alignment)
    }

    /// The first column, opaque: it stays in place while the months scroll below it.
    private func yearColumn(_ content: some View, minHeight: CGFloat, ground: SurfaceToken? = nil, topLine: Bool = false) -> some View {
        content.padding(.leading, 9).padding(.trailing, 6)
            .frame(minWidth: 48 * textScale, maxWidth: .infinity, minHeight: minHeight * textScale, maxHeight: .infinity, alignment: .leading)
            .background { if let ground { Rectangle().fill(ground) } }
            .background(Theme.card)
            .overlay(alignment: .top) { if topLine { line.frame(height: 1) } }
            .visualEffect { content, geo in content.offset(x: max(0, -geo.frame(in: .scrollView(axis: .horizontal)).minX)) }
            .zIndex(1)
    }

    private func header(_ title: Text) -> some View {
        sized(title.appFont(.caption2, weight: .medium).foregroundStyle(Theme.secondary).fixedSize(), minHeight: Self.headerHeight)
            .background(Theme.rowAlternate)
            .accessibilityHidden(true)
    }

    /// Without the symbol: the caption and the column names say the currency.
    private func amount(_ cents: Int64?, strong: Bool, whole: Bool, none: String = "–") -> some View {
        Text(verbatim: cents.map { whole ? Self.whole($0) : Money.plain($0) } ?? none).sensitive(.amounts)
            .appFont(.caption2, weight: strong ? .semibold : .regular, monospacedDigit: true).lineLimit(1).fixedSize()
    }

    private func sum(_ cents: Int64?, _ row: DistributionMonthRow, strong: Bool, whole: Bool) -> some View {
        sized(amount(cents, strong: strong, whole: whole).foregroundStyle(cents == nil ? Theme.tertiary : strong ? Theme.text : Theme.secondary),
              minHeight: Self.cellHeight)
            .background { if row.year == nil { Rectangle().fill(Theme.rowAlternate) } }
            .overlay(alignment: .top) { line.frame(height: 1) }
    }

    /// Without an amount in the currency of the table „–“, or „+“ where another currency was paid, like its column.
    private func month(_ month: String, _ cents: Int64?, others: [String: Int64], share: Double, whole: Bool) -> some View {
        let paid = cents != nil || !others.isEmpty
        let open = !paid && DistributionChart.isOpen(month, today: today)
        return Button { pick(month) } label: {
            sized(amount(cents, strong: month == picked, whole: whole, none: paid ? "+" : "–")
                .foregroundStyle(paid ? Theme.text : Theme.tertiary).opacity(open ? 0 : 1),
                  minWidth: Self.monthWidth, minHeight: Self.cellHeight)
                .background(cents == nil ? .clear : Theme.inflow.opacity(0.08 + 0.42 * max(0, share)))
                .overlay { if month == picked { Rectangle().strokeBorder(Theme.accent, lineWidth: 2) } }
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!paid)
        // outside of the button: a disabled one would draw it paler
        .background(alignment: .top) { line.frame(height: 1) }
        .onContinuousHover(coordinateSpace: .named(HoverCardSpace.name)) { phase in
            switch phase {
            case .active(let point): pointer.spot = !paid ? nil : HoverCardSpot(id: month, point: point)
            case .ended: if pointer.spot?.id == month { pointer.spot = nil }
            }
        }
        .accessibilityLabel(Text(DateText.monthYear(month)))
        .accessibilityValue(redaction.masking(Self.spoken(cents, others: others, currency: currency), .amounts))
        .accessibilityAddTraits(month == picked ? .isSelected : [])
    }

    /// „99,15 €, + 2,98 $“: every currency of a month, never added up.
    static func spoken(_ cents: Int64?, others: [String: Int64], currency: String) -> String {
        ((cents.map { [Money.format($0, currency: currency)] } ?? [])
            + others.sorted { $0.key < $1.key }.map { "+ " + Money.format($0.value, currency: $0.key) }).joined(separator: ", ")
    }

    /// The exact amount and that of other currencies, and that of the year before where it is in the table.
    func hint(_ month: String) -> DistributionHint? {
        let parts = month.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 2, let row = rows.first(where: { $0.year == parts[0] }) else { return nil }
        let cents = row.months[parts[1] - 1], others = row.monthOthers[parts[1] - 1]
        guard cents != nil || !others.isEmpty else { return nil }
        var lines = [DistributionHint.Line(label: String(parts[0]), value: Self.spoken(cents, others: others, currency: currency), strong: true)]
        if let before = rows.first(where: { $0.year == parts[0] - 1 })?.months[parts[1] - 1] {
            lines.append(.init(label: String(parts[0] - 1), value: Money.format(before, currency: currency)))
        }
        return DistributionHint(title: DateText.monthYear(month), lines: lines)
    }

    /// „1.234“; less than one unit keeps its cents.
    static func whole(_ cents: Int64) -> String {
        guard cents == 0 || abs(cents) >= 100 else { return Money.plain(cents) }
        return (Double(cents) / 100).formatted(.number.precision(.fractionLength(0))).replacingOccurrences(of: "-", with: "−")
    }

    #if os(iOS)
    private static let headerHeight: CGFloat = 44, cellHeight: CGFloat = 44, monthWidth: CGFloat = 44
    #else
    private static let headerHeight: CGFloat = 28, cellHeight: CGFloat = 28, monthWidth: CGFloat = 30
    #endif
}

/// A table without gaps: every column at least as wide as its widest cell, the narrow ones filled up first. A `Grid` gives flexible
/// columns the same width and then grows beyond its own where one needs more.
struct DistributionTableLayout: Layout {
    let columns: Int

    struct Measured { var widths: [CGFloat], heights: [CGFloat] }

    func makeCache(subviews: Subviews) -> Measured {
        var found = Measured(widths: Array(repeating: 0, count: columns), heights: Array(repeating: 0, count: (subviews.count + columns - 1) / columns))
        for (i, cell) in subviews.enumerated() {
            let size = cell.sizeThatFits(.unspecified)
            found.widths[i % columns] = max(found.widths[i % columns], size.width)
            found.heights[i / columns] = max(found.heights[i / columns], size.height)
        }
        return found
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Measured) -> CGSize {
        let least = cache.widths.reduce(0, +)
        let width = proposal.width.map { $0.isFinite ? max($0, least) : least } ?? least
        return CGSize(width: width, height: cache.heights.reduce(0, +))
    }

    /// `least` widened to `total`, as evenly as the widest columns allow.
    static func filled(_ least: [CGFloat], to total: CGFloat) -> [CGFloat] {
        var rest = total
        var level: CGFloat = 0
        for (i, width) in least.sorted(by: >).enumerated() {
            level = rest / CGFloat(least.count - i)
            if width <= level { break }
            rest -= width
        }
        return least.map { max($0, level) }
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Measured) {
        let widths = Self.filled(cache.widths, to: bounds.width)
        var x = bounds.minX, y = bounds.minY
        for (i, cell) in subviews.enumerated() {
            let column = i % columns, height = cache.heights[i / columns], width = widths[column]
            cell.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(width: width, height: height))
            x += width
            if column == columns - 1 { x = bounds.minX; y += height }
        }
    }
}
