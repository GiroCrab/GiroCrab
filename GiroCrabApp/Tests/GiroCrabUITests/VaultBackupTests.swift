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

    /// Restores what the dialog would show right now.
    private func restore(_ url: URL, _ password: String) async -> Bool {
        guard let preview = await model.restorePreview() else { return false }
        return await model.restoreBackup(from: url, password: password, confirmed: preview) == .restored
    }

    func testAnEmptyVaultIsRestoredWithoutAQuestion() async throws {
        let preview = await model.restorePreview()
        XCTAssertEqual(preview?.needsConfirmation, false)
        XCTAssertEqual(preview?.lines, [])
    }

    /// #4049: only accounts used to be asked about.
    func testAVaultWithoutAccountsAsksToo() async throws {
        XCTAssertNotNil(model.createTag(named: "Umzug"))
        let result = await model.restorePreview()
        let preview = try XCTUnwrap(result)
        XCTAssertTrue(preview.needsConfirmation)
        XCTAssertEqual(preview.accounts, 0)
        XCTAssertEqual(preview.lines, ["Tags: 1"])
    }

    /// #4049: the demo hides the own vault, which the backup replaces all the same.
    func testTheOwnVaultIsAskedAboutWhileTheDemoIsShown() async throws {
        XCTAssertNotNil(model.createTag(named: "Umzug"))
        model.showDemo()
        XCTAssertTrue(model.demoActive)
        let preview = await model.restorePreview()
        XCTAssertEqual(preview?.lines, ["Tags: 1"])
    }

    func testDataAddedAfterTheQuestionIsNotReplaced() async throws {
        let (url, accounts) = try demoBackup()
        XCTAssertNotNil(model.createTag(named: "Umzug"))
        let shown = await model.restorePreview()
        XCTAssertNotNil(model.createTag(named: "Urlaub"))
        let outcome = await model.restoreBackup(from: url, password: password, confirmed: try XCTUnwrap(shown))
        guard case .changed(let now) = outcome else { return XCTFail("\(outcome)") }
        XCTAssertEqual(now.lines, ["Tags: 2"])
        XCTAssertEqual(model.tags.count, 2)
        XCTAssertTrue(model.allAccounts.isEmpty)
        // confirmed again, it goes through
        let again = await model.restoreBackup(from: url, password: password, confirmed: now)
        XCTAssertEqual(again, .restored)
        XCTAssertEqual(model.allAccounts.count, Int(accounts))
    }

    /// An open form is not lost to a restore, and one opened meanwhile does not act on the restored contents.
    func testARestoreAndAnOpenForm() async throws {
        let (url, _) = try demoBackup()
        let shown = await model.restorePreview()
        let preview = try XCTUnwrap(shown)
        model.showCollectionSheet = true
        let refused = await model.restoreBackup(from: url, password: password, confirmed: preview)
        XCTAssertEqual(refused, .failed)
        XCTAssertTrue(model.showCollectionSheet)
        XCTAssertNotNil(model.toast)
        model.showCollectionSheet = false

        var started = false
        let restore = Task {
            started = true
            return await model.restoreBackup(from: url, password: password, confirmed: preview)
        }
        while !started { await Task.yield() }
        model.mandateDraft = MandateDraft(accountID: 1)
        model.showCollectionSheet = true
        model.showTransferSheet = true
        let outcome = await restore.value
        XCTAssertEqual(outcome, .restored)
        XCTAssertNil(model.mandateDraft)
        XCTAssertFalse(model.orderFormOpen)
    }

    func testLockingDuringARestoreStaysLocked() async throws {
        let (url, _) = try demoBackup()
        let shown = await model.restorePreview()
        let preview = try XCTUnwrap(shown)
        var started = false
        let restore = Task {
            started = true
            return await model.restoreBackup(from: url, password: password, confirmed: preview)
        }
        // same actor: once this goes on, the restore holds the vault and works in the background
        while !started { await Task.yield() }
        model.lock()
        let outcome = await restore.value
        XCTAssertEqual(outcome, .restored, "the restore itself went through")
        XCTAssertEqual(model.vaultState, .locked)
        XCTAssertFalse(model.isUnlocked)
        XCTAssertTrue(model.allAccounts.isEmpty)
    }

    /// An older backup still holds the key file of a login, new ones never do: a vault file with
    /// invented contents stands in for it, opened with its raw key. Restoring it leaves that key out.
    private func olderBackup() throws -> (URL, String) {
        let url = temp("older")
        let other = try AppModel.openSeededDemoVault(at: url, key: Data(repeating: 9, count: 32))
        let login = try XCTUnwrap(try other.listBankConnections().first)
        try other.setSetting(key: "fints.rah10.private.\(login.id)", value: "erfunden")
        return (url, "x'" + String(repeating: "09", count: 32) + "'")
    }

    /// Restores the older backup into the own vault and locks it meanwhile; the vault's file.
    private func restoreWhileLocking() async throws -> String {
        let (url, key) = try olderBackup()
        let file = try XCTUnwrap(model.vaultFilePath)
        let shown = await model.restorePreview()
        let preview = try XCTUnwrap(shown)
        var started = false
        let restore = Task {
            started = true
            return await model.restoreBackup(from: url, password: key, confirmed: preview)
        }
        while !started { await Task.yield() }
        model.lock()
        let outcome = await restore.value
        XCTAssertEqual(outcome, .restored)
        XCTAssertNil(model.toast, "nothing on the lock screen")
        return file
    }

    /// Opens the own vault's file again, like `AppModel.unlock()`. The loads of the locked vault let
    /// go of the file a moment later; if they never do, this throws.
    private func unlock(_ file: String) async throws {
        await model.waitForBackupWork(patience: .seconds(3))
        let key = Data(repeating: 0x5A, count: 32)
        for _ in 0..<500 {
            if let opened = try? Vault.open(path: file, key: key) { return try await unlock(opened) }
            try await Task.sleep(for: .milliseconds(10))
        }
        try await unlock(Vault.open(path: file, key: key))
    }

    private func unlock(_ opened: Vault) async throws {
        model.vaultState = .unlocking
        await model.adoptOpenedOwnVault(opened, isEmpty: false)
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertFalse(model.demoActive)
    }

    func testARestoreNamesKeysItLeftOut() async throws {
        let (url, key) = try olderBackup()
        let ok = await restore(url, key)
        XCTAssertTrue(ok, model.toast ?? "")
        XCTAssertEqual(model.toast?.contains("RAH-10"), true, model.toast ?? "")
    }

    func testTheRestoreNoticeComesAfterUnlockingAndOnlyOnce() async throws {
        let file = try await restoreWhileLocking()
        try await unlock(file)
        XCTAssertEqual(model.toast?.contains("RAH-10"), true, model.toast ?? "no notice")

        model.lock()
        try await unlock(file)
        XCTAssertNil(model.toast)
    }

    func testTheRestoreNoticeWaitsForItsOwnVault() async throws {
        let file = try await restoreWhileLocking()
        // another vault in between, and the demo
        let other = try AppModel.openSeededDemoVault(at: temp("another"), key: Data(repeating: 8, count: 32))
        try await unlock(other)
        XCTAssertNil(model.toast, "another vault must not show it")
        model.showDemo()
        XCTAssertFalse(model.toast?.contains("RAH-10") == true, model.toast ?? "")

        model.lock()
        try await unlock(file)
        XCTAssertEqual(model.toast?.contains("RAH-10"), true, model.toast ?? "no notice")
    }

    /// The sync after a restore waits for a running one; the demo may be shown by the time it starts.
    func testTheRestoreNoticeIsNotShownOverTheDemo() async throws {
        let folder = temp("sync")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let sync = CloudSyncManager.shared, wasEnabled = sync.isEnabled
        if !wasEnabled { sync.isEnabled = true }
        sync.setFolderForTesting(folder)
        var released = false
        sync.testingRunGate = { while !released { try? await Task.sleep(for: .milliseconds(5)) } }
        defer {
            sync.testingRunGate = nil
            sync.setFolderForTesting(nil)
            sync.stopAutoSync()
            if sync.isEnabled != wasEnabled { sync.isEnabled = wasEnabled }
        }
        sync.prepareAutoSyncForTesting(vault: try XCTUnwrap(model.ownVault))
        let running = Task { await sync.runForTesting(write: false, poll: true) }
        await Task.yield()

        let (url, key) = try olderBackup()
        let ok = await restore(url, key)
        XCTAssertTrue(ok, model.toast ?? "")
        model.showDemo()
        XCTAssertTrue(model.demoActive)
        model.toast = nil
        released = true
        await running.value
        // the restore's own sync has written this device's state
        let written = { (try? FileManager.default.contentsOfDirectory(atPath: folder.path))?.isEmpty == false }
        for _ in 0..<1000 where sync.isSyncing || !written() { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(written())
        XCTAssertFalse(model.toast?.contains("RAH-10") == true, model.toast ?? "")

        model.showOwnVault()
        XCTAssertFalse(model.demoActive)
        XCTAssertEqual(model.toast?.contains("RAH-10"), true, model.toast ?? "no notice")
    }

    /// A wrong password is no change: the reason shows, the question does not come again.
    func testAWrongPasswordForAVaultWithDataFails() async throws {
        let (url, _) = try demoBackup()
        XCTAssertNotNil(model.createTag(named: "Umzug"))
        let shown = await model.restorePreview()
        let outcome = await model.restoreBackup(from: url, password: "falsch", confirmed: try XCTUnwrap(shown))
        XCTAssertEqual(outcome, .failed)
        XCTAssertNotNil(model.toast)
        XCTAssertEqual(model.tags.count, 1)
        // also when the data has changed since: asking again would not help
        XCTAssertNotNil(model.createTag(named: "Urlaub"))
        let later = await model.restoreBackup(from: url, password: "falsch", confirmed: try XCTUnwrap(shown))
        XCTAssertEqual(later, .failed)
    }

    func testRestoreShowsTheBackedUpAccounts() async throws {
        let (url, accounts) = try demoBackup()
        XCTAssertGreaterThan(accounts, 0)
        let ok = await restore(url, password)
        XCTAssertTrue(ok, model.toast ?? "")
        XCTAssertEqual(model.allAccounts.count, Int(accounts))
        XCTAssertFalse(model.bookings.isEmpty)
        XCTAssertFalse(model.demoActive)
    }

    func testWrongPasswordChangesNothing() async throws {
        let (url, _) = try demoBackup()
        let before = model.allAccounts.count
        let ok = await restore(url, "falsch")
        XCTAssertFalse(ok)
        XCTAssertNotNil(model.toast)
        XCTAssertEqual(model.allAccounts.count, before)
    }

    /// Locked while the figures are read: they are not shown for whatever vault opens next.
    func testAPreviewOfALockedVaultIsDropped() async {
        var started = false
        let preview = Task {
            started = true
            return await model.restorePreview()
        }
        while !started { await Task.yield() }
        model.lock()
        let shown = await preview.value
        XCTAssertNil(shown)
        XCTAssertEqual(model.vaultState, .locked)
    }

    func testOwnBackupOpensOnAnotherDevice() async throws {
        let (url, accounts) = try demoBackup()
        let ok = await restore(url, password)
        XCTAssertTrue(ok, model.toast ?? "")
        XCTAssertEqual(model.allAccounts.count, Int(accounts))
        let data = await model.makeBackup(password: password)
        let file = temp("own")
        try XCTUnwrap(data).write(to: file)
        let other = try Vault.open(path: temp("device").path, key: Data(repeating: 4, count: 32))
        XCTAssertTrue(try other.restoreBackup(file, password: password))
        XCTAssertEqual(Int(try other.accountCount()), model.allAccounts.count)
    }

    /// The reminder (#3032) ends with the saved file, not when the backup is made or cancelled.
    func testHintEndsWithTheSavedBackup() async throws {
        let (url, _) = try demoBackup()
        let restored = await restore(url, password)
        XCTAssertTrue(restored, model.toast ?? "")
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
        let restored = await restore(url, password)
        XCTAssertTrue(restored, model.toast ?? "")
        let made = await model.makeBackup(password: password)
        XCTAssertNotNil(made)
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

    /// The automatic sync writes this device's state after a completed restore only (#4049).
    func testOnlyACompletedRestoreIsSynced() async throws {
        let (url, _) = try demoBackup()
        let first = await restore(url, password)
        XCTAssertTrue(first)
        let folder = temp("sync"), broken = temp("broken")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Data(repeating: 7, count: 8192).write(to: broken)
        let sync = CloudSyncManager.shared
        sync.setFolderForTesting(folder)
        defer { sync.setFolderForTesting(nil); sync.stopAutoSync() }
        sync.prepareAutoSyncForTesting(vault: try XCTUnwrap(model.ownVault))
        let written = { try FileManager.default.contentsOfDirectory(atPath: folder.path) }

        let shown = await model.restorePreview()
        let preview = try XCTUnwrap(shown)
        for (file, password) in [(url, "falsch"), (broken, password)] {
            let outcome = await model.restoreBackup(from: file, password: password, confirmed: preview)
            XCTAssertEqual(outcome, .failed)
            await sync.flushForTesting()
            XCTAssertEqual(try written(), [])
        }
        let restored = await restore(url, password)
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

extension Vault {
    /// Restores over whatever the vault holds now; `false`: it changed meanwhile and nothing was replaced.
    func restoreBackup(_ url: URL, password: String) throws -> Bool {
        try restoreConfirmedBackup(backupPath: url.path, password: password, expectedState: restorePreview().state)
    }
}
