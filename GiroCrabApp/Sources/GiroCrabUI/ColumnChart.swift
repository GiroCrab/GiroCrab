import Charts
import SwiftUI
import GiroCrabCore

/// One look for column charts (DESIGN.md › Säulendiagramme), taken from the distributions
/// (`DistributionChart`): solid colours, scale on the right, legend above, the amount over a column where all fit.
/// A chart that deviates says why at its use.
enum ColumnChart {
    /// Share of its period a column (or a pair of columns) takes.
    static let widthRatio = 0.66
    /// Only the free end of a column is rounded, never its base.
    static let cornerRadius: CGFloat = 3
    /// The other columns while one is pointed at.
    static let faded = 0.4
    /// Room above the highest column for its amount.
    static let sumRoom: CGFloat = 18

    /// The least height with room for two lines below the columns; less leaves out „laufend“.
    static func leastHeight(_ textScale: CGFloat) -> CGFloat { 56 + 28 * textScale }

    /// The height on the iPhone and iPad. `least` is meant for the standard text size: larger names (two lines and the gap above
    /// them) come on top, so that the columns keep their height.
    static func height(area: CGFloat, least: CGFloat, textScale: CGFloat) -> CGFloat {
        max(area, leastHeight(textScale), least > 0 ? least + 35 * max(0, textScale - 1) : 0)
    }

    /// Whether amounts above the columns, and with `sides` 2 also below them, leave the columns enough height beside two lines of names.
    static func hasRoomForSums(height: CGFloat, sides: CGFloat, textScale: CGFloat) -> Bool {
        height - (28 + sides * sumRoom) * textScale >= 38
    }

    /// A whole column, also a stacked one: its pieces are cut out of it, so the last one is rounded however thin it is.
    static func shape(isBelowZero: Bool = false) -> UnevenRoundedRectangle {
        UnevenRoundedRectangle(topLeadingRadius: isBelowZero ? 0 : cornerRadius, bottomLeadingRadius: isBelowZero ? cornerRadius : 0,
                               bottomTrailingRadius: isBelowZero ? cornerRadius : 0, topTrailingRadius: isBelowZero ? 0 : cornerRadius)
    }

    /// Width of one of `count` periods in a chart of this width.
    static func slot(_ count: Int, width: CGFloat, textScale: CGFloat) -> CGFloat {
        DistributionChart.plotWidth(width, textScale: textScale) / CGFloat(max(count, 1))
    }

    /// Room for the name of a period.
    static func nameRoom(_ textScale: CGFloat) -> CGFloat { 44 * textScale }

    /// Many periods: only every n-th name, so that they fit side by side. Counted from the newest one, which always has its name;
    /// none that the left edge would cut off.
    static func labelled<Period>(_ periods: [Period], slot: CGFloat, textScale: CGFloat) -> [Period] {
        let room = nameRoom(textScale), last = periods.count - 1
        let every = max(1, Int((room / max(slot, 1)).rounded(.up)))
        return periods.enumerated().filter { i, _ in
            (last - i).isMultiple(of: every) && (every == 1 || i == last || (CGFloat(i) + 0.5) * slot >= room / 2)
        }.map(\.element)
    }

    /// The first period of a year.
    struct YearStart: Equatable {
        let key: String
        /// Not every year may have room for its number.
        let isNamed: Bool
    }

    /// Months or quarters over several years whose names do not all fit: where the years begin, instead of every n-th name.
    /// `keys` begin with the year ("2026-03"). Empty: fewer than two years begin, the names say more.
    static func yearStarts(_ keys: [String], slot: CGFloat, textScale: CGFloat) -> [YearStart] {
        guard slot < nameRoom(textScale) else { return [] }
        let starts = keys.indices.filter { i in
            keys[i].count > 4 && (i > 0 ? keys[i].prefix(4) != keys[i - 1].prefix(4) : keys[i].hasSuffix("-01") || keys[i].hasSuffix("-Q1"))
        }
        guard starts.count > 1 else { return [] }
        let room = CGFloat(starts[1] - starts[0]) * slot
        let every = max(1, Int((36 * textScale / max(room, 1)).rounded(.up)))
        return starts.enumerated().map { i, start in YearStart(key: keys[start], isNamed: (starts.count - 1 - i).isMultiple(of: every)) }
    }

    /// The amounts at the scale where the usual ones (up to five) would run into each other (large text, little height): 0 and a
    /// round one near the end of the longest column. `sums`: the height the amounts at the columns take. nil: enough room.
    static func fewAmounts(from least: Double, to most: Double, height: CGFloat, sums: CGFloat, textScale: CGFloat) -> [Double]? {
        guard (height - 28 * textScale - sums) / (14 * textScale) < 4 else { return nil }
        let end = most >= -least ? most : least
        return abs(end) < 1 ? [0] : [0, end < 0 ? -roundBelow(-end) : roundBelow(end)]
    }

    /// 4.321 → 4.000, 1.730 → 1.500, 1,73 → 1 (the scale has no cents)
    private static func roundBelow(_ value: Double) -> Double {
        let unit = pow(10, floor(log10(value))), digits = value / unit
        return (unit > 1 && digits >= 1.5 && digits < 2 ? 1.5 : floor(digits)) * unit
    }

    /// Whether the widest of the amounts fits into `room`. All or none: a few amounts would look like the only ones.
    static func showsSums(_ cents: [Int64], currency: String, room: CGFloat, textScale: CGFloat) -> Bool {
        let widest = cents.map { DistributionChart.whole($0, currency).reduce(CGFloat(0)) { $0 + ($1.isPunctuation || $1.isWhitespace ? 3 : 6.5) } }.max() ?? 0
        return room >= (widest + 4) * textScale
    }
}

/// The amount over a column.
struct ColumnSum: View {
    let cents: Int64
    let currency: String
    var isFaded = false

    var body: some View {
        Text(DistributionChart.whole(cents, currency)).sensitive(.amounts)
            .appFont(.caption2, weight: .semibold, monospacedDigit: true)
            .foregroundStyle(isFaded ? Theme.tertiary : Theme.text)
            .fixedSize()
    }
}

/// The period under a column; the running one says that it is not over. Not „bis heute“: bookings dated later in it count too.
struct ColumnLabel: View {
    let title: String
    var isRunning = false

    var body: some View {
        VStack(spacing: 0) {
            Text(verbatim: title).foregroundStyle(Theme.secondary)
            if isRunning { Text("laufend").foregroundStyle(Theme.tertiary) }
        }
        .appFont(.caption2)
        .fixedSize()
    }
}

/// What a colour stands for.
struct ColumnLegendItem<Name: View>: View {
    let color: Color
    @ViewBuilder var name: Name

    var body: some View {
        HStack(spacing: 5) {
            Circle().fill(color).frame(width: 8, height: 8).accessibilityHidden(true)
            name
        }
        .appFont(.caption)
        .lineLimit(1)
    }
}

/// The height of a column chart without its legend. On the iPhone and iPad it grows with the text, so that the names below do
/// not take the place of the columns; on the Mac the window decides (`ChartArea`).
private struct ColumnChartHeight: ViewModifier {
    let least: CGFloat
    @Environment(\.chartAreaHeight) private var chartAreaHeight
    @ScaledMetric(relativeTo: .caption2) private var textScale = 1.0

    func body(content: Content) -> some View {
        #if os(iOS)
        content.frame(height: ColumnChart.height(area: chartAreaHeight, least: least, textScale: textScale))
        #else
        content.frame(height: max(chartAreaHeight, least))
        #endif
    }
}

extension View {
    /// `least`: for a chart that scrolls with the list and does not have to leave it room.
    func columnChartHeight(least: CGFloat = 0) -> some View { modifier(ColumnChartHeight(least: least)) }

    /// The look of a card at the pointer.
    func hoverCard() -> some View {
        padding(.horizontal, 8).padding(.vertical, 6)
            .background(Theme.card, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(Theme.border, lineWidth: 1))
            .shadow(color: .black.opacity(0.12), radius: 5, y: 2)
    }
}
