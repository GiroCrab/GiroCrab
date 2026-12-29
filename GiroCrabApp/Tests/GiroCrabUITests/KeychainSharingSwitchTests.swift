import XCTest
@testable import GiroCrabUI

/// Unsharing the vault key takes it from every device, so the settings ask first.
@MainActor
final class KeychainSharingSwitchTests: XCTestCase {
    private var shared = true
    private var calls: [Bool] = []
    private var failure: Error?

    private func makeSwitch() -> KeychainSharingSwitch {
        KeychainSharingSwitch(shared: { self.shared }, store: { on in
            self.calls.append(on)
            if let failure = self.failure { throw failure }
            self.shared = on
        })
    }

    func testOnlySwitchingOffAsks() {
        XCTAssertTrue(makeSwitch().needsConfirmation(for: false))
        shared = false
        XCTAssertFalse(makeSwitch().needsConfirmation(for: true))
        XCTAssertFalse(makeSwitch().needsConfirmation(for: false), "nothing is shared")
        XCTAssertTrue(calls.isEmpty)
    }

    func testConfirmedItStopsSharing() async {
        let sharing = makeSwitch()
        let error = await sharing.apply(false)
        XCTAssertNil(error)
        XCTAssertEqual(calls, [false])
        XCTAssertFalse(sharing.isOn)
    }

    func testAFailureShowsTheStoredStateAgain() async {
        failure = CocoaError(.userCancelled)
        let sharing = makeSwitch()
        let error = await sharing.apply(false)
        XCTAssertNotNil(error)
        XCTAssertTrue(sharing.isOn)
    }
}
