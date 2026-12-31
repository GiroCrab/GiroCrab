import Security
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// After a pasted key opens the synced vault, the app leaves the demo and remembers real data (#308).
@MainActor
final class KeyAdoptionTests: XCTestCase {
    private let realDataKey = "girocrab.hasRealData"
    private var saved: Any?

    override func setUp() {
        saved = AppDefaults.store.object(forKey: realDataKey)
        AppDefaults.store.set(false, forKey: realDataKey)
    }

    override func tearDown() {
        if let saved { AppDefaults.store.set(saved, forKey: realDataKey) } else { AppDefaults.store.removeObject(forKey: realDataKey) }
    }

    func test_adoption_with_synced_data_leaves_demo_and_marks_real_data() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertTrue(model.demoActive)
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("adopt-\(UUID().uuidString).girocrab")
        defer { for s in ["", "-wal", "-shm"] { try? FileManager.default.removeItem(atPath: url.path + s) } }
        let v = try Vault.open(path: url.path, key: Data(repeating: 7, count: 32))
        _ = try v.seedDemoData() // stands in for the merged snapshot: accounts exist
        model.finishKeyAdoption(vault: v)
        XCTAssertFalse(model.demoActive)
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertEqual(AppDefaults.store.object(forKey: realDataKey) as? Bool, true)
        model.stopAutoSync()
        CloudSyncManager.shared.stopAutoSync()
    }

    func test_adoption_without_data_stays_in_demo() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("adopt-\(UUID().uuidString).girocrab")
        defer { for s in ["", "-wal", "-shm"] { try? FileManager.default.removeItem(atPath: url.path + s) } }
        let v = try Vault.open(path: url.path, key: Data(repeating: 7, count: 32))
        model.finishKeyAdoption(vault: v)
        XCTAssertTrue(model.demoActive)
        XCTAssertEqual(AppDefaults.store.object(forKey: realDataKey) as? Bool, false)
    }

    func test_invalid_key_fails_inline_without_leaving_the_sheet_state() {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.showSettings = true
        XCTAssertEqual(model.keyAdoption, .idle)
        model.adoptSyncKey("kein schluessel")
        guard case .failed = model.keyAdoption else { return XCTFail("expected .failed, got \(model.keyAdoption)") }
        XCTAssertTrue(model.showSettings)
        XCTAssertTrue(model.demoActive)
        XCTAssertEqual(model.vaultState, .open)
    }

    func test_paste_in_demo_without_own_vault_opens_own_vault_and_defers_adoption() {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var unlockRequested = false
        model.requestOwnVaultUnlock = { unlockRequested = true }
        model.adoptSyncKey(String(repeating: "ab", count: 32))
        XCTAssertTrue(unlockRequested, "the own vault is created first, not a silent toast + dismiss (#646)")
        XCTAssertEqual(model.keyAdoption, .working)
        XCTAssertNotNil(model.pendingOwnVaultAction)
    }

    func test_paste_while_locked_outside_demo_reports_error() throws {
        let model = AppModel(options: LaunchOptions(arguments: [], environment: [:]))
        guard !model.demoActive, !model.hasOwnVault else { throw XCTSkip("needs a locked, non-demo model") }
        model.adoptSyncKey(String(repeating: "ab", count: 32))
        guard case .failed = model.keyAdoption else { return XCTFail("expected .failed") }
    }

    func test_paste_recovers_existing_vault_after_missing_key_error() async throws {
        let model = AppModel(options: LaunchOptions(arguments: [], environment: [:]))
        guard !model.demoActive, !model.hasOwnVault else { throw XCTSkip("needs a locked, non-demo model") }
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("recover-\(UUID().uuidString).girocrab")
        defer { for s in ["", "-wal", "-shm"] { try? FileManager.default.removeItem(atPath: url.path + s) } }

        let key = Data(repeating: 0xAB, count: 32)
        do {
            let seeded = try Vault.open(path: url.path, key: key)
            _ = try seeded.seedDemoData()
        }

        var storedKey: Data?
        model.recoveryVaultURLOverride = url
        AppDefaults.store.set(true, forKey: AppModel.vaultBackedUpKey) // backed up once
        defer { AppDefaults.store.removeObject(forKey: AppModel.vaultBackedUpKey) }
        model.storeRecoveredKeyHandler = {
            XCTAssertFalse(AppDefaults.store.bool(forKey: AppModel.vaultBackedUpKey), "forgotten before the new key is usable (#3032)")
            storedKey = $0
        }
        model.vaultState = .failed(VaultKeyManager.KeyError.keyMissing.localizedDescription)
        XCTAssertTrue(model.isMissingKeyRecoveryAllowed)

        AppDefaults.store.set(true, forKey: AppModel.vaultBackedUpKey)
        model.adoptSyncKey(key.base64EncodedString())
        for _ in 0..<50 where model.keyAdoption == .working {
            try await Task.sleep(for: .milliseconds(50))
        }

        XCTAssertEqual(model.keyAdoption, .done)
        XCTAssertEqual(storedKey, key)
        XCTAssertFalse(AppDefaults.store.bool(forKey: AppModel.vaultBackedUpKey), "reminds again (#3032)")
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertTrue(model.hasOwnVault)
        model.stopAutoSync()
        CloudSyncManager.shared.stopAutoSync()
    }

    /// A stored key that does not fit is no dead end, and a damaged file, which looks the same, stays as it is.
    func test_paste_is_offered_when_the_stored_key_does_not_fit() async throws {
        let key = Data(repeating: 0xAB, count: 32)
        for damaged in [false, true] {
            let url = FileManager.default.temporaryDirectory.appendingPathComponent("recover-damaged-\(UUID().uuidString).girocrab")
            defer { for s in ["", "-wal", "-shm"] { try? FileManager.default.removeItem(atPath: url.path + s) } }
            if damaged {
                try Data(repeating: 0x5C, count: 8192).write(to: url)
            } else {
                _ = try Vault.open(path: url.path, key: key).seedDemoData()
            }
            let before = try Data(contentsOf: url)
            let model = AppModel(options: LaunchOptions(arguments: [], environment: [:]))
            var storedKey: Data?
            model.recoveryVaultURLOverride = url
            model.storeRecoveredKeyHandler = { storedKey = $0 }
            do {
                _ = try await model.openOwnVault(path: url.path, key: Data(repeating: 1, count: 32), others: [Data(repeating: 2, count: 32)])
                XCTFail("wrong keys")
            } catch { model.vaultState = .failed(describe(error)) }
            XCTAssertTrue(model.isMissingKeyRecoveryAllowed)

            model.adoptSyncKey(key.base64EncodedString())
            for _ in 0..<200 where model.keyAdoption == .working { try await Task.sleep(for: .milliseconds(50)) }
            XCTAssertEqual(model.hasOwnVault, !damaged)
            XCTAssertEqual(storedKey, damaged ? nil : key)
            if damaged { XCTAssertEqual(try Data(contentsOf: url), before) }
            model.stopAutoSync()
            CloudSyncManager.shared.stopAutoSync()
        }
    }

    func test_locking_during_adoption_stays_locked() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("adopt-lock-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let cloud = CloudSyncManager.shared
        cloud.setFolderForTesting(folder)
        defer { cloud.setFolderForTesting(nil); try? FileManager.default.removeItem(at: folder) }

        let model = AppModel(options: LaunchOptions(arguments: ["--fresh-vault"], environment: [:]))
        let key = Data(repeating: 7, count: 32) // the vault's own key: nothing to rekey or store
        let v = try AppModel.openSeededDemoVault(at: folder.appendingPathComponent("own.sqlite"), key: key)
        model.lock()
        model.vaultState = .unlocking // like `unlock()`
        await model.adoptOpenedOwnVault(v, isEmpty: false)
        XCTAssertEqual(model.vaultState, .open)
        var lockedMidway = false
        model.readCurrentKey = {
            model.lock()
            lockedMidway = model.vaultState == .locked
            return key
        }
        model.adoptSyncKey(key.base64EncodedString())
        for _ in 0..<200 where model.keyAdoption == .working { try await Task.sleep(for: .milliseconds(50)) }

        XCTAssertTrue(lockedMidway)
        XCTAssertEqual(model.keyAdoption, .idle)
        XCTAssertEqual(model.vaultState, .locked)
        XCTAssertFalse(model.isUnlocked)
        XCTAssertFalse(model.hasOwnVault)
        cloud.stopAutoSync()
    }

    /// `--fresh-vault`: the key in the keychain belongs to the user's real vault, not to this one.
    func test_paste_into_the_developer_vault_leaves_the_real_key_alone() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("adopt-fresh-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let cloud = CloudSyncManager.shared
        cloud.setFolderForTesting(folder)
        defer { cloud.setFolderForTesting(nil); try? FileManager.default.removeItem(at: folder) }

        let model = AppModel(options: LaunchOptions(arguments: ["--fresh-vault"], environment: [:]))
        let v = try AppModel.openSeededDemoVault(at: folder.appendingPathComponent("own.sqlite"), key: Data(repeating: 7, count: 32))
        model.lock()
        model.vaultState = .unlocking // like `unlock()`
        await model.adoptOpenedOwnVault(v, isEmpty: false)
        nonisolated(unsafe) var changed = false
        model.keyManager = VaultKeyManager(keychain: AdvanziaKeychainClient(
            copy: { _ in (errSecSuccess, Data(repeating: 9, count: 32)) }, add: { _ in changed = true; return errSecSuccess },
            update: { _, _ in changed = true; return errSecSuccess }, delete: { _ in changed = true; return errSecSuccess }), ownerCheck: {})
        model.adoptSyncKey(String(repeating: "ab", count: 32))
        for _ in 0..<200 where model.keyAdoption == .working { try await Task.sleep(for: .milliseconds(50)) }

        XCTAssertFalse(changed)
        XCTAssertEqual(model.keyAdoption, .failed(VaultKeyManager.KeyError.throwAwayKey.localizedDescription))
        model.stopAutoSync()
        cloud.stopAutoSync()
    }

    func test_paste_with_wrong_key_keeps_missing_key_recovery_open() async throws {
        let model = AppModel(options: LaunchOptions(arguments: [], environment: [:]))
        guard !model.demoActive, !model.hasOwnVault else { throw XCTSkip("needs a locked, non-demo model") }
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("recover-wrong-\(UUID().uuidString).girocrab")
        defer { for s in ["", "-wal", "-shm"] { try? FileManager.default.removeItem(atPath: url.path + s) } }

        do {
            let seeded = try Vault.open(path: url.path, key: Data(repeating: 0x11, count: 32))
            _ = try seeded.seedDemoData()
        }

        var storedKey: Data?
        model.recoveryVaultURLOverride = url
        model.storeRecoveredKeyHandler = { storedKey = $0 }
        model.vaultState = .failed(VaultKeyManager.KeyError.keyMissing.localizedDescription)

        AppDefaults.store.set(true, forKey: AppModel.vaultBackedUpKey)
        defer { AppDefaults.store.removeObject(forKey: AppModel.vaultBackedUpKey) }
        model.adoptSyncKey(Data(repeating: 0x22, count: 32).base64EncodedString())
        for _ in 0..<50 where model.keyAdoption == .working {
            try await Task.sleep(for: .milliseconds(50))
        }

        guard case .failed = model.keyAdoption else { return XCTFail("expected .failed, got \(model.keyAdoption)") }
        XCTAssertNil(storedKey)
        XCTAssertTrue(AppDefaults.store.bool(forKey: AppModel.vaultBackedUpKey), "the key did not change")
        XCTAssertFalse(model.hasOwnVault)
    }
}
