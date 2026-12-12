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

    func testHeaderBandTextFollowsBrightness() {
        XCTAssertTrue(HeaderBand.isDark(hex: "", scheme: .dark), "the style's band is dark in dark mode")
        XCTAssertFalse(HeaderBand.isDark(hex: "", scheme: .light), "and light in light mode")
        for preset in HeaderBand.presets where !preset.hex.isEmpty && preset.hex != "#DDE1E6" {
            XCTAssertTrue(HeaderBand.isDark(hex: preset.hex, scheme: .light), preset.hex)
            if !preset.hex.isEmpty {
                XCTAssertGreaterThanOrEqual(ReadableColor.contrast(preset.hex, "#FFFFFF"), 4.5, preset.hex)
            }
        }
        XCTAssertFalse(HeaderBand.isDark(hex: "#DDE1E6", scheme: .dark), "light grey keeps dark text")
        XCTAssertFalse(HeaderBand.isDark(hex: "#FFFFFF", scheme: .dark))
    }

    func testBandFillKeepsAllBandTextReadable() {
        // presets, the default slate (light and dark) and custom mid tones
        let fills = HeaderBand.presets.map(\.hex).filter { !$0.isEmpty }
            + ["#52627A", "#26344A", "#7A8AA0", "#3E8A96", "#888888", "#B8C4D2", "#9E8E6A"]
        for hex in fills {
            let dark = HeaderBand.isDark(hex: hex, scheme: .light)
            let fill = ReadableColor.bandFill(hex: hex, darkBand: dark)
            for text in ReadableColor.bandTexts(darkBand: dark) {
                XCTAssertGreaterThanOrEqual(ReadableColor.contrast(text, fill), 4.5, "\(text) on \(hex) → \(fill)")
            }
            XCTAssertEqual(hue(fill), hue(hex), accuracy: 0.02, "hue of \(hex) → \(fill)")
        }
        // colours that already reach it stay as chosen
        XCTAssertEqual(ReadableColor.bandFill(hex: "#26344A", darkBand: true), "#26344A")
        XCTAssertEqual(ReadableColor.bandFill(hex: "#DDE1E6", darkBand: false), "#DDE1E6")
    }

    func testBandReadoutPlateKeepsTitleReadable() {
        // hover plate of the band chart (`Theme.bandBarHover`) under the increased-contrast title and amount
        for (plate, dark) in [("#374151", true), ("#4B5563", true)] {
            for text in ReadableColor.bandTexts(darkBand: dark) {
                XCTAssertGreaterThanOrEqual(ReadableColor.contrast(text, plate), 4.5, "\(text) on \(plate)")
            }
        }
    }

    /// The highlighted bar dims the others with the colour under the chart: a white veil showed
    /// as a box on a light band.
    func testChartVeilTakesTheBandColour() {
        for (hex, tone) in [("#C0C7CF", HeaderBandTone.light), ("#5B4A6B", .dark)] {
            let surface = HeaderBand.chartSurface(tone: tone, hex: hex, style: .tinted)
            XCTAssertEqual(surface, HeaderBand.color(hex: hex, style: .tinted), hex)
            XCTAssertNotEqual(surface, Theme.card, hex)
        }
        // off the band a picked band colour must not matter
        XCTAssertEqual(HeaderBand.chartSurface(tone: nil, hex: "#C0C7CF", style: .tinted), Theme.card)
    }
}
