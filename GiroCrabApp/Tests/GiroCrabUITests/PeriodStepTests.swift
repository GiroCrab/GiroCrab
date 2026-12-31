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

    private func step(_ period: PeriodSetting?, _ n: Int) -> PeriodSetting? { period?.stepped(by: n, now: now) }
    private func custom(_ from: String, _ to: String) -> PeriodSetting { PeriodSetting(.custom, customFrom: from, customTo: to) }

    /// Every period with a beginning and an end leads to the one of the same length before it, and back.
    func testRollingAndOwnPeriodsStepByTheirLength() throws {
        let calendar = Calendar(identifier: .gregorian)
        let day = { (back: Int) in DateText.iso(calendar.date(byAdding: .day, value: -back, to: self.now)!) }
        XCTAssertEqual(step(PeriodSetting(.days(30)), -1), custom(day(59), day(30)))
        XCTAssertEqual(step(step(PeriodSetting(.days(30)), -1), -1), custom(day(89), day(60)))
        for period: Period in [.days(30), .days(90), .months12] {
            let setting = PeriodSetting(period)
            XCTAssertEqual(step(step(setting, -1), 1), setting, "back at today it has its name again")
            XCTAssertNil(step(setting, 1), "nothing after today")
        }
        XCTAssertEqual(step(custom("2025-03-10", "2025-03-16"), 1), custom("2025-03-17", "2025-03-23"))
        XCTAssertEqual(step(custom("2025-03-01", "2025-04-30"), -1), custom("2025-01-01", "2025-02-28"), "whole months stay whole")
        XCTAssertEqual(step(custom("2025-01-01", "2025-02-28"), 1), custom("2025-03-01", "2025-04-30"))
        XCTAssertNil(step(PeriodSetting(.all), -1))
        XCTAssertNil(step(PeriodSetting(.sinceSalary), -1), "only the latest salary is known")
        XCTAssertEqual(step(PeriodSetting(.month(2025, 12)), 1), PeriodSetting(.month(2026, 1)))
    }

    /// Also when a range on the way is a whole calendar month: 30 Dec 2026, „90 Tage“ on 29 Jun 2026, „12 Monate“ on 28 Feb 2028.
    func testEveryWayBackLeadsToTheRollingPeriodAgain() throws {
        let calendar = Calendar(identifier: .gregorian)
        let noon = { (y: Int, m: Int, d: Int) in calendar.date(from: DateComponents(year: y, month: m, day: d, hour: 12))! }
        let days = [noon(2026, 12, 30), noon(2026, 6, 29), noon(2028, 2, 28), noon(2026, 8, 29)]
            + (0..<120).map { calendar.date(byAdding: .day, value: $0 * 7, to: self.now)! }
        for day in days {
            for period in Period.rolling {
                var setting = PeriodSetting(period)
                for _ in 0..<4 { setting = try XCTUnwrap(setting.stepped(by: -1, now: day)) }
                for _ in 0..<4 { setting = try XCTUnwrap(setting.stepped(by: 1, now: day)) }
                XCTAssertEqual(setting, PeriodSetting(period), DateText.iso(day))
            }
        }
        XCTAssertEqual(PeriodSetting(.days(30)).stepped(by: -1, now: days[0]), custom("2026-11-01", "2026-11-30"))
    }

    func testEveryRollingChipIsKnown() {
        for case let period in ChartPeriodChips.chips(now: now).map(\.period) where period != .all && period != .year(2026) {
            XCTAssertTrue(Period.rolling.contains(period), period.title)
        }
    }

    func testARangeInTheFutureLeadsBack() {
        XCTAssertEqual(step(custom("2026-05-01", "2026-05-31"), -1), custom("2026-04-01", "2026-04-30"))
        XCTAssertNil(step(custom("2026-05-01", "2026-05-31"), 1))
    }

    func testAStepFromARollingPeriodMovesTheList() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = .days(30)
        let earlier = try XCTUnwrap(model.requestedPeriod.stepped(by: -1))
        model.showPeriod(earlier)
        await model.selectionLoadTask?.value
        XCTAssertEqual(model.shownPeriod, earlier)
        XCTAssertFalse(model.bookings.isEmpty)
        for booking in model.bookings {
            XCTAssertTrue(booking.bookingDate >= earlier.customFrom! && booking.bookingDate <= earlier.customTo!, booking.bookingDate)
        }
        model.showPeriod(try XCTUnwrap(model.requestedPeriod.stepped(by: 1)))
        await model.selectionLoadTask?.value
        XCTAssertEqual(model.shownPeriod.period, .days(30))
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
