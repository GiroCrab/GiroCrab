import SwiftUI
import GiroCrabCore

/// How a not yet booked ("vorgemerkt") row looks (`docs/BUCHUNGSLISTE_UI.md`, „Vorgemerkte Zeilen“): every text in one
/// ink, every tile in one neutral tint, and a veil in the row colour over all of it but "Vorgemerkt".
/// The selected row looks like any other selected row.
struct PendingRow: ViewModifier {
    let booking: Booking
    /// What lies behind the row.
    let ground: Color
    @Environment(AppModel.self) private var model
    @Environment(\.colorScheme) private var scheme
    @Environment(\.colorSchemeContrast) private var contrast

    func body(content: Content) -> some View {
        // Reads the selection only in a pending row: a click must not invalidate the others on the iPhone.
        let pending = booking.isPending && !model.selectedBookingIDs.contains(booking.id)
        content
            .environment(\.onPendingRow, pending)
            .overlayPreferenceValue(PendingLabelBounds.self) { label in
                if pending {
                    GeometryReader { row in
                        Path { path in
                            path.addRect(CGRect(origin: .zero, size: row.size))
                            if let label { path.addRect(row[label]) }
                        }
                        .fill(ground.opacity(Self.veil(dark: scheme == .dark, highContrast: contrast == .increased)),
                              style: FillStyle(eoFill: true))
                    }
                    .allowsHitTesting(false)
                    .accessibilityHidden(true)
                }
            }
    }

    /// Fill of chips and logo tiles, the same as a booked row's tags.
    static let tile = Theme.neutralTint

    /// Everything a row can lie on.
    static let grounds: [ThemeShade] = {
        #if os(macOS)
        AppSurfaceStyle.allCases.map(Theme.surfaces).flatMap { [$0.row, $0.bookingAlternate] }
        #else
        // the system background, also the raised one of an iPad sheet
        [ThemeShade(light: "#FFFFFF", dark: "#000000"), ThemeShade(light: "#FFFFFF", dark: "#1C1C1E", darkHighContrast: "#242426")]
        #endif
    }()

    /// Opacity of the veil: as strong as the text on a tile allows (4.5:1, with increased contrast 7:1).
    static func veil(dark: Bool, highContrast: Bool) -> Double { veils[(dark ? 1 : 0) + (highContrast ? 2 : 0)] }

    // one value per appearance, in the order of `ThemeShade.variants`
    private static let veils: [Double] = Theme.textSpec.variants.enumerated().map { index, ink in
        stride(from: 0.9, to: 0, by: -0.005).first { opacity in
            grounds.allSatisfy { shade in
                let ground = shade.variants[index].hex
                func seen(_ hex: String) -> String { ReadableColor.mix(hex, ground, opacity) }
                let tile = ReadableColor.mix(ground, Theme.neutralTintHex, Theme.neutralTintShare)
                return ReadableColor.contrast(seen(ink.hex), seen(tile)) >= (index > 1 ? 7 : 4.5)
            }
        } ?? 0
    }
}

extension EnvironmentValues {
    /// The view is part of a pending booking row that is not selected.
    @Entry var onPendingRow = false
}

/// A colour of a booking row that gives way to the pending row's ink, or to `pending`.
struct RowTint: ShapeStyle {
    let booked: Color
    let pending: Color

    init(_ booked: Color, pending: Color = Theme.text) {
        self.booked = booked
        self.pending = pending
    }

    func resolve(in environment: EnvironmentValues) -> Color { environment.onPendingRow ? pending : booked }
}

/// Where "Vorgemerkt" stands: the veil leaves it out.
private struct PendingLabelBounds: PreferenceKey {
    static let defaultValue: Anchor<CGRect>? = nil
    static func reduce(value: inout Anchor<CGRect>?, nextValue: () -> Anchor<CGRect>?) { value = value ?? nextValue() }
}

/// "Vorgemerkt" in words under the amount. Where the clock does not fit beside it, the clock goes;
/// the word is never cut off.
struct PendingLabel: View {
    @Environment(\.onSelectedBookingRow) private var onSelection
    @Environment(\.listSelectionPalette) private var palette

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 3) {
                Image(systemName: "clock").accessibilityHidden(true)
                word
            }
            word
        }
        .appFont(.caption, weight: .medium)
        .foregroundStyle(onSelection ? palette.readable(hex: Theme.warningSpec.light) : Theme.warning)
        .help("Vorgemerkt – noch nicht gebucht")
        .anchorPreference(key: PendingLabelBounds.self, value: .bounds) { $0 }
    }

    private var word: some View { Text("Vorgemerkt").lineLimit(1).fixedSize() }
}
