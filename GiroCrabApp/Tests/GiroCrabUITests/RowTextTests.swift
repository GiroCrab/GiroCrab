import SwiftUI
import XCTest
@testable import GiroCrabUI

/// Secondary texts, tags and symbols on the actual selection, including subdued bands.
final class RowTextTests: XCTestCase {
    private func resolved(_ style: RowText, selected: Bool) -> Color {
        var environment = EnvironmentValues()
        environment.onSelectedBookingRow = selected
        return style.resolve(in: environment)
    }

    func testSelectedTextFollowsTheBandInTheSameWindow() throws {
        var environment = EnvironmentValues()
        environment.onSelectedBookingRow = true
        environment.colorScheme = .light
        environment.surfaceStyle = .tinted
        environment.headerStyle = .subdued
        let subdued = environment.listSelectionPalette
        XCTAssertEqual(subdued.fill.hexRGB, "#C9D3E0")
        XCTAssertEqual(RowText.text.resolve(in: environment).hexRGB, "#202B36")
        XCTAssertEqual(RowText.symbol.resolve(in: environment), subdued.primary)
        environment.headerStyle = .accent
        let accent = environment.listSelectionPalette
        XCTAssertNotEqual(accent.fill, subdued.fill)
        XCTAssertEqual(RowText.text.resolve(in: environment).hexRGB, "#FFFFFF")
        for style in [RowText.secondary, RowText.tertiary] {
            XCTAssertEqual(style.resolve(in: environment), accent.secondary)
        }
    }

    func testOtherRowsKeepTheThemeColours() {
        // dynamic colours are not Equatable: compare what they resolve to, in light and dark
        for scheme in [ColorScheme.light, .dark] {
            var environment = EnvironmentValues()
            environment.colorScheme = scheme
            for (style, spec) in [(RowText.secondary, Theme.secondarySpec), (.tertiary, Theme.tertiarySpec), (.text, Theme.textSpec)] {
                let shown = resolved(style, selected: false).resolve(in: environment)
                let expected = spec.color.resolve(in: environment)
                XCTAssertEqual(shown.red, expected.red, accuracy: 0.001)
                XCTAssertEqual(shown.green, expected.green, accuracy: 0.001)
                XCTAssertEqual(shown.blue, expected.blue, accuracy: 0.001)
            }
        }
    }

    func testSelectionContrastAcrossAllLooksAndBackgrounds() throws {
        for look in AppColorLook.allCases {
            for scheme in [ColorScheme.light, .dark] {
                for contrast in [ColorSchemeContrast.standard, .increased] {
                    let palette = ListSelectionPalette.resolve(look, scheme: scheme, contrast: contrast)
                    let row = try XCTUnwrap(palette.fill.hexRGB)
                    let tag = try XCTUnwrap(palette.tagFill.hexRGB)
                    let marker = try XCTUnwrap(palette.marker.hexRGB)
                    let minimum = contrast == .increased ? 7.0 : 4.5
                    let context = "\(look) \(scheme) \(contrast)"
                    XCTAssertGreaterThanOrEqual(ReadableColor.contrast(marker, row), 3, context)
                    let categories = ["#B5474F", "#EEEE00", "#000000", "#FFFFFF", "#556DEE", "#757575", ""]
                    let colours = [palette.primary, palette.secondary, palette.positive]
                        + categories.map { palette.readable(hex: $0) }
                    for colour in colours {
                        let ink = try XCTUnwrap(colour.hexRGB)
                        for surface in [row, tag] {
                            XCTAssertGreaterThanOrEqual(ReadableColor.contrast(ink, surface), minimum,
                                                        "\(context) \(ink) on \(surface)")
                        }
                    }
                }
            }
        }
    }
}
