import Security
import XCTest
@testable import GiroCrabUI

/// Unsharing the vault key takes it from iCloud Keychain on every device, so the settings ask first.
@MainActor
final class KeychainSharingSwitchTests: XCTestCase {
    private var stored = true
    private var calls: [Bool] = []
    private var failure: Error?
    private var removesKey = true
    /// Runs while the change waits for Touch ID.
    private var whileWaiting: (() async -> Void)?

    private func makeSwitch() -> KeychainSharingSwitch {
        KeychainSharingSwitch(stored: { self.stored }, removesKey: { self.removesKey }, store: { on in
            self.calls.append(on)
            if let whileWaiting = self.whileWaiting {
                self.whileWaiting = nil
                await whileWaiting()
            }
            if let failure = self.failure { throw failure }
            self.stored = on
        })
    }

    func testSwitchingOffAsksAndChangesNothingYet() async {
        let sharing = makeSwitch()
        await sharing.request(false)
        XCTAssertTrue(sharing.confirming)
        XCTAssertTrue(sharing.isOn)
        XCTAssertEqual(calls, [])
    }

    func testSwitchingOnDoesNotAsk() async {
        stored = false
        let sharing = makeSwitch()
        await sharing.request(true)
        XCTAssertFalse(sharing.confirming)
        XCTAssertTrue(sharing.isOn)
        XCTAssertEqual(calls, [true])
    }

    func testNothingToAskWhenTheKeyIsNoLongerShared() async {
        let sharing = makeSwitch()
        stored = false // ended elsewhere, e.g. by a recovery
        await sharing.request(false)
        XCTAssertFalse(sharing.confirming)
        XCTAssertFalse(sharing.isOn)
        XCTAssertEqual(calls, [])
    }

    /// The app was locked, or the settings closed, while the question was open.
    func testAnOpenQuestionEndsWithTheSettings() async {
        let sharing = makeSwitch()
        await sharing.request(false)
        sharing.refresh()
        XCTAssertFalse(sharing.confirming)
        XCTAssertTrue(sharing.isOn)
        XCTAssertEqual(calls, [])
        await sharing.request(false)
        XCTAssertTrue(sharing.confirming, "asks again")
    }

    /// Before the vault was opened iCloud Keychain stays as it is, so there is nothing to warn about.
    func testSwitchingOffBeforeTheVaultWasOpenedDoesNotAsk() async {
        removesKey = false
        let sharing = makeSwitch()
        await sharing.request(false)
        XCTAssertFalse(sharing.confirming)
        XCTAssertFalse(sharing.isOn)
        XCTAssertEqual(calls, [false])
    }

    func testConfirmedItStopsSharing() async {
        let sharing = makeSwitch()
        await sharing.apply(false)
        XCTAssertNil(sharing.error)
        XCTAssertEqual(calls, [false])
        XCTAssertFalse(sharing.isOn)
        XCTAssertFalse(sharing.isBusy)
    }

    /// Touch ID cancelled, or the shared key could not be deleted.
    func testAFailureShowsTheStoredStateAndTheReason() async {
        for on in [false, true] {
            stored = !on
            failure = VaultKeyManager.KeyError.keychain(errSecInteractionNotAllowed)
            let sharing = makeSwitch()
            await sharing.apply(on)
            XCTAssertEqual(sharing.error, failure?.localizedDescription)
            XCTAssertEqual(sharing.isOn, !on)
            XCTAssertFalse(sharing.isBusy)
            failure = nil
            await sharing.apply(on)
            XCTAssertNil(sharing.error, "gone with the next try")
            XCTAssertEqual(sharing.isOn, on)
        }
    }

    /// A second click while Touch ID is waiting left the switch on the opposite of the stored state.
    func testNoSecondChangeWhileOneIsRunning() async {
        for on in [false, true] {
            for fails in [false, true] {
                stored = !on
                calls = []
                failure = fails ? VaultKeyManager.KeyError.cancelled : nil
                let sharing = makeSwitch()
                var waited = false
                whileWaiting = {
                    waited = true
                    XCTAssertTrue(sharing.isBusy)
                    await sharing.request(!on)
                    await sharing.apply(!on)
                    await sharing.shareWithSync()
                    sharing.refresh()
                    XCTAssertEqual(sharing.isOn, on, "the change that is running")
                }
                await sharing.apply(on)
                XCTAssertTrue(waited)
                XCTAssertEqual(calls, [on])
                XCTAssertFalse(sharing.confirming)
                XCTAssertEqual(sharing.isOn, stored, "on \(on), fails \(fails)")
                XCTAssertFalse(sharing.isBusy)
            }
        }
    }

    func testReopenedSettingsShowTheStoredState() async {
        failure = VaultKeyManager.KeyError.cancelled
        let sharing = makeSwitch()
        await sharing.apply(false)
        stored = false
        sharing.refresh()
        XCTAssertFalse(sharing.isOn)
        XCTAssertNil(sharing.error)
    }

    /// The sync works without the shared key; only another vault's key in iCloud needs an answer.
    func testSwitchingOnTheSyncReportsOnlyTheKeyOfAnotherVault() async {
        for (error, reported) in [(.iCloudSyncUnavailable, false), (.cancelled, false), (.otherKeyInICloud, true), (.vaultNotOpened, true)] as [(VaultKeyManager.KeyError, Bool)] {
            stored = false
            failure = error
            let sharing = makeSwitch()
            await sharing.shareWithSync()
            XCTAssertEqual(sharing.error, reported ? error.localizedDescription : nil)
            XCTAssertFalse(sharing.isOn)
        }
    }
}
