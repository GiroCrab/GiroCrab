import SwiftUI

/// Small preview of the colour style in Einstellungen › Darstellung › Farbstil (design page: `docs/KOPFBAND_UI.md`):
/// the sidebar with a selected entry, the header band, a day band and two booking rows on the surfaces of the chosen style. The band uses
/// `HeaderBand.appearance` and the rows `Theme.surfaces`, as the real views do, so it follows light/dark and
/// increased contrast. Not a control: hidden from VoiceOver but for its label.
struct ColorLookPreview: View {
    let look: AppColorLook
    @Environment(\.colorScheme) private var appearance
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.textScale) private var scale

    /// The booking list draws the stronger tint only on the Mac.
    private func alternateRow(_ surfaces: SurfacePalette) -> ThemeShade {
        #if os(macOS)
        surfaces.bookingAlternate
        #else
        surfaces.rowAlternate
        #endif
    }

    var body: some View {
        let band = HeaderBand.appearance(surfaceScheme: HeaderBandScheme(surfaceStyle: look.surface), style: look.emphasis,
                                         scheme: appearance, contrast: contrast)
        let surfaces = Theme.surfaces(look.surface)
        HStack(spacing: 0) {
            sidebar(surfaces)
            VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Beispielkonto").appFont(.caption)
                    .foregroundStyle(Color(hex: band.tone.ink(for: Theme.secondarySpec)))
                Text(Self.amount(1234.56)).appFont(.title3, weight: .semibold, monospacedDigit: true)
                    .foregroundStyle(Color(hex: band.tone.ink(for: Theme.textSpec)))
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12).padding(.vertical, 8)
            .background(Color(hex: band.fill))
            Text("Heute").appFont(.caption2, weight: .semibold)
                .foregroundStyle(Theme.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 12).padding(.vertical, 3)
                .background(surfaces.dayBand.color)
            row("Supermarkt", Self.amount(-23.40), fill: surfaces.row.color)
            row("Gehalt", Self.amount(2400, signed: true), fill: alternateRow(surfaces).color)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(Theme.border, lineWidth: 0.5))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text("Vorschau des Farbstils"))
        .accessibilityValue(Text(look.title))
        .accessibilityAddTraits(.isImage)
    }

    /// Example amounts in the user's number format, so header and rows agree in every language.
    private static func amount(_ value: Decimal, signed: Bool = false) -> String {
        value.formatted(.currency(code: "EUR").sign(strategy: signed ? .always(showZero: false) : .automatic))
    }

    private func sidebar(_ surfaces: SurfacePalette) -> some View {
        #if os(macOS)
        let selection = ListSelectionPalette.resolve(look, scheme: appearance, contrast: contrast)
        let ink = selection.primary
        #else
        let ink = Color.white
        #endif
        return VStack(alignment: .leading, spacing: 2) {
            ForEach([("Alle Konten", true), ("Girokonto", false), ("Depot", false)], id: \.0) { name, selected in
                Text(LocalizedStringKey(name)).appFont(.caption2).lineLimit(1)
                    .foregroundStyle(selected ? ink : Theme.text)
                    .padding(.horizontal, 6).padding(.vertical, 3)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background {
                        if selected {
                            #if os(macOS)
                            ListSelectionFill(palette: selection).clipShape(RoundedRectangle(cornerRadius: 4))
                            #else
                            RoundedRectangle(cornerRadius: 4).fill(surfaces.rowSelection.color)
                            #endif
                        }
                    }
            }
            Spacer(minLength: 0)
        }
        .padding(6)
        .frame(width: 92 * scale)
        .background(surfaces.sidebar.color)
        .overlay(alignment: .trailing) { Rectangle().fill(Theme.border).frame(width: 0.5) }
    }

    private func row(_ title: LocalizedStringKey, _ amount: String, fill: Color) -> some View {
        HStack {
            Text(title).appFont(.caption).foregroundStyle(Theme.text)
            Spacer()
            Text(amount).appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.text)
        }
        .padding(.horizontal, 12).padding(.vertical, 5)
        .background(fill)
    }
}
