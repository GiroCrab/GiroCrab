// test: serial-defaults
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

    /// Right after an unlock the process has made no WebKit data store yet: removing a
    /// listed store crashed there on every unlock, because the id stayed listed (#3210).
    /// Also for a store this device never made (deleted on another device).
    func testRemovingAStoreBeforeAnyWebKitUseDoesNotCrash() async {
        let removed = await removePortalDataStore(UUID())
        XCTAssertTrue(removed)
    }
}
