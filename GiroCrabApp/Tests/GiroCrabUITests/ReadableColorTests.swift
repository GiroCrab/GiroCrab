import SwiftUI
import XCTest
@testable import GiroCrabUI

/// `Color.readable` in the dark theme: dark category / brand colours are
/// lightened just enough for text contrast, keeping hue and saturation.
final class ReadableColorTests: XCTestCase {
    private func hue(_ hex: String) -> Double {
        let (r, g, b) = ReadableColor.rgb(hex)
        return ReadableColor.hsl(r, g, b).0
    }

    private func saturation(_ hex: String) -> Double {
        let (r, g, b) = ReadableColor.rgb(hex)
        return ReadableColor.hsl(r, g, b).1
    }

    func testDarkColoursReachTextContrastAndKeepTheirHue() {
        // MoneyMoney demo colours and a few dark brand colours
        for hex in ["1E7199", "1E2C99", "1E9991", "5856D6", "0A2540", "8B0000"] {
            for target in [4.5, 7.0] {
                let out = ReadableColor.onDark(hex: hex, minContrast: target)
                XCTAssertGreaterThanOrEqual(
                    ReadableColor.contrast(out, ReadableColor.darkSurface), target, "\(hex) → \(out)")
                XCTAssertEqual(hue(out), hue(hex), accuracy: 0.02, "hue of \(hex) → \(out)")
                // stays a colour, not grey (rounding to bytes moves saturation a little)
                XCTAssertGreaterThan(saturation(out), saturation(hex) * 0.8, "saturation of \(hex) → \(out)")
            }
        }
    }

    func testColoursWithEnoughContrastStayUnchanged() {
        for hex in ["FF9500", "34C759", "F1F5F9"] {
            XCTAssertEqual(ReadableColor.onDark(hex: hex, minContrast: 4.5), "#" + hex)
        }
    }

    func testOnlyAsMuchLighterAsNeeded() {
        // the muted blue from MoneyMoney must not end up near white
        let out = ReadableColor.onDark(hex: "1E7199", minContrast: 4.5)
        XCTAssertLessThan(ReadableColor.luminance(hex: out), 0.35, out)
    }

    func testBlackBecomesReadableGrey() {
        let out = ReadableColor.onDark(hex: "000000", minContrast: 4.5)
        XCTAssertGreaterThanOrEqual(ReadableColor.contrast(out, ReadableColor.darkSurface), 4.5)
        let (r, g, b) = ReadableColor.rgb(out)
        XCTAssertEqual(r, g); XCTAssertEqual(g, b)
    }

    func testHSLRoundTrip() {
        for hex in ["1E7199", "FF9500", "808080", "000000", "FFFFFF"] {
            let (r, g, b) = ReadableColor.rgb(hex)
            let (h, s, l) = ReadableColor.hsl(r, g, b)
            let c = ReadableColor.rgbFromHSL(h, s, l)
            XCTAssertEqual(ReadableColor.hexString(c.0, c.1, c.2), "#" + hex)
        }
    }

    // MARK: - category tag fill (booking list)

    func testTagFillCarriesWhiteText() {
        // light pastels and mid tones of the category palette
        for hex in ["A7D3A6", "9CCFD8", "D2B48C", "F59E0B", "34C759", "FFFFFF"] {
            let out = ReadableColor.tagFill(hex: hex)
            XCTAssertGreaterThanOrEqual(ReadableColor.contrast(out, "#FFFFFF"), 4.5, "\(hex) → \(out)")
            if hex != "FFFFFF" {
                XCTAssertEqual(hue(out), hue(hex), accuracy: 0.02, "hue of \(hex) → \(out)")
            }
        }
    }

    func testDarkTagFillStaysUnchanged() {
        for hex in ["1E2C99", "8B0000", "0A2540"] {
            XCTAssertEqual(ReadableColor.tagFill(hex: hex), "#" + hex)
        }
    }

    // MARK: - header band (booking list)

    func testAccentBandsAreDistinctAndStandOutFromDarkBackgrounds() {
        for appearance in [ColorScheme.light, .dark] {
            for contrast in [ColorSchemeContrast.standard, .increased] {
                var fills = Set<String>()
                for surfaceScheme in HeaderBandScheme.allCases {
                    let band = HeaderBand.appearance(surfaceScheme: surfaceScheme, style: .accent,
                                                     scheme: appearance, contrast: contrast)
                    XCTAssertTrue(band.tone.isDark)
                    XCTAssertTrue(fills.insert(band.fill).inserted, "\(surfaceScheme) has the same fill as another scheme")
                    if appearance == .dark {
                        let (red, green, blue) = ReadableColor.rgb(band.fill)
                        switch surfaceScheme {
                        case .slate:
                            XCTAssertGreaterThan(blue - red, 0.25, "Schiefer keeps a distinct blue cast")
                        case .graphite:
                            XCTAssertEqual(red, green)
                            XCTAssertEqual(green, blue)
                        }
                        let separation = contrast == .increased ? 1.9 : 2.4
                        let subdued = HeaderBand.appearance(surfaceScheme: surfaceScheme, style: .subdued,
                                                            scheme: appearance, contrast: contrast)
                        let rows = AppSurfaceStyle.allCases.map { Theme.surfaces($0).row.dark }
                        for background in [Theme.canvasSpec.dark, "#000000", "#1E1E1E", subdued.fill] + rows {
                            XCTAssertGreaterThanOrEqual(ReadableColor.contrast(band.fill, background), separation,
                                                        "\(surfaceScheme) on \(background)")
                        }
                    }
                }
            }
        }
    }

    func testSubduedBandsUseTheirSchemeInBothAppearances() {
        for contrast in [ColorSchemeContrast.standard, .increased] {
            for (surfaceScheme, lightFill, darkFill) in [(HeaderBandScheme.slate, "#E4EEFC", "#172746"),
                                                          (.graphite, "#F3EFEA", "#252321")] {
                let light = HeaderBand.appearance(surfaceScheme: surfaceScheme, style: .subdued,
                                                  scheme: .light, contrast: contrast)
                let dark = HeaderBand.appearance(surfaceScheme: surfaceScheme, style: .subdued,
                                                 scheme: .dark, contrast: contrast)
                XCTAssertEqual(light.fill, lightFill)
                XCTAssertFalse(light.tone.isDark)
                XCTAssertEqual(dark.fill, darkFill)
                XCTAssertTrue(dark.tone.isDark)
            }
        }
    }

    func testHeaderTextAndChartContrastInEveryCombination() {
        for surfaceScheme in HeaderBandScheme.allCases {
            for style in HeaderBandEmphasis.allCases {
                for appearance in [ColorScheme.light, .dark] {
                    for contrast in [ColorSchemeContrast.standard, .increased] {
                        let band = HeaderBand.appearance(surfaceScheme: surfaceScheme, style: style,
                                                         scheme: appearance, contrast: contrast)
                        let card = ReadableColor.bandTextSurface(hex: band.fill, darkBand: band.tone.isDark)
                        let target = contrast == .increased ? 5.5 : 4.5
                        for text in ReadableColor.bandTexts(tone: band.tone) {
                            XCTAssertGreaterThanOrEqual(ReadableColor.contrast(text, card), target,
                                                        "\(surfaceScheme) \(style) \(appearance) \(contrast): \(text) on \(card)")
                        }
                        if band.tone.isDark {
                            XCTAssertGreaterThanOrEqual(ReadableColor.contrast("#FFFFFF", band.fill), target)
                        }
                    }
                }
            }
        }
    }

    func testBandFillKeepsAllBandTextReadable() {
        let fills = ["#52627A", "#26344A", "#7A8AA0", "#3E8A96", "#888888", "#B8C4D2", "#9E8E6A"]
        for hex in fills {
            let tone: HeaderBandTone = ReadableColor.luminance(hex: hex) < 0.18 ? .dark : .light
            let fill = ReadableColor.bandFill(hex: hex, tone: tone)
            for text in ReadableColor.bandTexts(tone: tone) {
                XCTAssertGreaterThanOrEqual(ReadableColor.contrast(text, fill), 4.5, "\(text) on \(hex) → \(fill)")
            }
            XCTAssertEqual(hue(fill), hue(hex), accuracy: 0.02, "hue of \(hex) → \(fill)")
        }
        // colours that already reach it stay as chosen
        XCTAssertEqual(ReadableColor.bandFill(hex: "#26344A", tone: .dark), "#26344A")
        XCTAssertEqual(ReadableColor.bandFill(hex: "#DDE1E6", tone: .light), "#DDE1E6")
    }

    func testBandReadoutPlateKeepsTitleReadable() {
        // hover plate of the band chart (`Theme.bandBarHover`) under the increased-contrast title and amount
        for plate in ["#374151", "#4B5563"] {
            for text in [Theme.textSpec.dark, Theme.secondarySpec.darkHighContrast ?? Theme.secondarySpec.dark] {
                XCTAssertGreaterThanOrEqual(ReadableColor.contrast(text, plate), 4.5, "\(text) on \(plate)")
            }
        }
    }

    /// The highlighted bar dims the others with the colour under the chart: a white veil showed
    /// as a box on a light band.
    func testChartVeilTakesTheBandColour() {
        for scheme in HeaderBandScheme.allCases {
            for style in HeaderBandEmphasis.allCases {
                for appearance in [ColorScheme.light, .dark] {
                    let band = HeaderBand.appearance(surfaceScheme: scheme, style: style,
                                                     scheme: appearance, contrast: .standard)
                    let fill = Color(hex: band.fill)
                    XCTAssertEqual(HeaderBand.chartSurface(fill: fill), fill)
                    XCTAssertNotEqual(fill, Theme.card)
                }
            }
        }
        XCTAssertEqual(HeaderBand.chartSurface(fill: nil), Theme.card)
    }
}
