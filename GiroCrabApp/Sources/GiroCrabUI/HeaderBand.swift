import SwiftUI
#if os(macOS)
import AppKit
#endif

/// Colour of the booking list's header band on the Mac (title, balance chart, figures, filters,
/// cash flow and budgets): slate by default, or a colour the user picks with the palette button
/// in the chart row. A dark band gets light text and a white chart; a light band keeps the
/// normal colours. Design page: `docs/BUCHUNGSLISTE_UI.md`.
enum HeaderBand {
    static let defaultsKey = "list.headerBandColor"

    /// Suggestions in the picker; "" is the default slate.
    static let presets: [(name: LocalizedStringKey, hex: String)] = [
        ("Schieferblau", ""),
        ("Anthrazit", "#3F4651"),
        ("Petrol", "#2F6670"),
        ("Tannengrün", "#3E6152"),
        ("Aubergine", "#5B4A6B"),
        ("Hellgrau", "#DDE1E6"),
    ]

    /// White text reads on the band (WCAG relative luminance below 0.18 ≈ contrast ≥ 4.5 with white).
    static func isDark(hex: String) -> Bool {
        hex.isEmpty || ReadableColor.luminance(hex: hex) < 0.18
    }

    static func color(hex: String) -> Color {
        hex.isEmpty ? Theme.headerBand : Color(hex: hex)
    }
}

/// Puts content on the header band: its background, and on a dark band the dark theme colours
/// and the white chart (`onHeaderBand`). `bleed` widens the background past the content's padding,
/// so the band under the scrolling cards lines up with the pinned header above them.
struct HeaderBandStyle: ViewModifier {
    @AppStorage(HeaderBand.defaultsKey) private var hex = ""
    @Environment(\.colorScheme) private var outside
    var horizontalBleed: CGFloat = 0
    var topBleed: CGFloat = 0

    func body(content: Content) -> some View {
        let dark = HeaderBand.isDark(hex: hex)
        content
            .environment(\.colorScheme, dark ? .dark : .light)
            .environment(\.onHeaderBand, dark)
            .environment(\.schemeOutsideHeaderBand, outside)
            .background(HeaderBand.color(hex: hex).padding(.horizontal, -horizontalBleed).padding(.top, -topBleed))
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
                        picked = HeaderBand.color(hex: preset.hex)
                    } label: {
                        Circle()
                            .fill(HeaderBand.color(hex: preset.hex))
                            .frame(width: 22, height: 22)
                            .overlay(Circle().strokeBorder(Theme.border))
                            .overlay {
                                if preset.hex == hex {
                                    Image(systemName: "checkmark")
                                        .appFont(.caption2, weight: .bold)
                                        .foregroundStyle(HeaderBand.isDark(hex: preset.hex) ? .white : Theme.text)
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
                    guard color != HeaderBand.color(hex: hex), let h = color.hexRGB else { return }
                    hex = h
                }
            Text("Bei hellen Farben wird die Schrift dunkel.")
                .appFont(.caption)
                .foregroundStyle(Theme.secondary)
        }
        .padding(14)
        .frame(width: 260, alignment: .leading)
        .onAppear { picked = HeaderBand.color(hex: hex) }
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
        } else {
            content
        }
    }
}

#if os(macOS)
/// Pop-up and context menus take the appearance of their window. A menu opened from the dark
/// header band would otherwise be drawn in the band's dark scheme (near black over a light window).
enum MenuAppearanceFollowsWindow {
    @MainActor private static var installed = false

    @MainActor static func install() {
        guard !installed else { return }
        installed = true
        NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: .main) { note in
            MainActor.assumeIsolated {
                // menu-bar menus (supermenu = main menu) keep the system's
                guard let menu = note.object as? NSMenu, menu !== NSApp.mainMenu, menu.supermenu == nil else { return }
                menu.appearance = NSApp.keyWindow?.effectiveAppearance ?? NSApp.effectiveAppearance
            }
        }
    }
}
#endif
