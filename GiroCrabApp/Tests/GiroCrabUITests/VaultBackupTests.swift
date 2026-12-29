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
        AppDefaults.store.removeObject(forKey: AppModel.vaultBackedUpKey)
    }

    override func tearDown() async throws {
        model = nil
        AppDefaults.store.removeObject(forKey: AppModel.vaultBackedUpKey)
    }

    private var showsHint: Bool {
        model.showsBackupHint(backedUp: AppDefaults.store.bool(forKey: AppModel.vaultBackedUpKey))
    }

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

    /// The reminder (#3032) ends with the saved file, not when the backup is made or cancelled.
    func testHintEndsWithTheSavedBackup() async throws {
        let (url, _) = try demoBackup()
        _ = await model.restoreBackup(from: url, password: password)
        XCTAssertTrue(showsHint)
        let made = await model.makeBackup(password: password)
        XCTAssertNotNil(made)
        XCTAssertTrue(showsHint, "the save dialog may still be cancelled")
        model.backupSaved()
        XCTAssertFalse(showsHint)
        XCTAssertEqual(AppDefaults.store.object(forKey: AppModel.vaultBackedUpKey) as? Bool, true, "nothing but the answer is stored")

        model.lock()
        XCTAssertTrue(AppDefaults.store.bool(forKey: AppModel.vaultBackedUpKey), "still known after locking")
        model.vaultKeyChanged()
        XCTAssertFalse(AppDefaults.store.bool(forKey: AppModel.vaultBackedUpKey), "another key: remind again")
    }

    func testBackupWithoutAccountsKeepsTheHint() async {
        let made = await model.makeBackup(password: password)
        XCTAssertNotNil(made)
        model.backupSaved()
        XCTAssertTrue(showsHint)
    }

    /// The key changed while the save dialog was open: that file is not this vault's.
    func testBackupOfAnEarlierKeyKeepsTheHint() async throws {
        let (url, _) = try demoBackup()
        _ = await model.restoreBackup(from: url, password: password)
        _ = await model.makeBackup(password: password)
        model.vaultKeyChanged()
        model.backupSaved()
        XCTAssertTrue(showsHint)
    }

    func testNoHintInTheDemoOrWhileLocked() {
        let demo = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertFalse(demo.showsBackupHint(backedUp: false))
        model.lock()
        XCTAssertFalse(showsHint)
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
