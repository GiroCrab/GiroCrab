import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Locking gives the space of deleted documents back to the disk (#4113).
@MainActor
final class FreeSpaceTests: XCTestCase {
    private let realDataKey = "girocrab.hasRealData"
    private let key = Data(repeating: 7, count: 32)
    private var hadRealData: Any?
    private var dir: URL!
    private var url: URL { dir.appendingPathComponent("tresor.girocrab") }

    override func setUp() async throws {
        hadRealData = AppDefaults.store.object(forKey: realDataKey)
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("free-space-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        AppDefaults.store.set(hadRealData, forKey: realDataKey)
        try? FileManager.default.removeItem(at: dir)
    }

    private func size() throws -> Int {
        try XCTUnwrap(FileManager.default.attributesOfItem(atPath: url.path)[.size] as? Int)
    }

    private func storeDocument(_ bytes: Data, in v: Vault) throws -> Int64 {
        let account = try XCTUnwrap(v.listAccountGroups().flatMap(\.accounts).first).id
        return try v.attachDocumentToAccount(
            accountId: account, title: "Beleg", fileName: "beleg.bin", bytes: bytes, docType: "beleg")
    }

    /// Stores documents of 5 MB each in `v` and deletes them again.
    private func leaveUnusedSpace(in v: Vault, megabytes: Int) throws {
        let ids = try (0..<megabytes / 5).map { _ in
            var bytes = Data(count: 5_000_000)
            bytes.withUnsafeMutableBytes { arc4random_buf($0.baseAddress, $0.count) }
            return try storeDocument(bytes, in: v)
        }
        for id in ids { try v.deleteDocument(docId: id) }
        try v.checkpoint()
    }

    /// The own vault open in a model that holds the only reference to it.
    private func openModel(unusedMegabytes: Int) async throws -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let v = try AppModel.openSeededDemoVault(at: url, key: key)
        try leaveUnusedSpace(in: v, megabytes: unusedMegabytes)
        model.vaultState = .unlocking
        await model.adoptOpenedOwnVault(v, isEmpty: false)
        return model
    }

    /// The loads of the open vault let go of it a moment after locking.
    private func waitUntilReleased(_ vault: () -> Vault?) async throws {
        for _ in 0..<1000 where vault() != nil { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertNil(vault())
    }

    /// Throws while the locked vault still holds the file.
    private func reopen(_ model: AppModel) async throws {
        model.vaultState = .unlocking
        _ = try await model.openOwnVault(path: url.path, key: key)
        model.stopAutoSync()
        XCTAssertEqual(model.vaultState, .open)
    }

    func testLockingMakesTheFileSmaller() async throws {
        let model = try await openModel(unusedMegabytes: 40)
        let before = try size()
        let kept = Data("bleibt".utf8)
        let id = try storeDocument(kept, in: XCTUnwrap(model.vault))
        model.lock()
        XCTAssertEqual(model.vaultState, .locked)
        await model.waitForBackupWork(patience: .seconds(60))

        XCTAssertLessThan(try size(), before - 30_000_000)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: dir.path), ["tresor.girocrab"])
        // throws while the locked vault still held the file
        let again = try Vault.open(path: url.path, key: key)
        XCTAssertEqual(try again.getDocumentBytes(docId: id), kept)
    }

    /// What `unlock()` does once its patience is over (it needs the Keychain itself): the work that
    /// locking started is broken off, the file is as before and opens again.
    func testRunningOutOfPatienceBreaksItOffAndTheVaultOpensAgain() async throws {
        let model = try await openModel(unusedMegabytes: 40)
        let before = try size()
        model.lock()
        XCTAssertNotNil(model.freeingVault, "locking starts it")
        await model.waitForBackupWork(patience: .zero)
        XCTAssertGreaterThanOrEqual(try size(), before, "broken off")
        try await waitUntilReleased { model.freeingVault }
        try await reopen(model)
        XCTAssertGreaterThan(try XCTUnwrap(model.ownVault).accountCount(), 0)
    }

    /// iPhone and iPad lock by themselves when someone comes back after a while (`AutoLockOnBackground`):
    /// that leaves the file alone. The next lock by hand makes it smaller.
    func testLockingOnReturnLeavesTheFileAlone() async throws {
        let model = try await openModel(unusedMegabytes: 40)
        let before = try size()
        weak var locked = model.ownVault
        model.lock(freeingSpace: false)
        XCTAssertEqual(model.vaultState, .locked)
        XCTAssertNil(model.freeingVault)
        try await waitUntilReleased { locked }
        XCTAssertGreaterThanOrEqual(try size(), before)

        try await reopen(model)
        model.lock()
        await model.waitForBackupWork(patience: .seconds(60))
        XCTAssertLessThan(try size(), before - 30_000_000)
    }

    func testSmallAmountsStay() async throws {
        let model = try await openModel(unusedMegabytes: 10)
        let before = try size()
        model.lock()
        await model.waitForBackupWork(patience: .seconds(60))
        XCTAssertEqual(try size(), before)
    }

    /// The contents stay the same: nothing to write for the other devices.
    func testNoUploadToTheOtherDevices() async throws {
        let v = try AppModel.openSeededDemoVault(at: url, key: key)
        try leaveUnusedSpace(in: v, megabytes: 40)
        let folder = dir.appendingPathComponent("cloud")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let sync = CloudSyncManager.shared
        sync.setFolderForTesting(folder)
        defer { sync.setFolderForTesting(nil); sync.stopAutoSync() }
        sync.prepareAutoSyncForTesting(vault: v)

        XCTAssertTrue(try v.freeUnusedSpace(freeDiskBytes: .max))
        await sync.flushForTesting()
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: folder.path), [])

        try v.setSetting(key: "test", value: "1")
        await sync.flushForTesting()
        XCTAssertNotEqual(try FileManager.default.contentsOfDirectory(atPath: folder.path), [], "a real change is written")
    }
}
