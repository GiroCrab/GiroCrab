import XCTest
import WebKit
@testable import GiroCrabUI

@MainActor
final class PortalStoreCleanupTests: XCTestCase {
    /// Ids that are no UUIDs skip WebKit (not usable in a test process) but go through the same list handling.
    /// Two cleanups at once (unlock + deletion) must neither crash nor leave listed stores (#3210).
    func testConcurrentCleanupsEmptyTheList() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertTrue(model.isUnlocked)
        let key = AppModel.removedPortalStoresKey
        let ids = (0..<3).map { "not-a-store-\($0)" }.joined(separator: "\n")
        let seeded = try await model.vaultOffMain { vault in
            try vault.setSetting(key: key, value: ids)
            return try vault.getSetting(key: key)
        }
        XCTAssertEqual(try XCTUnwrap(seeded), ids)

        async let first: Void = model.removeDeletedPortalStores()
        async let second: Void = model.removeDeletedPortalStores()
        _ = await (first, second)

        let left = try await model.vaultOffMain { try $0.getSetting(key: key) }
        // Writing an empty value deletes the setting.
        XCTAssertNil(try XCTUnwrap(left, "Vault must still be open after cleanup"))
    }
    #if os(macOS)
    func testKeychainFailureDoesNotRetainCompletedWebKitCleanup() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let portalID = UUID(), dabID = UUID()
        let portal = AppModel.removedPortalStoresKey, dab = AppModel.removedDABKeychainsKey
        let migration = AppModel.migratedDABCleanupKey
        _ = try await model.vaultOffMain { vault in
            try vault.setSetting(key: migration, value: "1")
            try vault.setSetting(key: portal, value: portalID.uuidString)
            try vault.setSetting(key: dab, value: dabID.uuidString)
        }
        var webAttempts: [UUID] = [], dabAttempts: [UUID] = []
        await model.removeDeletedPortalStores(removePortalStore: { id in
            webAttempts.append(id); return true
        }, removeDABKeychain: { id in
            dabAttempts.append(id); return false
        })
        XCTAssertEqual(webAttempts, [portalID])
        XCTAssertEqual(dabAttempts, [dabID])
        var left = try await model.vaultOffMain { vault in
            [try vault.getSetting(key: portal), try vault.getSetting(key: dab)]
        }
        XCTAssertEqual(left, [nil, dabID.uuidString])
        await model.removeDeletedPortalStores(removePortalStore: { id in
            webAttempts.append(id); return true
        }, removeDABKeychain: { id in
            dabAttempts.append(id); return true
        })
        XCTAssertEqual(webAttempts, [portalID], "Completed WebKit work must not be repeated")
        XCTAssertEqual(dabAttempts, [dabID, dabID])
        left = try await model.vaultOffMain { vault in
            [try vault.getSetting(key: portal), try vault.getSetting(key: dab)]
        }
        XCTAssertEqual(left, [nil, nil])
    }

    #endif

    func testMigrationFailureStillRemovesWebKitStore() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let legacy = UUID(), portal = AppModel.removedPortalStoresKey
        let migration = AppModel.migratedDABCleanupKey
        _ = try await model.vaultOffMain { vault in
            try vault.setSetting(key: migration, value: "")
            try vault.setSetting(key: portal, value: legacy.uuidString)
        }
        var attempts: [UUID] = []
        await model.removeDeletedPortalStores(removePortalStore: { id in
            attempts.append(id); return true
        }, migrateDABQueue: { _ in throw CancellationError() }, removeDABKeychain: { _ in true })
        XCTAssertEqual(attempts, [legacy])
        let retained = try await model.vaultOffMain { try $0.getSetting(key: portal) }
        XCTAssertEqual(try XCTUnwrap(retained), legacy.uuidString)
        await model.removeDeletedPortalStores(removePortalStore: { _ in true }, removeDABKeychain: { _ in true })
        let left = try await model.vaultOffMain { try $0.getSetting(key: portal) }
        XCTAssertNil(try XCTUnwrap(left))
    }

    func testRevisionChangeDuringMigrationDoesNotDropRequestedPass() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        let legacy = UUID(), portal = AppModel.removedPortalStoresKey
        try vault.setSetting(key: AppModel.migratedDABCleanupKey, value: "")
        try vault.setSetting(key: portal, value: legacy.uuidString)
        let entered = DispatchSemaphore(value: 0), resume = DispatchSemaphore(value: 0)
        var attempts: [UUID] = []
        let pending = Task { @MainActor in
            await model.removeDeletedPortalStores(removePortalStore: { id in
                attempts.append(id); return true
            }, migrateDABQueue: { v in
                entered.signal()
                guard resume.wait(timeout: .now() + 5) == .success else { throw CancellationError() }
                try v.migrateDabCleanupQueue()
            }, removeDABKeychain: { _ in true })
        }
        let started = await Task.detached { entered.wait(timeout: .now() + 5) == .success }.value
        XCTAssertTrue(started)
        model.useVault(vault, demo: true)
        await model.removeDeletedPortalStores()
        resume.signal()
        resume.signal() // also release the queued pass
        await pending.value
        XCTAssertEqual(attempts, [legacy])
        XCTAssertNil(try vault.getSetting(key: portal))
    }

    func testRevisionChangeDuringMigrationRetriesWithoutAnotherRequest() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        let legacy = UUID(), portal = AppModel.removedPortalStoresKey
        try vault.setSetting(key: AppModel.migratedDABCleanupKey, value: "")
        try vault.setSetting(key: portal, value: legacy.uuidString)
        let entered = DispatchSemaphore(value: 0), resume = DispatchSemaphore(value: 0)
        var attempts: [UUID] = []
        let pending = Task { @MainActor in
            await model.removeDeletedPortalStores(removePortalStore: { id in
                attempts.append(id); return true
            }, migrateDABQueue: { v in
                entered.signal()
                guard resume.wait(timeout: .now() + 5) == .success else { throw CancellationError() }
                try v.migrateDabCleanupQueue()
            }, removeDABKeychain: { _ in true })
        }
        let started = await Task.detached { entered.wait(timeout: .now() + 5) == .success }.value
        XCTAssertTrue(started)
        model.useVault(vault, demo: true)
        resume.signal()
        resume.signal() // also release the retry
        await pending.value
        XCTAssertEqual(attempts, [legacy])
        XCTAssertNil(try vault.getSetting(key: portal))
    }

    func testLegacyCleanupPreservesPendingKeychainWork() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let legacy = UUID()
        let portal = AppModel.removedPortalStoresKey, dab = AppModel.removedDABKeychainsKey
        let migration = AppModel.migratedDABCleanupKey
        _ = try await model.vaultOffMain { vault in
            try vault.setSetting(key: migration, value: "")
            try vault.setSetting(key: portal, value: legacy.uuidString)
        }
        await model.removeDeletedPortalStores(removePortalStore: { _ in true }, removeDABKeychain: { id in
            XCTAssertEqual(id, legacy); return false
        })
        let left = try await model.vaultOffMain { vault in
            [try vault.getSetting(key: portal), try vault.getSetting(key: dab), try vault.getSetting(key: migration)]
        }
        XCTAssertEqual(left, [nil, legacy.uuidString, "1"])
    }


    /// Right after an unlock the process has made no WebKit data store yet: removing a
    /// listed store crashed there on every unlock, because the id stayed listed (#3210).
    /// Also for a store this device never made (deleted on another device).
    func testRemovingAStoreBeforeAnyWebKitUseDoesNotCrash() async {
        let removed = await removePortalDataStore(UUID())
        XCTAssertTrue(removed)
    }
}
