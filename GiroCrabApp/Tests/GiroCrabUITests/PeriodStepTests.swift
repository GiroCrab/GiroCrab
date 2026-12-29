import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// ‹ › beside the period menu: the month, quarter or year before and after the chosen one.
@MainActor
final class PeriodStepTests: XCTestCase {
    private let now = Calendar(identifier: .gregorian).date(from: DateComponents(year: 2026, month: 2, day: 10, hour: 12))!

    func testStepsCrossTheTurnOfTheYear() {
        XCTAssertEqual(Period.month(2026, 1).stepped(by: -1, now: now), .month(2025, 12))
        XCTAssertEqual(Period.month(2025, 12).stepped(by: 1, now: now), .month(2026, 1))
        XCTAssertEqual(Period.quarter(2026, 1).stepped(by: -1, now: now), .quarter(2025, 4))
        XCTAssertEqual(Period.quarter(2025, 4).stepped(by: 1, now: now), .quarter(2026, 1))
        XCTAssertEqual(Period.year(2026).stepped(by: -1, now: now), .year(2025))
    }

    func testNothingFollowsTheCurrentPeriod() {
        XCTAssertNil(Period.month(2026, 2).stepped(by: 1, now: now))
        XCTAssertNil(Period.quarter(2026, 1).stepped(by: 1, now: now))
        XCTAssertNil(Period.year(2026).stepped(by: 1, now: now))
    }

    func testOtherPeriodsHaveNoNeighbours() {
        for period: Period in [.all, .days(30), .months12, .sinceSalary, .custom] { XCTAssertNil(period.stepped(by: -1, now: now)) }
    }

    /// A period older than the menu's entries is kept over a launch, like the ones in the menu.
    func testAPeriodOlderThanTheMenuIsSaved() {
        for period: Period in [.month(2024, 8), .quarter(2023, 3), .year(2019)] {
            XCTAssertEqual(Period(lastChoiceKey: period.lastChoiceKey(now: now), now: now), period)
        }
        XCTAssertEqual(Period.month(2025, 12).lastChoiceKey(now: now), "month:2", "the menu's entries keep their key")
        XCTAssertNil(Period.month(2026, 3).storageKey(now: now), "not begun")
    }

    func testAStepMovesTheList() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = Period.menu()[2][0]
        let earlier = try XCTUnwrap(model.period.stepped(by: -1))
        model.interactivePeriod = earlier
        XCTAssertEqual(model.period, Period.menu()[2][1])
        XCTAssertEqual(AppModel.storedPeriod, earlier)
    }
}
