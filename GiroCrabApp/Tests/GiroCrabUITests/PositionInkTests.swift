import SwiftUI
import XCTest
@testable import GiroCrabUI

final class PositionInkTests: XCTestCase {
    func testUnselectedGainsKeepDepotColours() {
        let environment = EnvironmentValues()
        for cents: Int64 in [-1, 0, 1] {
            XCTAssertEqual(PositionInk.gain(cents).resolve(in: environment), DepotFormat.tint(cents))
        }
    }

    func testSelectedPositionContrast() throws {
        var environment = EnvironmentValues()
        for look in AppColorLook.allCases {
            for scheme in [ColorScheme.light, .dark] {
                for contrast in [ColorSchemeContrast.standard, .increased] {
                    let palette = ListSelectionPalette.resolve(look, scheme: scheme, contrast: contrast)
                    environment.selectedPositionPalette = palette
                    let row = try XCTUnwrap(palette.fill.hexRGB)
                    XCTAssertEqual(PositionInk.gain(0).resolve(in: environment), palette.primary)
                    XCTAssertEqual(PositionInk.gain(1).resolve(in: environment), palette.positive)
                    let styles: [PositionInk] = [.text, .figure, .secondary, .tertiary, .warning, .gain(-1), .gain(0), .gain(1)]
                    for style in styles {
                        let ink = try XCTUnwrap(style.resolve(in: environment).hexRGB)
                        XCTAssertGreaterThanOrEqual(ReadableColor.contrast(ink, row), contrast == .increased ? 7 : 4.5,
                                                    "\(look) \(scheme) \(contrast) \(style)")
                    }
                }
            }
        }
    }
}
