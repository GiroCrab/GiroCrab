import SwiftUI

/// The history and head charts on the Mac (`docs/KOPFBAND_UI.md`): one height for every view, small
/// enough that band, chart and filter row never take more than half of the window.
enum ChartArea {
    static let fullHeight: CGFloat = 140
    static let minHeight: CGFloat = 44
    /// What shares the upper half with the chart: band, lines, type switch and filter row.
    static let reserved: CGFloat = 200

    static func height(windowHeight: CGFloat, textScale: CGFloat) -> CGFloat {
        max(minHeight, min(fullHeight, (windowHeight / 2 - reserved * textScale).rounded(.down)))
    }

    /// Whether the chart's smallest height still keeps the upper part within half the window; a window
    /// too low for that (small window, large text) shows no chart instead of a squeezed one.
    static func fits(windowHeight: CGFloat, textScale: CGFloat) -> Bool {
        windowHeight / 2 - reserved * textScale >= minHeight
    }

    /// Balance chart with larger axis labels on a compact width (#3955): half the window leaves too
    /// little for the curve and both amounts, and the header scrolls with the bookings anyway.
    static func balanceHeight(_ height: CGFloat, largerAxes: Bool, compact: Bool) -> CGFloat {
        largerAxes && compact ? 160 : height
    }
}

extension EnvironmentValues {
    @Entry var chartAreaHeight: CGFloat = ChartArea.fullHeight
    /// False on the Mac when the window is too low for a chart (`ChartArea.fits`).
    @Entry var chartAreaFits: Bool = true
}

/// Measures the window content once, for every chart below it.
struct ChartHeightFromWindow: ViewModifier {
    @Environment(\.textScale) private var textScale
    @State private var windowHeight: CGFloat = 0
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    @ScaledMetric(relativeTo: .body) private var mobileTextScale = 1.0
    #endif

    private var height: CGFloat {
        #if os(iOS)
        let maximum: CGFloat = sizeClass == .compact ? 92 : 130
        guard windowHeight > 0 else { return maximum }
        let remaining = (windowHeight / 2 - 150 * mobileTextScale).rounded(.down)
        return max(ChartArea.minHeight, min(maximum, remaining))
        #else
        windowHeight > 0
            ? ChartArea.height(windowHeight: windowHeight, textScale: textScale) : ChartArea.fullHeight
        #endif
    }

    private var fits: Bool {
        #if os(iOS)
        true
        #else
        windowHeight == 0 || ChartArea.fits(windowHeight: windowHeight, textScale: textScale)
        #endif
    }

    func body(content: Content) -> some View {
        content
            .environment(\.chartAreaHeight, height)
            .environment(\.chartAreaFits, fits)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { windowHeight = $0 }
    }
}
