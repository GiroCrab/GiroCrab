import SwiftUI
#if os(macOS)
import AppKit
#endif

/// Shared band behind headings, charts and figures; the filter row, cash flow and budgets below the booking
/// list's band are not on it. A dark band gets light text and a white chart. Design page: `docs/BUCHUNGSLISTE_UI.md`.
enum HeaderBand {
    static let darkCardVeil = 0.07
    static let controlInk = ThemeShade(light: "#1E3A8A", dark: "#D6E4FF")

    static func appearance(surfaceScheme: HeaderBandScheme, style: HeaderBandEmphasis, scheme: ColorScheme,
                           contrast: ColorSchemeContrast) -> (fill: String, tone: HeaderBandTone) {
        let shades = switch (surfaceScheme, style) {
        case (.slate, .accent): ThemeShade(light: "#365686", dark: "#34639F", darkHighContrast: "#395387")
        case (.graphite, .accent): ThemeShade(light: "#494641", dark: "#626262", darkHighContrast: "#505050")
        case (.slate, .subdued): ThemeShade(light: "#E4EEFC", dark: "#172746")
        case (.graphite, .subdued): ThemeShade(light: "#F3EFEA", dark: "#252321")
        }
        let increased = contrast == .increased
        let source = scheme == .light ? shades.light : (increased ? shades.darkHighContrast ?? shades.dark : shades.dark)
        let tone: HeaderBandTone = switch (scheme, style) {
        case (.dark, .accent): .darkAccent
        case (.light, .subdued): .light
        default: .dark
        }
        let fill = ReadableColor.bandFill(hex: source, tone: tone, minContrast: increased ? 5.5 : 4.5)
        return (fill, tone)
    }

    /// What a chart is drawn on: the band's fill on the band, the card elsewhere.
    static func chartSurface(fill: Color?) -> Color {
        fill ?? Theme.card
    }
}

#if os(macOS)
/// Where the header band lies in the main window (window content coordinates, top-left origin),
/// so a menu opened over it can be told from the app's other menus (`MenuAppearanceFollowsWindow`).
@MainActor enum HeaderBandFrames {
    static var frames: [UUID: CGRect] = [:]
    static func contains(_ point: CGPoint) -> Bool { frames.values.contains { $0.contains(point) } }
}
#endif

enum HeaderBandTone: Sendable {
    case dark, light, darkAccent

    var isDark: Bool { self != .light }

    func ink(for shade: ThemeShade) -> String {
        if self == .darkAccent {
            // Light inks keep their meaning on the brighter accent band and its translucent cards.
            switch shade {
            case Theme.secondarySpec: return "#F3F6FB"
            case Theme.tertiarySpec, Theme.loanSpec: return "#EEF3FC"
            case Theme.inflowSpec: return "#D7F9E8"
            case Theme.negativeSpec: return "#FFECEC"
            case Theme.warningSpec: return "#FFF4CB"
            case HeaderBand.controlInk: return "#EAF1FF"
            default: break
            }
        }
        return isDark ? shade.darkHighContrast ?? shade.dark : shade.lightHighContrast ?? shade.light
    }
}

/// Text colours that reach 4.5:1 on the header band and are the plain theme colours elsewhere:
/// on the band the theme's increased-contrast variants (`ReadableColor.bandTexts`, which
/// `bandFill` keeps readable), outside it `Theme.secondary` / `.tertiary` / `.inflow` as before.
struct BandText: ShapeStyle {
    let spec: ThemeShade
    /// On the band this colour instead (a status colour that cannot reach 4.5:1 there).
    var bandSpec: ThemeShade? = nil
    var offBandColor: Color? = nil

    static let text = BandText(spec: Theme.textSpec)
    static let negative = BandText(spec: Theme.negativeSpec)
    static let loan = BandText(spec: Theme.loanSpec)
    static let warning = BandText(spec: Theme.warningSpec)
    static let control = BandText(spec: HeaderBand.controlInk, offBandColor: Theme.accent)
    static let secondary = BandText(spec: Theme.secondarySpec)
    static let tertiary = BandText(spec: Theme.tertiarySpec)
    static let inflow = BandText(spec: Theme.inflowSpec)

    static func amount(_ cents: Int64) -> BandText {
        if cents == 0 { return .text }
        return cents < 0 ? .negative : .inflow
    }

    func resolve(in environment: EnvironmentValues) -> Color {
        guard let tone = environment.headerBandTone else { return offBandColor ?? spec.color }
        return Color(hex: tone.ink(for: bandSpec ?? spec))
    }
}

/// Puts content on the header band: its background, and on a dark band the dark theme colours
/// and the white chart (`onHeaderBand`). `bleed` widens the background past the content's padding,
/// so the band under the scrolling cards lines up with the pinned header above them.
struct HeaderBandStyle: ViewModifier {
    @Environment(\.colorScheme) private var outside
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.surfaceScheme) private var surfaceScheme
    @Environment(\.headerStyle) private var style
    @State private var frameID = UUID()
    var horizontalBleed: CGFloat = 0
    var topBleed: CGFloat = 0

    func body(content: Content) -> some View {
        let (fill, bandTone) = HeaderBand.appearance(surfaceScheme: surfaceScheme, style: style, scheme: outside,
                                                     contrast: contrast)
        let dark = bandTone.isDark
        content
            .environment(\.colorScheme, dark ? .dark : .light)
            .environment(\.headerBandTone, bandTone)
            .environment(\.onHeaderBand, dark)
            .environment(\.schemeOutsideHeaderBand, outside)
            .environment(\.headerBandFill, Color(hex: fill))
            .background(Color(hex: fill)
                .padding(.horizontal, -horizontalBleed).padding(.top, -topBleed))
            #if os(macOS)
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: {
                HeaderBandFrames.frames[frameID] = $0 == .zero ? nil : $0
            }
            .onDisappear { HeaderBandFrames.frames[frameID] = nil }
            #endif
    }
}

extension View {
    func headerBand(horizontalBleed: CGFloat = 0, topBleed: CGFloat = 0) -> some View {
        modifier(HeaderBandStyle(horizontalBleed: horizontalBleed, topBleed: topBleed))
    }
}

/// A card on the band that keeps the colours around the band (the demo notice): an opaque
/// card fill under its own tint, and the scheme outside the band.
struct OffBandCard: ViewModifier {
    @Environment(\.schemeOutsideHeaderBand) private var outside
    var cornerRadius: CGFloat = 12

    @ViewBuilder func body(content: Content) -> some View {
        if let outside {
            content
                .background(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous).fill(Theme.card))
                .environment(\.colorScheme, outside)
                .environment(\.onHeaderBand, false)
                .environment(\.headerBandTone, nil)
                .environment(\.headerBandFill, nil)
        } else {
            content
        }
    }
}

/// Surface of a card or tile: the opaque card with its hairline off the band; on the header band a
/// soft veil of the band's own tone, so the band's colour shows through (an opaque card turns into a
/// hard dark box on a dark band).
struct BandCardSurface: ViewModifier {
    @Environment(\.headerBandTone) private var tone
    var cornerRadius: CGFloat = 12

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        switch tone {
        case .dark, .darkAccent:
            content
                .background(shape.fill(Color.white.opacity(HeaderBand.darkCardVeil)))
                .overlay(shape.strokeBorder(Color.white.opacity(0.12), lineWidth: 1))
        case .light:
            content
                .background(shape.fill(Color.white.opacity(0.45)))
                .overlay(shape.strokeBorder(Color.black.opacity(0.07), lineWidth: 1))
        case nil:
            content
                .background(shape.fill(Theme.card))
                .overlay(shape.strokeBorder(Theme.border, lineWidth: 1))
        }
    }
}

extension View {
    func bandCardSurface(cornerRadius: CGFloat = 12) -> some View {
        modifier(BandCardSurface(cornerRadius: cornerRadius))
    }
}

#if os(macOS)
/// A pop-up or context menu opened over the header band takes the appearance of its window;
/// it would otherwise be drawn in the band's scheme (near black over a light window). Menus
/// elsewhere in the app, and the menu bar, are left alone.
enum MenuAppearanceFollowsWindow {
    @MainActor private static var installed = false

    @MainActor static func install() {
        guard !installed else { return }
        installed = true
        NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: .main) { note in
            MainActor.assumeIsolated {
                // menu-bar menus (supermenu = main menu) keep the system's
                guard let menu = note.object as? NSMenu, menu !== NSApp.mainMenu, menu.supermenu == nil,
                      let window = NSApp.keyWindow, let content = window.contentView else { return }
                // the pointer in window content coordinates with a top-left origin, like SwiftUI's `.global`
                let p = content.convert(window.mouseLocationOutsideOfEventStream, from: nil)
                let point = CGPoint(x: p.x, y: content.isFlipped ? p.y : content.bounds.height - p.y)
                guard HeaderBandFrames.contains(point) else { return }
                menu.appearance = window.effectiveAppearance
            }
        }
    }
}
#endif
