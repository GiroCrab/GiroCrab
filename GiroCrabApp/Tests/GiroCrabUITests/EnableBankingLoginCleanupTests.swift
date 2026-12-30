import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// What takes own Enable Banking applications out of the store shared between devices, and
/// when: a deletion there reaches every device. The store and the default application's
/// store are stand-ins, the iCloud Keychain is never touched.
@MainActor
final class EnableBankingLoginCleanupTests: XCTestCase {
    private final class SharedStore: EnableBankingLoginStore, @unchecked Sendable {
        var apps: [String: Date] = [:]
        var logins: [String: String] = [:]
        var keys: [String: String] = [:]
        var readable = true, writable = true, deletable = true
        /// What another device or the user does at that moment.
        var onLoadLogins: (() -> Void)?, onLoadAppEntries: (() -> Void)?, onDeleteLogin: (() -> Void)?
        func loadApp(id: String) -> EnableBankingApp? { keys[id].map { EnableBankingApp(applicationID: id, pem: $0) } }
        func saveApp(_ app: EnableBankingApp) throws {
            guard writable else { throw CocoaError(.fileWriteUnknown) }
            keys[app.applicationID] = app.pem
            apps[app.applicationID] = Date()
        }
        func loadLogins() -> [String: String]? {
            onLoadLogins?()
            return readable ? logins : nil
        }
        func saveLogin(syncKey: String, applicationID: String) throws {
            guard writable else { throw CocoaError(.fileWriteUnknown) }
            logins[syncKey] = applicationID
        }
        func deleteLogin(syncKey: String) throws {
            guard deletable else { throw CocoaError(.fileWriteUnknown) }
            logins[syncKey] = nil
            onDeleteLogin?()
        }
        func loadAppEntries() -> [String: Date]? {
            onLoadAppEntries?()
            return apps
        }
        func deleteApp(id: String) throws { apps[id] = nil; keys[id] = nil }
    }

    private final class NoDefaultStore: EnableBankingKeyStore {
        func load() -> EnableBankingApp? { nil }
        func save(_ app: EnableBankingApp) throws {}
    }

    /// A second object for the same vault that can fail to list the logins.
    private final class UnlistableVault: Vault, @unchecked Sendable {
        var fails = false
        convenience init(copying vault: Vault) { self.init(unsafeFromHandle: vault.uniffiCloneHandle()) }
        override func listEnableBankingLogins() throws -> [EnableBankingLoginApp] {
            if fails { throw CocoaError(.fileReadUnknown) }
            return try super.listEnableBankingLogins()
        }
    }

    private static let pem: String = {
        let attributes = [kSecAttrKeyType: kSecAttrKeyTypeRSA, kSecAttrKeySizeInBits: 2048] as CFDictionary
        let key = SecKeyCreateRandomKey(attributes, nil)!  // in memory only
        let der = SecKeyCopyExternalRepresentation(key, nil)! as Data
        return "-----BEGIN RSA PRIVATE KEY-----\n" + der.base64EncodedString(options: [.lineLength64Characters, .endLineWithLineFeed])
            + "\n-----END RSA PRIVATE KEY-----"
    }()

    private let long = Date().addingTimeInterval(-EnableBankingLoginSync.unusedAppGrace - 60)
    private var model: AppModel!
    private var vault: Vault!
    private var store: SharedStore!
    private var dir: URL!
    private var first: Int64 = 0

    override func setUp() async throws {
        clearBankingBlock()
        VaultKeyManager.shared.syncViaICloudKeychain = true
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("eb-cleanup-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        vault = try AppModel.openSeededDemoVault(at: dir.appendingPathComponent("v.girocrab"), key: Data(repeating: 7, count: 32))
        first = try addLogin("eins", app: "app-a")
        _ = try addLogin("zwei", app: "app-b")
        try vault.setSetting(key: "enablebanking.application_id", value: "app-default")
        store = SharedStore()
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.enableBankingLoginStore = store
        model.enableBankingKeyStore = NoDefaultStore()
    }

    override func tearDown() async throws {
        model.stopAutoSync()
        VaultKeyManager.shared.syncViaICloudKeychain = false
        clearBankingBlock()
        (model, vault) = (nil, nil)
        try? FileManager.default.removeItem(at: dir)
    }

    private func addLogin(_ name: String, app: String) throws -> Int64 {
        let id = try vault.addBankConnection(connector: .enableBanking, displayName: name, loginName: name)
        _ = try vault.setConnectionEnableBankingApp(connectionId: id, applicationId: app, privateKeyPem: Self.pem)
        return id
    }

    private func syncKey(_ id: Int64) throws -> String {
        try XCTUnwrap(vault.listEnableBankingLogins().first { $0.connectionId == id }).syncKey
    }

    /// Opens the vault as the app does and waits for the sync that follows.
    private func open(afterUnlock: Bool = false) async throws {
        model.enableBankingLoginTask = nil
        if afterUnlock {
            model.vaultState = .unlocking
            await model.useOwnVaultAfterUnlock(vault, hop: Task {})
        } else {
            model.useVault(vault, demo: false)
        }
        model.stopAutoSync()
        for _ in 0..<1000 where model.enableBankingLoginTask == nil { try await Task.sleep(for: .milliseconds(10)) }
        try await XCTUnwrap(model.enableBankingLoginTask, "opening the vault started no sync").value
    }

    /// An application no login uses, written and seen unused long ago.
    private func addUnusedApp() throws {
        store.apps["app-old"] = long
        let noted = try JSONEncoder().encode(["app-old": long, "app-rewritten": long])
        try vault.setSetting(key: AppModel.unusedAppsKey, value: String(decoding: noted, as: UTF8.self))
    }

    // MARK: Deleting a login

    func testRemovingALoginTakesItsAssignmentOutOfTheStore() async throws {
        try await open()
        let gone = try syncKey(first)
        XCTAssertEqual(store.logins.count, 2)
        model.removeConnection(first)
        await model.enableBankingLoginTask?.value
        XCTAssertNil(store.logins[gone])
        XCTAssertEqual(Array(store.logins.values), ["app-b"])
        XCTAssertEqual(store.apps.keys.sorted(), ["app-a", "app-b"], "the key itself waits")
    }

    /// The login changed to another application whose upload failed: the store still holds the one shared
    /// before. That one goes as well, but not what another device chose since.
    func testRemovingALoginTakesOutTheApplicationSharedBeforeAFailedUpload() async throws {
        for (stored, stays) in [("app-a", false), ("app-other", true)] {
            store.writable = true
            try await open()
            let id = try addLogin("drei-\(stored)", app: "app-a")
            try await open()
            let gone = try syncKey(id)
            XCTAssertEqual(store.logins[gone], "app-a")
            store.writable = false
            model.setConnectionEnableBankingApp(id, applicationID: "app-c", pem: Self.pem)
            await model.enableBankingLoginTask?.value
            XCTAssertEqual(store.logins[gone], "app-a", "the upload failed")
            store.logins[gone] = stored
            model.removeConnection(id)
            await model.enableBankingLoginTask?.value
            XCTAssertEqual(store.logins[gone] != nil, stays, stored)
        }
    }

    /// Locked right after the deletion, or the store refused it: the next opening catches up.
    func testAnAssignmentThatCouldNotGoIsRemovedOnTheNextOpening() async throws {
        for locks in [true, false] {
            try await open()
            let id = try addLogin("drei", app: "app-c")
            model.reloadAll()
            model.syncEnableBankingLogins(.force(id))
            await model.enableBankingLoginTask?.value
            let gone = try syncKey(id)
            XCTAssertEqual(store.logins[gone], "app-c")
            store.deletable = locks
            model.removeConnection(id)
            let removal = model.enableBankingLoginTask
            if locks { model.releaseVaultState() }  // what `lock()` does with the vault
            await removal?.value
            XCTAssertEqual(store.logins[gone], "app-c")
            store.deletable = true
            try await open()
            XCTAssertNil(store.logins[gone], "locks: \(locks)")
            XCTAssertEqual(try vault.getSetting(key: AppModel.forgottenLoginsKey) ?? "", "")
        }
    }

    /// Another device chose a different application, or the login is back: catching up leaves it.
    func testCatchingUpLeavesAssignmentsStillInUse() async throws {
        try await open()
        let present = try syncKey(first)
        (store.logins["login-elsewhere"], store.logins["login-gone"]) = ("app-new", "app-a")
        let noted = try JSONEncoder().encode([present: ["app-a"], "login-elsewhere": ["app-a"], "login-gone": ["app-a"]])
        try vault.setSetting(key: AppModel.forgottenLoginsKey, value: String(decoding: noted, as: UTF8.self))
        model.forgetEnableBankingLogin(syncKey: "login-unknown", applicationIDs: ["app-a"])
        await model.enableBankingLoginTask?.value
        XCTAssertEqual(store.logins[present], "app-a")
        XCTAssertEqual(store.logins["login-elsewhere"], "app-new")
        XCTAssertNil(store.logins["login-gone"], "control: the noted deletions were read")
        XCTAssertEqual(try vault.getSetting(key: AppModel.forgottenLoginsKey) ?? "", "")
    }

    /// Another device chooses a new application for a login while the removals run.
    func testAnAssignmentChangedDuringTheRemovalsStays() async throws {
        try await open()
        (store.logins["gone-1"], store.logins["gone-2"]) = ("app-a", "app-a")
        try vault.setSetting(key: AppModel.forgottenLoginsKey, value: #"{"gone-1":["app-a"]}"#)
        store.onDeleteLogin = { [store] in for key in ["gone-1", "gone-2"] where store!.logins[key] != nil { store!.logins[key] = "app-new" } }
        model.forgetEnableBankingLogin(syncKey: "gone-2", applicationIDs: ["app-a"])
        await model.enableBankingLoginTask?.value
        XCTAssertEqual(["gone-1", "gone-2"].compactMap { store.logins[$0] }, ["app-new"])
    }

    /// Deleted, added again and deleted once more while the first removal still runs: the second is not lost.
    func testASecondDeletionDuringTheRemovalIsNotLost() async throws {
        try await open()
        let gone = try syncKey(first)
        var reads = 0
        store.onLoadLogins = { [model, vault, first] in
            reads += 1
            if reads == 1 { // the login is here again, the first removal leaves its assignment
                DispatchQueue.main.sync { MainActor.assumeIsolated { model!.forgetEnableBankingLogin(syncKey: gone, applicationIDs: ["app-a"]) } }
            } else {
                try? vault!.deleteBankConnection(connectionId: first)
            }
        }
        model.forgetEnableBankingLogin(syncKey: gone, applicationIDs: ["app-a"])
        let firstRemoval = model.enableBankingLoginTask
        await firstRemoval?.value
        await model.enableBankingLoginTask?.value
        XCTAssertNil(store.logins[gone])
        XCTAssertEqual(try vault.getSetting(key: AppModel.forgottenLoginsKey) ?? "", "")
    }

    /// The vault cannot list its logins: the login still goes, and its assignment is not lost.
    func testALoginDeletedWhileTheListFailsIsForgottenLater() async throws {
        let unlistable = UnlistableVault(copying: vault)
        vault = unlistable
        try await open()
        let gone = try syncKey(first)
        unlistable.fails = true
        model.removeConnection(first)
        await model.enableBankingLoginTask?.value
        XCTAssertEqual(store.logins[gone], "app-a")
        unlistable.fails = false
        XCTAssertFalse(try vault.listEnableBankingLogins().contains { $0.connectionId == first })
        try await open()
        XCTAssertNil(store.logins[gone])
    }

    // MARK: Opening the vault

    /// A login here switches to an application right before that would be removed as unused.
    func testAnApplicationChosenHereMeanwhileStays() async throws {
        try addUnusedApp()
        var reads = 0
        store.onLoadAppEntries = { [vault, first] in
            reads += 1
            guard reads == 2 else { return }
            _ = try? vault!.setConnectionEnableBankingApp(connectionId: first, applicationId: "app-old", privateKeyPem: Self.pem)
        }
        try await open()
        XCTAssertEqual(reads, 2)
        XCTAssertNotNil(store.apps["app-old"])
    }

    /// A read that fails says nothing about use: nothing goes, and the wait goes on as noted.
    func testAFailedReadKeepsTheApplicationAndItsDate() {
        let since = ["app-old": long]
        for failing in 1...2 {
            store.apps = since
            var reads = 0
            store.onLoadLogins = { [store] in reads += 1; store!.readable = reads != failing }
            let left = EnableBankingLoginSync.removeUnusedApps(from: store, gate: EnableBankingUploadGate(), here: { [] }, since: since, now: Date())
            XCTAssertEqual(store.apps, since, "read \(failing)")
            XCTAssertEqual(left, since, "read \(failing)")
        }
    }

    /// Both ways a vault opens remove an application unused for long enough, and only that.
    func testOpeningRemovesAnApplicationUnusedForLong() async throws {
        for afterUnlock in [true, false] {
            store.apps["app-default"] = long
            store.apps["app-rewritten"] = Date()  // its login may still be on the way
            try addUnusedApp()
            try await open(afterUnlock: afterUnlock)
            XCTAssertEqual(store.apps.keys.sorted(), ["app-a", "app-b", "app-default", "app-rewritten"], "after unlock: \(afterUnlock)")
        }
    }

    /// The key was written long ago, but its last login is gone only now: the wait starts now.
    func testTheWaitStartsWhenTheApplicationIsFirstSeenUnused() async throws {
        try await open()
        store.apps["app-a"] = long
        model.removeConnection(first)
        await model.enableBankingLoginTask?.value
        try await open()
        XCTAssertNotNil(store.apps["app-a"])
        try await open()
        XCTAssertNotNil(store.apps["app-a"], "still waiting")
    }

    /// Anything that did not come through keeps every key.
    func testNothingIsRemovedWhenTheSyncWasIncomplete() async throws {
        let key = try syncKey(first)
        let cases: [(String, () -> Void)] = [
            ("store unreadable", { self.store.readable = false }),
            ("upload failed", { self.store.writable = false }),
            ("key of another device's choice not there yet", {
                try? self.vault.markEnableBankingLoginSynced(connectionId: self.first, applicationId: "app-a")
                self.store.logins[key] = "app-late"
            }),
            ("changed on two devices", {
                try? self.vault.markEnableBankingLoginSynced(connectionId: self.first, applicationId: "app-x")
                self.store.logins[key] = "app-late"
                self.store.keys["app-late"] = Self.pem
            }),
        ]
        for (name, prepare) in cases {
            (store.readable, store.writable, store.logins) = (true, true, [:])
            try addUnusedApp()
            prepare()
            try await open()
            XCTAssertNotNil(store.apps["app-old"], name)
        }
    }

    /// Another device tidied up a key before this device's assignment reached it.
    func testAMissingKeyOfASharedAssignmentIsSharedAgain() async throws {
        try await open()
        try store.deleteApp(id: "app-a")
        try await open()
        XCTAssertNotNil(store.keys["app-a"])
    }

    // MARK: The switch in the settings

    /// Off: neither deleting a login nor opening the vault changes what other devices see.
    /// On again: nothing they use goes.
    func testWithSharingOffTheStoreStaysAsItIs() async throws {
        try await open()
        try addUnusedApp()
        let (logins, apps) = (store.logins, store.apps)
        VaultKeyManager.shared.syncViaICloudKeychain = false
        model.enableBankingLoginTask = nil
        model.removeConnection(first)
        model.useVault(vault, demo: false)
        model.stopAutoSync()
        try await Task.sleep(for: .milliseconds(300))
        await model.enableBankingLoginTask?.value
        XCTAssertEqual(store.logins, logins)
        XCTAssertEqual(store.apps, apps)

        VaultKeyManager.shared.syncViaICloudKeychain = true
        try await open()
        XCTAssertEqual(store.logins, logins, "the login deleted meanwhile may still be in use elsewhere")
        XCTAssertEqual(store.apps.keys.sorted(), ["app-a", "app-b"])
    }

    /// Switched off while the removals run: nothing goes any more, and it stays noted.
    func testSwitchingSharingOffMeanwhileStopsTheRemovals() async throws {
        try await open()
        try addUnusedApp()
        var reads = 0
        store.onLoadAppEntries = {
            reads += 1
            if reads == 2 { VaultKeyManager.shared.syncViaICloudKeychain = false }
        }
        try await open()
        XCTAssertEqual(reads, 2)
        XCTAssertNotNil(store.apps["app-old"])
        XCTAssertTrue(try XCTUnwrap(vault.getSetting(key: AppModel.unusedAppsKey)).contains("app-old"))

        VaultKeyManager.shared.syncViaICloudKeychain = true
        store.onLoadAppEntries = nil
        let gone = try syncKey(first)
        store.onLoadLogins = { VaultKeyManager.shared.syncViaICloudKeychain = false }
        model.removeConnection(first)
        await model.enableBankingLoginTask?.value
        XCTAssertEqual(store.logins[gone], "app-a")

        VaultKeyManager.shared.syncViaICloudKeychain = true
        store.onLoadLogins = nil
        try await open()
        XCTAssertNil(store.logins[gone], "caught up")
        XCTAssertNil(store.apps["app-old"], "caught up")
    }

    // MARK: The default application

    /// A refused write must not take the stored key along; only a missing item is added.
    func testAFailedWriteOfTheDefaultApplicationDeletesNothing() throws {
        var added = 0
        func write(_ update: OSStatus) throws {
            try KeychainEnableBankingKeyStore.write(Data([1]), [:], update: { _, _ in update }, add: { _ in added += 1; return errSecSuccess })
        }
        XCTAssertThrowsError(try write(errSecInteractionNotAllowed))
        XCTAssertNoThrow(try write(errSecSuccess))
        XCTAssertEqual(added, 0)
        XCTAssertNoThrow(try write(errSecItemNotFound))
        XCTAssertEqual(added, 1)
    }
}
