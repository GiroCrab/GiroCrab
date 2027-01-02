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
        var logins: [String: EnableBankingLoginEntry] = [:]
        var keys: [String: String] = [:]
        var readable = true, writable = true, deletable = true
        /// What another device or the user does at that moment.
        var onLoadLogins: (() -> Void)?, onLoadAppEntries: (() -> Void)?, onDeleteLogin: (() -> Void)?
        var beforeSave: ((String) -> Void)?
        var beforeAddApp: (() -> Void)?
        func loadApp(id: String) -> EnableBankingApp? { keys[id].map { EnableBankingApp(applicationID: id, pem: $0) } }
        func saveApp(_ app: EnableBankingApp) throws {
            guard writable else { throw CocoaError(.fileWriteUnknown) }
            keys[app.applicationID] = app.pem
            apps[app.applicationID] = Date()
        }
        func addMissingApp(_ app: EnableBankingApp) throws {
            beforeAddApp?()
            guard keys[app.applicationID] == nil else { throw CocoaError(.fileWriteUnknown) }
            try saveApp(app)
        }
        func loadLogins() -> [String: EnableBankingLoginEntry]? {
            onLoadLogins?()
            return readable ? logins : nil
        }
        func saveLogin(syncKey: String, entry: EnableBankingLoginEntry, replacing: EnableBankingLoginEntry? = nil) throws {
            beforeSave?(syncKey)
            guard writable, logins[syncKey] == replacing else { throw CocoaError(.fileWriteUnknown) }
            var saved = entry
            saved.modified = Date()
            logins[syncKey] = saved
        }
        func deleteLogin(syncKey: String, matching: EnableBankingLoginEntry) throws {
            guard deletable, matching.modified != nil, logins[syncKey] == matching else { throw CocoaError(.fileWriteUnknown) }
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
        XCTAssertEqual(store.logins.values.map(\.applicationID), ["app-b"])
        XCTAssertEqual(store.apps.keys.sorted(), ["app-a", "app-b"], "the key itself waits")
    }

    /// An upload that is still running must finish before the removal, or it writes the login back.
    func testADeletedLoginIsForgottenAfterARunningUpload() async throws {
        try await open()
        let gone = try syncKey(first)
        let created = try XCTUnwrap(store.logins.removeValue(forKey: gone)?.createdMs)
        let upload = Task<Void, Never> {
            try? await Task.sleep(for: .milliseconds(200))
            do {
                try self.store.saveLogin(syncKey: gone, entry: .init(applicationID: "app-a", createdMs: created))
            } catch {
                XCTFail("Simulated upload failed: \(error)")
            }
        }
        model.enableBankingLoginTask = upload
        model.removeConnection(first)
        await model.enableBankingLoginTask?.value
        await upload.value
        XCTAssertNil(store.logins[gone])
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
            XCTAssertEqual(store.logins[gone]?.applicationID, "app-a")
            store.writable = false
            model.setConnectionEnableBankingApp(id, applicationID: "app-c", pem: Self.pem)
            await model.enableBankingLoginTask?.value
            XCTAssertEqual(store.logins[gone]?.applicationID, "app-a", "the upload failed")
            let created = try XCTUnwrap(store.logins[gone]?.createdMs)
            store.logins[gone] = .init(applicationID: stored, createdMs: created, modified: Date())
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
            XCTAssertEqual(store.logins[gone]?.applicationID, "app-c")
            store.deletable = locks
            model.removeConnection(id)
            let removal = model.enableBankingLoginTask
            if locks { model.releaseVaultState() }  // what `lock()` does with the vault
            await removal?.value
            XCTAssertEqual(store.logins[gone]?.applicationID, "app-c")
            XCTAssertEqual(try vault.enableBankingLoginRemovals().map(\.syncKey), [gone])
            store.deletable = true
            try await open()
            XCTAssertNil(store.logins[gone], "locks: \(locks)")
            XCTAssertTrue(try vault.enableBankingLoginRemovals().isEmpty)
        }
    }

    /// A legacy request covers only a matching unversioned assignment whose login is still gone.
    func testCatchingUpLeavesAssignmentsStillInUse() async throws {
        try await open()
        let present = try syncKey(first)
        store.logins[present] = .init(applicationID: "app-a", modified: long)
        store.logins["login-elsewhere"] = .init(applicationID: "app-new", modified: long)
        store.logins["login-gone"] = .init(applicationID: "app-a", modified: long)
        store.logins["login-new"] = .init(applicationID: "app-a", createdMs: 42, modified: long)
        let noted = try JSONEncoder().encode([present: ["app-a"], "login-elsewhere": ["app-a"],
                                              "login-gone": ["app-a"], "login-new": ["app-a"], "login-unknown": ["app-a"]])
        try vault.setSetting(key: AppModel.forgottenLoginsKey, value: String(decoding: noted, as: UTF8.self))
        model.removeDeletedEnableBankingLogins()
        await model.enableBankingLoginTask?.value
        XCTAssertEqual(store.logins[present]?.applicationID, "app-a")
        XCTAssertEqual(store.logins["login-elsewhere"]?.applicationID, "app-new")
        XCTAssertEqual(store.logins["login-new"]?.createdMs, 42)
        XCTAssertNil(store.logins["login-gone"], "control: the noted deletions were read")
        XCTAssertEqual(try vault.getSetting(key: AppModel.forgottenLoginsKey) ?? "", "")
    }

    /// Another device chooses a new application for a login while the removals run.
    func testAnAssignmentChangedDuringTheRemovalsStays() async throws {
        try await open()
        let gone = ["gone-1", "gone-2"]
        for key in gone { store.logins[key] = .init(applicationID: "app-a", modified: long) }
        try vault.setSetting(key: AppModel.forgottenLoginsKey, value: #"{"gone-1":["app-a"],"gone-2":["app-a"]}"#)
        store.onDeleteLogin = { [store] in
            for key in gone where store!.logins[key] != nil { store!.logins[key] = .init(applicationID: "app-new", modified: Date()) }
        }
        model.removeDeletedEnableBankingLogins()
        await model.enableBankingLoginTask?.value
        store.onDeleteLogin = nil
        XCTAssertEqual(gone.compactMap { store.logins[$0]?.applicationID }, ["app-new"])
    }

    /// Deleted, added again and deleted once more while the first removal still runs: the second is not lost.
    func testASecondDeletionDuringTheRemovalIsNotLost() async throws {
        try await open()
        let gone = try syncKey(first)
        var removed = 0
        store.onDeleteLogin = {
            removed += 1
            guard removed == 1 else { return }
            DispatchQueue.main.sync {
                MainActor.assumeIsolated {
                    do {
                        let id = try self.addLogin("eins", app: "app-c")
                        let login = try XCTUnwrap(self.vault.listEnableBankingLogins().first { $0.connectionId == id })
                        XCTAssertEqual(login.syncKey, gone)
                        try self.store.saveLogin(syncKey: gone, entry: .init(applicationID: "app-c", createdMs: login.createdMs))
                        self.model.removeConnection(id)
                    } catch { XCTFail("could not recreate the login") }
                }
            }
        }
        model.removeConnection(first)
        let firstRemoval = model.enableBankingLoginTask
        await firstRemoval?.value
        await model.enableBankingLoginTask?.value
        store.onDeleteLogin = nil
        XCTAssertEqual(removed, 2)
        XCTAssertNil(store.logins[gone])
        XCTAssertTrue(try vault.enableBankingLoginRemovals().isEmpty)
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
        XCTAssertEqual(store.logins[gone]?.applicationID, "app-a")
        unlistable.fails = false
        XCTAssertFalse(try vault.listEnableBankingLogins().contains { $0.connectionId == first })
        try await open()
        XCTAssertNil(store.logins[gone])
    }

    // MARK: Two vaults sharing one keychain

    /// B starts with a copy taken before A deleted the login. The snapshot for the merge
    /// deliberately remains the deletion, even if A adds the login again afterwards.
    private func deleteOnA(lastAccount: Int64? = nil, appOnB: String? = nil) async throws
        -> (b: Vault, deletion: URL, key: String, created: Int64) {
        let key = try syncKey(first)
        let created = try XCTUnwrap(store.logins[key]?.createdMs)
        let path = dir.appendingPathComponent("b.girocrab").path
        try vault.writeSnapshot(destPath: path)
        let b = try Vault.open(path: path, key: Data(repeating: 7, count: 32))
        if let appOnB {
            // B shares its own choice before A deletes the login. A has not adopted it.
            _ = try b.setConnectionEnableBankingApp(connectionId: first, applicationId: appOnB, privateKeyPem: Self.pem)
            try store.saveApp(EnableBankingApp(applicationID: appOnB, pem: Self.pem))
            try store.saveLogin(syncKey: key, entry: .init(applicationID: appOnB, createdMs: created), replacing: store.logins[key])
            try b.markEnableBankingLoginSynced(connectionId: first, applicationId: appOnB)
        }
        if let lastAccount { model.deleteAccount(lastAccount, archiveFirst: true) }
        else { model.removeConnection(first) }
        await model.enableBankingLoginTask?.value
        XCTAssertFalse(try vault.listEnableBankingLogins().contains { $0.syncKey == key })
        XCTAssertEqual(store.logins[key]?.applicationID, appOnB, "A must leave B's unknown assignment alone")
        XCTAssertTrue(try vault.enableBankingLoginRemovals().isEmpty)
        let deletion = dir.appendingPathComponent("a.girocrab")
        try vault.writeSnapshot(destPath: deletion.path)
        return (b, deletion, key, created)
    }

    private func mergeOnB(_ deletion: URL, key: String) async throws {
        let folder = SyncFolder(dir: dir, deviceID: UUID().uuidString.lowercased())
        let result = folder.merge(vault: vault, peers: [deletion], remoteKey: nil)
        XCTAssertEqual(result.stats.count, 1)
        XCTAssertFalse(try vault.listEnableBankingLogins().contains { $0.syncKey == key })
        XCTAssertEqual(try vault.enableBankingLoginRemovals().map(\.syncKey), [key])
        model.removeDeletedEnableBankingLogins()
        await model.enableBankingLoginTask?.value
        XCTAssertTrue(try vault.enableBankingLoginRemovals().isEmpty)
    }

    func testMergeRemovesTheAssignmentSharedAgainBeforeTheDeletionArrived() async throws {
        try await open()
        let pair = try await deleteOnA()
        vault = pair.b
        try await open()
        XCTAssertEqual(store.logins[pair.key]?.createdMs, pair.created)
        XCTAssertEqual(store.logins[pair.key]?.applicationID, "app-a")
        try await mergeOnB(pair.deletion, key: pair.key)
        XCTAssertNil(store.logins[pair.key])

        let now = Date(), month: TimeInterval = 30 * 24 * 60 * 60
        func tidy(_ since: [String: Date], after: TimeInterval) -> [String: Date] {
            EnableBankingLoginSync.removeUnusedApps(from: store, gate: EnableBankingUploadGate(), here: { [] },
                                                    since: since, now: now.addingTimeInterval(after))
        }
        let unused = tidy([:], after: 0)
        XCTAssertEqual(unused, ["app-a": now])
        XCTAssertEqual(tidy(unused, after: month - 1), unused)
        XCTAssertEqual(store.keys.keys.sorted(), ["app-a", "app-b"])
        XCTAssertTrue(tidy(unused, after: month).isEmpty)
        XCTAssertEqual(Array(store.keys.keys), ["app-b"])
        XCTAssertEqual(store.logins.values.map(\.applicationID), ["app-b"])
    }

    func testLastAccountDeletionAlsoRemovesTheOtherApplicationChosenOnB() async throws {
        try vault.setSetting(key: "enablebanking.use.amex", value: "1")
        try await open()
        first = try XCTUnwrap(model.connections.first { $0.connector == .americanExpress }).id
        model.setConnectionEnableBankingApp(first, applicationID: "app-c", pem: Self.pem)
        await model.enableBankingLoginTask?.value
        let accounts = model.allAccounts.filter { $0.connectionId == first }
        XCTAssertGreaterThan(accounts.count, 1)
        for account in accounts.dropLast() {
            model.deleteAccount(account.id, archiveFirst: true)
            await model.enableBankingLoginTask?.value
            XCTAssertEqual(store.logins[try syncKey(first)]?.applicationID, "app-c")
        }
        let pair = try await deleteOnA(lastAccount: XCTUnwrap(accounts.last).id, appOnB: "app-d")
        vault = pair.b
        try await open()
        XCTAssertEqual(store.logins[pair.key]?.applicationID, "app-d")
        XCTAssertEqual(store.logins[pair.key]?.createdMs, pair.created)
        try await mergeOnB(pair.deletion, key: pair.key)
        XCTAssertNil(store.logins[pair.key])
        XCTAssertEqual(store.logins.values.map(\.applicationID).sorted(), ["app-a", "app-b"])
    }

    /// Only keychain sharing, no vault merge. Both devices can adopt changes
    /// and the older login can still explicitly choose an application.
    func testIndependentLoginsShareBothWaysDespiteDifferentCreationTimes() async throws {
        try await open()
        let a = try XCTUnwrap(vault)
        let key = try syncKey(first)
        let original = try XCTUnwrap(store.logins[key]?.createdMs)
        vault = try AppModel.openSeededDemoVault(at: dir.appendingPathComponent("independent.girocrab"),
                                                 key: Data(repeating: 8, count: 32))
        let second = try vault.addBankConnection(connector: .enableBanking, displayName: "eins", loginName: "eins")
        XCTAssertEqual(try syncKey(second), key)
        try await open()
        let adopted = try XCTUnwrap(vault.listEnableBankingLogins().first { $0.connectionId == second })
        XCTAssertGreaterThan(adopted.createdMs, original)
        XCTAssertEqual(adopted.applicationId, "app-a")
        XCTAssertFalse(model.enableBankingLoginHasConflict(second))
        model.setConnectionEnableBankingApp(second, applicationID: "app-c", pem: Self.pem)
        await model.enableBankingLoginTask?.value
        XCTAssertEqual(store.logins[key]?.applicationID, "app-c")

        vault = a
        try await open()
        XCTAssertEqual(try vault.listEnableBankingLogins().first { $0.connectionId == first }?.applicationId, "app-c")
        model.setConnectionEnableBankingApp(first, applicationID: "app-d", pem: Self.pem)
        await model.enableBankingLoginTask?.value
        XCTAssertEqual(store.logins[key]?.applicationID, "app-d")
        XCTAssertEqual(store.logins[key]?.createdMs, adopted.createdMs)
        XCTAssertNil(store.logins[key]?.previousDeletedMs)
    }

    func testIndependentVaultCanResolveAConflictAfterPeerRecreatesLogin() async throws {
        try await open()
        let a = try XCTUnwrap(vault)
        let key = try syncKey(first)
        let b = try AppModel.openSeededDemoVault(at: dir.appendingPathComponent("independent.girocrab"),
                                                 key: Data(repeating: 8, count: 32))
        let second = try b.addBankConnection(connector: .enableBanking, displayName: "eins", loginName: "eins")
        vault = b
        try await open()
        let original = try XCTUnwrap(b.listEnableBankingLogins().first { $0.connectionId == second })
        XCTAssertEqual(original.syncKey, key)
        XCTAssertEqual(original.applicationId, "app-a")

        vault = a
        try await open()
        model.removeConnection(first)
        await model.enableBankingLoginTask?.value
        XCTAssertNil(store.logins[key])
        _ = try addLogin("eins", app: "app-c")
        try await open()
        let renewed = try XCTUnwrap(store.logins[key])
        XCTAssertEqual(renewed.applicationID, "app-c")
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(renewed.previousDeletedMs), original.createdMs)

        // B never merges with A. Opening or sharing alone must not undo A's choice.
        vault = b
        try await open()
        XCTAssertTrue(model.enableBankingLoginHasConflict(second))
        XCTAssertEqual(try b.listEnableBankingLogins().first { $0.connectionId == second }?.applicationId, "app-a")
        let automatic: [AppModel.EnableBankingLoginShare] = [.shareOnly, .enrolled(second), .force(second + 1)]
        for mode in automatic {
            model.syncEnableBankingLogins(mode)
            await model.enableBankingLoginTask?.value
            XCTAssertEqual(store.logins[key], renewed)
            XCTAssertTrue(model.enableBankingLoginHasConflict(second))
        }
        model.keepEnableBankingLoginApp(second)
        await model.enableBankingLoginTask?.value
        XCTAssertFalse(model.enableBankingLoginHasConflict(second))
        XCTAssertEqual(store.logins[key]?.applicationID, "app-a")
        XCTAssertEqual(store.logins[key]?.createdMs, renewed.createdMs)
        XCTAssertEqual(store.logins[key]?.previousDeletedMs, renewed.previousDeletedMs)

        try addUnusedApp()
        try await open()
        XCTAssertFalse(model.enableBankingLoginHasConflict(second))
        XCTAssertNil(store.apps["app-old"], "matching assignments must not block cleanup")
    }

    func testOldDeletionOnBLeavesTheLoginRecreatedOnAWithTheSameApplication() async throws {
        try await open()
        let pair = try await deleteOnA()
        try store.saveLogin(syncKey: pair.key, entry: .init(applicationID: "app-a", createdMs: pair.created))
        let newID = try addLogin("eins", app: "app-a")
        XCTAssertEqual(try syncKey(newID), pair.key)
        try await open()
        let renewed = try XCTUnwrap(store.logins[pair.key])
        XCTAssertEqual(renewed.applicationID, "app-a")
        XCTAssertGreaterThan(try XCTUnwrap(renewed.createdMs), pair.created)
        XCTAssertGreaterThanOrEqual(try XCTUnwrap(renewed.previousDeletedMs), pair.created)
        vault = pair.b
        try await open()
        XCTAssertEqual(store.logins[pair.key], renewed, "the older vault must not write its creation stamp back")
        try await mergeOnB(pair.deletion, key: pair.key)
        XCTAssertEqual(store.logins[pair.key], renewed)
    }

    func testRecreatedLoginDoesNotAdoptTheFormerApplication() async throws {
        try await open()
        let pair = try await deleteOnA()
        try store.saveLogin(syncKey: pair.key, entry: .init(applicationID: "app-a", createdMs: pair.created))
        let newID = try vault.addBankConnection(connector: .enableBanking, displayName: "eins", loginName: "eins")
        try await open()
        let login = try XCTUnwrap(vault.listEnableBankingLogins().first { $0.connectionId == newID })
        XCTAssertEqual(login.syncKey, pair.key)
        XCTAssertEqual(login.applicationId, "")
        XCTAssertTrue(model.enableBankingLoginHasConflict(newID))
    }

    func testRefreshingALegacyAssignmentDoesNotRewriteItsKey() async throws {
        try await open()
        let key = try syncKey(first)
        let created = try XCTUnwrap(store.logins[key]?.createdMs)
        store.logins[key] = .init(applicationID: "app-a", modified: long)
        store.keys["app-a"] = "peer-key"
        store.apps["app-a"] = long

        try await open()
        XCTAssertEqual(store.logins[key]?.createdMs, created)
        XCTAssertEqual(store.keys["app-a"], "peer-key")
        XCTAssertEqual(store.apps["app-a"], long)
    }

    func testLateUploadCannotOverwriteARecreatedLogin() async throws {
        try await open()
        let pair = try await deleteOnA()
        let replacement = EnableBankingLoginEntry(applicationID: "app-a", createdMs: pair.created + 60_000, modified: Date())
        vault = pair.b
        store.beforeSave = { [store] key in
            if key == pair.key { store!.logins[key] = replacement }
        }
        try await open()
        store.beforeSave = nil
        XCTAssertEqual(store.logins[pair.key], replacement)
        try await mergeOnB(pair.deletion, key: pair.key)
        XCTAssertEqual(store.logins[pair.key], replacement)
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
                self.store.logins[key] = .init(applicationID: "app-late")
            }),
            ("changed on two devices", {
                try? self.vault.markEnableBankingLoginSynced(connectionId: self.first, applicationId: "app-x")
                self.store.logins[key] = .init(applicationID: "app-late")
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
        let key = try syncKey(first)
        let initial = try XCTUnwrap(store.logins[key])
        let created = try XCTUnwrap(initial.createdMs)
        let expectedKey = try XCTUnwrap(store.keys["app-a"])
        let deletions: [Int64?] = [nil, created - 1, created + 1]
        for deleted in deletions {
            var entry = initial
            if let deleted {
                entry.createdMs = created + 2
                entry.previousDeletedMs = deleted
            }
            store.logins[key] = entry
            try store.deleteApp(id: "app-a")
            try await open()
            XCTAssertTrue(store.keys["app-a"] == expectedKey)
            XCTAssertEqual(store.logins[key], entry, "repair only the key, including for a newer login")
        }

        let newest = store.logins[key]
        try store.deleteApp(id: "app-a")
        store.beforeAddApp = { [store] in store!.keys["app-a"] = "peer-key" }
        try await open()
        store.beforeAddApp = nil
        XCTAssertEqual(store.keys["app-a"], "peer-key")
        XCTAssertEqual(store.logins[key], newest)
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
        XCTAssertEqual(store.logins[gone]?.applicationID, "app-a")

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
