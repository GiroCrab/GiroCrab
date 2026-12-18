import SwiftUI

/// Accent and tinted background of a history chart, after the header band's colour scheme
/// and style (`docs/KOPFBAND_UI.md`). `subdued` stays quiet.
struct ChartColors: Equatable {
    let inkHex: String
    let surfaceHex: String
    let onInkHex: String
    let areaOpacity: Double

    var ink: Color { Color(hex: inkHex) }
    var surface: Color { Color(hex: surfaceHex) }
    /// Text on a capsule filled with `ink`.
    var onInk: Color { Color(hex: onInkHex) }
    var area: LinearGradient {
        LinearGradient(colors: [ink.opacity(areaOpacity), ink.opacity(areaOpacity / 6)], startPoint: .top, endPoint: .bottom)
    }

    static func appearance(surfaceScheme: HeaderBandScheme, style: HeaderBandEmphasis, scheme: ColorScheme) -> ChartColors {
        let (ink, surface) = switch (surfaceScheme, style) {
        case (.slate, .accent): (ThemeShade(light: "#2A4F93", dark: "#93BBF5"), ThemeShade(light: "#DCE5F6", dark: "#1C2F55"))
        case (.graphite, .accent): (ThemeShade(light: "#4F4942", dark: "#D2CBC0"), ThemeShade(light: "#E9E4DC", dark: "#33302C"))
        case (.slate, .subdued): (ThemeShade(light: "#4A6795", dark: "#839FC6"), ThemeShade(light: "#EEF2FA", dark: "#182237"))
        case (.graphite, .subdued): (ThemeShade(light: "#6B655D", dark: "#ABA49A"), ThemeShade(light: "#F4F2EE", dark: "#252422"))
        }
        let dark = scheme == .dark
        return ChartColors(inkHex: dark ? ink.dark : ink.light, surfaceHex: dark ? surface.dark : surface.light,
                           onInkHex: dark ? "#000000" : "#FFFFFF", areaOpacity: style == .accent ? 0.34 : 0.2)
    }
}

extension EnvironmentValues {
    /// Set inside `chartArea()`; nil: the chart keeps the system accent.
    @Entry var chartColors: ChartColors? = nil
}

private struct HeadDiagramStyle: ViewModifier {
    @Environment(\.colorScheme) private var scheme
    @Environment(\.surfaceScheme) private var surfaceScheme
    @Environment(\.headerStyle) private var style

    func body(content: Content) -> some View {
        content.environment(\.chartColors, ChartColors.appearance(surfaceScheme: surfaceScheme, style: style, scheme: scheme))
    }
}

private struct ChartAreaStyle: ViewModifier {
    @Environment(\.colorScheme) private var scheme
    @Environment(\.surfaceScheme) private var surfaceScheme
    @Environment(\.headerStyle) private var style

    func body(content: Content) -> some View {
        let colors = ChartColors.appearance(surfaceScheme: surfaceScheme, style: style, scheme: scheme)
        content
            .environment(\.chartColors, colors)
            .padding(8)
            .background(colors.surface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    }
}

extension View {
    /// A composition card as the head diagram: tinted like a chart area, its ring follows the chart height.
    func headDiagram() -> some View { modifier(HeadDiagramStyle()) }

    /// The tinted area of a history chart.
    func chartArea() -> some View { modifier(ChartAreaStyle()) }
}
