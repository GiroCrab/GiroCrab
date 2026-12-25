import XCTest
@testable import GiroCrabUI

/// The bank logins' own Enable Banking applications via the iCloud Keychain
/// (#962): which side wins per login (`EnableBankingLoginSync.reconcile`).
final class EnableBankingLoginSyncTests: XCTestCase {
    private typealias Sync = EnableBankingLoginSync

    func testNothingSharedAndDefaultHereDoesNothing() {
        XCTAssertEqual(Sync.reconcile(here: "", synced: nil, store: nil), .none)
    }

    func testOwnApplicationNotSharedYetUploads() {
        XCTAssertEqual(Sync.reconcile(here: "app-b", synced: nil, store: nil), .upload("app-b"))
    }

    /// The repro of #962: Bank 2 got B on the Mac, the iPhone still uses the default.
    func testDefaultHereTakesOverOtherDevicesApplication() {
        XCTAssertEqual(Sync.reconcile(here: "", synced: nil, store: "app-b"), .adopt("app-b"))
    }

    func testSameOnBothSidesOnlyRemembersIt() {
        XCTAssertEqual(Sync.reconcile(here: "app-b", synced: nil, store: "app-b"), .markSynced("app-b"))
        XCTAssertEqual(Sync.reconcile(here: "app-b", synced: "app-b", store: "app-b"), .none)
    }

    func testChangeOnOtherDeviceWins() {
        XCTAssertEqual(Sync.reconcile(here: "app-b", synced: "app-b", store: "app-c"), .adopt("app-c"))
    }

    func testResetToDefaultOnOtherDeviceArrives() {
        XCTAssertEqual(Sync.reconcile(here: "app-b", synced: "app-b", store: ""), .adopt(""))
    }

    func testChangeHereIsShared() {
        XCTAssertEqual(Sync.reconcile(here: "app-c", synced: "app-b", store: "app-b"), .upload("app-c"))
        // back to the default here: shared as "" so the other devices follow
        XCTAssertEqual(Sync.reconcile(here: "", synced: "app-b", store: "app-b"), .upload(""))
    }

    func testChangeOnBothSidesIsNeverSilentlyReplaced() {
        XCTAssertEqual(Sync.reconcile(here: "app-c", synced: "app-b", store: "app-d"), .conflict)
        // own application here (e.g. pinned) never shared, another one in the store
        XCTAssertEqual(Sync.reconcile(here: "app-a", synced: nil, store: "app-b"), .conflict)
    }

    func testWhitespaceDoesNotCountAsChange() {
        XCTAssertEqual(Sync.reconcile(here: " app-b\n", synced: "app-b", store: "app-b "), .none)
    }

    func testShareOnlyNeverTakesOver() {
        XCTAssertEqual(Sync.filter(.adopt("app-c"), here: "app-b", forced: false, adopting: false), .none)
        XCTAssertEqual(Sync.filter(.conflict, here: "app-b", forced: false, adopting: false), .none)
        XCTAssertEqual(Sync.filter(.upload("app-b"), here: "app-b", forced: false, adopting: false), .upload("app-b"))
    }

    func testSavedHereWinsOverOtherDevice() {
        XCTAssertEqual(Sync.filter(.conflict, here: "app-c", forced: true, adopting: false), .upload("app-c"))
        XCTAssertEqual(Sync.filter(.adopt("app-d"), here: "app-c", forced: true, adopting: false), .upload("app-c"))
        XCTAssertEqual(Sync.filter(.none, here: "app-c", forced: true, adopting: false), .none)
    }

    func testOpenKeepsEveryAction() {
        XCTAssertEqual(Sync.filter(.adopt("app-c"), here: "", forced: false, adopting: true), .adopt("app-c"))
        XCTAssertEqual(Sync.filter(.conflict, here: "app-b", forced: false, adopting: true), .conflict)
    }

    func testNoticeNamesBanksAndShortIDsNeverKeys() throws {
        let notice = try XCTUnwrap(Sync.notice(assigned: [("Bank 2", "0f3c9a71-2b4e-4d1a-9c55-7e8f00a1b2c3"), ("Bank 3", "")],
                                               conflicts: ["Bank 4"]))
        XCTAssertTrue(notice.message.contains("Bank 2"))
        XCTAssertTrue(notice.message.contains("0f3c9a71…"))
        XCTAssertFalse(notice.message.contains("2b4e"))
        XCTAssertTrue(notice.message.contains("Bank 3"))
        XCTAssertTrue(notice.message.contains("Bank 4"))
    }

    func testNoNoticeWhenNothingHappened() {
        XCTAssertNil(Sync.notice(assigned: [], conflicts: []))
    }

    /// Lock/reset closes the gate: no upload writes after it.
    func testClosedUploadGateSkipsWrites() {
        let gate = EnableBankingUploadGate()
        var writes = 0
        XCTAssertTrue(gate.run { writes += 1 })
        gate.close()
        XCTAssertFalse(gate.run { writes += 1 })
        XCTAssertEqual(writes, 1)
    }

    /// An application leaves the store only when no login uses it, here or in the
    /// store, and it has not been written for a while (another device may still be
    /// about to share the login that uses it).
    func testUnusedApplicationsLeaveTheStoreAfterTheGrace() {
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let old = now.addingTimeInterval(-Sync.unusedAppGrace)
        let recent = now.addingTimeInterval(-Sync.unusedAppGrace + 1)
        let stored = ["app-old": old, "app-recent": recent, "app-in-store": old, "app-here": old, "app-default": old]
        let unused = Sync.unusedApps(stored: stored, storeLogins: ["login-1": " app-in-store\n", "login-2": ""],
                                     here: ["app-here", "", "app-default "], now: now)
        XCTAssertEqual(unused, ["app-old"])
        XCTAssertEqual(Sync.unusedApps(stored: [:], storeLogins: [:], here: [], now: now), [])
    }

    /// Another device takes an old application into use while this one tidies up: the
    /// key stays, since a deletion here would remove it everywhere.
    func testAnApplicationTakenIntoUseMeanwhileStays() {
        final class Shared: EnableBankingLoginStore {
            var apps: [String: Date] = [:]
            var logins: [String: String] = [:]
            var reads = 0
            func loadApp(id: String) -> EnableBankingApp? { nil }
            func saveApp(_ app: EnableBankingApp) throws {}
            func saveLogin(syncKey: String, applicationID: String) throws {}
            func loadLogins() -> [String: String]? {
                reads += 1
                if reads == 2 { logins["login-of-another-device"] = "app-a" }
                return logins
            }
            func loadAppEntries() -> [String: Date]? { apps }
            func deleteApp(id: String) throws { apps[id] = nil }
        }
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let store = Shared()
        store.apps = ["app-a": now.addingTimeInterval(-Sync.unusedAppGrace), "app-b": now.addingTimeInterval(-Sync.unusedAppGrace)]
        Sync.removeUnusedApps(from: store, gate: EnableBankingUploadGate(), here: [], now: now)
        XCTAssertEqual(store.apps.keys.sorted(), ["app-a"])
    }

    /// A deleted login is forgotten after an upload that is still running, which would
    /// otherwise write it back.
    @MainActor
    func testADeletedLoginIsForgottenAfterARunningUpload() async throws {
        final class Shared: EnableBankingLoginStore, @unchecked Sendable {
            var logins: [String: String] = [:]
            func loadApp(id: String) -> EnableBankingApp? { nil }
            func saveApp(_ app: EnableBankingApp) throws {}
            func loadLogins() -> [String: String]? { logins }
            func saveLogin(syncKey: String, applicationID: String) throws { logins[syncKey] = applicationID }
            func deleteLogin(syncKey: String) throws { logins[syncKey] = nil }
        }
        let wasOn = VaultKeyManager.shared.syncViaICloudKeychain
        VaultKeyManager.shared.syncViaICloudKeychain = true
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.demoActive = false
        defer {
            model.demoActive = true
            VaultKeyManager.shared.syncViaICloudKeychain = wasOn
        }
        let store = Shared()
        model.enableBankingLoginStore = store
        model.enableBankingLoginTask = Task {
            try? await Task.sleep(for: .milliseconds(200))
            try? store.saveLogin(syncKey: "login-1", applicationID: "app-a")
        }
        model.forgetEnableBankingLogin(syncKey: "login-1")
        await model.enableBankingLoginTask?.value
        XCTAssertEqual(store.logins, [:])
    }

    /// The demo vault never shares (or takes over) a login's application.
    @MainActor
    func testDemoVaultNeverSharesLogins() async throws {
        final class Recorder: EnableBankingLoginStore {
            var loads = 0
            var saved: [[String: String]] = []
            func loadApp(id: String) -> EnableBankingApp? { nil }
            func saveApp(_ app: EnableBankingApp) throws {}
            func loadLogins() -> [String: String]? { loads += 1; return [:] }
            func saveLogin(syncKey: String, applicationID: String) throws { saved.append([syncKey: applicationID]) }
        }
        let wasOn = VaultKeyManager.shared.syncViaICloudKeychain
        VaultKeyManager.shared.syncViaICloudKeychain = true
        defer { VaultKeyManager.shared.syncViaICloudKeychain = wasOn }
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertTrue(model.isDemo)
        let store = Recorder()
        model.enableBankingLoginStore = store
        model.syncEnableBankingLogins(.open)
        await Task.yield()
        XCTAssertEqual(store.loads, 0)
        XCTAssertTrue(store.saved.isEmpty)
    }
}
