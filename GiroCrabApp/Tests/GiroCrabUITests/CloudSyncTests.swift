import XCTest
import WebKit
import GiroCrabCore
@testable import GiroCrabUI

/// iCloud sync with one snapshot file per device: device ids, the sync
/// folder's files, and the automatic-sync schedule.
final class CloudSyncTests: XCTestCase {
    private var suiteName = ""
    private var defaults: UserDefaults!

    override func setUp() {
        suiteName = testDefaultsSuite("CloudSyncTests")
        defaults = UserDefaults(suiteName: suiteName)
    }

    override func tearDown() {
        defaults = nil
    }

    // MARK: device id

    private static let uuidPattern = #"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$"#

    func test_device_id_is_stable() {
        let a = SyncDeviceID.current(defaults: defaults, hardwareID: "A")
        let b = SyncDeviceID.current(defaults: defaults, hardwareID: "A")
        XCTAssertEqual(a, b)
        XCTAssertNotNil(a.range(of: Self.uuidPattern, options: .regularExpression))
    }

    func test_device_id_changes_with_hardware() {
        let a = SyncDeviceID.current(defaults: defaults, hardwareID: "A")
        let b = SyncDeviceID.current(defaults: defaults, hardwareID: "B")
        XCTAssertNotEqual(a, b)
    }

    func test_device_id_kept_without_hardware_id() {
        let a = SyncDeviceID.current(defaults: defaults, hardwareID: "A")
        let b = SyncDeviceID.current(defaults: defaults, hardwareID: nil)
        XCTAssertEqual(a, b)
    }

    // MARK: sync folder

    private static let key = Data(repeating: 7, count: 32)
    private var dirs: [URL] = []

    private func tempDir() throws -> URL {
        let d = FileManager.default.temporaryDirectory.appendingPathComponent("gc-sync-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: d) }
        return d
    }

    /// Copies of the demo share their random ids, two real devices don't: only a test's first
    /// seeded device is a copy.
    private var hasDemoCopy = false

    /// A device: its own local vault plus its view of the shared folder.
    private func device(_ folder: URL, key: Data = CloudSyncTests.key, seeded: Bool = false) throws -> (Vault, SyncFolder) {
        let local = try tempDir().appendingPathComponent("tresor.girocrab")
        let v: Vault
        if seeded, !hasDemoCopy {
            hasDemoCopy = true
            v = try AppModel.openSeededDemoVault(at: local, key: key)
        } else {
            v = try Vault.open(path: local.path, key: key)
            if seeded { _ = try v.seedDemoData() }
        }
        return (v, SyncFolder(dir: folder, deviceID: UUID().uuidString.lowercased()))
    }

    private func bookings(_ v: Vault) throws -> [Booking] {
        try v.listTransactions(filter: BookingFilter(
            accountIds: [], categoryId: nil, includeSubcategories: true, uncategorizedOnly: false,
            search: nil, dateFrom: nil, dateTo: nil, limit: 100_000, offset: 0,
            scope: .all, merchantKey: nil, direction: .all,
            checked: nil, wholeDays: false
        )).transactions
    }

    private func notes(_ v: Vault) throws -> Set<String> {
        Set(try bookings(v).map(\.note).filter { !$0.isEmpty })
    }

    /// A and B share the demo bookings, as after B's first sync.
    private func pair() throws -> (folder: URL, a: (Vault, SyncFolder), b: (Vault, SyncFolder)) {
        let folder = try tempDir()
        let a = try device(folder, seeded: true)
        let b = try device(folder)
        XCTAssertTrue(try a.1.write(vault: a.0).wrote)
        _ = b.1.merge(vault: b.0, peers: b.1.peers(), remoteKey: nil)
        XCTAssertGreaterThan(try bookings(b.0).count, 1)
        return (folder, a, b)
    }

    /// Notes a booking the other device doesn't touch: A the newest, B the oldest.
    private func note(_ v: Vault, newest: Bool, _ text: String) throws {
        let all = try bookings(v).sorted { $0.bookingDate < $1.bookingDate }
        let b = try XCTUnwrap(newest ? all.last : all.first)
        try v.updateTransactionNote(transactionId: b.id, note: text)
    }

    func test_two_devices_see_each_others_changes() throws {
        let (_, a, b) = try pair()
        try note(a.0, newest: true, "from A")
        XCTAssertTrue(try a.1.write(vault: a.0).wrote)
        _ = b.1.merge(vault: b.0, peers: b.1.peers(), remoteKey: nil)
        try note(b.0, newest: false, "from B")
        XCTAssertTrue(try b.1.write(vault: b.0).wrote)
        _ = a.1.merge(vault: a.0, peers: a.1.peers(), remoteKey: nil)
        XCTAssertEqual(try notes(a.0), ["from A", "from B"])
        XCTAssertEqual(try notes(b.0), ["from A", "from B"])
    }

    func test_overwrite_race_loses_nothing() throws {
        let (_, a, b) = try pair()
        try note(a.0, newest: true, "from A")
        try note(b.0, newest: false, "from B")
        // both write before either has seen the other's change
        XCTAssertTrue(try a.1.write(vault: a.0).wrote)
        XCTAssertTrue(try b.1.write(vault: b.0).wrote)
        _ = a.1.merge(vault: a.0, peers: a.1.peers(), remoteKey: nil)
        _ = b.1.merge(vault: b.0, peers: b.1.peers(), remoteKey: nil)
        XCTAssertEqual(try notes(a.0), ["from A", "from B"])
        XCTAssertEqual(try notes(b.0), ["from A", "from B"])
    }

    func test_legacy_file_is_read() throws {
        let folder = try tempDir()
        let (old, _) = try device(folder, seeded: true)
        try old.writeSnapshot(destPath: folder.appendingPathComponent(SyncFolder.legacyName).path)
        let (v, f) = try device(folder)
        XCTAssertEqual(f.peers().map(\.lastPathComponent), [SyncFolder.legacyName])
        let r = f.merge(vault: v, peers: f.peers(), remoteKey: nil)
        XCTAssertGreaterThan(r.stats.map(\.bookingsAdded).reduce(0, +), 0)
    }

    func test_conflict_copy_is_ignored() throws {
        let folder = try tempDir()
        let id = UUID().uuidString.lowercased()
        for name in ["tresor-\(id) 2.girocrab", "tresor-notauuid.girocrab", "tresor-\(id.uppercased()).girocrab"] {
            FileManager.default.createFile(atPath: folder.appendingPathComponent(name).path, contents: Data())
        }
        XCTAssertEqual(SyncFolder(dir: folder, deviceID: UUID().uuidString.lowercased()).peers(), [])
    }

    func test_own_file_is_not_a_peer() throws {
        let folder = try tempDir()
        let me = SyncFolder(dir: folder, deviceID: UUID().uuidString.lowercased())
        let other = "tresor-\(UUID().uuidString.lowercased()).girocrab"
        FileManager.default.createFile(atPath: me.ownURL.path, contents: Data())
        FileManager.default.createFile(atPath: folder.appendingPathComponent(other).path, contents: Data())
        XCTAssertEqual(me.peers().map(\.lastPathComponent), [other])
    }

    func test_foreign_key_peer_does_not_block_others() throws {
        let folder = try tempDir()
        let b = try device(folder, seeded: true)
        let c = try device(folder, key: Data(repeating: 9, count: 32), seeded: true)
        XCTAssertTrue(try b.1.write(vault: b.0).wrote)
        XCTAssertTrue(try c.1.write(vault: c.0).wrote)
        let (v, f) = try device(folder)
        let r = f.merge(vault: v, peers: f.peers(), remoteKey: nil)
        XCTAssertTrue(r.keyMismatch)
        XCTAssertGreaterThan(r.stats.map(\.bookingsAdded).reduce(0, +), 0)
        XCTAssertGreaterThan(try bookings(v).count, 0)
    }

    func test_unchanged_peer_is_skipped() throws {
        let (_, a, b) = try pair()
        let r = b.1.merge(vault: b.0, peers: b.1.peers(), remoteKey: nil)
        XCTAssertEqual(b.1.changedPeers(seen: r.seen), [])
        try note(a.0, newest: true, "from A")
        XCTAssertTrue(try a.1.write(vault: a.0).wrote)
        // A hasn't merged the transition file B could have changed, so it leaves it alone
        XCTAssertEqual(b.1.changedPeers(seen: r.seen).map(\.lastPathComponent), [a.1.ownURL.lastPathComponent])
    }

    private func legacyData(_ folder: URL) -> Data? {
        FileManager.default.contents(atPath: folder.appendingPathComponent(SyncFolder.legacyName).path)
    }

    func test_legacy_not_overwritten_after_key_mismatch() throws {
        let folder = try tempDir()
        let (old, _) = try device(folder, key: Data(repeating: 9, count: 32), seeded: true)
        try old.writeSnapshot(destPath: folder.appendingPathComponent(SyncFolder.legacyName).path)
        let before = legacyData(folder)
        let (v, f) = try device(folder, seeded: true)
        let r = f.merge(vault: v, peers: f.peers(), remoteKey: nil)
        XCTAssertTrue(r.keyMismatch)
        let w = try f.write(vault: v, merged: r.seen)
        XCTAssertTrue(w.wrote)
        XCTAssertNil(w.legacyModified)
        XCTAssertEqual(legacyData(folder), before)
        XCTAssertTrue(FileManager.default.fileExists(atPath: f.ownURL.path))
    }

    func test_legacy_written_once_merged() throws {
        let folder = try tempDir()
        let (old, _) = try device(folder, seeded: true)
        try old.writeSnapshot(destPath: folder.appendingPathComponent(SyncFolder.legacyName).path)
        let before = legacyData(folder)
        let (v, f) = try device(folder)
        let r = f.merge(vault: v, peers: f.peers(), remoteKey: nil)
        let w = try f.write(vault: v, merged: r.seen)
        XCTAssertNotNil(w.legacyModified)
        XCTAssertNotEqual(legacyData(folder), before)
        // our own write counts as merged: not picked up again as a change
        XCTAssertEqual(f.changedPeers(seen: r.seen.merging([SyncFolder.legacyName: w.legacyModified!]) { $1 }), [])
    }

    func test_legacy_not_overwritten_while_downloading() throws {
        let folder = try tempDir()
        FileManager.default.createFile(atPath: folder.appendingPathComponent(".\(SyncFolder.legacyName).icloud").path, contents: Data())
        let (v, f) = try device(folder, seeded: true)
        let w = try f.write(vault: v, merged: [:])
        XCTAssertTrue(w.wrote)
        XCTAssertNil(legacyData(folder))
    }

    func test_placeholder_peer_is_skipped_and_download_started() throws {
        let folder = try tempDir()
        let name = ".tresor-\(UUID().uuidString.lowercased()).girocrab.icloud"
        FileManager.default.createFile(atPath: folder.appendingPathComponent(name).path, contents: Data())
        let start = Date()
        XCTAssertEqual(SyncFolder(dir: folder, deviceID: UUID().uuidString.lowercased()).peers(), [])
        XCTAssertLessThan(Date().timeIntervalSince(start), 1)
    }

    /// Since File Provider, a file iCloud hasn't downloaded keeps its real
    /// name (no `.icloud` placeholder); only its download status tells.
    func test_not_downloaded_peer_is_skipped() throws {
        let folder = try tempDir()
        let name = "tresor-\(UUID().uuidString.lowercased()).girocrab"
        FileManager.default.createFile(atPath: folder.appendingPathComponent(name).path, contents: Data())
        let f = SyncFolder(dir: folder, deviceID: UUID().uuidString.lowercased(), isDownloaded: { _ in false })
        XCTAssertEqual(f.peers(), [])
        XCTAssertEqual(f.changedPeers(seen: [:]), [])
    }

    func test_wait_for_downloads_waits_for_not_downloaded_peer() throws {
        let folder = try tempDir()
        let name = "tresor-\(UUID().uuidString.lowercased()).girocrab"
        FileManager.default.createFile(atPath: folder.appendingPathComponent(name).path, contents: Data())
        let f = SyncFolder(dir: folder, deviceID: UUID().uuidString.lowercased(), isDownloaded: { _ in false })
        let start = Date()
        f.waitForDownloads(timeout: 0.6)
        XCTAssertGreaterThanOrEqual(Date().timeIntervalSince(start), 0.5)
    }

    func test_not_downloaded_legacy_is_not_overwritten() throws {
        let folder = try tempDir()
        let legacy = folder.appendingPathComponent(SyncFolder.legacyName)
        FileManager.default.createFile(atPath: legacy.path, contents: Data("old".utf8))
        let (v, plain) = try device(folder, seeded: true)
        let f = SyncFolder(dir: folder, deviceID: plain.deviceID, isDownloaded: { $0.lastPathComponent != SyncFolder.legacyName })
        let modified = try XCTUnwrap(legacy.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate)
        XCTAssertTrue(try f.write(vault: v, merged: [SyncFolder.legacyName: modified.timeIntervalSince1970]).wrote)
        XCTAssertEqual(legacyData(folder), Data("old".utf8))
    }

    func test_empty_vault_writes_nothing() throws {
        let folder = try tempDir()
        let (v, f) = try device(folder)
        XCTAssertFalse(try f.write(vault: v).wrote)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: folder.path), [])
    }

    // MARK: automatic sync schedule

    private let t0 = Date(timeIntervalSince1970: 1_000_000)

    func test_write_after_change_settles() {
        var s = AutoSyncState()
        XCTAssertFalse(s.tick(changeCount: 10, now: t0).contains(.write))
        XCTAssertFalse(s.tick(changeCount: 11, now: t0 + 5).contains(.write))
        XCTAssertTrue(s.tick(changeCount: 11, now: t0 + 10).contains(.write))
        s.wrote(changeCount: 11)
        XCTAssertFalse(s.tick(changeCount: 11, now: t0 + 15).contains(.write))
    }

    func test_merge_does_not_schedule_a_write() {
        var s = AutoSyncState()
        _ = s.tick(changeCount: 10, now: t0)
        s.merged(changes: 15)
        XCTAssertFalse(s.hasPendingWrite)
        XCTAssertFalse(s.tick(changeCount: 25, now: t0 + 5).contains(.write))
        XCTAssertFalse(s.tick(changeCount: 25, now: t0 + 10).contains(.write))
        XCTAssertFalse(s.hasPendingWrite)
    }

    func test_local_change_before_merge_is_still_written() {
        var s = AutoSyncState()
        _ = s.tick(changeCount: 10, now: t0)
        _ = s.tick(changeCount: 12, now: t0 + 5) // local edit, not settled yet
        s.merged(changes: 8)
        XCTAssertTrue(s.tick(changeCount: 20, now: t0 + 10).contains(.write))
    }

    func test_local_change_during_merge_is_written() {
        var s = AutoSyncState()
        _ = s.tick(changeCount: 10, now: t0)
        s.merged(changes: 5) // meanwhile the user edited 2 rows: 10 + 5 + 2
        XCTAssertFalse(s.tick(changeCount: 17, now: t0 + 5).contains(.write))
        XCTAssertTrue(s.tick(changeCount: 17, now: t0 + 10).contains(.write))
    }

    func test_poll_every_30_seconds() {
        var s = AutoSyncState()
        let polls = stride(from: 0, through: 35, by: 5).filter {
            s.tick(changeCount: 10, now: t0 + TimeInterval($0)).contains(.poll)
        }
        XCTAssertEqual(polls, [0, 30])
    }

    func test_pending_write_reported() {
        var s = AutoSyncState()
        _ = s.tick(changeCount: 10, now: t0)
        XCTAssertFalse(s.hasPendingWrite)
        _ = s.tick(changeCount: 12, now: t0 + 5)
        XCTAssertTrue(s.hasPendingWrite)
    }

    // MARK: manager

    @MainActor
    func test_manager_sync_writes_own_and_legacy_file() async throws {
        let folder = try tempDir()
        let (v, _) = try device(folder, seeded: true)
        let sync = CloudSyncManager.shared
        sync.setFolderForTesting(folder)
        defer { sync.setFolderForTesting(nil) }
        await sync.sync(vault: v)
        XCTAssertNil(sync.lastError)
        let names = try FileManager.default.contentsOfDirectory(atPath: folder.path).sorted()
        XCTAssertEqual(names.count, 2)
        XCTAssertTrue(names.contains(SyncFolder.legacyName))
        XCTAssertTrue(names.contains { $0.hasPrefix("tresor-") })
    }

    /// macOS without permission for iCloud Drive: the settings offer
    /// „Ordner wählen …“ / Systemeinstellungen instead of only an error text.
    @MainActor
    func test_unreadable_folder_is_reported_as_access_denied() async throws {
        let folder = try tempDir()
        let (v, _) = try device(folder, seeded: true)
        let sync = CloudSyncManager.shared
        sync.setFolderForTesting(folder)
        defer {
            try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: folder.path)
            sync.setFolderForTesting(nil)
        }
        try FileManager.default.setAttributes([.posixPermissions: 0o000], ofItemAtPath: folder.path)
        await sync.sync(vault: v)
        XCTAssertNotNil(sync.lastError)
        XCTAssertTrue(sync.folderAccessDenied)

        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: folder.path)
        await sync.sync(vault: v)
        XCTAssertNil(sync.lastError)
        XCTAssertFalse(sync.folderAccessDenied)
    }

    @MainActor
    func test_flush_waits_for_a_running_poll() async throws {
        let folder = try tempDir()
        let peer = try device(folder, seeded: true)
        XCTAssertTrue(try peer.1.write(vault: peer.0).wrote)
        let (v, _) = try device(folder, seeded: true)
        let sync = CloudSyncManager.shared
        sync.setFolderForTesting(folder)
        defer { sync.setFolderForTesting(nil); sync.stopAutoSync() }
        sync.prepareAutoSyncForTesting(vault: v)
        try note(v, newest: true, "pending")
        let polling = Task { await sync.runForTesting(write: false, poll: true) }
        for _ in 0..<1000 where !sync.isAutoBusy { await Task.yield() }
        XCTAssertTrue(sync.isAutoBusy, "the poll should be running")
        await sync.flushForTesting()
        await polling.value
        let own = try FileManager.default.contentsOfDirectory(atPath: folder.path)
            .filter { $0.hasPrefix("tresor-") && $0 != peer.1.ownURL.lastPathComponent }
        XCTAssertEqual(own.count, 1, "the pending change was written after the poll")
    }

    /// #1090: the sync after a restore waits for a running one, and another sync
    /// started while it waits never makes it drop out (`isSyncing` guard): it
    /// runs last and reports its start only then.
    @MainActor
    func test_restore_sync_runs_after_a_sync_started_while_it_waits() async throws {
        let folder = try tempDir()
        let peer = try device(folder, seeded: true)
        XCTAssertTrue(try peer.1.write(vault: peer.0).wrote)
        let (v, _) = try device(folder, seeded: true)
        let sync = CloudSyncManager.shared
        let gate = holdAutoSync(sync, folder: folder, vault: v)
        defer { gate.finish() }
        let started = StartLog()
        let polling = Task { await sync.runForTesting(write: false, poll: true) }
        await gate.entered()
        // the poll holds the turn (`inFlight`) until released
        let restore = Task { await sync.syncWhenIdle(vault: v) { started.names.append("restore") } }
        let other = Task {
            await sync.sync(vault: v) {
                started.names.append("other")
                gate.release()
            }
        }
        let otherRan = await other.value
        gate.release() // also when `other` did not run, so the test fails instead of hanging
        let restoreRan = await restore.value
        await polling.value
        XCTAssertTrue(otherRan)
        XCTAssertTrue(restoreRan, "the restore sync must not be dropped")
        XCTAssertEqual(started.names, ["other", "restore"])
        XCTAssertFalse(sync.isSyncing)
    }

    /// #1090: a vault locked while the restore sync waits is never synced.
    @MainActor
    func test_restore_sync_drops_out_when_the_vault_is_released_while_waiting() async throws {
        let folder = try tempDir()
        let (v, _) = try device(folder, seeded: true)
        let sync = CloudSyncManager.shared
        let gate = holdAutoSync(sync, folder: folder, vault: v)
        defer { gate.finish() }
        let current = Flag()
        let started = StartLog()
        let polling = Task { await sync.runForTesting(write: false, poll: true) }
        await gate.entered()
        let restore = Task {
            await sync.syncWhenIdle(vault: v, onStart: { started.names.append("restore") }, isCurrent: { current.value })
        }
        await Task.yield()
        current.value = false
        gate.release()
        let ran = await restore.value
        await polling.value
        XCTAssertFalse(ran, "a released vault must not be synced")
        XCTAssertEqual(started.names, [])
        XCTAssertFalse(sync.isSyncing)
    }

    #if os(macOS)
    /// Turning the sync on looks for its folder in iCloud Drive and creates or moves it
    /// there: never in a test run, where that is the developer's own data (#4117).
    @MainActor
    func test_enabling_sync_leaves_icloud_drive_alone() throws {
        let sync = CloudSyncManager.shared
        let wasEnabled = sync.isEnabled
        XCTAssertNil(sync.folderName, "with a known folder the sync looks for none")
        // stands in for iCloud Drive, which a CI machine does not have
        let drive = try tempDir()
        sync.cloudDocsForTesting = drive
        defer {
            sync.isEnabled = wasEnabled
            sync.cloudDocsForTesting = nil
        }
        sync.isEnabled = true
        XCTAssertNil(sync.folderName)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: drive.path), [])
    }
    #endif

    /// Locked while the sync started by unlocking still runs: its continuation
    /// must not hand the released vault back to the automatic sync.
    @MainActor
    func test_lock_during_sync_after_unlock_keeps_auto_sync_off() async throws {
        let folder = try tempDir()
        let (v, _) = try device(folder, seeded: true)
        let sync = CloudSyncManager.shared
        let wasEnabled = sync.isEnabled
        if !wasEnabled { sync.isEnabled = true }
        sync.setFolderForTesting(folder)
        defer {
            sync.setFolderForTesting(nil)
            sync.stopAutoSync()
            if sync.isEnabled != wasEnabled { sync.isEnabled = wasEnabled }
        }
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.vaultState = .unlocking
        await model.adoptOpenedOwnVault(v, isEmpty: false)
        model.stopAutoSync()
        XCTAssertEqual(model.vaultState, .open)

        XCTAssertTrue(model.syncNow())
        for _ in 0..<1000 where !sync.isSyncing { await Task.yield() }
        XCTAssertTrue(sync.isSyncing, "the sync should be running")
        model.lock()
        await sync.waitUntilIdle()
        for _ in 0..<10 { await Task.yield() }

        XCTAssertEqual(model.vaultState, .locked)
        XCTAssertFalse(model.isUnlocked)
        XCTAssertFalse(sync.hasAutoVaultForTesting, "automatic sync must not hold the locked vault")
    }

    /// A login deleted on another device: the merge with the vault open removes its
    /// portal session on this one (#3001).
    @MainActor
    func test_merged_login_deletion_removes_its_portal_session() async throws {
        let folder = try tempDir()
        let peer = try device(folder, seeded: true)
        let own = try device(folder)
        XCTAssertTrue(try peer.1.write(vault: peer.0).wrote)
        _ = own.1.merge(vault: own.0, peers: own.1.peers(), remoteKey: nil)
        let login = try XCTUnwrap(own.0.listBankConnections().first)
        let id = UUID()
        do { try await PortalSessionStoreTests.signIn(WKWebsiteDataStore(forIdentifier: id)) }
        try own.0.setSetting(key: AppModel.portalStoreKey(login.id), value: id.uuidString)
        let there = try XCTUnwrap(peer.0.listBankConnections().first { $0.displayName == login.displayName })
        try peer.0.deleteBankConnection(connectionId: there.id)
        XCTAssertTrue(try peer.1.write(vault: peer.0).wrote)

        try await withCloudSyncTestEnv(folder: folder) {
            let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
            defer { model.stopAutoSync() }
            model.vaultState = .unlocking
            await model.adoptOpenedOwnVault(own.0, isEmpty: false)
            model.stopAutoSync()
            XCTAssertNotNil(try own.0.getSetting(key: AppModel.portalStoreKey(login.id)))

            let ran = await model.performSyncOrAutoAdopt(vault: own.0)
            XCTAssertTrue(ran)

            XCTAssertFalse(try own.0.listBankConnections().contains { $0.id == login.id }, "deletion merged")
            let removed = try await PortalSessionStoreTests.storeRemoved(id, from: own.0)
            if !removed { await removePortalDataStore(id) }
            XCTAssertTrue(removed)
        }
    }

    /// Runs `body` with iCloud Sync enabled against `folder` and restores shared defaults afterwards.
    @MainActor
    private func withCloudSyncTestEnv(folder: URL, _ body: () async throws -> Void) async throws {
        let sync = CloudSyncManager.shared
        let wasEnabled = sync.isEnabled
        if !wasEnabled { sync.isEnabled = true }
        sync.setFolderForTesting(folder)
        let realDataKey = "girocrab.hasRealData"
        let savedRealData = AppDefaults.store.object(forKey: realDataKey)
        defer {
            sync.setFolderForTesting(nil)
            sync.stopAutoSync()
            if sync.isEnabled != wasEnabled { sync.isEnabled = wasEnabled }
            if let savedRealData {
                AppDefaults.store.set(savedRealData, forKey: realDataKey)
            } else {
                AppDefaults.store.removeObject(forKey: realDataKey)
            }
        }
        try await body()
    }

    /// Background sync completing while the user explicitly switched to Demo
    /// must not yank them back to the own vault.
    @MainActor
    func test_sync_does_not_switch_back_from_explicit_demo() async throws {
        let folder = try tempDir()
        let (v, _) = try device(folder, seeded: true)
        try await withCloudSyncTestEnv(folder: folder) {
            let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
            defer { model.stopAutoSync() }
            model.vaultState = .unlocking
            await model.adoptOpenedOwnVault(v, isEmpty: false)
            model.stopAutoSync()
            model.showDemo()
            XCTAssertTrue(model.demoActive)

            let ran = await model.performSyncOrAutoAdopt(vault: v)
            XCTAssertTrue(ran)

            XCTAssertTrue(model.demoActive, "explicit Demo must stay active after background sync")
            XCTAssertTrue(model.vault !== v)
        }
    }

    /// Empty-vault startup fallback to Demo must not switch vaults while a sheet
    /// is open, and should adopt once Settings closes (`settingsDismissed()`).
    @MainActor
    func test_sync_defers_empty_fallback_adoption_while_sheet_is_open() async throws {
        let folder = try tempDir()
        let peer = try device(folder, seeded: true)
        XCTAssertTrue(try peer.1.write(vault: peer.0).wrote)
        let (v, _) = try device(folder, seeded: false)
        try await withCloudSyncTestEnv(folder: folder) {
            let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
            defer { model.stopAutoSync() }
            model.vaultState = .unlocking
            await model.adoptOpenedOwnVault(v, isEmpty: true)
            XCTAssertTrue(model.demoActive)
            model.showSettings = true

            let ran = await model.performSyncOrAutoAdopt(vault: v)
            XCTAssertTrue(ran)

            XCTAssertGreaterThan(try v.accountCount(), 0, "peer data should still be merged into ownVault")
            XCTAssertTrue(model.demoActive, "must not force-switch while a sheet is open")
            XCTAssertTrue(model.showSettings)

            model.showSettings = false
            model.settingsDismissed()

            XCTAssertFalse(model.demoActive, "once Settings closes, deferred fallback adoption should proceed")
            XCTAssertTrue(model.vault === v)
        }
    }

    @MainActor
    func test_sync_adopts_populated_vault_when_booking_windows_close() async throws {
        let folder = try tempDir()
        let peer = try device(folder, seeded: true)
        XCTAssertTrue(try peer.1.write(vault: peer.0).wrote)
        let (vault, _) = try device(folder, seeded: false)
        try await withCloudSyncTestEnv(folder: folder) {
            let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
            defer { model.stopAutoSync() }
            model.vaultState = .unlocking
            await model.adoptOpenedOwnVault(vault, isEmpty: true)
            let booking = try XCTUnwrap(model.bookings.first { !$0.isPending })
            model.splitBooking = booking
            model.customRecurringBooking = booking

            let ran = await model.performSyncOrAutoAdopt(vault: vault)
            XCTAssertTrue(ran)
            XCTAssertGreaterThan(try vault.accountCount(), 0)
            XCTAssertTrue(model.demoActive)

            model.splitBooking = nil
            model.bookingWindowDismissed()
            XCTAssertTrue(model.demoActive, "Custom Dates still holds a booking")

            model.showCollectionSheet = true
            model.customRecurringBooking = nil
            model.bookingWindowDismissed()
            XCTAssertTrue(model.demoActive, "a collection form is open")

            model.mandateDraft = MandateDraft(accountID: booking.accountId)
            model.showCollectionSheet = false
            model.bookingWindowDismissed()
            XCTAssertTrue(model.demoActive, "a mandate is being edited")

            model.mandateDraft = nil
            model.bookingWindowDismissed()
            XCTAssertFalse(model.demoActive)
            XCTAssertTrue(model.vault === vault)
        }
    }

    /// Secondary device: empty-vault startup fallback still auto-adopts when iCloud
    /// brings real data and the user is not in a sheet/draft.
    @MainActor
    func test_sync_auto_adopts_empty_fallback_when_idle() async throws {
        let folder = try tempDir()
        let peer = try device(folder, seeded: true)
        XCTAssertTrue(try peer.1.write(vault: peer.0).wrote)
        let (v, _) = try device(folder, seeded: false)
        try await withCloudSyncTestEnv(folder: folder) {
            let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
            defer { model.stopAutoSync() }
            model.vaultState = .unlocking
            await model.adoptOpenedOwnVault(v, isEmpty: true)
            XCTAssertTrue(model.demoActive)

            let ran = await model.performSyncOrAutoAdopt(vault: v)
            XCTAssertTrue(ran)

            XCTAssertFalse(model.demoActive, "idle empty-vault fallback should auto-adopt synced ownVault")
            XCTAssertTrue(model.vault === v)
        }
    }

    /// Holds the next automatic run inside `inFlight` until released; turns
    /// iCloud Sync on for the test (the manager reads it from its defaults).
    @MainActor
    private func holdAutoSync(_ sync: CloudSyncManager, folder: URL, vault: Vault) -> RunGate {
        let gate = RunGate(sync: sync, wasEnabled: sync.isEnabled)
        if !sync.isEnabled { sync.isEnabled = true }
        sync.setFolderForTesting(folder)
        sync.prepareAutoSyncForTesting(vault: vault)
        sync.testingRunGate = { [gate] in await gate.hold() }
        return gate
    }

    @MainActor
    private final class RunGate {
        let sync: CloudSyncManager
        let wasEnabled: Bool
        private var entry: CheckedContinuation<Void, Never>?
        private var didEnter = false
        private var exit: CheckedContinuation<Void, Never>?
        private var released = false

        init(sync: CloudSyncManager, wasEnabled: Bool) {
            self.sync = sync
            self.wasEnabled = wasEnabled
        }

        func hold() async {
            didEnter = true
            entry?.resume(); entry = nil
            guard !released else { return }
            await withCheckedContinuation { exit = $0 }
        }

        func entered() async {
            guard !didEnter else { return }
            await withCheckedContinuation { entry = $0 }
        }

        func release() {
            released = true
            exit?.resume(); exit = nil
        }

        func finish() {
            release()
            sync.testingRunGate = nil
            sync.setFolderForTesting(nil)
            sync.stopAutoSync()
            if sync.isEnabled != wasEnabled { sync.isEnabled = wasEnabled }
        }
    }

    @MainActor
    private final class StartLog { var names: [String] = [] }

    @MainActor
    private final class Flag { var value = true }

    // MARK: where to sync

    private let container = URL(fileURLWithPath: "/c/Documents")
    private let bookmark = URL(fileURLWithPath: "/b/Chosen")
    private let fallback = URL(fileURLWithPath: "/f/GiroCrab")

    func test_container_wins_over_chosen_and_default_folder() {
        let c = CloudSyncManager.syncLocation(override: nil, container: container, bookmark: bookmark, fallback: fallback)
        XCTAssertEqual(c?.url, container)
        XCTAssertEqual(c?.location, .container)
    }

    /// #1703: an unreachable picked folder is reported (auto-sync too), but not as a
    /// permission problem: no "open System Settings" for a folder that is just not there yet.
    func test_an_unreachable_picked_folder_is_no_permission_error() {
        let e = CloudSyncManager.folderUnreachableError(URL(fileURLWithPath: "/x/Picked", isDirectory: true))
        XCTAssertTrue(CloudSyncManager.isPickedFolderError(e))
        XCTAssertFalse(CloudSyncManager.isFolderAccessError(e))
        XCTAssertTrue(e.localizedDescription.contains("Picked"))
        XCTAssertTrue(CloudSyncManager.folderUnreachableError(nil).localizedDescription.contains("…"))
    }

    #if os(macOS)
    /// #1703: a picked folder that can't be reached stays the sync folder. Automatic
    /// sync reports it instead of skipping in silence or writing anywhere else, and
    /// the message goes once the folder is back.
    @MainActor
    func test_an_unreachable_picked_folder_is_kept_reported_and_cleared() async throws {
        let picked = try tempDir()
        let sync = CloudSyncManager.shared
        try sync.setFolder(picked, chosen: true)
        defer { sync.useContainerAgain(); sync.stopAutoSync() }
        let (v, _) = try device(try tempDir(), seeded: true)
        sync.prepareAutoSyncForTesting(vault: v)
        try FileManager.default.removeItem(at: picked)

        await sync.runForTesting(write: true, poll: false)
        XCTAssertTrue(sync.lastError?.contains(picked.lastPathComponent) == true, "unreachable folder is reported")
        XCTAssertFalse(sync.folderAccessDenied, "not a permission problem")
        XCTAssertTrue(sync.folderChosen, "the picked folder stays chosen")
        XCTAssertNotNil(AppDefaults.store.data(forKey: "girocrab.sync.bookmark"), "its bookmark is kept")

        try FileManager.default.createDirectory(at: picked, withIntermediateDirectories: true)
        await sync.runForTesting(write: true, poll: false)
        XCTAssertNil(sync.lastError, "the message goes once the folder is back")
        let written = try FileManager.default.contentsOfDirectory(atPath: picked.path).filter { $0.hasPrefix("tresor-") }
        XCTAssertEqual(written.count, 1, "the snapshot went to the picked folder")
    }
    #endif

    func test_without_container_the_chosen_folder_then_the_default_is_used() {
        XCTAssertEqual(CloudSyncManager.syncLocation(override: nil, container: nil, bookmark: bookmark, fallback: fallback)?.url, bookmark)
        let d = CloudSyncManager.syncLocation(override: nil, container: nil, bookmark: nil, fallback: fallback)
        XCTAssertEqual(d?.url, fallback)
        XCTAssertEqual(d?.location, .folder)
        XCTAssertNil(CloudSyncManager.syncLocation(override: nil, container: nil, bookmark: nil, fallback: nil))
    }

    /// #484: the iPhone (container) picks the folder a Mac without container
    /// syncs through; that choice beats the container. The default folder
    /// the app set up by itself does not.
    func test_a_folder_the_user_chose_wins_over_the_container() {
        let c = CloudSyncManager.syncLocation(override: nil, chosen: bookmark, container: container, bookmark: bookmark, fallback: fallback)
        XCTAssertEqual(c?.url, bookmark)
        XCTAssertEqual(c?.location, .folder)
    }

    @MainActor
    func test_choosing_a_folder_and_going_back_to_icloud() throws {
        let folder = try tempDir()
        let sync = CloudSyncManager.shared
        defer { sync.useContainerAgain() }
        try sync.setFolder(folder, chosen: true)
        XCTAssertTrue(sync.folderChosen)
        sync.useContainerAgain()
        XCTAssertFalse(sync.folderChosen)
    }

    /// The status line names the place that was actually written.
    func test_written_status_names_the_location() {
        XCTAssertEqual(CloudSyncManager.writtenText(.folder), "Tresor in iCloud Drive aktualisiert")
        XCTAssertEqual(CloudSyncManager.writtenText(.container), "Tresor in iCloud aktualisiert")
    }

    func test_test_override_wins() {
        let o = URL(fileURLWithPath: "/tmp/test")
        XCTAssertEqual(CloudSyncManager.syncLocation(override: o, container: container, bookmark: bookmark, fallback: fallback)?.url, o)
    }

    // MARK: folder access

    /// A folder the app may not read, like iCloud Drive before the user
    /// allowed access in Privacy & Security.
    private func lockedDir() throws -> URL {
        let d = try tempDir()
        try FileManager.default.setAttributes([.posixPermissions: 0o000], ofItemAtPath: d.path)
        addTeardownBlock { try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: d.path) }
        return d
    }

    func test_unreadable_folder_is_detected() throws {
        XCTAssertNotNil(SyncFolder(dir: try lockedDir(), deviceID: UUID().uuidString.lowercased()).accessError())
        XCTAssertNil(SyncFolder(dir: try tempDir(), deviceID: UUID().uuidString.lowercased()).accessError())
    }

    @MainActor
    func test_sync_reports_unreadable_folder() async throws {
        let folder = try lockedDir()
        let (v, _) = try device(folder) // empty: nothing to write, so no write error either
        let sync = CloudSyncManager.shared
        sync.setFolderForTesting(folder)
        defer { sync.setFolderForTesting(nil) }
        await sync.sync(vault: v)
        let error = try XCTUnwrap(sync.lastError)
        XCTAssertTrue(error.contains(folder.lastPathComponent), error)
    }

    @MainActor
    func test_auto_sync_reports_unreadable_folder() async throws {
        let folder = try lockedDir()
        let (v, _) = try device(folder)
        let sync = CloudSyncManager.shared
        sync.setFolderForTesting(folder)
        defer { sync.setFolderForTesting(nil); sync.stopAutoSync() }
        sync.prepareAutoSyncForTesting(vault: v)
        await sync.runForTesting(write: false, poll: true)
        let error = try XCTUnwrap(sync.lastError)
        XCTAssertTrue(error.contains(folder.lastPathComponent), error)
    }

    func test_contains_vault_detects_new_names() throws {
        let folder = try tempDir()
        XCTAssertFalse(SyncFolder.containsVault(folder))
        let copy = folder.appendingPathComponent("tresor-\(UUID().uuidString.lowercased()) 2.girocrab")
        FileManager.default.createFile(atPath: copy.path, contents: Data())
        XCTAssertFalse(SyncFolder.containsVault(folder))
        let placeholder = folder.appendingPathComponent(".tresor-\(UUID().uuidString.lowercased()).girocrab.icloud")
        FileManager.default.createFile(atPath: placeholder.path, contents: Data())
        XCTAssertTrue(SyncFolder.containsVault(folder))
        try FileManager.default.removeItem(at: placeholder)
        FileManager.default.createFile(atPath: folder.appendingPathComponent(SyncFolder.legacyName).path, contents: Data())
        XCTAssertTrue(SyncFolder.containsVault(folder))
    }
}
