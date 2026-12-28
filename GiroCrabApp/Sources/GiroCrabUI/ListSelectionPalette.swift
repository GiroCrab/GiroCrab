import SwiftUI

/// One opaque selection for the Mac sidebar and booking list. Resolve against the
/// actual band (including its contrast correction), not just the system appearance:
/// even a light window can have a dark accent band.
struct ListSelectionPalette: Equatable {
    let fill, primary, secondary, marker, tagFill, positive: Color
    private let background: String
    private let lightInk: Bool
    private let minimum: Double

    // Resolve the small set of looks once. Scrolling must not run the band correction per row.
    private static let palettes = Dictionary(uniqueKeysWithValues: AppColorLook.allCases.map { look in
        let variants = [ColorScheme.light, .dark].flatMap { scheme in
            [ColorSchemeContrast.standard, .increased].map { contrast in
                ListSelectionPalette(look: look, scheme: scheme, contrast: contrast)
            }
        }
        return (look, variants)
    })

    static func resolve(_ look: AppColorLook, scheme: ColorScheme, contrast: ColorSchemeContrast) -> Self {
        let index = (scheme == .dark ? 2 : 0) + (contrast == .increased ? 1 : 0)
        return palettes[look]?[index] ?? Self(look: look, scheme: scheme, contrast: contrast)
    }

    private init(look: AppColorLook, scheme: ColorScheme, contrast: ColorSchemeContrast) {
        let band = HeaderBand.appearance(surfaceScheme: HeaderBandScheme(surfaceStyle: look.surface),
                                         style: look.emphasis, scheme: scheme, contrast: contrast)
        let bright = band.tone.isDark
        let slate = look.surface == .tinted
        let high = contrast == .increased
        let ink = bright ? (slate ? "#F2F6FB" : "#F9F6F1") : (slate ? "#202B36" : "#292723")
        let extreme = bright ? "#FFFFFF" : "#000000"
        let bg = look.emphasis == .accent ? band.fill : Self.mix(band.fill, ink, 0.14)
        let target = high ? 7.0 : 5.0
        let other = bright ? "#000000" : "#FFFFFF"
        let label = bright ? (slate ? "#D7E3EB" : "#E7E1D9") : (slate ? "#2F4051" : "#443F38")
        let stripe = bright ? (slate ? "#A0C2DB" : "#E9DBCB") : (slate ? "#476781" : "#6B5A46")
        background = bg
        lightInk = bright
        minimum = target
        fill = Color(hex: bg)
        primary = Color(hex: high || look.emphasis == .accent ? extreme : ink)
        secondary = Self.ink(label, on: bg, light: bright, minimum: high ? 7 : 6)
        marker = Self.ink(stripe, on: bg, light: bright, minimum: high ? 4.5 : 3.5)
        // Tags move away from the ink, so every colour readable on the row also works on a tag.
        tagFill = Color(hex: Self.mix(bg, other, 0.35))
        positive = Self.ink(bright ? "#84E4B7" : Theme.inflowSpec.light, on: bg, light: bright, minimum: target)
    }

    func readable(hex: String) -> Color {
        Self.ink(hex, on: background, light: lightInk, minimum: minimum)
    }

    private static func mix(_ a: String, _ b: String, _ fraction: Double) -> String {
        let (r, g, blue) = ReadableColor.rgb(a)
        let (x, y, z) = ReadableColor.rgb(b)
        return ReadableColor.hexString(r + fraction * (x - r), g + fraction * (y - g), blue + fraction * (z - blue))
    }

    /// Keep a category's hue. Search towards white or black only when its contrast falls short.
    private static func ink(_ hex: String, on background: String, light: Bool, minimum: Double) -> Color {
        let base = ReadableColor.luminance(hex: background) + 0.05
        let limit = light ? base * minimum : base / minimum
        func passes(_ candidate: String) -> Bool {
            let value = ReadableColor.luminance(hex: candidate) + 0.05
            return light ? value >= limit : value <= limit
        }
        let digits = hex.hasPrefix("#") ? hex.dropFirst() : hex[...]
        guard digits.utf8.count == 6, UInt32(digits, radix: 16) != nil else { return light ? .white : .black }
        if passes(hex) { return Color(hex: hex) }
        let (r, g, b) = ReadableColor.rgb(hex)
        let (h, s, initial) = ReadableColor.hsl(r, g, b)
        var failing = initial, passing: Double = light ? 1 : 0
        var best = light ? "#FFFFFF" : "#000000"
        for _ in 0..<8 {
            let mid = (failing + passing) / 2
            let rgb = ReadableColor.rgbFromHSL(h, s, mid)
            let candidate = ReadableColor.hexString(rgb.0, rgb.1, rgb.2)
            if passes(candidate) {
                passing = mid
                best = candidate
            } else {
                failing = mid
            }
        }
        return Color(hex: best)
    }
}

extension EnvironmentValues {
    var listSelectionPalette: ListSelectionPalette {
        .resolve(AppColorLook(surface: surfaceStyle, emphasis: headerStyle), scheme: colorScheme, contrast: colorSchemeContrast)
    }
}

struct ListSelectionFill: View {
    let palette: ListSelectionPalette

    var body: some View {
        palette.fill.overlay(alignment: .leading) { palette.marker.frame(width: 4) }
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}
