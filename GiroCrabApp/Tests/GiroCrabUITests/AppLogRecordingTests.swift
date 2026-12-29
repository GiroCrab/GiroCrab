import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Failed vault syncs in the app log (ADR 0007, #2171), and what deletes the log.
final class AppLogRecordingTests: XCTestCase {
    private let secret = "Familie Krabbe"

    override func setUpWithError() throws { try AppLog.shared.clear() }
    override func tearDownWithError() throws { try AppLog.shared.clear() }

    private func tempDir() throws -> URL {
        let d = FileManager.default.temporaryDirectory
            .appendingPathComponent("\(secret)-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        addTeardownBlock {
            try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: d.path)
            try? FileManager.default.removeItem(at: d)
        }
        return d
    }

    private func vault(key: UInt8 = 7, seeded: Bool = false) throws -> Vault {
        let v = try Vault.open(
            path: try tempDir().appendingPathComponent("tresor.girocrab").path, key: Data(repeating: key, count: 32))
        if seeded { _ = try v.seedDemoData() }
        return v
    }

    private func lock(_ dir: URL, _ permissions: Int) throws {
        try FileManager.default.setAttributes([.posixPermissions: permissions], ofItemAtPath: dir.path)
    }

    // MARK: causes

    func testCausesKeepTheFactsAndNoText() {
        XCTAssertEqual(AppLogCause.of(CoreError.WrongKey), .wrongKey)
        XCTAssertEqual(
            AppLogCause.of(CoreError.SchemaTooNew(vaultVersion: 90, appVersion: 77)),
            .schemaTooNew(vaultVersion: 90, appVersion: 77))
        XCTAssertEqual(AppLogCause.of(CoreError.Database(message: secret)), .database)
        XCTAssertEqual(AppLogCause.of(CoreError.InvalidInput(message: secret)), .unknown)
        XCTAssertEqual(AppLogCause.of(CancellationError()), .interrupted)
        XCTAssertEqual(AppLogCause.of(CocoaError(.fileWriteNoPermission)), .accessDenied)
        XCTAssertEqual(AppLogCause.of(CocoaError(.fileReadNoSuchFile)), .notFound)
        XCTAssertEqual(AppLogCause.of(CocoaError(.fileWriteOutOfSpace)), .file(code: 640))
        XCTAssertEqual(AppLogCause.of(NSError(domain: NSPOSIXErrorDomain, code: Int(EACCES))), .accessDenied)
        XCTAssertEqual(AppLogCause.of(NSError(domain: NSPOSIXErrorDomain, code: Int(ENOSPC))), .file(code: ENOSPC))
        XCTAssertEqual(AppLogCause.of(NSError(domain: secret, code: 1)), .unknown)
        XCTAssertEqual(AppLogCause.of(VaultKeyManager.KeyError.keyMissing), .keyMissing)
        XCTAssertEqual(AppLogCause.of(VaultKeyManager.KeyError.keychain(-25308)), .keyStore(code: -25308))
        XCTAssertEqual(AppLogCause.of(VaultKeyManager.KeyError.biometryUnavailable(secret)), .deviceAuthUnavailable)
        XCTAssertEqual(AppLogCause.of(NSError(domain: NSOSStatusErrorDomain, code: -34018)), .keyStore(code: -34018))
    }

    func testAFailedUnlockIsRecordedButNotACancelledOne() async {
        XCTAssertNil(AppLog.recordUnlockFailure(VaultKeyManager.KeyError.cancelled))
        await AppLog.recordUnlockFailure(CoreError.WrongKey)?.value
        XCTAssertEqual(AppLog.shared.entries().count, 1)
    }

    func testAnUnreachablePickedFolderCountsAsNotFound() {
        XCTAssertEqual(AppLogCause.of(CloudSyncManager.folderUnreachableError(URL(fileURLWithPath: "/\(secret)"))), .notFound)
    }

    // MARK: merge

    func testMergeNamesTheFailedStepOfEachPeer() throws {
        let dir = try tempDir()
        let other = SyncFolder(dir: dir, deviceID: UUID().uuidString.lowercased())
        XCTAssertTrue(try other.write(vault: vault(key: 9, seeded: true)).wrote)
        let gone = dir.appendingPathComponent("tresor-\(UUID().uuidString.lowercased()).girocrab")
        let folder = SyncFolder(dir: dir, deviceID: UUID().uuidString.lowercased())
        let r = folder.merge(vault: try vault(), peers: [other.ownURL, gone], remoteKey: nil)
        XCTAssertEqual(r.failures, [
            .vaultSyncFailed(step: .mergeSnapshot, cause: .wrongKey),
            .vaultSyncFailed(step: .readSnapshot, cause: .notFound),
        ])
    }

    // MARK: manual and automatic sync

    @MainActor
    func testManualAndAutomaticFailuresAreCountedWithoutNames() async throws {
        let folder = try tempDir()
        let v = try vault()
        let sync = CloudSyncManager.shared
        sync.setFolderForTesting(folder)
        defer { sync.setFolderForTesting(nil); sync.stopAutoSync() }
        try lock(folder, 0o000)
        await sync.sync(vault: v)
        XCTAssertNotNil(sync.lastError)
        sync.prepareAutoSyncForTesting(vault: v)
        await sync.runForTesting(write: false, poll: true)

        let entries = AppLog.shared.entries()
        XCTAssertEqual(entries.map(\.count), [2], "one entry for the same failure")
        let message = try XCTUnwrap(entries.first?.message)
        XCTAssertFalse(message.contains(secret), message)

        // the error leaves the screen with the next sync, the entry stays
        try lock(folder, 0o755)
        await sync.sync(vault: v)
        XCTAssertNil(sync.lastError)
        XCTAssertEqual(AppLog.shared.entries().count, 1)
    }

    @MainActor
    func testAFailedWriteIsRecorded() async throws {
        let folder = try tempDir()
        let v = try vault(seeded: true)
        let sync = CloudSyncManager.shared
        sync.setFolderForTesting(folder)
        defer { sync.setFolderForTesting(nil); sync.stopAutoSync() }
        try lock(folder, 0o500)
        await sync.sync(vault: v)
        XCTAssertNotNil(sync.lastError)
        XCTAssertEqual(AppLog.shared.entries().map(\.count), [1])
        sync.prepareAutoSyncForTesting(vault: v)
        await sync.runForTesting(write: true, poll: false)
        XCTAssertEqual(AppLog.shared.entries().map(\.count), [2])
    }

    // MARK: deleting the log

    private func recordOne() {
        AppLog.recordSyncFailure(.openFolder, CocoaError(.fileReadNoSuchFile))
        XCTAssertEqual(AppLog.shared.entries().count, 1)
    }

    @MainActor
    func testRestoringABackupDeletesTheLogOnlyWhenItWorked() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--fresh-vault"], environment: [:]))
        let backup = try tempDir().appendingPathComponent("backup")
        try vault(seeded: true).writeBackup(destPath: backup.path, password: "Krabbe am Strand 7")
        recordOne()
        let preview = await model.restorePreview()
        let empty = try XCTUnwrap(preview)
        let refused = await model.restoreBackup(from: backup, password: "falsch", confirmed: empty)
        XCTAssertEqual(refused, .failed)
        XCTAssertEqual(AppLog.shared.entries().count, 1, "a mistyped password is no failure")
        let unreadable = await model.restoreBackup(from: backup.appendingPathExtension("weg"), password: "falsch",
                                                   confirmed: empty)
        XCTAssertEqual(unreadable, .failed)
        XCTAssertEqual(AppLog.shared.entries().count, 2)
        let restored = await model.restoreBackup(from: backup, password: "Krabbe am Strand 7", confirmed: empty)
        XCTAssertEqual(restored, .restored, model.toast ?? "")
        XCTAssertEqual(shownInPrivacyMode(model), model.toast)
        XCTAssertEqual(AppLog.shared.entries().count, 0)
    }

    @MainActor
    func testResetDeletesTheLogAndSaysWhenItCouldNot() async throws {
        let dir = try tempDir()
        func resources(_ clearAppLog: @escaping () -> String?) -> VaultResources {
            VaultResources(
                vaultURL: dir.appendingPathComponent("tresor.girocrab"), clearAppLog: clearAppLog,
                clearSettings: {}, clearKeychainItems: {}, clearKey: {})
        }
        recordOne()
        XCTAssertNil(try AppReset.perform(resources(VaultResources.current().clearAppLog)))
        XCTAssertEqual(AppLog.shared.entries().count, 0)

        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        await model.resetApp(resources: resources { "Protokoll noch da" }, authenticate: false)
        XCTAssertFalse(model.hasOwnVault)
        XCTAssertTrue(model.toast?.contains("Protokoll noch da") ?? false, model.toast ?? "")
        XCTAssertEqual(shownInPrivacyMode(model), model.toast)
    }

    /// A record queued before the log was deleted must not end up in the new, empty log (ADR 0007).
    func testARecordQueuedBeforeTheDeletionIsDropped() throws {
        let gate = AppLogClearGate()
        let queued = gate.current
        var written: [String] = []
        gate.record(ifGeneration: queued) { written.append("before") }
        gate.cleared {}
        gate.record(ifGeneration: queued) { written.append("late") }
        gate.record(ifGeneration: gate.current) { written.append("after") }
        XCTAssertEqual(written, ["before", "after"])
    }

    /// The notice names nothing personal: privacy mode must not hide the warning in it.
    @MainActor
    private func shownInPrivacyMode(_ model: AppModel) -> String? {
        model.toast.map { ToastText.shown($0, hiding: model.toastHiding, redaction: .personal) }
    }
}
