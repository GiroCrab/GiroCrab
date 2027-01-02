import Security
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

    /// An application counts as unused only when no login uses it, here or in the store.
    func testApplicationsOfAnyLoginAreInUse() {
        let day = Date(timeIntervalSince1970: 1_800_000_000)
        let stored = ["app-free": day, "app-in-store": day, "app-here": day, "app-default": day]
        let unused = Sync.unusedApps(stored: stored, storeLogins: ["login-1": " app-in-store\n", "login-2": ""],
                                     here: ["app-here", "", "app-default "])
        XCTAssertEqual(unused, ["app-free": day])
        XCTAssertEqual(Sync.unusedApps(stored: [:], storeLogins: [:], here: []), [:])
    }

    /// Another device takes an old application into use while this one tidies up: the
    /// key stays, since a deletion here would remove it everywhere.
    func testAnApplicationTakenIntoUseMeanwhileStays() {
        final class Shared: EnableBankingLoginStore {
            var apps: [String: Date] = [:]
            var logins: [String: EnableBankingLoginEntry] = [:]
            var reads = 0
            func loadApp(id: String) -> EnableBankingApp? { nil }
            func saveApp(_ app: EnableBankingApp) throws {}
            func addMissingApp(_ app: EnableBankingApp) throws {}
            func saveLogin(syncKey: String, entry: EnableBankingLoginEntry, replacing: EnableBankingLoginEntry?) throws {}
            func loadLogins() -> [String: EnableBankingLoginEntry]? {
                reads += 1
                if reads == 2 { logins["login-of-another-device"] = .init(applicationID: "app-a") }
                return logins
            }
            func loadAppEntries() -> [String: Date]? { apps }
            func deleteApp(id: String) throws { apps[id] = nil }
        }
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let store = Shared()
        let old = now.addingTimeInterval(-Sync.unusedAppGrace)
        store.apps = ["app-a": old, "app-b": old]
        let left = Sync.removeUnusedApps(from: store, gate: EnableBankingUploadGate(), here: { [] }, since: store.apps, now: now)
        XCTAssertEqual(store.apps.keys.sorted(), ["app-a"])
        XCTAssertEqual(left, [:], "in use again: the wait starts over")
    }

    func testMissingAndEmptyStampsAreLegacyButInvalidStampsStopTheRead() {
        let written = Date(timeIntervalSince1970: 2)
        func read(_ stamp: Any?) -> EnableBankingLoginEntry? {
            EnableBankingLoginEntry.fromKeychain(applicationID: "app-a", modified: written, attribute: stamp)
        }
        let legacy = EnableBankingLoginEntry(applicationID: "app-a", modified: written)
        XCTAssertEqual(read(nil), legacy)
        XCTAssertEqual(read(Data()), legacy)
        XCTAssertEqual(read(Data("1000".utf8))?.createdMs, 1000)
        let revived = EnableBankingLoginEntry(applicationID: "app-a", createdMs: 1000, previousDeletedMs: 999, modified: written)
        XCTAssertEqual(read(revived.attribute), revived)
        XCTAssertNil(read(Data("1000:1000".utf8)))
        XCTAssertNil(read(Data("1000:bad".utf8)))
        XCTAssertNil(read(Data("1000:999:998".utf8)))
        XCTAssertNil(read(Data("-1".utf8)))
        XCTAssertNil(read(Data("invalid".utf8)))
        XCTAssertNil(read("1000"))
    }

    func testKeychainUpdateAndDeleteRecheckTheObservedAssignment() throws {
        let store = KeychainEnableBankingLoginStore()
        let written = Date(timeIntervalSince1970: 42)
        let stamps: [Int64?] = [nil, 1000]
        for stamp in stamps {
            let observed = EnableBankingLoginEntry(applicationID: "app-a", createdMs: stamp, modified: written)
            var item: [String: Any] = [
                kSecValueData as String: Data("app-a".utf8),
                kSecAttrModificationDate as String: written,
            ]
            if let attribute = observed.attribute { item[kSecAttrGeneric as String] = attribute }
            let query = try store.matchingLogin("test", observed) { lookup in
                XCTAssertEqual(lookup[kSecAttrAccount as String] as? String, "login.test")
                XCTAssertEqual(lookup[kSecReturnAttributes as String] as? Bool, true)
                XCTAssertEqual(lookup[kSecReturnData as String] as? Bool, true)
                return item
            }
            XCTAssertEqual(query[kSecAttrGeneric as String] as? Data, observed.attribute)
            XCTAssertNil(query[kSecReturnData as String])
            XCTAssertNil(query[kSecReturnAttributes as String])
            XCTAssertThrowsError(try store.matchingLogin("test", observed, read: { _ in nil }))
            // Same generation and write date, but the application changed.
            item[kSecValueData as String] = Data("app-b".utf8)
            XCTAssertThrowsError(try store.matchingLogin("test", observed, read: { _ in item }))
            item[kSecValueData as String] = Data("app-a".utf8)
            item[kSecAttrModificationDate as String] = written.addingTimeInterval(1)
            XCTAssertThrowsError(try store.matchingLogin("test", observed, read: { _ in item }))
            item[kSecAttrModificationDate as String] = written
            item[kSecAttrGeneric as String] = Data("3000:2000".utf8)
            XCTAssertThrowsError(try store.matchingLogin("test", observed, read: { _ in item }))
        }
    }

    func testOldAssignmentsUseTheLastWriteOnlyWhenTheLoginAgeIsUnknown() {
        let before = Date(timeIntervalSince1970: 1)
        let after = Date(timeIntervalSince1970: 3)
        func belongs(_ created: Int64?, _ modified: Date?) -> Bool {
            EnableBankingLoginEntry(applicationID: "app-a", createdMs: created, modified: modified)
                .belongsToDeletedLogin(deletedMs: 2000)
        }
        XCTAssertTrue(belongs(1000, after), "a late upload of the old login")
        XCTAssertFalse(belongs(3000, before), "a new login with the same application")
        XCTAssertTrue(belongs(nil, before))
        XCTAssertFalse(belongs(nil, after))
        XCTAssertFalse(belongs(nil, nil))
    }

    /// The demo vault never shares (or takes over) a login's application.
    @MainActor
    func testDemoVaultNeverSharesLogins() async throws {
        final class Recorder: EnableBankingLoginStore {
            var loads = 0
            var saved: [[String: String]] = []
            func loadApp(id: String) -> EnableBankingApp? { nil }
            func saveApp(_ app: EnableBankingApp) throws {}
            func addMissingApp(_ app: EnableBankingApp) throws {}
            func loadLogins() -> [String: EnableBankingLoginEntry]? { loads += 1; return [:] }
            func saveLogin(syncKey: String, entry: EnableBankingLoginEntry, replacing: EnableBankingLoginEntry?) throws { saved.append([syncKey: entry.applicationID]) }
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
