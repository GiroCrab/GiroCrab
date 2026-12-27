import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The reminder to back up the vault key (#3032): shown until the key was copied once,
/// and only a copy that worked counts. No Keychain and no real clipboard in here.
@MainActor
final class VaultKeyCopyReminderTests: XCTestCase {
    private let key = Data(repeating: 7, count: 32).base64EncodedString()
    private var exports = 0
    private var clipboard: [String] = []
    /// The export waiting for „Touch ID“ (`startHeldCopy`).
    private var waiting: CheckedContinuation<Void, Never>?

    override func setUp() async throws { AppDefaults.store.removeObject(forKey: AppModel.vaultKeyCopiedKey) }
    override func tearDown() async throws { AppDefaults.store.removeObject(forKey: AppModel.vaultKeyCopiedKey) }

    private var copied: Bool { AppDefaults.store.bool(forKey: AppModel.vaultKeyCopiedKey) }

    /// An own, empty vault in a temporary file, or the demo.
    private func makeModel(_ argument: String = "--fresh-vault") -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: [argument], environment: [:]))
        model.exportVaultKey = { [unowned self] in exports += 1; return key }
        model.putVaultKeyOnClipboard = { [unowned self] in clipboard.append($0); return true }
        return model
    }

    /// Starts a copy and returns once its export waits for the owner.
    private func startHeldCopy(_ model: AppModel) async -> Task<String?, Never> {
        let asked = expectation(description: "export asked")
        model.exportVaultKey = { [unowned self] in
            exports += 1
            await withCheckedContinuation { waiting = $0; asked.fulfill() }
            return key
        }
        let copy = Task { await model.copyVaultKey() }
        await fulfillment(of: [asked], timeout: 5)
        return copy
    }

    func testCopyHidesTheHintButKeepsTheButton() async {
        let model = makeModel()
        XCTAssertTrue(model.showsVaultKeyHint(copied: copied))
        let error = await model.copyVaultKey()
        XCTAssertNil(error)
        XCTAssertEqual(exports, 1)
        XCTAssertEqual(clipboard, [key])
        XCTAssertNotNil(model.vaultKeyCopiedUntil)
        XCTAssertFalse(model.showsVaultKeyHint(copied: copied))
        XCTAssertFalse(makeModel().showsVaultKeyHint(copied: copied), "still known after a restart")

        XCTAssertTrue(model.canCopyVaultKey)
        _ = await model.copyVaultKey()
        XCTAssertEqual(clipboard, [key, key])
    }

    /// Only the answer is stored, never the key.
    func testStoresNothingOfTheKey() async {
        _ = await makeModel().copyVaultKey()
        XCTAssertEqual(AppDefaults.store.object(forKey: AppModel.vaultKeyCopiedKey) as? Bool, true)
        XCTAssertFalse(AppDefaults.store.dictionaryRepresentation().values.contains { "\($0)".contains(key) })
    }

    func testCancelledOrFailedCopyKeepsTheHint() async {
        let model = makeModel()
        model.exportVaultKey = { throw VaultKeyManager.KeyError.cancelled }
        let cancelled = await model.copyVaultKey()
        XCTAssertNil(cancelled, "a cancelled prompt stays silent")

        model.exportVaultKey = { throw VaultKeyManager.KeyError.keyMissing }
        let missing = await model.copyVaultKey()
        XCTAssertNotNil(missing)
        XCTAssertTrue(clipboard.isEmpty)

        model.exportVaultKey = { [key] in key }
        model.putVaultKeyOnClipboard = { _ in false }
        let refused = await model.copyVaultKey()
        XCTAssertNotNil(refused)

        XCTAssertNil(model.vaultKeyCopiedUntil)
        XCTAssertFalse(copied)
        XCTAssertFalse(model.isCopyingVaultKey)
    }

    /// A refused copy empties the clipboard, a cancelled prompt leaves the earlier key there.
    func testCountdownEndsWithARefusedCopyOnly() async {
        let model = makeModel()
        _ = await model.copyVaultKey()
        model.exportVaultKey = { throw VaultKeyManager.KeyError.cancelled }
        _ = await model.copyVaultKey()
        XCTAssertNotNil(model.vaultKeyCopiedUntil)

        model.exportVaultKey = { [key] in key }
        model.putVaultKeyOnClipboard = { _ in false }
        _ = await model.copyVaultKey()
        XCTAssertNil(model.vaultKeyCopiedUntil)
    }

    func testDemoAndLockedVaultNeverExport() async {
        let demo = makeModel("--demo-seed")
        XCTAssertFalse(demo.showsVaultKeyHint(copied: false))
        _ = await demo.copyVaultKey()

        let locked = makeModel()
        locked.lock()
        XCTAssertFalse(locked.showsVaultKeyHint(copied: false))
        _ = await locked.copyVaultKey()

        XCTAssertEqual(exports, 0)
        XCTAssertFalse(copied)
    }

    /// Privacy mode blocks copying every secret, also when it is switched on during the prompt.
    func testPrivacyModeBlocksTheCopy() async {
        defer { AppDefaults.store.removeObject(forKey: PrivacyMode.enabledKey) }
        let model = makeModel()
        AppDefaults.store.set(true, forKey: PrivacyMode.enabledKey)
        XCTAssertFalse(model.canCopyVaultKey)
        XCTAssertTrue(model.showsVaultKeyHint(copied: false))
        _ = await model.copyVaultKey()
        XCTAssertEqual(exports, 0)

        AppDefaults.store.set(false, forKey: PrivacyMode.enabledKey)
        let copy = await startHeldCopy(model)
        AppDefaults.store.set(true, forKey: PrivacyMode.enabledKey)
        waiting?.resume()
        _ = await copy.value
        XCTAssertTrue(clipboard.isEmpty)
    }

    /// Switched on and off again while Touch ID is asked: the earlier request no longer counts.
    func testPrivacyModeDuringThePromptDropsTheCopyForGood() async {
        defer { AppDefaults.store.removeObject(forKey: PrivacyMode.enabledKey) }
        let model = makeModel()
        let copy = await startHeldCopy(model)
        AppDefaults.store.set(true, forKey: PrivacyMode.enabledKey)
        AppDefaults.store.set(false, forKey: PrivacyMode.enabledKey)
        waiting?.resume()
        let error = await copy.value
        XCTAssertNil(error)
        XCTAssertTrue(clipboard.isEmpty)
        XCTAssertTrue(model.canCopyVaultKey, "a new request works again")
    }

    /// Privacy mode by launch option hides secrets as well, without the saved switch.
    func testLaunchPrivacyBlocksTheCopy() async {
        for option in ["--privacy", "--redact"] {
            let model = AppModel(options: LaunchOptions(arguments: ["--fresh-vault", option], environment: [:]))
            model.exportVaultKey = { [unowned self] in exports += 1; return key }
            model.putVaultKeyOnClipboard = { [unowned self] in clipboard.append($0); return true }
            XCTAssertFalse(model.canCopyVaultKey, option)
            _ = await model.copyVaultKey()
        }
        XCTAssertEqual(exports, 0)
        XCTAssertTrue(clipboard.isEmpty)
    }

    /// Lock, demo or another key while Touch ID is asked: the key is not copied afterwards.
    func testChangeDuringThePromptDropsTheCopy() async {
        let changes: [(String, (AppModel) -> Void)] = [
            ("lock", { $0.lock() }), ("demo", { $0.showDemo() }), ("other key", { $0.forgetVaultKeyCopy() }),
        ]
        for (name, change) in changes {
            let model = makeModel()
            let copy = await startHeldCopy(model)
            change(model)
            waiting?.resume()
            let error = await copy.value
            XCTAssertNil(error, name)
            XCTAssertTrue(clipboard.isEmpty, name)
            XCTAssertFalse(copied, name)
        }
    }

    /// Locked while Touch ID is asked: the file is free at once, or unlocking again would fail.
    func testPromptDoesNotKeepTheVaultOpen() async throws {
        let model = makeModel()
        let path = try XCTUnwrap(model.vaultFilePath)
        let copy = await startHeldCopy(model)
        model.lock()
        var reopened: Vault?
        for _ in 0..<50 where reopened == nil {
            reopened = try? Vault.open(path: path, key: Data(repeating: 0x5A, count: 32))
            if reopened == nil { try await Task.sleep(for: .milliseconds(20)) }
        }
        XCTAssertNotNil(reopened)
        waiting?.resume()
        _ = await copy.value
        XCTAssertTrue(clipboard.isEmpty)
    }

    func testCancelledTaskDropsTheCopy() async {
        let copy = await startHeldCopy(makeModel())
        copy.cancel()
        waiting?.resume()
        _ = await copy.value
        XCTAssertTrue(clipboard.isEmpty)
        XCTAssertFalse(copied)
    }

    func testOnlyOneCopyAtATime() async {
        let model = makeModel()
        let copy = await startHeldCopy(model)
        XCTAssertTrue(model.isCopyingVaultKey)
        _ = await model.copyVaultKey()
        XCTAssertEqual(exports, 1)
        waiting?.resume()
        _ = await copy.value
        XCTAssertEqual(clipboard, [key])
    }

    func testLockKeepsTheAnswerAndAnotherKeyClearsIt() async {
        let model = makeModel()
        _ = await model.copyVaultKey()
        model.lock()
        XCTAssertTrue(copied)
        model.forgetVaultKeyCopy()
        XCTAssertFalse(copied)
        XCTAssertNil(model.vaultKeyCopiedUntil, "the countdown was the earlier key's")
    }
}
