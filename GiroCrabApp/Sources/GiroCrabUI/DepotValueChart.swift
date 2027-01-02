import SwiftUI
import Charts
import GiroCrabCore

/// What the value chart's axis shows: amounts, or the change since the start of the period in percent.
/// Never a return: purchases, sales and transfers move both.
enum ValueChartUnit: String, CaseIterable, Identifiable {
    case amount, percent
    var id: Self { self }
    static let defaultsKey = "valueChartUnit"
}

/// The value line of one or more securities depots. A value holds until the next known one (a step
/// line, never a smoothed curve: nothing is suggested between two valuations), a partial sum is
/// dashed, and the line breaks where another depot joins or days have no value (a small mark at the
/// axis says so). Amounts use the depots' currency. A dotted rule marks the start value, a capsule
/// at the axis the last one. Hover (or a touch) names the day, its value and the change since the
/// start of the period: in the host's line above the chart (`hover`), else in a small box of its own.
struct DepotValueChart: View {
    let points: [DepotValuePoint]
    var currency = "EUR"
    /// The shown period: the axis spans it even where the first value comes later (nil: the data).
    var period: ClosedRange<Date>?
    var unit: ValueChartUnit = .amount
    /// The host shows the hovered day itself (`AssetValueChart`); nil: the chart's own readout box.
    var hover: Binding<String?>?
    /// Optional pinned reference date (ISO `YYYY-MM-DD`, e.g. Wealth Stichtag).
    var selectedDate: String? = nil
    /// Optional tap/click callback with the selected ISO day (`YYYY-MM-DD`).
    var onSelect: ((String) -> Void)? = nil
    /// The last value as a capsule on the axis; without it only the dot at the end of the line stays.
    var labelsEnd = true
    @State private var ownHover: String?
    /// On a dark header band the line is white, like the booking list's balance chart.
    @Environment(\.onHeaderBand) private var onBand
    @Environment(\.chartColors) private var chartColors
    private var ink: Color { onBand ? .white : chartColors?.ink ?? Theme.accent }
    private static let bandAreaFill = LinearGradient(colors: [.white.opacity(0.28), .white.opacity(0.04)], startPoint: .top, endPoint: .bottom)

    private var hoveredDay: String? { hover?.wrappedValue ?? ownHover }
    private func setHover(_ day: String?) {
        if let hover { hover.wrappedValue = day } else { ownHover = day }
    }

    /// One drawn point: its day, its value on the axis and the stretch it belongs to.
    private struct Mark {
        let day: Date
        let y: Double
        let segment: Int
        let partial: Bool
        let singleDay: Bool
    }

    private var drawnSegments: [DepotValueSegment] { DepotValueHistory.drawnSegments(points) }
    private var drawnPoints: [DepotValuePoint] { drawnSegments.flatMap(\.points) }
    /// Percent needs a positive start of every stretch; otherwise the chart stays in amounts.
    private var percentValues: [Double]? { unit == .percent ? DepotValueHistory.percentChange(of: drawnPoints, in: points) : nil }

    private var marks: [Mark] {
        let segments = drawnSegments
        let percent = percentValues
        var result: [Mark] = []
        var index = 0
        for (segmentIndex, segment) in segments.enumerated() {
            for point in segment.points {
                defer { index += 1 }
                guard let day = DateText.parseISODay(point.date) else { continue }
                let y = percent.map { $0[index] } ?? Double(point.valueCents) / 100
                result.append(Mark(day: day, y: y, segment: segmentIndex, partial: segment.isPartial, singleDay: segment.isSingleDay))
            }
        }
        return result
    }

    var body: some View {
        let marks = marks
        let domain = yDomain(marks)
        let ticks = DepotValueHistory.axisTicks(domain.lowerBound, domain.upperBound)
        let last = marks.last
        // an axis value too close to the last value's capsule would sit under it
        let shownTicks = !labelsEnd ? ticks : ticks.filter { tick in last.map { abs($0.y - tick) > (domain.upperBound - domain.lowerBound) * 0.09 } ?? true }
        Chart {
            if let first = marks.first {
                // where the period started: above or below it at a glance
                RuleMark(y: .value("Beginn", first.y))
                    .foregroundStyle(BandText.tertiary)
                    .lineStyle(StrokeStyle(lineWidth: 1, dash: [1, 3]))
            }
            ForEach(Array(marks.enumerated()), id: \.offset) { _, mark in
                if mark.singleDay {
                    // a line needs two points: a day on its own shows as a dot
                    PointMark(x: .value("Datum", mark.day), y: .value("Wert", mark.y))
                        .symbolSize(20)
                        .foregroundStyle(ink)
                } else {
                    // a soft fill under the line; a partial sum gets a lighter one and a dashed line
                    AreaMark(x: .value("Datum", mark.day), yStart: .value("Basis", domain.lowerBound),
                             yEnd: .value("Wert", mark.y), series: .value("Fläche", mark.segment))
                        .interpolationMethod(.stepEnd)
                        .foregroundStyle(onBand ? Self.bandAreaFill : chartColors?.area ?? Theme.chartAreaFill)
                        .opacity(mark.partial ? 0.5 : 1)
                    LineMark(x: .value("Datum", mark.day), y: .value("Wert", mark.y), series: .value("Abschnitt", mark.segment))
                        .interpolationMethod(.stepEnd)
                        .lineStyle(StrokeStyle(lineWidth: 1.75, lineJoin: .round, dash: mark.partial ? [4, 3] : []))
                        .foregroundStyle(ink)
                }
            }
            ForEach(joins, id: \.day) { join in
                // another depot joins here: the step is its value, not growth
                RuleMark(x: .value("Datum", join.day))
                    .foregroundStyle(BandText.tertiary)
                    .lineStyle(StrokeStyle(lineWidth: 1, dash: [2, 3]))
                    .annotation(position: .top, alignment: .leading, spacing: 0,
                                overflowResolution: .init(x: .fit(to: .chart), y: .fit(to: .plot))) {
                        Text(join.label).appFont(.caption2).foregroundStyle(BandText.secondary).fixedSize()
                            .padding(.leading, 4)
                    }
            }
            if let last {
                PointMark(x: .value("Datum", last.day), y: .value("Wert", last.y))
                    .symbolSize(24)
                    .foregroundStyle(ink)
            }
            if let selected = selectedMark(marks) {
                RuleMark(x: .value("Stichtag", selected.day))
                    .foregroundStyle(ink.opacity(0.8))
                    .lineStyle(StrokeStyle(lineWidth: 1.5))
                PointMark(x: .value("Stichtag", selected.day), y: .value("Wert", selected.y))
                    .symbolSize(64)
                    .foregroundStyle(ink)
            }
            if let hovered = hoveredMark(marks) {
                RuleMark(x: .value("Datum", hovered.day))
                    .foregroundStyle(BandText.tertiary)
                    .lineStyle(StrokeStyle(lineWidth: 1))
                PointMark(x: .value("Datum", hovered.day), y: .value("Wert", hovered.y))
                    .symbolSize(48)
                    .foregroundStyle(ink)
            }
        }
        .chartYScale(domain: domain)
        .chartXScale(domain: xDomain)
        .chartYAxis {
            AxisMarks(position: .trailing, values: shownTicks) { value in
                AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5))
                AxisValueLabel {
                    if let y = value.as(Double.self) {
                        Text(axisLabel(y)).appFont(.caption2, monospacedDigit: true).fixedSize()
                    }
                }
            }
            if labelsEnd, let last {
                // the last value as a capsule on the axis, where the line ends
                AxisMarks(position: .trailing, values: [last.y]) { _ in
                    AxisValueLabel {
                        Text(endLabel(last.y))
                            .appFont(.caption2, weight: .semibold, monospacedDigit: true)
                            .foregroundStyle(onBand ? Color.black : chartColors?.onInk ?? Color.white)
                            .padding(.horizontal, 6).padding(.vertical, 2)
                            .background(Capsule().fill(ink))
                            .fixedSize()
                    }
                }
            }
        }
        .chartXAxis {
            // fixedSize: without it the last label is cut to "…"
            AxisMarks(values: .automatic(desiredCount: 4)) { value in
                AxisValueLabel {
                    if let date = value.as(Date.self) {
                        Text(date, format: dateFormat).appFont(.caption2).fixedSize()
                    }
                }
            }
        }
        .chartOverlay { proxy in
            GeometryReader { geo in
                Color.clear
                    .contentShape(Rectangle())
                    #if os(macOS)
                    .onContinuousHover { phase in
                        switch phase {
                        case .active(let location): setHover(day(at: location, proxy: proxy, geo: geo))
                        case .ended: setHover(nil)
                        }
                    }
                    .onTapGesture { location in
                        guard let onSelect, let picked = selectableDay(at: location, proxy: proxy, geo: geo) else { return }
                        onSelect(picked)
                    }
                    #else
                    .gesture(DragGesture(minimumDistance: 0)
                        .onChanged { setHover(day(at: $0.location, proxy: proxy, geo: geo)) }
                        .onEnded { value in
                            let moved = hypot(value.translation.width, value.translation.height)
                            if moved < 8, let onSelect, let picked = selectableDay(at: value.location, proxy: proxy, geo: geo) {
                                onSelect(picked)
                            }
                            setHover(nil)
                        })
                    #endif
            }
        }
        .overlay(alignment: .topLeading) { if hover == nil { readout } }
        .accessibilityLabel(summary)
    }

    /// The mark whose value holds on the hovered day; nil past the last point or in a gap.
    private func hoveredMark(_ marks: [Mark]) -> Mark? {
        guard let hoveredDay, DepotValueHistory.hoveredPoint(on: hoveredDay, in: points) != nil,
              let day = DateText.parseISODay(hoveredDay),
              let held = marks.last(where: { $0.day <= day }) else { return nil }
        return Mark(day: day, y: held.y, segment: held.segment, partial: held.partial, singleDay: held.singleDay)
    }

    /// The mark whose value holds on `selectedDate`, only when `selectedDate` lies inside the drawn series.
    /// Computes `y` from the full `points` series so thinned series (>900 points) still place the marker accurately.
    private func selectedMark(_ marks: [Mark]) -> Mark? {
        guard let selectedDate,
              let day = DateText.parseISODay(selectedDate),
              let held = marks.last(where: { $0.day <= day }),
              let y = DepotValueHistory.yValue(on: selectedDate, in: points, unit: unit) else { return nil }
        return Mark(day: day, y: y, segment: held.segment, partial: held.partial, singleDay: held.singleDay)
    }

    /// Resolves a clicked location to a valid ISO day covered by the drawn series.
    private func selectableDay(at location: CGPoint, proxy: ChartProxy, geo: GeometryProxy) -> String? {
        let valued = DepotValueHistory.valued(points)
        guard let iso = day(at: location, proxy: proxy, geo: geo),
              let first = valued.first, let last = valued.last,
              iso >= first.date else { return nil }
        let clamped = min(iso, last.date)
        return DepotValueHistory.hoveredPoint(on: clamped, in: points) != nil ? clamped : nil
    }

    /// Where another depot joins the sum inside the period (only in a sum over several depots).
    private var joins: [(day: Date, label: String)] {
        let segments = drawnSegments
        guard segments.count > 1 else { return [] }
        return segments.dropFirst().compactMap { segment in
            guard let first = segment.points.first, first.totalDepots > 1, let day = DateText.parseISODay(first.date) else { return nil }
            return (day, String(localized: "ab hier \(Int(first.coveredDepots)) von \(Int(first.totalDepots))"))
        }
    }

    private func day(at location: CGPoint, proxy: ChartProxy, geo: GeometryProxy) -> String? {
        guard let plot = proxy.plotFrame else { return nil }
        let x = location.x - geo[plot].origin.x
        guard let date: Date = proxy.value(atX: x) else { return nil }
        return DateText.iso(date)
    }

    /// "16.000 €" (no cents on the axis) or "+5 %".
    private func axisLabel(_ y: Double) -> String {
        switch unit == .percent && percentValues != nil {
        case true: return DepotFormat.percent(y, signed: true, digits: axisDigits)
        case false: return Self.wholeAmount(y, currency: currency)
        }
    }

    /// Enough decimal places that neighbouring percent ticks never read the same ("0 %", "0 %").
    private var axisDigits: Int {
        let domain = yDomain(marks)
        return DepotValueHistory.axisDigits(DepotValueHistory.axisTicks(domain.lowerBound, domain.upperBound))
    }

    private func endLabel(_ y: Double) -> String {
        if unit == .percent, percentValues != nil { return DepotFormat.percent(y, signed: true, digits: 1) }
        return Self.wholeAmount(y, currency: currency)
    }

    static func wholeAmount(_ value: Double, currency: String) -> String {
        value.formatted(.currency(code: currency.isEmpty ? "EUR" : currency).precision(.fractionLength(0)))
            .replacingOccurrences(of: "-", with: "−")
    }

    /// "Mo. 9. Nov. 2026 · 54.170,00 € · +1.200,00 € (+2,3 %)": the change only against the same coverage.
    @ViewBuilder
    private var readout: some View {
        if let hoveredDay, let hovered = DepotValueHistory.hoveredPoint(on: hoveredDay, in: points) {
            let change = DepotValueHistory.change(of: hovered, in: points)
            HStack(spacing: 6) {
                Text(DateText.medium(hoveredDay)).foregroundStyle(BandText.secondary)
                Text(Money.format(hovered.valueCents, currency: currency)).fontWeight(.semibold)
                if let change {
                    Text("\(Money.signed(change.cents, currency: currency))\(change.percent.map { " (\(DepotFormat.percent($0, signed: true, digits: 1)))" } ?? "")")
                        .foregroundStyle(DepotFormat.tint(change.cents))
                }
            }
            .appFont(.caption2, monospacedDigit: true)
            .padding(.horizontal, 6).padding(.vertical, 2)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 5))
            .fixedSize()
            .allowsHitTesting(false)
        }
    }

    /// Close to the values (a depot's value moves by a few percent: from zero or a wide automatic
    /// domain the line would look flat), with a little air above and below.
    private func yDomain(_ marks: [Mark]) -> ClosedRange<Double> {
        let values = marks.map(\.y)
        guard let lo = values.min(), let hi = values.max() else { return 0...1 }
        let pad = max((hi - lo) * 0.12, abs(hi) * 0.004, unit == .percent ? 0.1 : 1)
        return (lo - pad)...(hi + pad)
    }

    /// Short periods name the day, longer ones the month, more than about a year also the year
    /// (two "Jan." would be ambiguous).
    private var dateFormat: Date.FormatStyle {
        let domain = xDomain
        let days = domain.upperBound.timeIntervalSince(domain.lowerBound) / 86_400
        if days > 400 { return .dateTime.month(.abbreviated).year(.twoDigits) }
        if days > 100 { return .dateTime.month(.abbreviated) }
        return .dateTime.day().month(.abbreviated)
    }

    /// The period, but never past today (a calendar year that has just begun would be empty on the right).
    private var xDomain: ClosedRange<Date> {
        let first = points.first.flatMap { DateText.parseISODay($0.date) } ?? Date()
        let last = points.last.flatMap { DateText.parseISODay($0.date) } ?? first
        let end = min(period?.upperBound ?? last, max(last, Date()))
        let lo = min(period?.lowerBound ?? first, first), hi = max(end, last)
        return lo...max(hi, lo.addingTimeInterval(86_400))
    }

    private var summary: String {
        let valued = DepotValueHistory.valued(points)
        guard let first = valued.first, let last = valued.last else { return "" }
        return String(localized: "Depotwert von \(Money.format(first.valueCents, currency: currency)) am \(first.date) auf \(Money.format(last.valueCents, currency: currency)) am \(last.date)")
    }
}
