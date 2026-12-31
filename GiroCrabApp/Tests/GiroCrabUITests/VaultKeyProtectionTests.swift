import GiroCrabCore
import Security
import XCTest
@testable import GiroCrabUI

/// iCloud Keychain: one place for all devices of an Apple Account.
private final class FakeICloud: @unchecked Sendable {
    var key: Data?
    init(_ key: Data? = nil) { self.key = key }
}

/// The key items of one device in memory, and the one it sees in iCloud Keychain.
private final class FakeVaultKeychain: @unchecked Sendable {
    enum Slot: String { case login, device, icloud }
    /// An iPhone has no login keychain.
    let phone: Bool
    let icloud: FakeICloud
    private(set) var local: [Slot: Data]
    var marker: Data?
    /// Status for an operation on a slot, e.g. "delete icloud".
    var failures: [String: OSStatus] = [:]
    private(set) var changes: [String] = []
    /// Whether a key was stored somewhere after every single change.
    private(set) var neverEmpty = true

    init(own: Data? = nil, stranded: Data? = nil, icloud: FakeICloud = FakeICloud(), phone: Bool = false) {
        self.phone = phone
        self.icloud = icloud
        local = [:]
        local[phone ? .device : .login] = own
        if let stranded { local[.device] = stranded }
    }

    var own: Data? { local[ownSlot] }
    var ownSlot: Slot { phone ? .device : .login }

    subscript(slot: Slot) -> Data? {
        get { slot == .icloud ? icloud.key : local[slot] }
        set { if slot == .icloud { icloud.key = newValue } else { local[slot] = newValue } }
    }

    private func slot(_ q: [String: Any]) -> Slot {
        if q[kSecAttrSynchronizable as String] as? Bool == true { return .icloud }
        return phone || q[kSecUseDataProtectionKeychain as String] as? Bool == true ? .device : .login
    }

    private func change(_ operation: String, _ q: [String: Any], to value: Data?) -> OSStatus {
        let slot = slot(q)
        if let failure = failures["\(operation) \(slot.rawValue)"] { return failure }
        if operation == "add", self[slot] != nil { return errSecDuplicateItem }
        if operation != "add", self[slot] == nil { return errSecItemNotFound }
        self[slot] = value
        changes.append("\(operation) \(slot.rawValue)")
        neverEmpty = neverEmpty && !(local.isEmpty && icloud.key == nil)
        return errSecSuccess
    }

    private func isMarker(_ q: [String: Any]) -> Bool {
        q[kSecAttrAccount as String] as? String == "unlock-without-biometrics"
    }

    var client: AdvanziaKeychainClient {
        AdvanziaKeychainClient(copy: { q in
            if self.isMarker(q) { return (self.marker == nil ? errSecItemNotFound : errSecSuccess, self.marker) }
            if let failure = self.failures["copy \(self.slot(q).rawValue)"] { return (failure, nil) }
            let key = self[self.slot(q)]
            return (key == nil ? errSecItemNotFound : errSecSuccess, key)
        }, add: { q in
            let value = q[kSecValueData as String] as? Data
            if self.isMarker(q) { self.marker = value; return errSecSuccess }
            return self.change("add", q, to: value)
        }, update: { q, attributes in
            self.change("update", q, to: attributes[kSecValueData as String] as? Data)
        }, delete: { q in
            if self.isMarker(q) { self.marker = nil; return errSecSuccess }
            return self.change("delete", q, to: nil)
        })
    }
}

/// The vault key of this and of the other devices survives switching the sharing and pasting a key.
/// Everything runs against `FakeVaultKeychain`, never the user's keychain; `phone` runs the iPhone's way.
@MainActor
final class VaultKeyProtectionTests: XCTestCase {
    private let own = Data(repeating: 2, count: 32)
    private let other = Data(repeating: 1, count: 32)
    private let pasted = Data(repeating: 3, count: 32)
    private var folder: URL!

    override func setUp() async throws {
        reset()
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("vault-keys-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        reset()
        try? FileManager.default.removeItem(at: folder)
    }

    private func reset() {
        for name in ["GIROCRAB_NO_KEYCHAIN", "GIROCRAB_DEMO_SEED"] { unsetenv(name) }
        VaultKeyManager.launchOptions = .current
        for key in [VaultKeyManager.syncDefaultsKey, VaultKeyManager.requireBiometricsDefaultsKey] { AppDefaults.store.removeObject(forKey: key) }
    }

    /// `opened`: the key that opened the vault before.
    private func manager(_ keychain: FakeVaultKeychain, sharing: Bool = false, opened: Data? = nil, canShare: Bool = true,
                         ownerCheck: @escaping () async throws -> Void = {}) async -> VaultKeyManager {
        let manager = VaultKeyManager(keychain: keychain.client, usesLoginKeychain: !keychain.phone, canShare: { canShare }, ownerCheck: ownerCheck)
        manager.syncViaICloudKeychain = sharing
        if let opened { // as the app does: read, then open
            _ = try? await manager.unlockCandidates()
            manager.vaultOpened(with: opened)
        }
        return manager
    }

    private func assertRefused(_ expected: VaultKeyManager.KeyError, file: StaticString = #filePath, line: UInt = #line,
                               _ body: () async throws -> Void) async {
        do { try await body(); XCTFail("expected an error", file: file, line: line) } catch {
            XCTAssertEqual(error.localizedDescription, expected.localizedDescription, file: file, line: line)
        }
    }

    private func makeVault(_ name: String, key: Data) throws -> String {
        let path = folder.appendingPathComponent(name).path
        _ = try Vault.open(path: path, key: key).seedDemoData()
        return path
    }

    /// Unlocks like the app: asks once, then tries the stored keys on the vault file.
    @discardableResult
    private func open(_ path: String, _ manager: VaultKeyManager) async throws -> Vault {
        let model = AppModel(options: LaunchOptions(arguments: [], environment: [:]))
        model.keyManager = manager
        let keys = try await manager.unlockCandidates()
        let vault = try await model.openOwnVault(path: path, key: keys[0], others: Array(keys.dropFirst()))
        return try XCTUnwrap(vault)
    }

    // MARK: - Two devices

    /// B shares since an older version: its key is only in iCloud Keychain, until its vault is opened once.
    func testWhatOneDeviceDoesNeverLocksOutTheOther() async throws {
        let actions: [(String, (VaultKeyManager) async throws -> Void)] = [
            ("paste", { try $0.importKey(self.pasted, replacing: self.own) }),
            ("stop sharing", { try await $0.setICloudKeychainSync(false, mayRemoveSharedKey: true) }),
            ("reset", { $0.destroyKey() }),
        ]
        for phone in [false, true] {
            for (name, action) in actions {
                let icloud = FakeICloud(own)
                let a = FakeVaultKeychain(own: own, icloud: icloud), b = FakeVaultKeychain(icloud: icloud, phone: phone)
                let path = try makeVault("\(name) \(phone)", key: own)
                try await open(path, manager(b, sharing: true))
                XCTAssertEqual(b.own, own)
                try await action(await manager(a, sharing: true, opened: own))
                do { try await open(path, manager(b, sharing: true)) } catch { XCTFail("\(name), phone \(phone): \(error)") }
            }
        }
    }

    // MARK: - Which key opens the vault

    func testAnOwnCopyThatDoesNotFitGivesWayToTheSharedKey() async throws {
        for phone in [false, true] {
            let keychain = FakeVaultKeychain(own: other, icloud: FakeICloud(own), phone: phone)
            let manager = await manager(keychain, sharing: true)
            try await open(try makeVault("stale \(phone)", key: own), manager)
            XCTAssertEqual(keychain.changes, [], "the user has not decided anything")
            let key = try await manager.unlock()
            XCTAssertEqual(key, own, "copied and shared: the key of the open vault")
            // the only copy that fits stays, until the user pastes it here
            await assertRefused(.otherOwnCopy) { try await manager.setICloudKeychainSync(false, mayRemoveSharedKey: true) }
            XCTAssertEqual(keychain.changes, [])
            XCTAssertTrue(manager.hasOtherOwnCopy)
            XCTAssertEqual(manager.sharingNote, .otherOwnCopy, "said before switching off fails")
            try manager.importKey(own, replacing: own)
            try await manager.setICloudKeychainSync(false, mayRemoveSharedKey: true)
            XCTAssertEqual(keychain.own, own)
            XCTAssertNil(keychain.icloud.key)
        }
    }

    func testAForeignSharedKeyIsNeverKeptAsTheOwnCopy() async throws {
        for phone in [false, true] {
            let keychain = FakeVaultKeychain(icloud: FakeICloud(other), phone: phone)
            let manager = await manager(keychain)
            let path = try makeVault("foreign \(phone)", key: own)
            do { try await open(path, manager); XCTFail("wrong key") } catch CoreError.WrongKey {}
            XCTAssertEqual(keychain.changes, [])
            // pasting the right one helps, and iCloud keeps the other device's
            try manager.storeRecoveredKey(own)
            try await open(path, manager)
            XCTAssertEqual(keychain.own, own)
            XCTAssertEqual(keychain.icloud.key, other)
        }
    }

    #if os(macOS)
    /// An Xcode build left its key where other builds cannot read it.
    func testAStrandedKeyIsCopiedOnceItOpenedTheVault() async throws {
        let keychain = FakeVaultKeychain(stranded: own)
        try await open(try makeVault("stranded", key: own), manager(keychain))
        XCTAssertEqual(keychain.changes, ["add login"])
    }
    #endif

    // MARK: - Another vault's key in iCloud Keychain

    func testSharingNeverReplacesTheKeyOfAnotherDevice() async throws {
        for phone in [false, true] {
            let keychain = FakeVaultKeychain(own: own, icloud: FakeICloud(other), phone: phone)
            let manager = await manager(keychain, opened: own)
            await assertRefused(.otherKeyInICloud) { try await manager.setICloudKeychainSync(true) }
            XCTAssertEqual(keychain.changes, [])
            XCTAssertFalse(manager.syncViaICloudKeychain)
            let key = try await manager.unlock()
            XCTAssertEqual(key, own)
        }
    }

    func testAnUnreadableICloudKeyIsNotTakenForNone() async {
        for sharing in [false, true] {
            let keychain = FakeVaultKeychain(own: own, icloud: FakeICloud(other))
            keychain.failures["copy icloud"] = errSecInteractionNotAllowed
            let manager = await manager(keychain, sharing: sharing, opened: own)
            await assertRefused(.keychain(errSecInteractionNotAllowed)) { try await manager.setICloudKeychainSync(!sharing, mayRemoveSharedKey: true) }
            XCTAssertEqual(keychain.changes, [])
            XCTAssertEqual(manager.syncViaICloudKeychain, sharing)
        }
    }

    func testStoppingLeavesTheKeyOfAnotherDevice() async throws {
        let keychain = FakeVaultKeychain(own: own, icloud: FakeICloud(other))
        let manager = await manager(keychain, sharing: true, opened: own)
        try await manager.setICloudKeychainSync(false, mayRemoveSharedKey: true)
        XCTAssertEqual(keychain.changes, [])
        XCTAssertFalse(manager.syncViaICloudKeychain)
    }

    /// The switch is on, but this device's key is not what is shared: said once the vault is open.
    func testOpeningTheVaultSaysWhatIsShared() async {
        typealias Note = VaultKeyManager.SharingNote
        for (shared, sharing, canShare, note) in [(nil, true, true, .missing), (other, true, true, .otherKey), (own, true, true, nil),
                                                  (nil, true, false, nil), (nil, false, true, nil), (other, false, true, nil)] as [(Data?, Bool, Bool, Note?)] {
            let keychain = FakeVaultKeychain(own: own, icloud: FakeICloud(shared))
            let manager = await manager(keychain, sharing: sharing, opened: own, canShare: canShare)
            XCTAssertEqual(manager.sharingNote, note)
            XCTAssertEqual(keychain.changes, [])
            XCTAssertEqual(manager.syncViaICloudKeychain, sharing, "nothing is switched")
            // unreadable is not "missing"
            keychain.failures["copy icloud"] = errSecInteractionNotAllowed
            manager.vaultOpened(with: own)
            XCTAssertNil(manager.sharingNote)
        }
    }

    /// Without an open vault no stored key is proven: nothing is shared, kept or taken away.
    func testSwitchingBeforeTheVaultWasEverOpened() async throws {
        for (ownKey, shared) in [(nil, other), (own, own), (own, nil)] as [(Data?, Data?)] {
            let keychain = FakeVaultKeychain(own: ownKey, icloud: FakeICloud(shared))
            let manager = await manager(keychain, sharing: true)
            try await manager.setICloudKeychainSync(false, mayRemoveSharedKey: true)
            XCTAssertFalse(manager.syncViaICloudKeychain)
            XCTAssertEqual(manager.sharingNote, .leftInICloud)
            await assertRefused(.vaultNotOpened) { try await manager.setICloudKeychainSync(true) }
            XCTAssertFalse(manager.syncViaICloudKeychain)
            XCTAssertEqual(keychain.changes, [])
        }
    }

    /// The key came only from iCloud Keychain and cannot be stored here: said, and tried again at the next opening.
    func testAnOwnCopyThatCannotBeStoredIsSaid() async throws {
        for phone in [false, true] {
            let keychain = FakeVaultKeychain(icloud: FakeICloud(own), phone: phone)
            keychain.failures["add \(keychain.ownSlot.rawValue)"] = errSecInteractionNotAllowed
            let manager = await manager(keychain, sharing: true, opened: own)
            XCTAssertEqual(manager.sharingNote, .notStored)
            try await manager.setICloudKeychainSync(true)
            XCTAssertEqual(manager.sharingNote, .notStored, "still true")
            keychain.failures = [:]
            manager.vaultOpened(with: own)
            XCTAssertNil(manager.sharingNote)
            XCTAssertEqual(keychain.own, own)
        }
    }

    /// The vault's own key, pasted to replace an old copy: that works while the sync folder is out of reach.
    func testTheVaultsOwnKeyIsStoredWithoutTheSyncFolder() async throws {
        let cloud = CloudSyncManager.shared
        let file = folder.appendingPathComponent("no folder")
        try Data().write(to: file)
        cloud.setFolderForTesting(file.appendingPathComponent("sub"))
        defer { cloud.setFolderForTesting(nil); cloud.stopAutoSync() }
        for old in [other, nil] as [Data?] {
            let path = try makeVault("reach \(old == nil)", key: own)
            let keychain = FakeVaultKeychain(own: old, icloud: FakeICloud(own))
            keychain.failures["add login"] = errSecInteractionNotAllowed // `nil`: storing it at the opening failed
            let model = AppModel(options: LaunchOptions(arguments: [], environment: [:]))
            model.keyManager = await manager(keychain, sharing: true)
            model.vaultState = .unlocking
            let keys = try await model.keyManager.unlockCandidates()
            _ = try await model.openOwnVault(path: path, key: keys[0], others: Array(keys.dropFirst()))
            XCTAssertEqual(keychain.own, old)
            keychain.failures = [:]
            await paste(own, into: model)
            XCTAssertEqual(keychain.own, own)
            XCTAssertFalse(model.keyManager.needsOwnCopy)
            guard case .failed = model.keyAdoption else { XCTFail("the folder is out of reach: \(model.keyAdoption)"); continue }
            model.lock()
        }
    }

    /// A place that cannot be read does not hide a key already found; without one it is an error, not "no key".
    func testAnUnreadableSecondPlaceDoesNotBlockTheOwnCopy() async throws {
        for place in ["device", "icloud"] {
            let keychain = FakeVaultKeychain(own: own, icloud: FakeICloud(other))
            keychain.failures["copy \(place)"] = errSecInteractionNotAllowed
            let keys = try await manager(keychain).unlockCandidates()
            XCTAssertEqual(keys.first, own)
            let empty = FakeVaultKeychain()
            empty.failures = keychain.failures
            let manager = await manager(empty)
            await assertRefused(.keychain(errSecInteractionNotAllowed)) { _ = try await manager.unlockCandidates(allowCreate: true) }
            XCTAssertEqual(empty.changes, [], "no new key")
        }
    }

    /// A Mac that can never share: no advice to open the vault or to switch it on again.
    func testSwitchingBeforeOpeningWhereSharingIsNotAvailable() async throws {
        let keychain = FakeVaultKeychain(own: own)
        let manager = await manager(keychain, sharing: true, canShare: false)
        try await manager.setICloudKeychainSync(false, mayRemoveSharedKey: true)
        XCTAssertEqual(manager.sharingNote, .outOfReach)
        await assertRefused(.iCloudSyncUnavailable) { try await manager.setICloudKeychainSync(true) }
        XCTAssertFalse(manager.syncViaICloudKeychain)
        XCTAssertEqual(keychain.changes, [])
    }

    /// The switch in the settings with the real key manager behind it.
    func testTheSwitchAsksOnlyWhereTheSharedKeyGoes() async {
        let keychain = FakeVaultKeychain(icloud: FakeICloud(own))
        let locked = await manager(keychain, sharing: true)
        let before = KeychainSharingSwitch(locked)
        await before.request(false)
        XCTAssertFalse(before.confirming)
        XCTAssertFalse(before.isOn)
        XCTAssertEqual(keychain.changes, [])
        XCTAssertEqual(locked.sharingNote, .leftInICloud)

        let opened = await manager(keychain, sharing: true, opened: own)
        let after = KeychainSharingSwitch(opened)
        await after.request(false)
        XCTAssertTrue(after.confirming)
        XCTAssertTrue(after.isOn)
        XCTAssertEqual(keychain.icloud.key, own, "not before the answer")
        await after.apply(false, mayRemoveSharedKey: true)
        XCTAssertNil(after.error)
        XCTAssertFalse(after.isOn)
        XCTAssertNil(keychain.icloud.key)
        XCTAssertEqual(keychain.own, own)
    }

    /// The vault opens in the background after the switch found nothing to ask: the shared key stays.
    func testWithoutTheQuestionTheSharedKeyStays() async throws {
        for (stored, note) in [(true, .leftInICloud), (false, .notStored)] as [(Bool, VaultKeyManager.SharingNote)] {
            let keychain = FakeVaultKeychain(icloud: FakeICloud(own))
            if !stored { keychain.failures["add login"] = errSecInteractionNotAllowed }
            let manager = await manager(keychain, sharing: true)
            _ = try await manager.unlockCandidates()
            let sharing = KeychainSharingSwitch(stored: { manager.syncViaICloudKeychain }, removesKey: { manager.stoppingRemovesSharedKey }, store: {
                manager.vaultOpened(with: self.own)
                try await manager.setICloudKeychainSync($0, mayRemoveSharedKey: $1)
            })
            await sharing.request(false)
            XCTAssertFalse(sharing.confirming)
            XCTAssertNil(sharing.error)
            XCTAssertFalse(sharing.isOn)
            XCTAssertEqual(keychain.icloud.key, own)
            XCTAssertEqual(manager.sharingNote, note)
        }
    }

    /// What was seen in iCloud Keychain at the opening can be out of date: the question comes anyway.
    func testTheQuestionDoesNotRelyOnTheNote() async {
        let keychain = FakeVaultKeychain(own: own)
        let manager = await manager(keychain, sharing: true, opened: own)
        XCTAssertEqual(manager.sharingNote, .missing)
        keychain.icloud.key = own // shared by another device since
        let sharing = KeychainSharingSwitch(manager)
        await sharing.request(false)
        XCTAssertTrue(sharing.confirming)
        XCTAssertEqual(keychain.icloud.key, own)
    }

    /// The only copy that fits is in iCloud Keychain: refused at once, without a question or Touch ID.
    func testTheSwitchRefusesAtOnceWithAnotherOwnCopy() async {
        var asked = 0
        let keychain = FakeVaultKeychain(own: other, icloud: FakeICloud(own))
        let manager = await manager(keychain, sharing: true, opened: own, ownerCheck: { asked += 1 })
        asked = 0
        let sharing = KeychainSharingSwitch(manager)
        await sharing.request(false)
        XCTAssertFalse(sharing.confirming)
        XCTAssertEqual(sharing.error, VaultKeyManager.KeyError.otherOwnCopy.localizedDescription)
        XCTAssertTrue(sharing.isOn)
        XCTAssertEqual(asked, 0)
        XCTAssertEqual(keychain.changes, [])
    }

    /// The notarized Mac app cannot reach iCloud Keychain, whether the vault was opened or not.
    func testTheSwitchDoesNotAskWhereICloudIsOutOfReach() async throws {
        for opened in [nil, own] {
            var asked = 0
            let keychain = FakeVaultKeychain(own: own, icloud: FakeICloud(own))
            let manager = await manager(keychain, sharing: true, opened: opened, canShare: false, ownerCheck: { asked += 1 })
            asked = 0
            let sharing = KeychainSharingSwitch(manager)
            await sharing.request(false)
            XCTAssertFalse(sharing.confirming)
            XCTAssertFalse(sharing.isOn)
            XCTAssertNil(sharing.error)
            XCTAssertEqual(manager.sharingNote, .outOfReach)
            XCTAssertEqual(keychain.changes, [])
            XCTAssertEqual(asked, 0, "no Touch ID")
            _ = try await manager.unlockCandidates() // as the app does: read, then open
            manager.vaultOpened(with: own)
            XCTAssertEqual(manager.sharingNote, .outOfReach, "still true")
        }
    }

    // MARK: - Pasting a key

    /// It changes only this device. The sharing goes on only if iCloud Keychain has the pasted key already.
    func testPastingAKeyNeverChangesICloud() async throws {
        for phone in [false, true] {
            for (shared, sharing) in [(own, true), (other, true), (pasted, true), (nil, true), (other, false)] as [(Data?, Bool)] {
                for recovery in [false, true] {
                    let keychain = FakeVaultKeychain(own: own, icloud: FakeICloud(shared), phone: phone)
                    let manager = await manager(keychain, sharing: sharing)
                    if recovery { try manager.storeRecoveredKey(pasted) } else { try manager.importKey(pasted, replacing: own) }
                    XCTAssertEqual(keychain.own, pasted)
                    XCTAssertEqual(keychain.icloud.key, shared)
                    XCTAssertEqual(manager.syncViaICloudKeychain, sharing && shared == pasted)
                    XCTAssertEqual(manager.sharingNote, sharing && shared != pasted ? .ended : nil, "said, not silent")
                }
            }
        }
    }

    func testAPastedKeyThatCannotBeStoredLeavesThePreviousOne() async {
        for phone in [false, true] {
            let keychain = FakeVaultKeychain(own: own, phone: phone)
            keychain.failures["delete \(keychain.ownSlot.rawValue)"] = errSecInteractionNotAllowed
            let manager = await manager(keychain, sharing: true)
            await assertRefused(.keychain(errSecInteractionNotAllowed)) { try manager.importKey(pasted, replacing: own) }
            XCTAssertEqual(keychain.own, own)
            XCTAssertTrue(manager.syncViaICloudKeychain)
        }
    }

    /// The keychain fails halfway: the vault stays on a key that somebody still has.
    func testAFailureAfterTheFittingCopyIsGoneKeepsThePastedKey() async {
        let status = errSecInteractionNotAllowed
        // the copy that fits was in the other keychain of the Mac, which is emptied first
        let lost = FakeVaultKeychain(own: other, stranded: own)
        lost.failures["delete login"] = status
        let onPasted = await manager(lost, opened: own)
        await assertRefused(.keyNotRestored(status)) { try onPasted.importKey(pasted, replacing: own) }
        XCTAssertTrue(onPasted.isVaultKey(pasted))
        // in iCloud Keychain, or nothing was deleted, or the keychain cannot even be read any more
        for (stranded, shared) in [(own, own), (nil, own), (nil, nil)] as [(Data?, Data?)] {
            let safe = FakeVaultKeychain(own: shared == nil ? own : other, stranded: stranded, icloud: FakeICloud(shared))
            let manager = await manager(safe, opened: own)
            safe.failures = ["delete login": status, "copy login": status]
            await assertRefused(.keychain(status)) { try manager.importKey(pasted, replacing: own) }
            XCTAssertTrue(manager.isVaultKey(own))
        }
        // it is still there
        let kept = FakeVaultKeychain(own: own, stranded: other)
        kept.failures["delete login"] = status
        let onPrevious = await manager(kept, opened: own)
        await assertRefused(.keychain(status)) { try onPrevious.importKey(pasted, replacing: own) }
        XCTAssertTrue(onPrevious.isVaultKey(own))
        XCTAssertEqual(kept.own, own)
    }

    /// Neither the pasted nor the previous key could be stored: the vault stays on the pasted one, which
    /// the user still has, and pasting it again works.
    func testPastingAgainAfterNothingCouldBeStored() async throws {
        let cloud = CloudSyncManager.shared
        cloud.setFolderForTesting(folder)
        defer { cloud.setFolderForTesting(nil); cloud.stopAutoSync() }
        // `other`: iCloud Keychain holds another key and must not get in the way
        for shared in [nil, other] as [Data?] {
            let path = try makeVault("again \(shared == nil)", key: own)
            let keychain = FakeVaultKeychain(own: own, icloud: FakeICloud(shared))
            let model = AppModel(options: LaunchOptions(arguments: [], environment: [:]))
            model.keyManager = await manager(keychain, sharing: true)
            model.vaultState = .unlocking
            _ = try await model.openOwnVault(path: path, key: own)

            keychain.failures["add login"] = errSecInteractionNotAllowed
            await paste(pasted, into: model)
            XCTAssertEqual(model.keyAdoption, .failed(VaultKeyManager.KeyError.keyNotRestored(errSecInteractionNotAllowed).localizedDescription))
            XCTAssertNil(keychain.own)
            XCTAssertTrue(model.isUnlocked)

            // the second failure, with another key: that one counts now
            let second = Data(repeating: 4, count: 32)
            await paste(second, into: model)
            XCTAssertEqual(model.keyAdoption, .failed(VaultKeyManager.KeyError.keyNotRestored(errSecInteractionNotAllowed).localizedDescription))

            keychain.failures = [:]
            await paste(second, into: model)
            XCTAssertEqual(model.keyAdoption, .done)
            XCTAssertEqual(keychain.own, second)
            XCTAssertNotNil(model.keySharingNotice)
            XCTAssertTrue(model.toast?.contains(model.keySharingNotice ?? "–") == true)
            model.stopAutoSync()
            cloud.stopAutoSync()
            await cloud.waitUntilIdle()
            model.lock()
            await cloud.waitForPendingFlush()
            for name in try FileManager.default.contentsOfDirectory(atPath: folder.path) where !name.hasPrefix("again") {
                try FileManager.default.removeItem(at: folder.appendingPathComponent(name)) // this round's snapshot
            }
        }
    }

    #if os(macOS)
    /// The backup reminder and a copy of the earlier key follow the key the vault really has.
    func testReminderAndCopiedKeyFollowTheVaultsKey() async throws {
        let cloud = CloudSyncManager.shared
        cloud.setFolderForTesting(folder)
        let pb = NSPasteboard(name: NSPasteboard.Name("de.girocrab.test.\(UUID().uuidString)"))
        let backedUp = AppModel.vaultBackedUpKey
        defer {
            cloud.setFolderForTesting(nil); cloud.stopAutoSync(); pb.releaseGlobally()
            AppDefaults.store.removeObject(forKey: backedUp)
        }
        let keychain = FakeVaultKeychain(own: own)
        let model = AppModel(options: LaunchOptions(arguments: [], environment: [:]))
        model.keyManager = await manager(keychain)
        model.vaultState = .unlocking
        _ = try await model.openOwnVault(path: try makeVault("reminder", key: own), key: own)
        AppDefaults.store.set(true, forKey: backedUp)
        VaultKeyManager.copyKeyToPasteboard(own.base64EncodedString(), pasteboard: pb)

        // nothing changed in the end: the vault is back on its key
        keychain.failures["delete login"] = errSecInteractionNotAllowed
        await paste(pasted, into: model)
        XCTAssertTrue(AppDefaults.store.bool(forKey: backedUp))
        XCTAssertEqual(pb.types?.isEmpty, false)

        // stays on the pasted key although it could not be stored
        keychain.failures = ["add login": errSecInteractionNotAllowed]
        await paste(pasted, into: model)
        XCTAssertEqual(model.keyAdoption, .failed(VaultKeyManager.KeyError.keyNotRestored(errSecInteractionNotAllowed).localizedDescription))
        XCTAssertFalse(AppDefaults.store.bool(forKey: backedUp))
        XCTAssertNil(VaultKeyManager.keyFromPasteboard(pb))

        // storing the same key again is no change: a backup made meanwhile counts
        AppDefaults.store.set(true, forKey: backedUp)
        let generation = model.vaultKeyGeneration
        keychain.failures = [:]
        await paste(pasted, into: model)
        XCTAssertEqual(model.keyAdoption, .done)
        XCTAssertEqual(model.vaultKeyGeneration, generation)
        XCTAssertTrue(AppDefaults.store.bool(forKey: backedUp))
        model.stopAutoSync()
    }
    #endif

    private func paste(_ key: Data, into model: AppModel) async {
        model.adoptSyncKey(key.base64EncodedString())
        for _ in 0..<200 where model.keyAdoption == .working { try? await Task.sleep(for: .milliseconds(50)) }
    }

    // MARK: - Throw-away keys

    /// Started by the environment or, `launch`, only by an argument.
    func testADemoRunNeverChangesTheKeychain() async throws {
        for (launch, sharing) in [(nil, false), ("--demo-seed", false), ("--demo-seed", true), ("--fresh-vault", true)] as [(String?, Bool)] {
            reset()
            if let launch {
                VaultKeyManager.launchOptions = LaunchOptions(arguments: [launch], environment: [:])
            } else { setenv("GIROCRAB_DEMO_SEED", "1", 1) }
            let keychain = FakeVaultKeychain(own: own, icloud: FakeICloud(own))
            keychain.marker = VaultKeyManager.biometricsOffValue(for: own)
            let manager = await manager(keychain, sharing: sharing)
            await assertRefused(.throwAwayKey) { try await manager.setICloudKeychainSync(!sharing, mayRemoveSharedKey: true) }
            await assertRefused(.throwAwayKey) { try manager.importKey(pasted, replacing: own) }
            manager.vaultOpened(with: pasted)
            try manager.storeRecoveredKey(pasted)
            try await manager.setRequireBiometrics(true)
            manager.destroyKey()
            XCTAssertEqual(keychain.changes, [], launch ?? "environment")
            XCTAssertNotNil(keychain.marker)
            let key = try await manager.unlock()
            XCTAssertNotEqual(key, own, "a throw-away key")
            XCTAssertEqual(manager.syncViaICloudKeychain, sharing)
        }
    }

    // MARK: - Interruption and errors

    func testSwitchingNeverLeavesTheKeychainEmpty() async throws {
        for phone in [false, true] {
            // the second: shared by an older version, which kept no own copy
            for keychain in [FakeVaultKeychain(own: own, phone: phone), FakeVaultKeychain(icloud: FakeICloud(own), phone: phone)] {
                let sharing = keychain.icloud.key != nil
                let manager = await manager(keychain, sharing: sharing, opened: own)
                try await manager.setICloudKeychainSync(!sharing, mayRemoveSharedKey: true)
                try await manager.setICloudKeychainSync(sharing, mayRemoveSharedKey: true)
                XCTAssertTrue(keychain.neverEmpty, "\(keychain.changes)")
                XCTAssertEqual(keychain.own, own)
            }
        }
    }

    func testAFailedDeletionKeepsSharingOn() async {
        let keychain = FakeVaultKeychain(own: own, icloud: FakeICloud(own))
        keychain.failures["delete icloud"] = errSecInteractionNotAllowed
        let manager = await manager(keychain, sharing: true, opened: own)
        await assertRefused(.keychain(errSecInteractionNotAllowed)) { try await manager.setICloudKeychainSync(false, mayRemoveSharedKey: true) }
        XCTAssertTrue(manager.syncViaICloudKeychain)
        XCTAssertEqual(keychain.changes, [])
    }

    func testWithoutTheEntitlementSharingStaysOff() async {
        let keychain = FakeVaultKeychain(own: own)
        keychain.failures["add icloud"] = errSecMissingEntitlement
        let manager = await manager(keychain, opened: own)
        await assertRefused(.iCloudSyncUnavailable) { try await manager.setICloudKeychainSync(true) }
        XCTAssertEqual(keychain.own, own)
        XCTAssertFalse(manager.syncViaICloudKeychain)
    }

    // MARK: - The normal way

    func testSharingAndStopping() async throws {
        for phone in [false, true] {
            let keychain = FakeVaultKeychain(own: own, phone: phone)
            let manager = await manager(keychain, opened: own)
            try await manager.setICloudKeychainSync(true)
            XCTAssertEqual(keychain.icloud.key, own)
            XCTAssertTrue(manager.syncViaICloudKeychain)
            try await manager.setICloudKeychainSync(false, mayRemoveSharedKey: true)
            XCTAssertNil(keychain.icloud.key)
            XCTAssertEqual(keychain.own, own)
            XCTAssertFalse(manager.syncViaICloudKeychain)
        }
    }

    func testAFirstStartStoresTheNewKeyWhereTheSwitchSays() async throws {
        for phone in [false, true] {
            for sharing in [false, true] {
                let keychain = FakeVaultKeychain(phone: phone)
                let manager = await manager(keychain, sharing: sharing)
                let keys = try await manager.unlockCandidates(allowCreate: true)
                XCTAssertTrue(manager.lastUnlockCreatedKey)
                XCTAssertEqual([keychain.own], keys)
                XCTAssertEqual(keychain.icloud.key, sharing ? keys[0] : nil)
                XCTAssertNil(manager.sharingNote)
            }
        }
        // a new device takes the shared key instead of creating one
        let manager = await manager(FakeVaultKeychain(icloud: FakeICloud(other)))
        let keys = try await manager.unlockCandidates(allowCreate: true)
        XCTAssertEqual(keys, [other])
        XCTAssertFalse(manager.lastUnlockCreatedKey)
    }

    #if os(macOS)
    func testTheTouchIDChoiceFollowsThePastedKey() async throws {
        let keychain = FakeVaultKeychain(own: own)
        keychain.marker = VaultKeyManager.biometricsOffValue(for: own)
        let manager = await manager(keychain)
        try await open(try makeVault("touch-id", key: own), manager)
        XCTAssertFalse(manager.requireBiometrics)
        try manager.importKey(pasted, replacing: own)
        XCTAssertTrue(VaultKeyManager.isBiometricsOff(stored: keychain.marker, key: pasted))
        XCTAssertFalse(manager.requireBiometrics)
    }
    #endif

    func testResettingTheAppRemovesEveryCopyItCan() async {
        for failing in [nil, "delete login", "delete icloud"] {
            let keychain = FakeVaultKeychain(own: own, stranded: own, icloud: FakeICloud(own))
            keychain.marker = VaultKeyManager.biometricsOffValue(for: own)
            if let failing { keychain.failures[failing] = errSecInteractionNotAllowed }
            await manager(keychain, sharing: true).destroyKey()
            XCTAssertEqual(keychain.own == nil, failing != "delete login")
            XCTAssertNil(keychain[.device])
            XCTAssertEqual(keychain.icloud.key == nil, failing != "delete icloud")
            XCTAssertNil(keychain.marker)
        }
    }
}
