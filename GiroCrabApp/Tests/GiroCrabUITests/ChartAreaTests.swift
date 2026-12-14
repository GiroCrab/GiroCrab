import SwiftUI
import XCTest
@testable import GiroCrabUI

final class ChartAreaTests: XCTestCase {
    func testFullHeightInTheDefaultWindow() {
        XCTAssertEqual(ChartArea.height(windowHeight: 820, textScale: 1), 140)
    }

    func testSmallWindowsShrinkTheChartToKeepTheUpperHalf() {
        let height = ChartArea.height(windowHeight: 600, textScale: 1)
        XCTAssertEqual(height, 100)
        XCTAssertLessThanOrEqual(height + ChartArea.reserved, 300)
    }

    func testLargeTextLeavesLessRoomButTheChartStaysReadable() {
        XCTAssertLessThan(ChartArea.height(windowHeight: 700, textScale: 1.3), ChartArea.height(windowHeight: 700, textScale: 1))
        XCTAssertEqual(ChartArea.height(windowHeight: 480, textScale: 1.3), ChartArea.minHeight)
    }
}

final class ChartColorsTests: XCTestCase {
    private var all: [(ChartColors, ColorScheme)] {
        [AppSurfaceScheme.slate, .graphite].flatMap { surface in
            [AppHeaderStyle.accent, .subdued].flatMap { style in
                [ColorScheme.light, .dark].map { (ChartColors.appearance(surfaceScheme: surface, style: style, scheme: $0), $0) }
            }
        }
    }

    func testLineAndAxisLabelsStayReadableOnTheTintedArea() {
        for (colors, scheme) in all {
            XCTAssertGreaterThanOrEqual(ReadableColor.contrast(colors.inkHex, colors.surfaceHex), 3, colors.inkHex)
            let labels = scheme == .dark ? Theme.secondarySpec.dark : Theme.secondarySpec.light
            XCTAssertGreaterThanOrEqual(ReadableColor.contrast(labels, colors.surfaceHex), 4.5, colors.surfaceHex)
            XCTAssertGreaterThanOrEqual(ReadableColor.contrast(colors.onInkHex, colors.inkHex), 4.5, colors.inkHex)
        }
    }

    func testEveryChoiceHasItsOwnTone() {
        XCTAssertEqual(Set(all.map { $0.0.surfaceHex }).count, 8)
    }
}
