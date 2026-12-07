import XCTest
@testable import GiroCrabUI

/// The debug log shows the time of the user's clock, not UTC (#2778).
final class DebugLogTimeTests: XCTestCase {
    private let berlin = TimeZone(identifier: "Europe/Berlin")!

    func testWinterLineShowsLocalTimeAndOffset() {
        // 2026-12-07 14:11:05 UTC, when the reporter's clock showed 15:11:05
        let line = AppModel.debugLogLine("unlock", at: Date(timeIntervalSince1970: 1_796_652_665), timeZone: berlin)
        XCTAssertEqual(line, "2026-12-07 15:11:05+0100 unlock\n")
    }

    func testSummerLineFollowsDaylightSavingTime() {
        // 2026-07-07 14:11:05 UTC
        let line = AppModel.debugLogLine("unlock", at: Date(timeIntervalSince1970: 1_783_433_465), timeZone: berlin)
        XCTAssertEqual(line, "2026-07-07 16:11:05+0200 unlock\n")
    }
}
