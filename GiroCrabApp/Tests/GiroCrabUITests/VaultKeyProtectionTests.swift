import Security
import XCTest
@testable import GiroCrabUI

/// The key items in memory: the own copies (`login`, `device`) and the one in iCloud Keychain.
private final class FakeVaultKeychain: @unchecked Sendable {
    enum Slot: String { case login, device, icloud }
    var keys: [Slot: Data]
    var marker: Data?
    /// Status for an operation on a slot, e.g. "delete icloud".
    var failures: [String: OSStatus] = [:]
    private(set) var changes: [String] = []
    /// Whether a key was stored somewhere after every single change.
    private(set) var neverEmpty = true

    init(_ keys: [Slot: Data] = [:]) { self.keys = keys }

    private func slots(_ q: [String: Any]) -> [Slot] {
        let dataProtection = q[kSecUseDataProtectionKeychain as String] as? Bool == true
        if q[kSecAttrSynchronizable as String] as? String == kSecAttrSynchronizableAny as String {
            return dataProtection ? [.icloud, .device] : [.login]
        }
        if q[kSecAttrSynchronizable as String] as? Bool == true { return [.icloud] }
        return [dataProtection ? .device : .login]
    }

    private func change(_ operation: String, _ q: [String: Any], _ body: (Slot) -> OSStatus) -> OSStatus {
        var result = errSecItemNotFound
        for slot in slots(q) {
            if let failure = failures["\(operation) \(slot.rawValue)"] { return failure }
            let status = body(slot)
            if status == errSecSuccess {
                result = status
                changes.append("\(operation) \(slot.rawValue)")
                neverEmpty = neverEmpty && !keys.isEmpty
            } else if status != errSecItemNotFound { return status }
        }
        return result
    }

    private func isMarker(_ q: [String: Any]) -> Bool {
        q[kSecAttrAccount as String] as? String == "unlock-without-biometrics"
    }

    var client: AdvanziaKeychainClient {
        AdvanziaKeychainClient(copy: { q in
            if self.isMarker(q) { return (self.marker == nil ? errSecItemNotFound : errSecSuccess, self.marker) }
            for slot in self.slots(q) {
                if let failure = self.failures["copy \(slot.rawValue)"] { return (failure, nil) }
                if let key = self.keys[slot] { return (errSecSuccess, key) }
            }
            return (errSecItemNotFound, nil)
        }, add: { q in
            let value = q[kSecValueData as String] as? Data
            if self.isMarker(q) { self.marker = value; return errSecSuccess }
            return self.change("add", q) { slot in
                guard self.keys[slot] == nil else { return errSecDuplicateItem }
                self.keys[slot] = value
                return errSecSuccess
            }
        }, update: { q, attributes in
            self.change("update", q) { slot in
                guard self.keys[slot] != nil else { return errSecItemNotFound }
                self.keys[slot] = attributes[kSecValueData as String] as? Data
                return errSecSuccess
            }
        }, delete: { q in
            if self.isMarker(q) { self.marker = nil; return errSecSuccess }
            return self.change("delete", q) { self.keys.removeValue(forKey: $0) == nil ? errSecItemNotFound : errSecSuccess }
        })
    }
}

/// The vault key of this and of the other devices survives switching the sharing and pasting a key.
/// Everything runs against `FakeVaultKeychain`, never the user's keychain.
final class VaultKeyProtectionTests: XCTestCase {
    private let own = Data(repeating: 2, count: 32)
    private let other = Data(repeating: 1, count: 32)
    private let pasted = Data(repeating: 3, count: 32)

    override func setUp() { reset() }
    override func tearDown() { reset() }

    private func reset() {
        for name in ["GIROCRAB_NO_KEYCHAIN", "GIROCRAB_DEMO_SEED"] { unsetenv(name) }
        AppDefaults.store.removeObject(forKey: VaultKeyManager.syncDefaultsKey)
    }

    private func manager(_ keychain: FakeVaultKeychain, sharing: Bool = false) -> VaultKeyManager {
        let manager = VaultKeyManager(keychain: keychain.client, ownerCheck: {})
        manager.syncViaICloudKeychain = sharing
        return manager
    }

    private func assertRefused(_ expected: VaultKeyManager.KeyError, file: StaticString = #filePath, line: UInt = #line,
                               _ body: () async throws -> Void) async {
        do { try await body(); XCTFail("expected an error", file: file, line: line) } catch {
            XCTAssertEqual(error.localizedDescription, expected.localizedDescription, file: file, line: line)
        }
    }

    // MARK: - Another vault's key in iCloud Keychain

    func testSharingNeverReplacesTheKeyOfAnotherDevice() async throws {
        let keychain = FakeVaultKeychain([.login: own, .icloud: other])
        let manager = manager(keychain)
        await assertRefused(.otherKeyInICloud) { try await manager.setICloudKeychainSync(true) }
        XCTAssertEqual(keychain.keys, [.login: own, .icloud: other])
        XCTAssertEqual(keychain.changes, [])
        XCTAssertFalse(manager.syncViaICloudKeychain)
        let key = try await manager.unlock()
        XCTAssertEqual(key, own)
    }

    func testAnUnreadableICloudKeyIsNotTakenForNone() async {
        for sharing in [false, true] {
            let keychain = FakeVaultKeychain([.login: own, .icloud: other])
            keychain.failures["copy icloud"] = errSecInteractionNotAllowed
            let manager = manager(keychain, sharing: sharing)
            await assertRefused(.keychain(errSecInteractionNotAllowed)) { try await manager.setICloudKeychainSync(!sharing) }
            XCTAssertEqual(keychain.changes, [])
            XCTAssertEqual(manager.syncViaICloudKeychain, sharing)
        }
    }

    func testStoppingLeavesTheKeyOfAnotherDevice() async throws {
        let keychain = FakeVaultKeychain([.login: own, .icloud: other])
        let manager = manager(keychain, sharing: true)
        try await manager.setICloudKeychainSync(false)
        XCTAssertEqual(keychain.keys, [.login: own, .icloud: other])
        XCTAssertFalse(manager.syncViaICloudKeychain)
    }

    func testPastingAKeyWithoutSharingLeavesICloudAlone() async throws {
        // `[:]`: this device had its key only from iCloud Keychain so far
        for ownCopy in [[.login: other], [:]] as [[FakeVaultKeychain.Slot: Data]] {
            let keychain = FakeVaultKeychain(ownCopy.merging([.icloud: other]) { $1 })
            let manager = manager(keychain)
            try manager.importKey(pasted, replacing: other)
            XCTAssertEqual(keychain.keys, [.login: pasted, .icloud: other])
            let key = try await manager.unlock()
            XCTAssertEqual(key, pasted, "the own key, not the one in iCloud")
        }
    }

    func testPastingAKeyWhileSharingNeverReplacesTheKeyOfAnotherDevice() async {
        let keychain = FakeVaultKeychain([.login: own, .icloud: other])
        let manager = manager(keychain, sharing: true)
        await assertRefused(.otherKeyInICloud) { try manager.importKey(pasted, replacing: own) }
        XCTAssertEqual(keychain.changes, [])
    }

    func testRecoveryKeepsTheKeyOfAnotherDeviceAndStopsSharing() async throws {
        let keychain = FakeVaultKeychain([.icloud: other]) // arrived after the failed unlock
        let manager = manager(keychain, sharing: true)
        try manager.storeRecoveredKey(pasted)
        XCTAssertEqual(keychain.keys, [.login: pasted, .icloud: other])
        XCTAssertFalse(manager.syncViaICloudKeychain)
        let key = try await manager.unlock()
        XCTAssertEqual(key, pasted)
    }

    // MARK: - Throw-away keys

    func testADemoRunNeverChangesTheKeychain() async {
        setenv("GIROCRAB_DEMO_SEED", "1", 1)
        for sharing in [false, true] {
            let keychain = FakeVaultKeychain([.login: own, .icloud: own])
            let manager = manager(keychain, sharing: sharing)
            await assertRefused(.throwAwayKey) { try await manager.setICloudKeychainSync(!sharing) }
            await assertRefused(.throwAwayKey) { try manager.importKey(pasted, replacing: own) }
            XCTAssertEqual(keychain.changes, [])
            XCTAssertEqual(manager.syncViaICloudKeychain, sharing)
        }
    }

    // MARK: - Interruption and errors

    func testSwitchingNeverLeavesTheKeychainEmpty() async throws {
        // the last one: shared by an older version, which kept no own copy
        for (keys, sharing) in [([.login: own], false), ([.device: own], false), ([.icloud: own], true)] as [([FakeVaultKeychain.Slot: Data], Bool)] {
            let keychain = FakeVaultKeychain(keys)
            let manager = manager(keychain, sharing: sharing)
            try await manager.setICloudKeychainSync(!sharing)
            try await manager.setICloudKeychainSync(sharing)
            XCTAssertTrue(keychain.neverEmpty, "\(keychain.changes)")
            XCTAssertEqual(keychain.keys[.login], own)
        }
    }

    func testAFailedDeletionKeepsSharingOn() async {
        let keychain = FakeVaultKeychain([.login: own, .icloud: own])
        keychain.failures["delete icloud"] = errSecInteractionNotAllowed
        let manager = manager(keychain, sharing: true)
        await assertRefused(.keychain(errSecInteractionNotAllowed)) { try await manager.setICloudKeychainSync(false) }
        XCTAssertTrue(manager.syncViaICloudKeychain)
        XCTAssertEqual(keychain.keys, [.login: own, .icloud: own])
    }

    func testAFailedImportRestoresThePreviousKey() async {
        for (operation, sharing) in [("update icloud", true), ("delete login", false)] {
            let keychain = FakeVaultKeychain([.login: own, .icloud: own])
            keychain.failures[operation] = errSecInteractionNotAllowed
            let manager = manager(keychain, sharing: sharing)
            await assertRefused(.keychain(errSecInteractionNotAllowed)) { try manager.importKey(pasted, replacing: own) }
            XCTAssertEqual(keychain.keys, [.login: own, .icloud: own], operation)
        }
    }

    func testWithoutTheEntitlementSharingStaysOff() async {
        let keychain = FakeVaultKeychain([.login: own])
        keychain.failures["add icloud"] = errSecMissingEntitlement
        let manager = manager(keychain)
        await assertRefused(.iCloudSyncUnavailable) { try await manager.setICloudKeychainSync(true) }
        XCTAssertEqual(keychain.keys, [.login: own])
        XCTAssertFalse(manager.syncViaICloudKeychain)
    }

    // MARK: - The normal way

    func testSharingAndStopping() async throws {
        let keychain = FakeVaultKeychain([.login: own])
        let manager = manager(keychain)
        try await manager.setICloudKeychainSync(true)
        XCTAssertEqual(keychain.keys, [.login: own, .icloud: own])
        XCTAssertTrue(manager.syncViaICloudKeychain)
        try await manager.setICloudKeychainSync(false)
        XCTAssertEqual(keychain.keys, [.login: own])
        XCTAssertFalse(manager.syncViaICloudKeychain)
    }

    func testANewDeviceTakesTheSharedKeyAndKeepsACopy() async throws {
        let keychain = FakeVaultKeychain([.icloud: other])
        let manager = manager(keychain)
        let key = try await manager.unlock(allowCreate: true)
        XCTAssertEqual(key, other)
        XCTAssertFalse(manager.lastUnlockCreatedKey)
        try await manager.setICloudKeychainSync(true)
        XCTAssertEqual(keychain.keys, [.login: other, .icloud: other])
        XCTAssertEqual(keychain.changes, ["add login"], "the shared key is not written again")
    }

    func testAFirstStartStoresTheNewKeyWhereTheSwitchSays() async throws {
        for sharing in [false, true] {
            let keychain = FakeVaultKeychain()
            let manager = manager(keychain, sharing: sharing)
            let key = try await manager.unlock(allowCreate: true)
            XCTAssertTrue(manager.lastUnlockCreatedKey)
            XCTAssertEqual(keychain.keys, sharing ? [.login: key, .icloud: key] : [.login: key])
        }
    }

    func testPastingAKeyWhileSharing() throws {
        // `pasted` in iCloud: another device already shares the key that is pasted here
        for shared in [own, pasted] {
            let keychain = FakeVaultKeychain([.login: own, .icloud: shared])
            try manager(keychain, sharing: true).importKey(pasted, replacing: own)
            XCTAssertEqual(keychain.keys, [.login: pasted, .icloud: pasted])
            XCTAssertFalse(keychain.changes.contains("delete icloud"))
        }
    }

    #if os(macOS)
    func testTheTouchIDChoiceFollowsThePastedKey() async throws {
        let keychain = FakeVaultKeychain([.login: own])
        keychain.marker = VaultKeyManager.biometricsOffValue(for: own)
        let manager = manager(keychain)
        _ = try await manager.unlock()
        try manager.importKey(pasted, replacing: own)
        XCTAssertTrue(VaultKeyManager.isBiometricsOff(stored: keychain.marker, key: pasted))
        XCTAssertFalse(manager.requireBiometrics)
    }
    #endif

    func testResettingTheAppRemovesEveryCopy() {
        let keychain = FakeVaultKeychain([.login: own, .device: own, .icloud: own])
        keychain.marker = VaultKeyManager.biometricsOffValue(for: own)
        manager(keychain, sharing: true).destroyKey()
        XCTAssertEqual(keychain.keys, [:])
        XCTAssertNil(keychain.marker)
    }
}
