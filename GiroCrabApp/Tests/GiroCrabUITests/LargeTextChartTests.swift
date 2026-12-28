import SwiftUI
import XCTest
@testable import GiroCrabUI

/// The header chart at very large text on a narrow screen (#4090).
@MainActor
final class LargeTextChartTests: XCTestCase {
    private let german = Locale(identifier: "de_DE")

    private func day(_ year: Int, _ month: Int, _ day: Int) -> Date {
        Calendar.current.date(from: DateComponents(year: year, month: month, day: day, hour: 12))!
    }

    func testPeriodEndsReplaceTheAxisOnlyForLargeTextOnANarrowScreen() {
        XCTAssertTrue(BalanceChart.showsPeriodEnds(largerAxes: true, compact: true))
        XCTAssertFalse(BalanceChart.showsPeriodEnds(largerAxes: false, compact: true))
        XCTAssertFalse(BalanceChart.showsPeriodEnds(largerAxes: true, compact: false))
    }

    func testPeriodEndsNameTheFirstAndLastDateAsFineAsThePeriodNeeds() {
        XCTAssertEqual(BalanceChart.periodEnds(from: day(2022, 3, 1), to: day(2026, 12, 27), locale: german),
                       ["2022", "2026"])
        let months = BalanceChart.periodEnds(from: day(2026, 1, 1), to: day(2026, 12, 27), locale: german)
        XCTAssertEqual(months.count, 2)
        XCTAssertTrue(months[0].hasPrefix("Jan") && months[0].hasSuffix("2026"), months[0])
        let days = BalanceChart.periodEnds(from: day(2026, 12, 1), to: day(2026, 12, 27), locale: german)
        XCTAssertTrue(days[0].hasPrefix("1.") && days[1].hasPrefix("27."), "\(days)")
        XCTAssertEqual(BalanceChart.periodEnds(from: day(2026, 12, 1), to: day(2026, 12, 1), locale: german).count, 1)
    }

    #if os(macOS)
    /// Stands for the type buttons and the bar-width menu, which never shrink.
    private func row(wraps: Bool) -> some View {
        ChartControlsRow(wraps: wraps) {
            Color.clear.frame(width: 180, height: 44)
        } menus: {
            Color.clear.frame(width: 200, height: 44)
        }
    }

    func testMenusMoveBelowTheTypeButtonsInsteadOfWideningTheHeader() {
        let proposal = CGSize(width: 300, height: 1000)
        let wrapped = NSHostingController(rootView: row(wraps: true)).sizeThatFits(in: proposal)
        XCTAssertLessThanOrEqual(wrapped.width, 300)
        XCTAssertGreaterThanOrEqual(wrapped.height, 88)
        // room for both: one line, as at normal text sizes
        let wide = NSHostingController(rootView: row(wraps: true)).sizeThatFits(in: CGSize(width: 500, height: 1000))
        XCTAssertEqual(wide.height, 44, accuracy: 1)
    }
    #endif
}
