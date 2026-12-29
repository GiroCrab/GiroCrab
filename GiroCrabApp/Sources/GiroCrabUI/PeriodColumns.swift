import Charts
import SwiftUI
import GiroCrabCore

/// The period the pointer is over. A class, so that moving the pointer redraws the card and the highlight, never the chart.
/// Two values, because the highlight changes with `period` only.
@Observable @MainActor
final class ColumnPointer {
    private(set) var period: String?
    private(set) var point = CGPoint.zero

    func move(to period: String?, at point: CGPoint = .zero) {
        if self.period != period { self.period = period }
        if period != nil, self.point != point { self.point = point }
    }
}

/// Columns per period in the look of `ColumnChart`: side by side (`lanes`) or stacked. The columns of the period under the
/// pointer stand out, on the iPhone and iPad after a tap; `columnCard` shows its amounts. Swift Charts draws scale and names
/// from a few invisible marks, one canvas all columns, so that the pointer never makes the chart evaluate its marks again.
struct PeriodColumns: View {
    struct Period: Equatable {
        let key: String
        let title: String
        /// Not over yet („bis heute“).
        var isRunning = false
    }

    /// A column or a piece of one. The pieces of a column follow each other from the base and all have its sign.
    struct Piece: Equatable {
        let period: String
        /// Which of the columns side by side it belongs to.
        var lane = 0
        let cents: Int64
        let color: Color
    }

    @Environment(\.textScale) private var macTextScale
    /// Dynamic Type of the iPhone and iPad; always 1 on the Mac.
    @ScaledMetric(relativeTo: .caption2) private var mobileTextScale = 1.0
    private var textScale: CGFloat { macTextScale * mobileTextScale }
    @State private var width: CGFloat = 700
    let periods: [Period]
    let pieces: [Piece]
    var lanes = 1
    let currency: String
    let pointer: ColumnPointer

    var body: some View {
        let columns = Column.columns(pieces)
        let slot = ColumnChart.slot(periods.count, width: width, textScale: textScale)
        let named = ColumnChart.labelled(periods, slot: slot, textScale: textScale).map(\.key)
        let showsSums = ColumnChart.showsSums(columns.map(\.cents), currency: currency,
                                              room: lanes == 1 ? slot : slot * ColumnChart.widthRatio / CGFloat(lanes), textScale: textScale)
        let titles = Dictionary(periods.map { ($0.key, $0) }, uniquingKeysWith: { first, _ in first })
        Chart {
            // only for the scale
            ForEach(Set([0, columns.map(\.cents).max() ?? 0, columns.map(\.cents).min() ?? 0]).sorted(), id: \.self) { cents in
                BarMark(x: .value("Zeitraum", periods.first?.key ?? ""), y: .value("Betrag", Double(cents) / 100))
                    .opacity(0)
                    .accessibilityHidden(true)
            }
        }
        .chartXScale(domain: periods.map(\.key))
        .chartYScale(range: .plotDimension(endPadding: showsSums ? ColumnChart.sumRoom * textScale : 0))
        .chartLegend(.hidden)
        .chartYAxis { DistributionChart.axis(currency) }
        .chartXAxis {
            AxisMarks(values: named) { value in
                // the newest name can be wider than its period: then it goes below the lowest amount of the scale
                AxisValueLabel(verticalSpacing: slot < ColumnChart.nameRoom(textScale) ? 7 * textScale : nil) {
                    // iOS 27 draws every name in spite of `values`
                    if let key = value.as(String.self), named.contains(key), let period = titles[key] {
                        ColumnLabel(title: period.title, isRunning: period.isRunning)
                    }
                }
            }
        }
        .chartOverlay { proxy in
            GeometryReader { geo in
                if let plot = proxy.plotFrame.map({ geo[$0] }), let zero = proxy.position(forY: 0.0), let one = proxy.position(forY: 1.0) {
                    let layout = Layout(plot: plot, zero: plot.minY + zero, unit: zero - one, periods: periods.map(\.key), lanes: lanes)
                    Path { path in
                        for x in layout.yearStarts {
                            path.move(to: CGPoint(x: x, y: plot.minY))
                            path.addLine(to: CGPoint(x: x, y: plot.maxY))
                        }
                    }
                    .stroke(Theme.tertiary.opacity(0.6), style: StrokeStyle(lineWidth: 1, dash: [2, 3]))
                    .allowsHitTesting(false)
                    PlacedColumns(columns: columns.compactMap { layout.place($0) }, sums: showsSums ? currency : nil, pointer: pointer)
                    Color.clear.contentShape(Rectangle())
                        #if os(iOS)
                        .onTapGesture { point in
                            let shown = pointer.period
                            report(point, layout, geo)
                            // a second tap puts it away
                            if pointer.period == shown { pointer.move(to: nil) }
                        }
                        #endif
                        .onContinuousHover { phase in
                            guard case .active(let point) = phase else { return pointer.move(to: nil) }
                            report(point, layout, geo)
                        }
                }
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .onChange(of: pieces) { pointer.move(to: nil) }
    }

    private func report(_ point: CGPoint, _ layout: Layout, _ geo: GeometryProxy) {
        guard let period = layout.period(at: point) else { return pointer.move(to: nil) }
        let origin = geo.frame(in: .named(HoverCardSpace.name)).origin
        pointer.move(to: period, at: CGPoint(x: origin.x + point.x, y: origin.y + point.y))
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

/// The only part of the chart that follows the pointer.
private struct PlacedColumns: View {
    let columns: [PeriodColumns.Placed]
    /// Currency of the amounts over the columns; nil: not enough room for them.
    let sums: String?
    let pointer: ColumnPointer

    var body: some View {
        let period = pointer.period
        let isFaded = { (column: PeriodColumns.Placed) in period != nil && column.period != period }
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
