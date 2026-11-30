#if os(macOS)
import XCTest
@testable import GiroCrabUI

/// Watch of the menu bar "Aktualisieren" (#2141).
final class MenuBarRefreshTests: XCTestCase {
    /// A portal login that opens at the end of a long run (here after 5 s) still
    /// brings up the main window.
    func testPortalLoginLateInRunOpensMainWindow() {
        var idle = 0
        for _ in 0..<10 {
            XCTAssertEqual(MenuBarActions.refreshWatchStep(prompting: false, busy: true, idleChecks: &idle), .wait)
        }
        XCTAssertEqual(MenuBarActions.refreshWatchStep(prompting: true, busy: true, idleChecks: &idle), .showMain)
    }

    /// A short gap between two logins does not end the watch.
    func testShortIdleGapKeepsWatching() {
        var idle = 0
        for _ in 0..<(MenuBarActions.refreshIdleChecks - 1) {
            XCTAssertEqual(MenuBarActions.refreshWatchStep(prompting: false, busy: false, idleChecks: &idle), .wait)
        }
        XCTAssertEqual(MenuBarActions.refreshWatchStep(prompting: false, busy: true, idleChecks: &idle), .wait)
        XCTAssertEqual(idle, 0)
    }

    /// Without a run the watch ends after ~3 s and never opens the window.
    func testIdleRunEndsWatch() {
        var idle = 0
        var step = MenuBarActions.RefreshWatchStep.wait
        for _ in 0..<MenuBarActions.refreshIdleChecks {
            step = MenuBarActions.refreshWatchStep(prompting: false, busy: false, idleChecks: &idle)
        }
        XCTAssertEqual(step, .done)
    }
}
#endif
