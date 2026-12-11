import SwiftUI
import GiroCrabCore

/// A stretch of the depot value line with the same coverage: a new stretch starts where another depot
/// joins (or a gap in coverage ends), so the line breaks there and the jump is not drawn as growth.
struct DepotValueSegment: Equatable {
    var points: [DepotValuePoint]
    /// Not every depot had a value: the line is dashed and the sum is a partial one.
    var isPartial: Bool { points.first.map { $0.coveredDepots < $0.totalDepots } ?? false }
}

/// The value history of securities depots for the chart (`Vault.depotValueHistory`).
/// Pure: the period filter, the segments and the coverage note live here, so they are tested without a view.
enum DepotValueHistory {
    /// How far back the view asks the core; the period then cuts what it shows.
    static let lookbackDays: UInt32 = 3650

    /// The header chart of all `points` cut to `period` (ISO days, nil = open), or why there is none.
    static func chartContent(_ points: [DepotValuePoint], period: (from: String?, to: String?)) -> AssetValueChart.Content {
        if points.isEmpty {
            return .unavailable(String(localized: "Noch kein Verlauf: der Wert wird ab dem ersten Abruf festgehalten"))
        }
        return .depot(Self.points(points, from: period.from, to: period.to), from: period.from, to: period.to)
    }

    /// The points inside `from...to` (ISO dates, nil = open), oldest first.
    /// The core sends `YYYY-MM-DD`, so the comparison is a plain string comparison.
    static func points(_ all: [DepotValuePoint], from: String?, to: String?) -> [DepotValuePoint] {
        all.filter { point in
            (from.map { point.date >= $0 } ?? true) && (to.map { point.date <= $0 } ?? true)
        }
    }

    /// Splits the points wherever the number of covered depots changes.
    static func segments(_ points: [DepotValuePoint]) -> [DepotValueSegment] {
        var result: [DepotValueSegment] = []
        for point in points {
            if var last = result.last, last.points.last?.coveredDepots == point.coveredDepots,
               last.points.last?.totalDepots == point.totalDepots {
                last.points.append(point)
                result[result.count - 1] = last
            } else {
                result.append(DepotValueSegment(points: [point]))
            }
        }
        return result
    }

    /// Value series of other assets (Sachwerte) as chart points: full coverage, the leading days on which
    /// nothing was held yet (value 0) cut away, so the axis fits what is known.
    static func assetPoints(_ balances: [DailyBalance]) -> [DepotValuePoint] {
        Array(balances.drop(while: { $0.balanceCents == 0 }))
            .map { DepotValuePoint(date: $0.date, valueCents: $0.balanceCents, coveredDepots: 1, totalDepots: 1) }
    }

    /// What is drawn: equal values in a row collapse into the first of them (lossless for a step line),
    /// and a series still longer than `maxPoints` keeps the last point of each stretch (the first and
    /// the last point always stay, so the line reaches the last day even after an unchanged stretch).
    static func drawn(_ points: [DepotValuePoint], maxPoints: Int = 900) -> [DepotValuePoint] {
        var collapsed: [DepotValuePoint] = []
        for point in points {
            if let last = collapsed.last, last.valueCents == point.valueCents,
               last.coveredDepots == point.coveredDepots, last.totalDepots == point.totalDepots { continue }
            collapsed.append(point)
        }
        if let last = points.last, collapsed.last?.date != last.date { collapsed.append(last) }
        guard collapsed.count > maxPoints, maxPoints > 2 else { return collapsed }
        let step = Int((Double(collapsed.count) / Double(maxPoints)).rounded(.up))
        var thinned = [collapsed[0]]
        var i = step
        while i < collapsed.count - 1 { thinned.append(collapsed[i]); i += step }
        thinned.append(collapsed[collapsed.count - 1])
        return thinned
    }

    /// The one note under every depot value chart (depot view and Vermögen).
    static let footnote: LocalizedStringKey = "Wertänderung, keine Rendite: Käufe, Verkäufe und Übertragungen verändern den Wert."

    /// The value that holds on `day` (ISO): the last point up to it (the points are oldest first).
    static func value(on day: String, in points: [DepotValuePoint]) -> DepotValuePoint? {
        points.last { $0.date <= day }
    }

    struct Change: Equatable {
        let cents: Int64
        /// nil when the start value is not positive.
        let percent: Double?
    }

    /// The change since the first point of the period. Only between days with the same coverage: when
    /// another depot has joined, the difference is that depot's value, not a gain.
    static func change(of point: DepotValuePoint, since first: DepotValuePoint) -> Change? {
        guard point.coveredDepots == first.coveredDepots, point.totalDepots == first.totalDepots else { return nil }
        let cents = point.valueCents - first.valueCents
        return Change(cents: cents, percent: first.valueCents > 0 ? Double(cents) / Double(first.valueCents) * 100 : nil)
    }

    /// "Werte ab 19.07.2026" when the first value is clearly later than the start of the shown period
    /// (the left of the chart is empty then: before that day the value is unknown).
    static func startNote(_ points: [DepotValuePoint], from: String?) -> String? {
        guard let from, let first = points.first,
              let periodStart = DateText.parseISODay(from), let firstDay = DateText.parseISODay(first.date),
              firstDay.timeIntervalSince(periodStart) > 3 * 86_400 else { return nil }
        return String(localized: "Werte ab \(DateText.medium(first.date))")
    }

    /// The currency of a chart over depots in `currencies`: one depot's own, else EUR (the core sums
    /// only EUR depots, `Vault.depotValueHistory`).
    static func chartCurrency(_ currencies: [String]) -> String {
        if currencies.count == 1, let only = currencies.first, !only.isEmpty { return only }
        return "EUR"
    }

    /// "Ohne Depots in anderer Währung (1)" when a sum over several depots leaves some out.
    static func excludedNote(_ currencies: [String]) -> String? {
        guard currencies.count > 1 else { return nil }
        let other = currencies.filter { !$0.isEmpty && $0 != "EUR" }.count
        return other > 0 ? String(localized: "Ohne Depots in anderer Währung (\(other))") : nil
    }

    /// "Teilsumme · 2 von 3 Depots" when some day of the shown period is not fully covered
    /// (the lowest coverage in it), else nil.
    static func coverageNote(_ points: [DepotValuePoint]) -> String? {
        let partial = points.filter { $0.coveredDepots < $0.totalDepots }
        guard let worst = partial.min(by: { $0.coveredDepots < $1.coveredDepots }) else { return nil }
        return String(localized: "Teilsumme · \(Int(worst.coveredDepots)) von \(Int(worst.totalDepots)) Depots")
    }

    // MARK: change since the start of the period (the € / % switch)

    /// The change of every point since the first point of the period, in percent. A new stretch (another
    /// depot joins) continues from where the previous one ended, so a joining depot's value is no jump:
    /// the line shows how the value moved, never a return (purchases and transfers still move it).
    /// nil when a stretch starts at zero or below (no percentage can be taken from it).
    static func percentChange(_ points: [DepotValuePoint]) -> [Double]? {
        var result: [Double] = []
        var factor = 1.0
        for segment in segments(points) {
            guard let base = segment.points.first?.valueCents, base > 0 else { return nil }
            for point in segment.points {
                result.append((factor * Double(point.valueCents) / Double(base) - 1) * 100)
            }
            factor *= Double(segment.points.last?.valueCents ?? base) / Double(base)
        }
        return result
    }

    /// About `count` round values inside `lo...hi` for the value axis (1, 2, 2.5 or 5 times a power of ten).
    static func axisTicks(_ lo: Double, _ hi: Double, count: Int = 3) -> [Double] {
        guard hi > lo, count > 0 else { return [] }
        let raw = (hi - lo) / Double(count)
        let magnitude = pow(10, floor(log10(raw)))
        // a round step a little below the raw one is fine too: a range rather gets one line more than one
        let step = [1, 2, 2.5, 5, 10].map { $0 * magnitude }.first { $0 >= raw * 0.7 } ?? raw
        var ticks: [Double] = []
        var value = (lo / step).rounded(.up) * step
        while value <= hi + step * 1e-9 {
            ticks.append(abs(value) < step * 1e-9 ? 0 : value)
            value += step
        }
        return ticks
    }

    /// The change of `points[index]` since the first point as an amount, only while the coverage stays the
    /// same over the whole stretch: "1 of 2 depots" at both ends can be two different depots (one stopped,
    /// another joined), and their difference is no change of value.
    static func periodChange(_ points: [DepotValuePoint], upTo index: Int) -> Change? {
        guard points.indices.contains(index), let first = points.first else { return nil }
        let steady = points[...index].allSatisfy { $0.coveredDepots == first.coveredDepots && $0.totalDepots == first.totalDepots }
        return steady ? change(of: points[index], since: first) : nil
    }

    /// The percentages of the drawn points, taken from the complete series: thinning can drop the end of a
    /// stretch, and the next stretch must still continue from the real end (as the line above the chart does).
    static func percentChange(of drawn: [DepotValuePoint], in all: [DepotValuePoint]) -> [Double]? {
        guard let percents = percentChange(all) else { return nil }
        var byDate: [String: Double] = [:]
        for (point, percent) in zip(all, percents) { byDate[point.date] = percent }
        return drawn.map { byDate[$0.date] ?? 0 }
    }

    /// The chart y-value holding on `day` (ISO) from the full series (never thinned), in EUR or %.
    /// Falls back to EUR when `unit == .percent` cannot be computed (matching the axis).
    static func yValue(on day: String, in points: [DepotValuePoint], unit: ValueChartUnit) -> Double? {
        guard let index = points.lastIndex(where: { $0.date <= day }) else { return nil }
        if unit == .percent, let percents = percentChange(points) {
            return percents[index]
        }
        return Double(points[index].valueCents) / 100
    }

    /// Decimal places that tell neighbouring axis values apart (0 for whole steps, 1 for 2.5 or 0.5 …).
    static func axisDigits(_ ticks: [Double]) -> Int {
        guard ticks.count > 1 else { return 0 }
        let step = abs(ticks[1] - ticks[0])
        for digits in 0...3 {
            let scaled = step * pow(10, Double(digits))
            if abs(scaled - scaled.rounded()) < 1e-6 { return digits }
        }
        return 3
    }
}
