import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Einstellungen › Sicherheit › „Tresor sichern …“ / „Tresor wiederherstellen …“.
@MainActor
final class VaultBackupTests: XCTestCase {
    private var model: AppModel!
    private let password = "Krabbe am Strand 7"

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--fresh-vault"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertTrue(model.hasOwnVault)
        model.period = .all
    }

    override func tearDown() async throws { model = nil }

    private func temp(_ name: String) -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("\(name)-\(UUID().uuidString)")
        addTeardownBlock {
            for s in ["", "-wal", "-shm"] { try? FileManager.default.removeItem(atPath: url.path + s) }
        }
        return url
    }

    /// A backup of a vault with demo accounts (another device), and its account count.
    private func demoBackup() throws -> (URL, UInt32) {
        let other = try AppModel.openSeededDemoVault(at: temp("other"), key: Data(repeating: 9, count: 32))
        let url = temp("backup")
        try other.writeBackup(destPath: url.path, password: password)
        return (url, try other.accountCount())
    }

    func testRestoreShowsTheBackedUpAccounts() async throws {
        let (url, accounts) = try demoBackup()
        XCTAssertGreaterThan(accounts, 0)
        let ok = await model.restoreBackup(from: url, password: password)
        XCTAssertTrue(ok, model.toast ?? "")
        XCTAssertEqual(model.allAccounts.count, Int(accounts))
        XCTAssertFalse(model.bookings.isEmpty)
        XCTAssertFalse(model.demoActive)
    }

    func testWrongPasswordChangesNothing() async throws {
        let (url, _) = try demoBackup()
        let before = model.allAccounts.count
        let ok = await model.restoreBackup(from: url, password: "falsch")
        XCTAssertFalse(ok)
        XCTAssertNotNil(model.toast)
        XCTAssertEqual(model.allAccounts.count, before)
    }

    func testLockingDuringARestoreStaysLocked() async throws {
        let (url, _) = try demoBackup()
        var started = false
        let restore = Task {
            started = true
            return await model.restoreBackup(from: url, password: password)
        }
        // same actor: once this goes on, the restore holds the vault and works in the background
        while !started { await Task.yield() }
        model.lock()
        let restored = await restore.value
        XCTAssertTrue(restored, "the restore itself went through")
        XCTAssertEqual(model.vaultState, .locked)
        XCTAssertFalse(model.isUnlocked)
        XCTAssertTrue(model.allAccounts.isEmpty)
    }

    func testOwnBackupOpensOnAnotherDevice() async throws {
        let (url, _) = try demoBackup()
        _ = await model.restoreBackup(from: url, password: password)
        let data = await model.makeBackup(password: password)
        let file = temp("own")
        try XCTUnwrap(data).write(to: file)
        let other = try Vault.open(path: temp("device").path, key: Data(repeating: 4, count: 32))
        try other.restoreBackup(backupPath: file.path, password: password)
        XCTAssertEqual(Int(try other.accountCount()), model.allAccounts.count)
    }

    /// Restoring must not sync while iCloud Sync is off: `syncNow` starts
    /// nothing then (restoring called it unconditionally).
    func testSyncNowDoesNothingWhileSyncIsOff() {
        let sync = CloudSyncManager.shared
        let was = sync.isEnabled
        defer { if sync.isEnabled != was { sync.isEnabled = was } }
        if sync.isEnabled { sync.isEnabled = false }
        XCTAssertFalse(model.syncNow())
    }

    /// The automatic sync writes this device's state after a completed restore only (#4049).
    func testOnlyACompletedRestoreIsSynced() async throws {
        let (url, _) = try demoBackup()
        let first = await model.restoreBackup(from: url, password: password)
        XCTAssertTrue(first)
        let folder = temp("sync"), broken = temp("broken")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Data(repeating: 7, count: 8192).write(to: broken)
        let sync = CloudSyncManager.shared
        sync.setFolderForTesting(folder)
        defer { sync.setFolderForTesting(nil); sync.stopAutoSync() }
        sync.prepareAutoSyncForTesting(vault: try XCTUnwrap(model.ownVault))
        let written = { try FileManager.default.contentsOfDirectory(atPath: folder.path) }

        for (file, password) in [(url, "falsch"), (broken, password)] {
            let restored = await model.restoreBackup(from: file, password: password)
            XCTAssertFalse(restored)
            await sync.flushForTesting()
            XCTAssertEqual(try written(), [])
        }
        let restored = await model.restoreBackup(from: url, password: password)
        XCTAssertTrue(restored)
        await sync.flushForTesting()
        XCTAssertFalse(try written().isEmpty)
    }

    func testPasswordRules() {
        XCTAssertFalse(VaultBackup.acceptable("kurz", repeated: "kurz"))
        XCTAssertFalse(VaultBackup.acceptable("lang genug", repeated: "lang genug!"))
        XCTAssertTrue(VaultBackup.acceptable("lang genug", repeated: "lang genug"))
    }

    /// „Passwort vorschlagen“ (#491): three groups of six, no look-alike characters.
    func testSuggestedPasswordLooksLikeThePasswordsApp() {
        let p = VaultBackup.suggestedPassword()
        let groups = p.split(separator: "-", omittingEmptySubsequences: false)
        XCTAssertEqual(groups.count, 3, p)
        XCTAssertTrue(groups.allSatisfy { $0.count == 6 }, p)
        let allowed = Set(VaultBackup.passwordAlphabet)
        XCTAssertTrue(groups.joined().allSatisfy { allowed.contains($0) }, p)
        XCTAssertTrue(p.allSatisfy { !"lIO01".contains($0) }, p)
        XCTAssertTrue(VaultBackup.acceptable(p, repeated: p))
    }

    func testSuggestedPasswordsDiffer() {
        let many = Set((0..<50).map { _ in VaultBackup.suggestedPassword() })
        XCTAssertEqual(many.count, 50)
    }

    func testFileNameCarriesTheDate() {
        var c = DateComponents(); c.year = 2026; c.month = 11; c.day = 15; c.hour = 12
        let date = Calendar.current.date(from: c)!
        XCTAssertEqual(VaultBackup.fileName(date: date), "GiroCrab-Sicherung 2026-11-15.girocrab-backup")
    }
}
