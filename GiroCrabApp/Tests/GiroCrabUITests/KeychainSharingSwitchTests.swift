import Security
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// Unsharing the vault key takes it from iCloud Keychain on every device, so the settings ask first.
@MainActor
final class KeychainSharingSwitchTests: XCTestCase {
    private var stored = true
    private var calls: [Bool] = []
    /// Whether each call may take the shared key away.
    private var allowed: [Bool] = []
    private var failure: Error?
    private var removesKey = true
    /// Runs while the change waits for Touch ID.
    private var whileWaiting: (() async -> Void)?

    private func makeSwitch() -> KeychainSharingSwitch {
        KeychainSharingSwitch(stored: { self.stored }, removesKey: { self.removesKey }, store: { on, mayRemove in
            self.calls.append(on)
            self.allowed.append(mayRemove)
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
        XCTAssertEqual(allowed, [false], "nobody was asked")
    }

    func testConfirmedItStopsSharing() async {
        let sharing = makeSwitch()
        await sharing.apply(false, mayRemoveSharedKey: true)
        XCTAssertNil(sharing.error)
        XCTAssertEqual(calls, [false])
        XCTAssertEqual(allowed, [true])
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

    #if os(macOS)
    /// On iOS locking the app takes the settings away while the question is open.
    func testTheQuestionEndsWhenTheSettingsGoAway() async throws {
        let sharing = makeSwitch()
        let (window, hosting) = try await host(sharing, demoModel())
        defer { window.orderOut(nil); window.contentView = nil }
        await sharing.request(false)
        XCTAssertTrue(sharing.confirming)
        hosting.rootView = AnyView(EmptyView())
        for _ in 0..<100 where sharing.confirming { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertFalse(sharing.confirming)
        XCTAssertEqual(calls, [])
    }

    /// The notice below the switch can be out of date, e.g. after a reset that failed: updating it must not take the question away.
    func testAnOutdatedNoticeDoesNotEndTheQuestion() async throws {
        let sharing = makeSwitch()
        let model = demoModel()
        model.keySharingNotice = "veraltet"
        let (window, _) = try await host(sharing, model)
        defer { window.orderOut(nil); window.contentView = nil }
        await sharing.request(false, in: model)
        try await Task.sleep(for: .milliseconds(300)) // time for the view to follow the notice
        XCTAssertTrue(sharing.confirming)
        // without a question the notice is updated at once
        sharing.confirming = false
        removesKey = false
        await sharing.request(false, in: model)
        XCTAssertNil(model.keySharingNotice)
    }

    /// Updating an outdated notice leaves the reason why switching on just failed; opening the settings again clears it.
    func testAnOutdatedNoticeDoesNotHideWhyAChangeFailed() async throws {
        stored = false
        failure = VaultKeyManager.KeyError.otherKeyInICloud
        let sharing = makeSwitch()
        let model = demoModel()
        model.keySharingNotice = "veraltet"
        let (window, _) = try await host(sharing, model)
        defer { window.orderOut(nil); window.contentView = nil }
        await sharing.request(true, in: model)
        try await Task.sleep(for: .milliseconds(300)) // time for the view to follow the notice
        XCTAssertNil(model.keySharingNotice)
        XCTAssertEqual(sharing.error, failure?.localizedDescription)
        XCTAssertFalse(sharing.isOn)
        sharing.refresh()
        XCTAssertNil(sharing.error)
    }

    private func demoModel() -> AppModel {
        AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }

    private func host(_ sharing: KeychainSharingSwitch, _ model: AppModel) async throws -> (NSWindow, NSHostingView<AnyView>) {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0 // nothing flashes up on the developer's screen
        var appeared = false
        let hosting = NSHostingView(rootView: AnyView(Color.clear.modifier(KeychainSharingQuestion(sharing: sharing))
            .onAppear { appeared = true }.environment(model)))
        window.contentView = hosting
        window.orderFront(nil)
        for _ in 0..<200 where !appeared { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(appeared)
        return (window, hosting)
    }
    #endif
}
