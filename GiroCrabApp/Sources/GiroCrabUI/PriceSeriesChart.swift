import Charts
import SwiftUI
import GiroCrabCore

/// What the price chart draws: the prices and trades of one security (`security_price_series`,
/// `security_trade_marks`), cut to a period and one currency. Nothing is converted or filled in.
struct PriceSeries {
    let prices: [SecurityPricePoint]
    let trades: [SecurityTradeMark]

    /// Neighbouring prices further apart are not joined: nobody knows the price in between.
    static let maxGapDays = 7

    /// The currencies the axis can show, the one with the most prices first. Without any price those of the trades.
    var currencies: [String] {
        let codes = prices.isEmpty ? trades.map(\.currency) : prices.map(\.currency)
        return Dictionary(grouping: codes, by: { $0 }).sorted { ($1.value.count, $0.key) < ($0.value.count, $1.key) }.map(\.key)
    }

    /// The currency to show while the user has picked none: the most frequent one of the prices in the period.
    func preselectedCurrency(in shown: PriceSeries) -> String? { (shown.prices.isEmpty ? self : shown).currencies.first }

    /// The part inside a period (ISO days, inclusive; nil: open).
    func cut(from: String?, to: String?) -> PriceSeries {
        func inside(_ day: String) -> Bool { day >= from ?? "" && day <= to ?? "9999" }
        return PriceSeries(prices: prices.filter { inside($0.date) }, trades: trades.filter { inside($0.date) })
    }

    /// For a period without a start: from the first price of the currency on, so years with nothing but trades do not
    /// squeeze the line. `older`: the trades left out. Without a price nothing is left out.
    func fromFirstPrice(in currency: String) -> (shown: PriceSeries, older: [SecurityTradeMark]) {
        guard let first = prices(in: currency).first?.date else { return (self, []) }
        return (cut(from: first, to: nil), trades.filter { $0.date < first })
    }

    /// Nothing to draw. Trades in another currency count: they stand at the lower edge.
    func isEmpty(in currency: String) -> Bool { trades.isEmpty && prices(in: currency).isEmpty }

    /// Without the trades of a direction the user has hidden (`SecurityTradeMark.buy`).
    func hiding(_ hidden: Set<Bool>) -> PriceSeries {
        PriceSeries(prices: prices, trades: trades.filter { !hidden.contains($0.buy) })
    }

    func prices(in currency: String) -> [SecurityPricePoint] { prices.filter { $0.currency == currency } }

    /// The prices of a currency as stretches without a gap; a stretch of one day is a dot.
    func segments(in currency: String) -> [[SecurityPricePoint]] {
        var result: [[SecurityPricePoint]] = []
        var last: Date?
        for point in prices(in: currency) {
            guard let day = DateText.parseISODay(point.date) else { continue }
            // half a day of tolerance: the clock change
            if let last, day.timeIntervalSince(last) < (Double(Self.maxGapDays) + 0.5) * 86_400 {
                result[result.count - 1].append(point)
            } else {
                result.append([point])
            }
            last = day
        }
        return result
    }

    /// The stretches with about `maxPoints` points at most: more than pixels only cost time. Each block of days keeps
    /// its lowest and highest price, so a short slump stays, and a stretch keeps its ends.
    func drawnSegments(in currency: String, maxPoints: Int = 900) -> [[SecurityPricePoint]] {
        let segments = segments(in: currency)
        let count = segments.reduce(0) { $0 + $1.count }
        guard count > maxPoints else { return segments }
        let block = (2 * count + maxPoints - 1) / maxPoints
        return segments.map { segment in
            var kept: Set<Int> = [0, segment.count - 1]
            for start in stride(from: 0, to: segment.count, by: block) {
                let days = start..<min(start + block, segment.count)
                if let low = days.min(by: { segment[$0].priceMicros < segment[$1].priceMicros }) { kept.insert(low) }
                if let high = days.max(by: { segment[$0].priceMicros < segment[$1].priceMicros }) { kept.insert(high) }
            }
            return kept.sorted().map { segment[$0] }
        }
    }

    /// A trade in words, with its real price also where the mark stands at the lower edge.
    static func description(_ trade: SecurityTradeMark) -> String {
        let day = DateText.medium(trade.date), price = format(trade.priceMicros, trade.currency)
        return trade.buy ? String(localized: "Kauf am \(day) zu \(price)") : String(localized: "Verkauf am \(day) zu \(price)")
    }

    /// The day with a price or a trade closest to `day`.
    func nearestDay(to day: Date, currency: String) -> String? {
        let iso = DateText.iso(day)
        let days = prices(in: currency).map(\.date) + trades.map(\.date)
        return [days.filter { $0 <= iso }.max(), days.filter { $0 > iso }.min()]
            .compactMap { $0.flatMap(DateText.parseISODay) }
            .min { abs($0.timeIntervalSince(day)) < abs($1.timeIntervalSince(day)) }
            .map(DateText.iso)
    }

    /// A coin: its prices are stored under its ticker (`crypto:BTC`), and the core can load them.
    static func isCoin(_ key: String?) -> Bool { key?.hasPrefix("crypto:") == true }

    /// Where a price comes from.
    static func title(source: String) -> String? {
        switch source {
        case "bank": String(localized: "Abruf")
        case "import": String(localized: "Import")
        case "service": String(localized: "Nachgeladen")
        case "manual": String(localized: "Von Hand")
        default: nil
        }
    }

    /// The prices kept in the vault (imported, loaded or typed in), without those worked out from depot fetches.
    static func stored(_ prices: [SecurityPricePoint]) -> [SecurityPricePoint] { prices.filter { $0.source != "bank" } }

    /// „Importierte Kurse: 509 Tage, 02.01.2025 – 22.12.2026 (EUR)“; nil without imported prices.
    /// Also of days where a typed-in price is shown instead, like the deletion in `StoredPricesSheet`.
    static func importSummary(_ imported: PriceCoverage) -> String? {
        guard let first = imported.dateFrom, let last = imported.dateTo else { return nil }
        let days = imported.days, currencies = imported.currencies.joined(separator: ", ")
        let from = DateText.medium(first), to = DateText.medium(last)
        return days == 1 ? String(localized: "Importierte Kurse: 1 Tag, \(from) (\(currencies))")
            : String(localized: "Importierte Kurse: \(days.formatted()) Tage, \(from) – \(to) (\(currencies))")
    }

    /// A price for a text field: all its digits, no thousands separators. `parse` reads it back.
    static func editable(_ micros: Int64, locale: Locale = .autoupdatingCurrent) -> String {
        let locale = latinDigits(locale)
        return (Decimal(micros) / 1_000_000).formatted(.number.precision(.fractionLength(2...6)).grouping(.never).locale(locale))
    }

    /// `parse` reads the digits 0 to 9; some regions (e.g. Egypt) write others by default.
    private static func latinDigits(_ locale: Locale) -> Locale {
        var parts = Locale.Components(locale: locale)
        parts.numberingSystem = Locale.NumberingSystem("latn")
        return Locale(components: parts)
    }

    /// A typed price in millionths; nil if it is none. With both separators the last one is the decimal separator; a
    /// single `1.234` is read the way the user's region writes numbers. An apostrophe (Switzerland) only ever groups thousands.
    static func parse(_ text: String, locale: Locale = .autoupdatingCurrent) -> Int64? {
        let text = text.trimmingCharacters(in: .whitespaces).replacingOccurrences(of: "’", with: "'")
        if text.contains("'") {
            let parts = text.split(maxSplits: 1, omittingEmptySubsequences: false) { ",.".contains($0) }
            let groups = parts[0].split(separator: "'", omittingEmptySubsequences: false)
            guard grouped(groups), !text.hasPrefix("0") else { return nil }
            return micros(groups.joined(), parts.count > 1 ? String(parts[1]) : "")
        }
        guard let last = text.lastIndex(where: { ",.".contains($0) }) else { return micros(text, "") }
        let separator = text[last], other: Character = separator == "," ? "." : ","
        let head = text[..<last], tail = text[text.index(after: last)...]
        let thousands = head.contains(separator)
            || (!head.contains(other) && tail.count == 3 && String(separator) != latinDigits(locale).decimalSeparator && head != "0")
        let groups = (thousands ? text[...] : head).split(separator: thousands ? separator : other, omittingEmptySubsequences: false)
        guard grouped(groups) else { return nil }
        return micros(groups.joined(), thousands ? "" : String(tail))
    }

    /// Not grouped at all, or in threes from the right.
    private static func grouped(_ groups: [Substring]) -> Bool {
        groups.count == 1 || (1...3).contains(groups[0].count) && groups.dropFirst().allSatisfy { $0.count == 3 }
    }

    private static func micros(_ whole: String, _ fraction: String) -> Int64? {
        guard !whole.isEmpty, fraction.count <= 6, (whole + fraction).allSatisfy({ $0.isASCII && $0.isNumber }),
              let value = Int64(whole + fraction.padding(toLength: 6, withPad: "0", startingAt: 0)), value > 0 else { return nil }
        return value
    }

    static func format(_ micros: Int64, _ currency: String) -> String {
        format(Double(micros) / 1_000_000, currency, digits: micros < 10_000 ? 6 : micros < 1_000_000 ? 4 : 2)
    }

    static func format(_ price: Double, _ currency: String, digits: Int) -> String {
        price.formatted(.currency(code: currency).precision(.fractionLength(digits)))
    }
}

/// The day under the pointer that has a price or a trade. An object of its own: only the views that read it follow
/// the pointer, the chart is not built again.
@MainActor @Observable
final class PriceChartHover {
    var day: String?
}

/// The price line of a security with its purchases and sales. The line is broken where no price is known for
/// more than a week. A trade in another currency has no place on the axis: it stands at the lower edge, at its day.
/// Design: `docs/DEPOT_UND_VERMOEGEN_UI.md`.
struct PriceSeriesChart: View {
    /// Already cut to the period.
    let series: PriceSeries
    let currency: String
    let period: (from: String?, to: String?)
    /// Hidden marks still count for both axes, so hiding them moves nothing.
    var hiddenTrades: Set<Bool> = []
    /// Written here, named by the host. Not read in `body`: that would build the whole chart on every move.
    let hover: PriceChartHover

    private struct Point: Identifiable {
        let id: String
        let day: Date
        let price: Double
        let segment: Int
        let single: Bool
    }

    private struct Trade: Identifiable {
        let id: Int
        let day: Date
        /// nil: in another currency
        let price: Double?
        let buy: Bool
        let description: String
    }

    static func color(buy: Bool) -> Color { buy ? Theme.inflow : Theme.warning }

    /// A mark with a rim in the background colour that sets it off from the line.
    private static func symbol(buy: Bool) -> some View {
        let shape: BasicChartSymbolShape = buy ? .triangle : .diamond
        return shape.fill(color(buy: buy)).frame(width: 9, height: 9)
            .background { shape.fill(Theme.systemBackground).frame(width: 12, height: 12) }
    }

    private var points: [Point] {
        series.drawnSegments(in: currency).enumerated().flatMap { index, segment in
            segment.compactMap { p in
                DateText.parseISODay(p.date).map {
                    Point(id: p.date, day: $0, price: Double(p.priceMicros) / 1_000_000, segment: index, single: segment.count == 1)
                }
            }
        }
    }

    private var trades: [Trade] {
        series.hiding(hiddenTrades).trades.enumerated().compactMap { index, t in
            DateText.parseISODay(t.date).map {
                Trade(id: index, day: $0, price: t.currency == currency ? Double(t.priceMicros) / 1_000_000 : nil, buy: t.buy,
                      description: PriceSeries.description(t))
            }
        }
    }

    var body: some View {
        let points = points, trades = trades
        let domain = yDomain, days = xDomain
        let dateFormat = Self.dateFormat(days)
        let visible = series.hiding(hiddenTrades)
        // only trades in another currency: no axis, its prices would be made up
        let priced = !points.isEmpty || series.trades.contains { $0.currency == currency }
        let ticks = priced ? DepotValueHistory.axisTicks(domain.lowerBound, domain.upperBound) : []
        let lowerEdge = domain.lowerBound + (domain.upperBound - domain.lowerBound) * 0.03
        let digits = DepotValueHistory.axisDigits(ticks)
        Chart {
            ForEach(points) { p in
                if p.single {
                    PointMark(x: .value("Datum", p.day), y: .value("Kurs", p.price)).symbolSize(20).foregroundStyle(Theme.accent)
                } else {
                    AreaMark(x: .value("Datum", p.day), yStart: .value("Basis", domain.lowerBound), yEnd: .value("Kurs", p.price),
                             series: .value("Fläche", p.segment))
                        .interpolationMethod(.linear)
                        .foregroundStyle(Theme.chartAreaFill)
                    LineMark(x: .value("Datum", p.day), y: .value("Kurs", p.price), series: .value("Abschnitt", p.segment))
                        .interpolationMethod(.linear)
                        .lineStyle(StrokeStyle(lineWidth: 2, lineJoin: .round))
                        .foregroundStyle(Theme.accent)
                }
            }
            ForEach(trades) { t in
                PointMark(x: .value("Datum", t.day), y: .value("Kurs", t.price ?? lowerEdge))
                    .symbol { Self.symbol(buy: t.buy) }
                    .accessibilityHidden(true) // read from the list below
            }
        }
        .chartYScale(domain: domain)
        // the padding keeps a mark on the first or last day inside the plot
        .chartXScale(domain: days, range: .plotDimension(padding: 8))
        .chartYAxis {
            AxisMarks(position: .trailing, values: ticks) { value in
                AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5))
                AxisValueLabel {
                    if let v = value.as(Double.self) {
                        Text(PriceSeries.format(v, currency, digits: digits)).appFont(.caption2, monospacedDigit: true).fixedSize()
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
                if let plot = proxy.plotFrame {
                    PriceHoverMarker(hover: hover, prices: visible.prices(in: currency), proxy: proxy, plot: geo[plot])
                }
                Color.clear
                    .contentShape(Rectangle())
                    #if os(macOS)
                    .onContinuousHover { phase in
                        if case .active(let location) = phase { point(at: location, in: visible, proxy: proxy, geo: geo) } else { hover.day = nil }
                    }
                    #else
                    .gesture(DragGesture(minimumDistance: 0)
                        .onChanged { point(at: $0.location, in: visible, proxy: proxy, geo: geo) }
                        .onEnded { _ in hover.day = nil })
                    #endif
            }
        }
        .accessibilityLabel(summary)
        // VoiceOver reads the chart in stretches of time, where a single mark is lost: a list of its own, nothing to see
        .background {
            if !trades.isEmpty {
                Color.clear
                    .accessibilityElement()
                    .accessibilityLabel("Käufe und Verkäufe")
                    .accessibilityChildren { ForEach(trades) { Text(verbatim: $0.description) } }
            }
        }
    }

    private func point(at location: CGPoint, in visible: PriceSeries, proxy: ChartProxy, geo: GeometryProxy) {
        var day: String?
        if let plot = proxy.plotFrame, let date: Date = proxy.value(atX: location.x - geo[plot].origin.x) {
            day = visible.nearestDay(to: date, currency: currency)
        }
        if hover.day != day { hover.day = day }
    }

    /// Close to the prices, with a little air: from zero most lines would look flat.
    private var yDomain: ClosedRange<Double> {
        let micros = series.prices(in: currency).map(\.priceMicros) + series.trades.filter { $0.currency == currency }.map(\.priceMicros)
        guard let low = micros.min(), let high = micros.max() else { return 0...1 }
        let lo = Double(low) / 1_000_000, hi = Double(high) / 1_000_000
        let pad = max((hi - lo) * 0.12, hi * 0.004)
        return (lo - pad)...(hi + pad)
    }

    /// The period, but never past today.
    private var xDomain: ClosedRange<Date> {
        let days = series.prices.map(\.date) + series.trades.map(\.date)
        let today = DateText.iso(Date())
        let lo = (period.from ?? days.min()).flatMap(DateText.parseISODay) ?? Date()
        let hi = max(min(period.to ?? today, today), days.max() ?? today)
        return lo...max(DateText.parseISODay(hi) ?? lo, lo.addingTimeInterval(86_400))
    }

    private static func dateFormat(_ domain: ClosedRange<Date>) -> Date.FormatStyle {
        let days = domain.upperBound.timeIntervalSince(domain.lowerBound) / 86_400
        if days > 400 { return .dateTime.month(.abbreviated).year(.twoDigits) }
        return days > 100 ? .dateTime.month(.abbreviated) : .dateTime.day().month(.abbreviated)
    }

    private var summary: String {
        let shown = series.prices(in: currency)
        guard let first = shown.first, let last = shown.last else { return String(localized: "Käufe und Verkäufe ohne Kursverlauf") }
        return String(localized: "Kurs von \(PriceSeries.format(first.priceMicros, currency)) am \(DateText.medium(first.date)) auf \(PriceSeries.format(last.priceMicros, currency)) am \(DateText.medium(last.date))")
    }
}

/// The line and the dot at the day under the pointer, drawn over the finished chart.
private struct PriceHoverMarker: View {
    let hover: PriceChartHover
    let prices: [SecurityPricePoint]
    let proxy: ChartProxy
    let plot: CGRect

    var body: some View {
        if let hovered = hover.day, let day = DateText.parseISODay(hovered), let x = proxy.position(forX: day) {
            Theme.tertiary.frame(width: 1, height: plot.height).position(x: plot.minX + x, y: plot.midY)
            if let p = prices.first(where: { $0.date == hovered }), let y = proxy.position(forY: Double(p.priceMicros) / 1_000_000) {
                Circle().fill(Theme.accent).frame(width: 8, height: 8).position(x: plot.minX + x, y: plot.minY + y)
            }
        }
    }
}
