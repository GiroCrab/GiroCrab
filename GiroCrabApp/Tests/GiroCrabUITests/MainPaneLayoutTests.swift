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
            for surface in [palette.sidebar, palette.inspectorBackground] {
                XCTAssertEqual(surface.light, palette.row.light, "\(style), light")
                XCTAssertEqual(surface.dark, palette.row.dark, "\(style), dark")
            }
        }
        #endif
    }

    /// The colour scheme colours the header band only; sidebar and rows look the same in both.
    func testColourSchemeLeavesTheSidebarAlone() {
        for appearance in [ColorScheme.light, .dark] {
            var environment = EnvironmentValues()
            environment.colorScheme = appearance
            environment.surfaceScheme = .slate
            let slate = Theme.sidebar.resolve(in: environment)
            environment.surfaceScheme = .graphite
            XCTAssertEqual(Theme.sidebar.resolve(in: environment), slate)
        }
    }

    #if os(macOS)
    @MainActor
    func testInspectorBarKeepsItsContentSixteenPointsFromEdge() {
        for scale: CGFloat in [1, 1.3] {
            for editing in [false, true] {
                for canReset in [false, true] {
                    let bar = InspectorLayoutBar(editing: .constant(editing), detail: .constant(.advanced), canReset: canReset, reset: {})
                    let padded = NSHostingView(rootView: bar.environment(\.textScale, scale).fixedSize()).fittingSize.width
                    let content = NSHostingView(rootView: bar.controls.environment(\.textScale, scale).fixedSize()).fittingSize.width
                    XCTAssertEqual((padded - content) / 2, 16, accuracy: 0.5)
                }
            }
        }
    }
    #endif
}
