import Charts
import SwiftUI
import GiroCrabCore

/// The period the pointer is over. A class, so that moving the pointer redraws the card and the highlight, never the chart.
/// Separate values, because the highlight changes with `period` and `lane` only.
@Observable @MainActor
final class ColumnPointer {
    private(set) var period: String?
    /// The column of the period a click would open; nil: the whole period stands out.
    private(set) var lane: Int?
    private(set) var point = CGPoint.zero
    /// A mouse or trackpad is over the chart, also on the iPad: its click finds the card open already.
    @ObservationIgnored var isHovering = false

    func move(to period: String?, lane: Int? = nil, at point: CGPoint = .zero) {
        if self.period != period { self.period = period }
        if self.lane != lane { self.lane = lane }
        if period != nil, self.point != point { self.point = point }
    }

    /// Which columns step back. Asked before drawing: a `Canvas` does not notice that the pointer moved.
    var isFaded: (PeriodColumns.Placed) -> Bool {
        let period = period, lane = lane
        return { column in period != nil && (column.period != period || lane != nil && column.lane != lane) }
    }

    /// A tap: a second one on the same period puts the card away.
    func toggle(_ period: String?, at point: CGPoint) { move(to: self.period == period && !isHovering ? nil : period, at: point) }
}

/// Columns per period in the look of `ColumnChart`: side by side (`lanes`) or stacked. The columns of the period under the
/// pointer stand out, on the iPhone and iPad after a tap; `columnCard` shows its amounts. Swift Charts draws scale and names
/// from a few invisible marks, one canvas all columns, so that the pointer never makes the chart evaluate its marks again.
struct PeriodColumns: View {
    struct Period: Equatable {
        let key: String
        let title: String
        /// Not over yet („laufend“).
        var isRunning = false
    }

    /// A column or a piece of one. The pieces of a column follow each other from the base and all have its sign.
    struct Piece: Equatable {
        let period: String
        /// Which of the columns side by side it belongs to.
        var lane = 0
        /// For VoiceOver.
        let name: String
        let cents: Int64
        let color: Color
    }

    @Environment(\.textScale) private var macTextScale
    /// Dynamic Type of the iPhone and iPad; always 1 on the Mac.
    @ScaledMetric(relativeTo: .caption2) private var mobileTextScale = 1.0
    private var textScale: CGFloat { macTextScale * mobileTextScale }
    @Environment(\.reportRedaction) private var redaction
    @State private var size = CGSize(width: 700, height: 140)
    let periods: [Period]
    let pieces: [Piece]
    var lanes = 1
    let currency: String
    let pointer: ColumnPointer
    /// What a click or tap does, for columns side by side: the nearest one of the period takes it, so that a low one is as easy
    /// to hit as a high one, and only that one stands out. nil: a tap shows the card.
    var tap: ((Piece) -> Void)?

    var body: some View {
        let columns = Column.columns(pieces)
        let slot = ColumnChart.slot(periods.count, width: size.width, textScale: textScale)
        let years = ColumnChart.yearStarts(periods.map(\.key), slot: slot, textScale: textScale)
        let named = years.isEmpty ? ColumnChart.labelled(periods, slot: slot, textScale: textScale).map(\.key) : years.map(\.key)
        let hasRoomBelow = size.height >= ColumnChart.leastHeight(textScale)
        let sumSides: CGFloat = columns.contains { $0.cents < 0 } ? 2 : 1
        let showsSums = ColumnChart.hasRoomForSums(height: size.height, sides: sumSides, textScale: textScale)
            && ColumnChart.showsSums(columns.map(\.cents), currency: currency,
                                      room: lanes == 1 ? slot : slot * ColumnChart.widthRatio / CGFloat(lanes), textScale: textScale)
        let sumRoom = showsSums ? ColumnChart.sumRoom * textScale : 0
        let cents = columns.map(\.cents)
        let amounts = ColumnChart.fewAmounts(from: Double(min(0, cents.min() ?? 0)) / 100, to: Double(max(0, cents.max() ?? 0)) / 100,
                                             height: size.height, sums: sumSides * sumRoom, textScale: textScale)
        let titles = Dictionary(periods.map { ($0.key, $0) }, uniquingKeysWith: { first, _ in first })
        Chart {
            // only for the scale: at most one mark on each side of zero, because Charts stacks marks of one side
            ForEach(Set([0, max(0, cents.max() ?? 0), min(0, cents.min() ?? 0)]).sorted(), id: \.self) { cents in
                BarMark(x: .value("Zeitraum", periods.first?.key ?? ""), y: .value("Betrag", Double(cents) / 100))
                    .opacity(0)
                    .accessibilityHidden(true)
            }
        }
        .chartXScale(domain: periods.map(\.key))
        .chartYScale(range: .plotDimension(startPadding: (sumSides - 1) * sumRoom, endPadding: sumRoom))
        .chartLegend(.hidden)
        .chartYAxis { DistributionChart.axis(currency, values: amounts, textScale: macTextScale) }
        .chartXAxis {
            AxisMarks(values: named) { value in
                // the newest name can be wider than its period: then it goes below the lowest amount of the scale
                AxisValueLabel(verticalSpacing: slot < ColumnChart.nameRoom(textScale) ? 7 * textScale : nil) {
                    // iOS 27 draws every name in spite of `values`
                    if let key = value.as(String.self), named.contains(key), let period = titles[key] {
                        // the years only take their height here, `YearLines` draws them beside the lines
                        ColumnLabel(title: years.isEmpty ? period.title : " ", isRunning: years.isEmpty && period.isRunning && hasRoomBelow)
                            .environment(\.textScale, macTextScale) // Charts measures the names without it
                    }
                }
            }
        }
        .chartOverlay { proxy in
            GeometryReader { geo in
                if let plot = proxy.plotFrame.map({ geo[$0] }), let zero = proxy.position(forY: 0.0), let one = proxy.position(forY: 1.0) {
                    let layout = Layout(plot: plot, zero: plot.minY + zero, unit: zero - one, periods: periods.map(\.key), lanes: lanes)
                    // between the names of months only the lines, without a year
                    YearLines(years: years.isEmpty ? layout.yearStarts.map { ($0, "") } : years.compactMap { year in
                        layout.start(of: year.key).map { ($0, year.isNamed ? String(year.key.prefix(4)) : "") }
                    }, plot: plot, textScale: textScale)
                    let placed = columns.compactMap { layout.place($0) }
                    PlacedColumns(columns: placed, sums: showsSums ? currency : nil, pointer: pointer)
                    Color.clear.contentShape(Rectangle())
                        .gesture(SpatialTapGesture().onEnded { click in
                            if let tap { return meant(click.location, layout, in: placed).map(tap) ?? () }
                            pointer.toggle(period(at: click.location, layout, in: placed), at: cardPoint(click.location, geo))
                        }, isEnabled: takesClicks)
                        .onContinuousHover { phase in
                            guard case .active(let point) = phase else { pointer.isHovering = false; return pointer.move(to: nil) }
                            pointer.isHovering = true
                            follow(point, layout, placed, card: cardPoint(point, geo))
                        }
                }
            }
        }
        .accessibilityChildren {
            ForEach(periods, id: \.key) { period in
                Text(verbatim: spokenName(period))
                    .accessibilityValue(spoken(period.key))
                    // without it a double tap would open what lies in the middle of the element, maybe of another period
                    .modifier(DefaultAction(action: tap.map { tap in { choices(period.key).first.map(tap) ?? () } }))
                    .accessibilityActions {
                        if let tap {
                            ForEach(choices(period.key), id: \.lane) { piece in Button(piece.name) { tap(piece) } }
                        }
                    }
            }
        }
        // the card stands where the pointer was: not over another size, other data or a chart that comes back
        .onGeometryChange(for: CGSize.self) { $0.size } action: { size = $0; pointer.move(to: nil) }
        .onChange(of: pieces) { pointer.move(to: nil) }
        .onDisappear { pointer.move(to: nil) }
    }

    func spokenName(_ period: Period) -> String {
        period.isRunning ? "\(period.title), \(String(localized: "laufend"))" : period.title
    }

    /// „Konsum 120,00 € und Investiert 50,00 €“
    func spoken(_ period: String) -> String {
        let amount = { (cents: Int64) in redaction.masking(Money.format(cents, currency: currency), .amounts) }
        let shown = pieces.filter { $0.period == period }.map { "\($0.name) \(amount($0.cents))" }
        return shown.isEmpty ? amount(0) : shown.formatted(.list(type: .and, width: .narrow))
    }

    /// What VoiceOver offers to open: the columns side by side in a period. A double tap opens the first.
    func choices(_ period: String) -> [Piece] { pieces.filter { $0.period == period && $0.cents != 0 } }

    /// On the Mac a click without `tap` belongs to what is behind the chart.
    var takesClicks: Bool {
        #if os(iOS)
        true
        #else
        tap != nil
        #endif
    }

    /// The pointer is at `point`: the card shows its period, and the column a click opens stands out.
    func follow(_ point: CGPoint, _ layout: Layout, _ columns: [Placed], card: CGPoint) {
        pointer.move(to: period(at: point, layout, in: columns), lane: meant(point, layout, in: columns)?.lane, at: card)
    }

    private func meant(_ point: CGPoint, _ layout: Layout, in columns: [Placed]) -> Piece? {
        tap == nil ? nil : layout.period(at: point).flatMap { Placed.nearest(to: point.x, in: $0, of: columns) }
    }

    /// The period under a point; one without a column has nothing to show.
    private func period(at point: CGPoint, _ layout: Layout, in columns: [Placed]) -> String? {
        layout.period(at: point).flatMap { period in columns.contains { $0.period == period } ? period : nil }
    }

    private func cardPoint(_ point: CGPoint, _ geo: GeometryProxy) -> CGPoint {
        let origin = geo.frame(in: .named(HoverCardSpace.name)).origin
        return CGPoint(x: origin.x + point.x, y: origin.y + point.y)
    }
}

extension PeriodColumns {
    /// One column of a period with everything stacked in it.
    struct Column {
        let period: String
        let lane: Int
        var pieces: [Piece]
        var cents: Int64 { pieces.reduce(0) { $0 + $1.cents } }

        static func columns(_ pieces: [Piece]) -> [Column] {
            var columns: [Column] = [], places: [String: Int] = [:]
            for piece in pieces where piece.cents != 0 {
                let key = "\(piece.lane)|\(piece.period)"
                if let i = places[key] {
                    columns[i].pieces.append(piece)
                } else {
                    places[key] = columns.count
                    columns.append(Column(period: piece.period, lane: piece.lane, pieces: [piece]))
                }
            }
            return columns
        }
    }

    /// A column where it is drawn.
    struct Placed {
        let period: String
        let frame: CGRect
        let cents: Int64
        let pieces: [(piece: Piece, frame: CGRect)]
        var lane: Int? { pieces.first?.piece.lane }

        /// Of the columns side by side in a period the one closest to `x`, however low it is.
        static func nearest(to x: CGFloat, in period: String, of columns: [Placed]) -> Piece? {
            columns.filter { $0.period == period }.min { abs($0.frame.midX - x) < abs($1.frame.midX - x) }?.pieces.first?.piece
        }
    }

    /// Every period has the same width, like the names Swift Charts puts below.
    struct Layout {
        let plot: CGRect
        /// Where the base line is, and the points of one unit of the currency.
        let zero: CGFloat, unit: CGFloat
        let periods: [String]
        let lanes: Int
        private let places: [String: Int]
        private var slot: CGFloat { plot.width / CGFloat(max(periods.count, 1)) }

        init(plot: CGRect, zero: CGFloat, unit: CGFloat, periods: [String], lanes: Int) {
            (self.plot, self.zero, self.unit, self.periods, self.lanes) = (plot, zero, unit, periods, lanes)
            places = Dictionary(periods.enumerated().map { ($1, $0) }, uniquingKeysWith: { first, _ in first })
        }

        /// Between December and January. Not between years, where every gap is one.
        var yearStarts: [CGFloat] {
            zip(periods, periods.dropFirst()).enumerated().compactMap { i, pair in
                pair.1.count > 4 && pair.0.prefix(4) != pair.1.prefix(4) ? plot.minX + CGFloat(i + 1) * slot : nil
            }
        }

        func period(at point: CGPoint) -> String? {
            guard plot.contains(point) else { return nil }
            let i = Int((point.x - plot.minX) / slot)
            return periods.indices.contains(i) ? periods[i] : nil
        }

        /// Where the period begins.
        func start(of period: String) -> CGFloat? { places[period].map { plot.minX + CGFloat($0) * slot } }

        func place(_ column: Column) -> Placed? {
            guard let i = places[column.period] else { return nil }
            let lane = slot * ColumnChart.widthRatio / CGFloat(lanes)
            // side by side they keep a narrow gap
            let width = lanes == 1 ? lane : lane * 0.92
            let x = plot.minX + (CGFloat(i) + 0.5) * slot + (CGFloat(column.lane) - CGFloat(lanes) / 2 + 0.5) * lane - width / 2
            let frame = { (from: Int64, to: Int64) in
                let a = zero - CGFloat(from) / 100 * unit, b = zero - CGFloat(to) / 100 * unit
                return CGRect(x: x, y: min(a, b), width: width, height: abs(a - b))
            }
            var sum: Int64 = 0
            let pieces = column.pieces.map { piece in
                defer { sum += piece.cents }
                return (piece, frame(sum, sum + piece.cents))
            }
            return Placed(period: column.period, frame: frame(0, sum), cents: sum, pieces: pieces)
        }
    }
}

/// Where the years begin, like in the balance chart.
private struct YearLines: View {
    let years: [(x: CGFloat, title: String)]
    let plot: CGRect
    let textScale: CGFloat

    var body: some View {
        ZStack(alignment: .topLeading) {
            Path { path in
                for year in years {
                    path.move(to: CGPoint(x: year.x, y: plot.minY))
                    path.addLine(to: CGPoint(x: year.x, y: plot.maxY + (year.title.isEmpty ? 0 : 20 * textScale)))
                }
            }
            .stroke(Theme.tertiary.opacity(0.6), style: StrokeStyle(lineWidth: 0.5, dash: [2, 3]))
            ForEach(years, id: \.x) { year in
                ColumnLabel(title: year.title).offset(x: year.x + 4, y: plot.maxY + 7 * textScale)
            }
        }
        .accessibilityHidden(true)
        .allowsHitTesting(false)
    }
}

private struct DefaultAction: ViewModifier {
    let action: (() -> Void)?

    func body(content: Content) -> some View {
        if let action { content.accessibilityAction(.default, action) } else { content }
    }
}

/// The only part of the chart that follows the pointer.
private struct PlacedColumns: View {
    let columns: [PeriodColumns.Placed]
    /// Currency of the amounts over the columns; nil: not enough room for them.
    let sums: String?
    let pointer: ColumnPointer

    var body: some View {
        let isFaded = pointer.isFaded
        ZStack(alignment: .topLeading) {
            Canvas { context, _ in
                for column in columns {
                    let color = { (piece: PeriodColumns.Piece) in GraphicsContext.Shading.color(piece.color.opacity(isFaded(column) ? ColumnChart.faded : 1)) }
                    let outline = ColumnChart.shape(isBelowZero: column.cents < 0).path(in: column.frame)
                    if column.pieces.count == 1 {
                        context.fill(outline, with: color(column.pieces[0].piece))
                    } else {
                        var context = context
                        context.clip(to: outline)
                        for (piece, frame) in column.pieces { context.fill(Path(frame), with: color(piece)) }
                    }
                }
            }
            if let sums {
                ForEach(columns.indices, id: \.self) { i in
                    let column = columns[i], isBelow = column.cents < 0
                    ColumnSum(cents: column.cents, currency: sums, isFaded: isFaded(column))
                        .frame(width: 0, height: 0, alignment: isBelow ? .top : .bottom)
                        .position(x: column.frame.midX, y: isBelow ? column.frame.maxY + 2 : column.frame.minY - 2)
                }
            }
        }
        .allowsHitTesting(false)
    }
}

private struct ColumnCardHost<Card: View>: ViewModifier {
    let pointer: ColumnPointer
    @ViewBuilder let card: (String) -> Card

    func body(content: Content) -> some View {
        content.hoverCardHost(pointer.period.map { HoverCardSpot(id: $0, point: pointer.point) }, card: card)
    }
}

extension View {
    /// Shows the card of the period `pointer` reports, over this view and those after it.
    func columnCard(_ pointer: ColumnPointer, @ViewBuilder card: @escaping (String) -> some View) -> some View {
        modifier(ColumnCardHost(pointer: pointer, card: card))
    }
}
