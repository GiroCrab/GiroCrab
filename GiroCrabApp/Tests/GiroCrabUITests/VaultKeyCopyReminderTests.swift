import XCTest
#if os(macOS)
import AppKit
#endif
import GiroCrabCore
@testable import GiroCrabUI

/// „Tresor-Schlüssel kopieren“ (#3032): only from the own, open vault, also without the
/// sync. No Keychain and no real clipboard in here.
@MainActor
final class VaultKeyCopyReminderTests: XCTestCase {
    private let key = Data(repeating: 7, count: 32).base64EncodedString()
    private var exports = 0
    private var clipboard: [String] = []
    /// The export waiting for „Touch ID“ (`startHeldCopy`).
    private var waiting: CheckedContinuation<Void, Never>?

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

    func testCopyKeepsTheButton() async {
        let model = makeModel()
        let error = await model.copyVaultKey()
        XCTAssertNil(error)
        XCTAssertEqual(exports, 1)
        XCTAssertEqual(clipboard, [key])
        XCTAssertNotNil(model.vaultKeyCopiedUntil)

        XCTAssertTrue(model.canCopyVaultKey)
        _ = await model.copyVaultKey()
        XCTAssertEqual(clipboard, [key, key])
    }

    func testCancelledOrFailedCopy() async {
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
        _ = await demo.copyVaultKey()

        let locked = makeModel()
        locked.lock()
        _ = await locked.copyVaultKey()

        XCTAssertEqual(exports, 0)
    }

    /// Privacy mode blocks copying every secret, also when it is switched on during the prompt.
    func testPrivacyModeBlocksTheCopy() async {
        defer { AppDefaults.store.removeObject(forKey: PrivacyMode.enabledKey) }
        let model = makeModel()
        AppDefaults.store.set(true, forKey: PrivacyMode.enabledKey)
        XCTAssertFalse(model.canCopyVaultKey)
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
            ("lock", { $0.lock() }), ("demo", { $0.showDemo() }), ("other key", { $0.vaultKeyChanged() }),
        ]
        for (name, change) in changes {
            let model = makeModel()
            let copy = await startHeldCopy(model)
            change(model)
            waiting?.resume()
            let error = await copy.value
            XCTAssertNil(error, name)
            XCTAssertTrue(clipboard.isEmpty, name)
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

    /// The countdown was the earlier key's; copying a key never counts as a backup.
    func testAnotherKeyEndsTheCountdown() async {
        let model = makeModel()
        _ = await model.copyVaultKey()
        XCTAssertFalse(AppDefaults.store.bool(forKey: AppModel.vaultBackedUpKey))
        XCTAssertNotNil(model.vaultKeyCopiedUntil)
        model.vaultKeyChanged()
        XCTAssertNil(model.vaultKeyCopiedUntil)
    }

    #if os(macOS)
    /// The earlier key opens nothing any more: it must not be pasted on another device.
    func testAnotherKeyTakesTheCopyOffTheClipboard() async {
        let pb = NSPasteboard(name: NSPasteboard.Name("de.girocrab.test.\(UUID().uuidString)"))
        defer { pb.releaseGlobally() }
        let model = makeModel()
        model.putVaultKeyOnClipboard = { VaultKeyManager.copyKeyToPasteboard($0, pasteboard: pb) }
        _ = await model.copyVaultKey()
        model.vaultRekeyed()
        XCTAssertNil(VaultKeyManager.keyFromPasteboard(pb))

        _ = await model.copyVaultKey()
        pb.clearContents()
        pb.setString("Einkaufsliste", forType: .string)
        model.vaultRekeyed()
        XCTAssertEqual(pb.string(forType: .string), "Einkaufsliste", "what was copied since stays")
    }

    /// After a reset the copy may be the last way to the data still in iCloud Drive.
    func testAResetLeavesTheCopy() async {
        let pb = NSPasteboard(name: NSPasteboard.Name("de.girocrab.test.\(UUID().uuidString)"))
        defer { pb.releaseGlobally() }
        let model = makeModel()
        model.putVaultKeyOnClipboard = { VaultKeyManager.copyKeyToPasteboard($0, pasteboard: pb) }
        _ = await model.copyVaultKey()
        model.vaultKeyChanged() // what the reset calls
        XCTAssertEqual(VaultKeyManager.keyFromPasteboard(pb), key)
    }
    #endif

    /// A new vault file has no backup, even if the key of an earlier vault was still there.
    func testANewVaultUnderTheOldKeyIsNotBackedUp() {
        defer { AppDefaults.store.removeObject(forKey: AppModel.vaultBackedUpKey) }
        let model = makeModel()
        AppDefaults.store.set(true, forKey: AppModel.vaultBackedUpKey)
        model.vaultKeyRead(created: false, vaultExists: true)
        XCTAssertTrue(AppDefaults.store.bool(forKey: AppModel.vaultBackedUpKey))
        model.vaultKeyRead(created: false, vaultExists: false)
        XCTAssertFalse(AppDefaults.store.bool(forKey: AppModel.vaultBackedUpKey))
    }

    func testCancelledTaskDropsTheCopy() async {
        let copy = await startHeldCopy(makeModel())
        copy.cancel()
        waiting?.resume()
        _ = await copy.value
        XCTAssertTrue(clipboard.isEmpty)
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
}
