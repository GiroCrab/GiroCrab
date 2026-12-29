import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// ‹ › beside the period menu: the month, quarter or year before and after the chosen one.
@MainActor
final class PeriodStepTests: XCTestCase {
    private let now = Calendar(identifier: .gregorian).date(from: DateComponents(year: 2026, month: 2, day: 10, hour: 12))!

    override func tearDown() async throws { AppDefaults.store.removeObject(forKey: AppModel.lastPeriodKey) }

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

    /// The menu's entries are saved relative to today; an older period keeps its date, also after the turn of a month.
    func testAPeriodOlderThanTheMenuIsSavedWithItsDate() {
        let later = Calendar(identifier: .gregorian).date(byAdding: .year, value: 1, to: now)!
        for period: Period in [.month(2024, 8), .quarter(2023, 3), .year(2019)] {
            XCTAssertEqual(Period(lastChoiceKey: period.lastChoiceKey(now: now), now: later), period)
        }
        XCTAssertEqual(Period(lastChoiceKey: Period.month(2025, 12).lastChoiceKey(now: now), now: later), .month(2026, 12))
    }

    func testADamagedOrFutureKeyIsNoPeriod() {
        for key in ["month:2024-13", "quarter:2024-0", "month:", "year:9", "month:9", "month:2024", "month:2024-x-3", "month:-2024-3",
                    "month:2024-3-1", "year:2024-1", "month:9223372036854775807-1", "month:2026-3", "quarter:2026-2", "year:2027"] {
            XCTAssertNil(Period(storageKey: key, now: now), key)
        }
        XCTAssertEqual(Period(storageKey: "month:2024-3", now: now), .month(2024, 3), "a good one is read")
    }

    func testAStepMovesTheList() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = Period.menu()[2][0]
        let earlier = try XCTUnwrap(model.period.stepped(by: -1))
        model.interactivePeriod = earlier
        await model.selectionLoadTask?.value
        XCTAssertEqual(model.period, Period.menu()[2][1])
        XCTAssertEqual(AppModel.storedPeriod, earlier)
        let (from, to) = earlier.range(now: Date())
        XCTAssertFalse(model.bookings.isEmpty)
        for booking in model.bookings { XCTAssertTrue(booking.bookingDate >= (from ?? "") && booking.bookingDate <= (to ?? "9"), booking.bookingDate) }
    }

    /// On iPhone and iPad the filter row with ‹ › stays on screen after a step, a new selection starts at its newest day.
    func testOnlyANewPeriodKeepsTheFilterRow() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let category = try XCTUnwrap(model.categories.first?.id), account = try XCTUnwrap(model.allAccounts.first?.id)
        let months = (0...5).compactMap { Period.menu()[2][0].stepped(by: -$0) }
        XCTAssertEqual(months.count, 6)
        func keepsFilters(_ change: () -> Void) async -> Bool {
            let before = model.streamTopRequest
            change()
            await model.selectionLoadTask?.value
            XCTAssertGreaterThan(model.streamTopRequest.all, before.all)
            return model.streamTopRequest.selections == before.selections
        }
        var kept = await keepsFilters { model.interactivePeriod = months[1] }
        XCTAssertTrue(kept)
        kept = await keepsFilters { model.interactivePeriod = months[2]; model.interactivePeriod = months[3] }
        XCTAssertTrue(kept, "two quick steps")
        kept = await keepsFilters { model.interactiveSidebarSelection = .category(category) }
        XCTAssertFalse(kept, "a category view brings its own period along")
        kept = await keepsFilters { model.interactiveSidebarSelection = .account(account); model.interactivePeriod = months[4] }
        XCTAssertFalse(kept, "a new period before the selection has loaded")
        kept = await keepsFilters { model.interactiveSidebarSelection = .allAccounts; model.period = months[5] }
        XCTAssertFalse(kept, "a synchronous reload takes over")
        kept = await keepsFilters { model.sidebarSelection = .account(account); model.period = months[1] }
        XCTAssertFalse(kept, "both without a background load")
        kept = await keepsFilters { model.interactivePeriod = months[2] }
        XCTAssertTrue(kept, "the next step")
    }
}
