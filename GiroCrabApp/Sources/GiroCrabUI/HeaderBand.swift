import SwiftUI
#if os(macOS)
import AppKit
#endif

/// Colour of the booking list's header band on the Mac (title, balance chart, figures;
/// the filter row, cash flow and budgets below are not on it): the colour style's band by default (`AppSurfaceStyle`, light in light
/// mode, dark in dark mode), or a colour the user picks with the palette button in the chart row.
/// A dark band gets light text and a white chart; a light band keeps the normal colours. Design page: `docs/BUCHUNGSLISTE_UI.md`.
enum HeaderBand {
    static let defaultsKey = "list.headerBandColor"

    /// Suggestions in the picker; "" is the colour style's band.
    static let presets: [(name: LocalizedStringKey, hex: String)] = [
        ("Standard", ""),
        ("Schieferblau", "#52627A"),
        ("Anthrazit", "#3F4651"),
        ("Petrol", "#2F6670"),
        ("Tannengrün", "#3E6152"),
        ("Aubergine", "#5B4A6B"),
        ("Hellgrau", "#DDE1E6"),
    ]

    /// White text reads on the band (WCAG relative luminance below 0.18 ≈ contrast ≥ 4.5 with white).
    /// The style's band ("") is dark exactly in dark mode.
    static func isDark(hex: String, scheme: ColorScheme) -> Bool {
        hex.isEmpty ? scheme == .dark : ReadableColor.luminance(hex: hex) < 0.18
    }

    /// The band's fill: the chosen colour, moved just enough that all band text reaches 4.5:1
    /// (`ReadableColor.bandFill`).
    static func color(hex: String, style: AppSurfaceStyle) -> Color {
        hex.isEmpty ? Theme.surfaces(style).headerBandFill
            : Color(hex: ReadableColor.bandFill(hex: hex, darkBand: isDark(hex: hex, scheme: .light)))
    }

    /// What a chart is drawn on: the band's fill on the band, the card elsewhere.
    static func chartSurface(tone: HeaderBandTone?, hex: String, style: AppSurfaceStyle) -> Color {
        tone == nil ? Theme.card : color(hex: hex, style: style)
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

enum HeaderBandTone: Sendable { case dark, light }

/// Text colours that reach 4.5:1 on the header band and are the plain theme colours elsewhere:
/// on the band the theme's increased-contrast variants (`ReadableColor.bandTexts`, which
/// `bandFill` keeps readable), outside it `Theme.secondary` / `.tertiary` / `.inflow` as before.
struct BandText: ShapeStyle {
    let spec: ThemeShade
    /// On the band this colour instead (a status colour that cannot reach 4.5:1 there).
    var bandSpec: ThemeShade? = nil

    static let secondary = BandText(spec: Theme.secondarySpec)
    static let tertiary = BandText(spec: Theme.tertiarySpec)
    static let inflow = BandText(spec: Theme.inflowSpec)

    func resolve(in environment: EnvironmentValues) -> Color {
        let band = bandSpec ?? spec
        switch environment.headerBandTone {
        case .dark: return Color(hex: band.darkHighContrast ?? band.dark)
        case .light: return Color(hex: band.lightHighContrast ?? band.light)
        case nil: return spec.color
        }
    }
}

/// Puts content on the header band: its background, and on a dark band the dark theme colours
/// and the white chart (`onHeaderBand`). `bleed` widens the background past the content's padding,
/// so the band under the scrolling cards lines up with the pinned header above them.
struct HeaderBandStyle: ViewModifier {
    @AppStorage(HeaderBand.defaultsKey) private var hex = ""
    @Environment(\.colorScheme) private var outside
    @Environment(\.surfaceStyle) private var style
    /// A hidden header leaves no coloured area behind (`HiddenHeaderStyle`).
    @AppStorage(ViewLayout.compactHeaderKey) private var off = false
    @State private var frameID = UUID()
    var horizontalBleed: CGFloat = 0
    var topBleed: CGFloat = 0

    func body(content: Content) -> some View {
        let dark = !off && HeaderBand.isDark(hex: hex, scheme: outside)
        content
            .environment(\.colorScheme, off ? outside : dark ? .dark : .light)
            .environment(\.headerBandTone, off ? nil : dark ? .dark : .light)
            .environment(\.onHeaderBand, dark)
            .environment(\.schemeOutsideHeaderBand, off ? nil : outside)
            .background((off ? Color.clear : HeaderBand.color(hex: hex, style: style))
                .padding(.horizontal, -horizontalBleed).padding(.top, -topBleed))
            #if os(macOS)
            .onGeometryChange(for: CGRect.self) { [off] in off ? .zero : $0.frame(in: .global) } action: {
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

/// Palette button at the end of the chart row: opens the band colour picker.
struct HeaderBandColorButton: View {
    @State private var showsPicker = false

    var body: some View {
        Button { showsPicker = true } label: {
            // in colour, so it stands out on any band colour
            Image(systemName: "paintpalette.fill")
                .symbolRenderingMode(.multicolor)
                .appFont(.callout)
        }
        .buttonStyle(.borderless)
        .help("Farbe des Kopfbereichs")
        .accessibilityLabel("Farbe des Kopfbereichs")
        .capturablePopover(isPresented: $showsPicker, arrowEdge: .bottom) {
            // keeps the app's scheme while the band's flips (`schemeOutsideHeaderBand`), so the
            // colour well stays tied to the colour panel
            HeaderBandColorPicker()
        }
    }
}

private struct HeaderBandColorPicker: View {
    @AppStorage(HeaderBand.defaultsKey) private var hex = ""
    @Environment(\.colorScheme) private var scheme
    @Environment(\.surfaceStyle) private var style
    /// The colour well's own colour. Only it writes the setting; it is never fed back from the
    /// rounded `#RRGGBB`, which would move the colour panel while the user drags.
    @State private var picked: Color = .clear

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Farbe des Kopfbereichs").appFont(.headline)
            HStack(spacing: 8) {
                ForEach(HeaderBand.presets, id: \.hex) { preset in
                    Button {
                        hex = preset.hex
                        picked = HeaderBand.color(hex: preset.hex, style: style)
                    } label: {
                        Circle()
                            .fill(HeaderBand.color(hex: preset.hex, style: style))
                            .frame(width: 22, height: 22)
                            .overlay(Circle().strokeBorder(Theme.border))
                            .overlay {
                                if preset.hex == hex {
                                    Image(systemName: "checkmark")
                                        .appFont(.caption2, weight: .bold)
                                        .foregroundStyle(HeaderBand.isDark(hex: preset.hex, scheme: scheme) ? .white : Theme.text)
                                }
                            }
                    }
                    .buttonStyle(.plain)
                    .help(preset.name)
                    .accessibilityLabel(preset.name)
                }
            }
            ColorPicker("Eigene Farbe", selection: $picked, supportsOpacity: false)
                .appFont(.callout)
                .onChange(of: picked) { _, color in
                    // opening the popover or a preset sets `picked` too: only the user's own pick is stored
                    guard color != HeaderBand.color(hex: hex, style: style), let h = color.hexRGB else { return }
                    hex = h
                }
            Text("Bei hellen Farben wird die Schrift dunkel.")
                .appFont(.caption)
                .foregroundStyle(Theme.secondary)
        }
        .padding(14)
        .frame(width: 260, alignment: .leading)
        .onAppear { picked = HeaderBand.color(hex: hex, style: style) }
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
        case .dark:
            content
                .background(shape.fill(Color.white.opacity(0.07)))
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
