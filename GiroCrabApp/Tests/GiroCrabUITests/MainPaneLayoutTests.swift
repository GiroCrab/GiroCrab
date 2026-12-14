import SwiftUI
import XCTest
@testable import GiroCrabUI
#if os(macOS)
import AppKit
#endif

final class MainPaneLayoutTests: XCTestCase {
    func testPlatformInset() {
        #if os(macOS)
        XCTAssertEqual(ViewLayout.sectionInset, 16)
        #else
        XCTAssertEqual(ViewLayout.sectionInset, 12)
        #endif
    }

    func testSharedMacSurfacesInBothStylesAndSchemes() {
        #if os(macOS)
        for style in AppSurfaceStyle.allCases {
            let palette = Theme.surfaces(style)
            for surface in [palette.sidebar, palette.inspectorBackground, palette.headerBand] {
                XCTAssertEqual(surface.light, palette.row.light, "\(style), light")
                XCTAssertEqual(surface.dark, palette.row.dark, "\(style), dark")
            }
        }
        #endif
    }

    func testExplicitHeaderColorSurvivesBothSurfaceStyles() {
        for hex in ["#52627A", "#DDE1E6", "#124355"] {
            for scheme in [ColorScheme.light, .dark] {
                var environment = EnvironmentValues()
                environment.colorScheme = scheme
                let neutral = HeaderBand.color(hex: hex, style: .neutral).resolve(in: environment)
                let tinted = HeaderBand.color(hex: hex, style: .tinted).resolve(in: environment)
                XCTAssertEqual(neutral, tinted)
                for style in AppSurfaceStyle.allCases {
                    XCTAssertNotEqual(neutral, HeaderBand.color(hex: "", style: style).resolve(in: environment))
                }
            }
        }
    }

    #if os(macOS)
    @MainActor
    func testInspectorBarKeepsItsContentSixteenPointsFromEdge() {
        for scale: CGFloat in [1, 1.3] {
            for editing in [false, true] {
                for canReset in [false, true] {
                    let bar = InspectorLayoutBar(editing: .constant(editing), canReset: canReset, reset: {})
                    let padded = NSHostingView(rootView: bar.environment(\.textScale, scale).fixedSize()).fittingSize.width
                    let content = NSHostingView(rootView: bar.controls.environment(\.textScale, scale).fixedSize()).fittingSize.width
                    XCTAssertEqual((padded - content) / 2, 16, accuracy: 0.5)
                }
            }
        }
    }
    #endif
}
