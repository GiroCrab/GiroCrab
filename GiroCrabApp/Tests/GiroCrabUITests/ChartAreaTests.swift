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

    func testNoChartInWindowsTooLowForOne() {
        XCTAssertFalse(ChartArea.fits(windowHeight: 480, textScale: 1), "smallest window")
        XCTAssertFalse(ChartArea.fits(windowHeight: 480, textScale: 1.3))
        XCTAssertTrue(ChartArea.fits(windowHeight: 622, textScale: 1))
        XCTAssertTrue(ChartArea.fits(windowHeight: 820, textScale: 1.3))
    }

    func testAccessibilityTextOnACompactWidthKeepsChartAndReadoutApart() {
        XCTAssertEqual(ChartArea.balanceHeight(44, largerAxes: true, compact: true), 160)
        XCTAssertEqual(ChartArea.balanceHeight(92, largerAxes: false, compact: true), 92)
        XCTAssertEqual(ChartArea.balanceHeight(130, largerAxes: true, compact: false), 130, "iPad stays as it was")

        func above(compact: Bool, size: DynamicTypeSize) -> Bool {
            BalanceChart.readoutAbovePlot(largerAxes: true, compact: compact, size: size)
        }
        XCTAssertTrue(above(compact: true, size: .accessibility1))
        XCTAssertFalse(above(compact: true, size: .xxxLarge))
        XCTAssertFalse(above(compact: false, size: .accessibility3), "iPad stays as it was")
        XCTAssertTrue(above(compact: false, size: .accessibility4))
    }

    /// Band, filters and chart never take more than half of the window, whatever its height or text size.
    func testChartAreaStaysWithinHalfTheWindow() {
        for scale in [1, 1.15, 1.3] as [CGFloat] {
            for window in stride(from: CGFloat(480), through: 1400, by: 10) where ChartArea.fits(windowHeight: window, textScale: scale) {
                let used = ChartArea.height(windowHeight: window, textScale: scale) + ChartArea.reserved * scale
                XCTAssertLessThanOrEqual(used, window / 2, "window \(window), text \(scale)")
            }
        }
    }
}

final class ChartColorsTests: XCTestCase {
    private var all: [(ChartColors, ColorScheme)] {
        [HeaderBandScheme.slate, .graphite].flatMap { surface in
            [HeaderBandEmphasis.accent, .subdued].flatMap { style in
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
