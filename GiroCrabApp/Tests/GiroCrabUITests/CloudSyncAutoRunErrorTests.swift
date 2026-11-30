import XCTest
@testable import GiroCrabUI

/// Which error an automatic sync run leaves on screen when a manual sync failed meanwhile (#2131).
final class CloudSyncAutoRunErrorTests: XCTestCase {
    func testManualFailureKeepsItsMessageOverAutoWriteError() {
        let shown = CloudSyncManager.autoRunError(shown: "manuell", run: "auto-schreiben", manualFailedDuringRun: true)
        XCTAssertEqual(shown, "manuell")
    }

    func testManualFailureIsNotClearedByAutoMerge() {
        let shown = CloudSyncManager.autoRunError(shown: "manuell", run: nil, manualFailedDuringRun: true)
        XCTAssertEqual(shown, "manuell")
    }

    func testManualFailureKeepsItsMessageOverAutoMergeError() {
        let shown = CloudSyncManager.autoRunError(shown: "manuell", run: "anderer Schlüssel", manualFailedDuringRun: true)
        XCTAssertEqual(shown, "manuell")
    }

    func testWithoutManualFailureAutoErrorIsShown() {
        let shown = CloudSyncManager.autoRunError(shown: "alt", run: "auto-schreiben", manualFailedDuringRun: false)
        XCTAssertEqual(shown, "auto-schreiben")
    }

    func testWithoutManualFailureAutoMergeClearsOldMessage() {
        XCTAssertNil(CloudSyncManager.autoRunError(shown: "alt", run: nil, manualFailedDuringRun: false))
    }
}
