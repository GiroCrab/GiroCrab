import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// „App zurücksetzen“ (#241): works on a temp vault and recorded callbacks, never the real one.
@MainActor
final class AppResetTests: XCTestCase {
    private var dir: URL!

    override func setUp() {
        super.setUp()
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("reset-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }

    override func tearDown() {
        try? FileManager.default.removeItem(at: dir)
        super.tearDown()
    }

    private func touch(_ name: String) -> URL {
        let url = dir.appendingPathComponent(name)
        FileManager.default.createFile(atPath: url.path, contents: Data([1]))
        return url
    }

    func testDeletesVaultSideFilesAndRunsStepsInOrder() throws {
        let vault = touch("tresor.girocrab")
        let wal = touch("tresor.girocrab-wal")
        let legacy = touch("tresor.key")
        var steps: [String] = []
        let resources = VaultResources(
            vaultURL: vault, extraPaths: [legacy],
            clearSettings: { steps.append("settings") },
            clearKeychainItems: { steps.append("keychain") },
            clearKey: { steps.append("key") })
        try AppReset.perform(resources)
        for url in [vault, wal, legacy] { XCTAssertFalse(FileManager.default.fileExists(atPath: url.path)) }
        XCTAssertEqual(steps, ["settings", "keychain", "key"])
    }

    /// The working copy of a vault being made smaller (#4113) goes as well. Opening the vault clears it
    /// away too, which shows that app and core mean the same file. Other files beside the vault stay.
    func testDeletesTheWorkingCopyTheCoreKnows() throws {
        let vault = dir.appendingPathComponent("tresor.girocrab")
        let copyName = "tresor.girocrab" + VaultResources.workingCopySuffix
        let other = touch("tresor.girocrab.compact")
        var copy = touch(copyName)
        _ = try Vault.open(path: vault.path, key: Data(repeating: 7, count: 32))
        XCTAssertFalse(FileManager.default.fileExists(atPath: copy.path), "the core has another name for it")

        copy = touch(copyName)
        let sideFiles = ["-wal", "-shm", "-journal"].map { touch(copyName + $0) }
        try AppReset.perform(VaultResources(
            vaultURL: vault, clearSettings: {}, clearKeychainItems: {}, clearKey: {}))
        for url in [copy] + sideFiles { XCTAssertFalse(FileManager.default.fileExists(atPath: url.path), url.lastPathComponent) }
        XCTAssertTrue(FileManager.default.fileExists(atPath: other.path))
    }

    func testMissingFilesAreFine() throws {
        let resources = VaultResources(
            vaultURL: dir.appendingPathComponent("none.girocrab"),
            clearSettings: {}, clearKeychainItems: {}, clearKey: {})
        XCTAssertNoThrow(try AppReset.perform(resources))
    }

    func testFailedFileDeletionKeepsKeyAndSettings() throws {
        let vault = touch("tresor.girocrab")
        // A non-empty folder in the place of a side file cannot be removed by a read-only parent.
        try FileManager.default.setAttributes([.posixPermissions: 0o500], ofItemAtPath: dir.path)
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: dir.path) }
        var called = false
        let resources = VaultResources(
            vaultURL: vault,
            clearSettings: { called = true }, clearKeychainItems: { called = true }, clearKey: { called = true })
        XCTAssertThrowsError(try AppReset.perform(resources))
        XCTAssertFalse(called)
        XCTAssertTrue(FileManager.default.fileExists(atPath: vault.path))
    }

    func testResourcesNeverListTheBankingPolicy() {
        let r = VaultResources.current()
        XCTAssertFalse(r.filePaths.contains { $0.lastPathComponent.contains("banking-policy") })
    }

    /// The whole reset in a demo run: only the demo's own vault goes. The key: `testADemoRunNeverChangesTheKeychain`.
    func testResetInADemoRunLeavesTheUsersFilesAndSettings() async throws {
        let cloud = CloudSyncManager.shared, wasOn = cloud.isEnabled
        cloud.isEnabled = true
        let options = LaunchOptions(arguments: ["--demo-seed"], environment: [:])
        VaultKeyManager.launchOptions = options
        defer { VaultKeyManager.launchOptions = .current; cloud.isEnabled = wasOn }
        #if os(macOS)
        AppDefaults.store.removeObject(forKey: ViewSets.activeKey)
        #endif
        let users = [touch("tresor.girocrab"), touch("tresor.girocrab-wal"), touch("tresor.key")]
        var resources = VaultResources.current() // its files, but in `dir`
        resources.vaultURL = touch(resources.vaultURL.lastPathComponent)
        resources.extraPaths = resources.extraPaths.map { dir.appendingPathComponent($0.lastPathComponent) }
        resources.clearKeychainItems = {} // never the real ones, even if the guard were gone
        await AppModel(options: options).resetApp(resources: resources, authenticate: false)
        XCTAssertFalse(FileManager.default.fileExists(atPath: resources.vaultURL.path))
        for url in users { XCTAssertTrue(FileManager.default.fileExists(atPath: url.path), url.lastPathComponent) }
        XCTAssertTrue(AppDefaults.store.bool(forKey: "girocrab.sync.enabled"))
        #if os(macOS)
        XCTAssertNil(AppDefaults.store.object(forKey: ViewSets.activeKey), "no view chosen for the installed app")
        #endif
    }

    func testResetAppRestartsAtDemo() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = touch("tresor.girocrab")
        var cleared = false
        let resources = VaultResources(
            vaultURL: vault, clearSettings: { cleared = true }, clearKeychainItems: {}, clearKey: {})
        AppDefaults.store.set(true, forKey: AppModel.vaultBackedUpKey)
        await model.resetApp(resources: resources, authenticate: false)
        XCTAssertFalse(AppDefaults.store.bool(forKey: AppModel.vaultBackedUpKey), "the next vault needs a backup of its own (#3032)")
        XCTAssertTrue(cleared)
        XCTAssertFalse(FileManager.default.fileExists(atPath: vault.path))
        XCTAssertFalse(model.isResettingApp)
        XCTAssertFalse(model.hasOwnVault)
    }

    /// The reset waits for work on the vault file. Unlocking meanwhile would bring the vault back.
    func testNothingUnlocksWhileTheResetWaits() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = touch("tresor.girocrab")
        let resources = VaultResources(vaultURL: vault, clearSettings: {}, clearKeychainItems: {}, clearKey: {})
        let (held, release) = AsyncStream.makeStream(of: Void.self)
        let work = Task { try await model.trackBackupWork { for await _ in held {} } }
        for _ in 0..<10_000 where !model.hasBackupWork { await Task.yield() }
        model.keyAdoption = .working
        let reset = Task { await model.resetApp(resources: resources, authenticate: false) }
        for _ in 0..<10_000 where !model.isResettingApp { await Task.yield() }
        guard model.isResettingApp else { release.finish(); return XCTFail("the reset did not wait") }

        model.adoptSyncKey(Data(repeating: 7, count: 32).base64EncodedString())
        XCTAssertEqual(model.keyAdoption, .idle, "the one running is dropped, no new one starts")
        model.unlock()
        XCTAssertNotEqual(model.vaultState, .unlocking)
        model.pendingOwnVaultAction = {}
        XCTAssertTrue(FileManager.default.fileExists(atPath: vault.path), "control: the reset still waits")

        release.finish()
        try await work.value
        await reset.value
        XCTAssertFalse(FileManager.default.fileExists(atPath: vault.path))
        XCTAssertFalse(model.hasOwnVault)
        XCTAssertNil(model.pendingOwnVaultAction)
    }

    /// A key paste that was dropped goes on for a moment: it must not store its key or a file after the reset.
    func testTheResetWaitsForADroppedKeyPaste() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let file = dir.appendingPathComponent("tresor.girocrab")
        model.vaultState = .unlocking
        await model.adoptOpenedOwnVault(try AppModel.openSeededDemoVault(at: file, key: Data(repeating: 7, count: 32)), isEmpty: false)
        let (held, release) = AsyncStream.makeStream(of: Void.self)
        model.readCurrentKey = {
            for await _ in held {}
            throw VaultKeyManager.KeyError.cancelled
        }
        model.adoptSyncKey(Data(repeating: 8, count: 32).base64EncodedString())
        XCTAssertEqual(model.keyAdoptionsRunning, 1)
        let resources = VaultResources(vaultURL: file, clearSettings: {}, clearKeychainItems: {}, clearKey: {})
        let reset = Task { await model.resetApp(resources: resources, authenticate: false) }
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertTrue(FileManager.default.fileExists(atPath: file.path), "the reset did not wait")
        release.finish()
        await reset.value
        XCTAssertEqual(model.keyAdoptionsRunning, 0)
        XCTAssertFalse(FileManager.default.fileExists(atPath: file.path))
    }

    func testNoResetWhileTheVaultIsBeingOpened() async {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = touch("tresor.girocrab")
        model.vaultState = .unlocking
        XCTAssertFalse(model.canResetApp)
        await model.resetApp(
            resources: VaultResources(vaultURL: vault, clearSettings: {}, clearKeychainItems: {}, clearKey: {}),
            authenticate: false)
        XCTAssertTrue(FileManager.default.fileExists(atPath: vault.path))
    }
}
