import SwiftUI
import XCTest
@testable import GiroCrabUI

/// Secondary texts and symbols of a booking row on the solid selection colour (#2594).
final class RowTextTests: XCTestCase {
    private func resolved(_ style: RowText, selected: Bool) -> Color {
        var environment = EnvironmentValues()
        environment.onSelectedBookingRow = selected
        return style.resolve(in: environment)
    }

    func testSelectedRowTurnsEveryRowTextWhite() {
        for style in [RowText.secondary, RowText.tertiary] {
            XCTAssertEqual(resolved(style, selected: true), RowText.selectedSecondary)
        }
        XCTAssertEqual(resolved(RowText.text, selected: true), .white)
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

    /// The row sits on an opaque fill: the colour the row really draws (resolved from `RowText`), mixed
    /// with that fill, must reach AA on both styles, light and dark.
    func testSelectedSecondaryReachesAAOnTheSelectionFill() throws {
        let foreground = try Self.srgb(resolved(RowText.secondary, selected: true))
        for style in AppSurfaceStyle.allCases {
            let fill = Theme.surfaces(style).rowSelection
            for hex in [fill.light, fill.dark] {
                let mixed = Self.mix(foreground, over: hex)
                XCTAssertGreaterThanOrEqual(ReadableColor.contrast(mixed, hex), 4.5, "\(style) \(hex)")
            }
        }
    }

    /// Red, green, blue and alpha (0…1) of a colour in sRGB.
    private static func srgb(_ color: Color) throws -> [Double] {
        let resolved = color.resolve(in: EnvironmentValues()).cgColor
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
        let converted = try XCTUnwrap(resolved.converted(to: space, intent: .defaultIntent, options: nil))
        return try XCTUnwrap(converted.components).map(Double.init)
    }

    private static func mix(_ foreground: [Double], over hex: String) -> String {
        let digits = hex.replacingOccurrences(of: "#", with: "")
        let value = UInt32(digits, radix: 16) ?? 0
        let background = [16, 8, 0].map { Double((value >> UInt32($0)) & 0xFF) / 255 }
        let alpha = foreground[3]
        let mixed = (0..<3).map { Int(((alpha * foreground[$0] + (1 - alpha) * background[$0]) * 255).rounded()) }
        return String(format: "#%02X%02X%02X", mixed[0], mixed[1], mixed[2])
    }
}
