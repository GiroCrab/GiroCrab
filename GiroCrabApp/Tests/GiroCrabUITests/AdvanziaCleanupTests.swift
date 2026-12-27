import XCTest
import Security
import GiroCrabCore
@testable import GiroCrabUI

/// Clean-up of deleted Advanzia logins against a save, a lock or a restore that happens in the
/// middle of it. Fake keychain and fake WebKit removal; both are the points a test cuts in at.
@MainActor
final class AdvanziaCleanupTests: XCTestCase {
    private var model: AppModel!
    private var vault: Vault!
    private var fake: FakeAdvanziaKeychain!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        await model.merchantStatsTask?.value
        vault = try XCTUnwrap(model.vault)
        fake = FakeAdvanziaKeychain()
    }
    override func tearDown() async throws { model = nil; vault = nil; fake = nil }

    /// A login with a stored password: its id and profile.
    private func login(renamedTo name: String = "demo") throws -> (id: Int64, profile: String) {
        // only the demo login skips the policy check, which needs the network
        let id = try vault.addBankConnection(connector: .advanzia, displayName: "", loginName: "demo")
        try vault.updateBankConnection(connectionId: id, displayName: "", loginName: name)
        let profile = try vault.advanziaProfile(connectionId: id).profileId
        try AdvanziaLocalSecrets.save(password: "fictional", for: profile, using: fake.client)
        return (id, profile)
    }
    private func deletedLogin() throws -> String {
        let (id, profile) = try login()
        try vault.deleteBankConnection(connectionId: id)
        XCTAssertEqual(try listed(), [profile])
        return profile
    }
    private func listed() throws -> [String] {
        (try vault.getSetting(key: AppModel.removedPortalStoresKey) ?? "").split(separator: "\n").map(String.init)
    }
    private func password(_ profile: String) throws -> String? {
        try AdvanziaLocalSecrets.read(profile, using: fake.client)
    }
    private func cleanUp(keychain: AdvanziaKeychainClient? = nil,
                         removeStore: @escaping @MainActor (UUID) async -> Bool = { _ in true }) async {
        await model.removeDeletedPortalStores(
            using: PortalCleanupTools(keychain: keychain ?? fake.client, removeStore: removeStore))
    }

    /// A keychain in which a save writes "late" right after the first delete of `profile`.
    private func savingAfterTheDelete(of profile: String) -> AdvanziaKeychainClient {
        let vault = vault!, client = fake.client
        var late = client
        nonisolated(unsafe) var written = false
        late.delete = { query in
            let status = client.delete(query)
            guard status == errSecSuccess, !written else { return status }
            written = true
            XCTAssertNotNil(try? AdvanziaLocalSecrets.save(password: "late", for: profile, using: client))
            XCTAssertEqual(try? vault.advanziaPasswordWritten(profileId: profile), true)
            return status
        }
        return late
    }

    func testOnlyTheDeletedLoginLosesItsPassword() async throws {
        let live = try login(renamedTo: "live")
        let gone = try deletedLogin()
        for _ in 0..<2 {  // a second run changes nothing
            await cleanUp()
            XCTAssertNil(try password(gone))
            XCTAssertEqual(try password(live.profile), "fictional")
            XCTAssertEqual(try listed(), [])
        }
    }

    /// The save writes after the clean-up deleted the password and before it takes the entry
    /// off the list, and its own delete fails: the entry must survive for the next run.
    func testAPasswordWrittenBeforeTheAcknowledgementStaysListed() async throws {
        let gone = try deletedLogin()
        await cleanUp(keychain: savingAfterTheDelete(of: gone))
        XCTAssertEqual(try password(gone), "late")
        XCTAssertEqual(try listed(), [gone])

        await cleanUp()
        XCTAssertNil(try password(gone))
        XCTAssertEqual(try listed(), [])
    }

    /// The same when the task of the clean-up is cancelled as the entry leaves the list
    /// (closing the form cancels a save, which starts one).
    func testACancelAtTheAcknowledgementKeepsThePasswordListed() async throws {
        let gone = try deletedLogin()
        let cancelling = CancellingVault(unsafeFromHandle: vault.uniffiCloneHandle())
        model.useVault(cancelling, demo: true)
        let keychain = savingAfterTheDelete(of: gone)
        let run = Task { await cleanUp(keychain: keychain) }
        cancelling.onForget = { run.cancel() }
        await run.value
        XCTAssertTrue(run.isCancelled)
        XCTAssertEqual(try password(gone), "late")
        XCTAssertEqual(try listed(), [gone])
    }

    func testAFailedDeleteIsTriedAgain() async throws {
        let gone = try deletedLogin()
        fake.forcedError = errSecInteractionNotAllowed
        await cleanUp()
        XCTAssertEqual(try listed(), [gone])
        fake.forcedError = nil
        XCTAssertEqual(try password(gone), "fictional")

        await cleanUp(removeStore: { _ in false })
        XCTAssertEqual(try password(gone), "fictional", "WebKit still holds the data: both stay")
        XCTAssertEqual(try listed(), [gone])

        await cleanUp()
        XCTAssertNil(try password(gone))
        XCTAssertEqual(try listed(), [])
    }

    /// The save's own delete fails: the login is gone, the list keeps the password in reach.
    func testAFailedDeleteAfterTheSaveIsListed() async throws {
        let gone = try deletedLogin()
        await cleanUp()
        try AdvanziaLocalSecrets.save(password: "late", for: gone, using: fake.client)
        var refusing = fake.client
        refusing.delete = { _ in errSecInteractionNotAllowed }
        let kept = try await model.keepsAdvanziaPassword(
            profile: gone, pin: try XCTUnwrap(model.pinVault()), keychain: refusing)
        XCTAssertFalse(kept)
        XCTAssertEqual(try listed(), [gone])
        await cleanUp()
        XCTAssertNil(try password(gone))
    }

    func testALockDuringTheRunLeavesTheRestForLater() async throws {
        let gone = try deletedLogin()
        let model = try XCTUnwrap(model)
        await cleanUp(removeStore: { _ in model.releaseVaultState(); return true })
        XCTAssertFalse(model.isUnlocked)
        XCTAssertEqual(try password(gone), "fictional")
        XCTAssertEqual(try listed(), [gone])

        model.useVault(vault, demo: true)
        await cleanUp()
        XCTAssertNil(try password(gone))
        XCTAssertEqual(try listed(), [])
    }

    /// Locking while WebKit removes the data closes the vault file: an unlock right after it
    /// finds the file's lock free.
    func testALockDuringTheRemovalLetsGoOfTheVault() async throws {
        _ = try deletedLogin()
        let model = try XCTUnwrap(model)
        weak var held = vault
        vault = nil
        var closed = false
        await cleanUp(removeStore: { _ in
            model.releaseVaultState()
            for _ in 0..<200 where held != nil { try? await Task.sleep(for: .milliseconds(10)) }
            closed = held == nil
            return true
        })
        XCTAssertTrue(closed)
    }

    /// The run has read its list when a restore brings the login back under the same profile:
    /// a password saved after it stays.
    func testARestoreDuringTheRunKeepsTheNewPassword() async throws {
        let (id, profile) = try login()
        let backup = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString).bak")
        defer { try? FileManager.default.removeItem(at: backup) }
        try vault.writeBackup(destPath: backup.path, password: "password-123")
        try vault.deleteBankConnection(connectionId: id)
        XCTAssertEqual(try listed(), [profile])

        let model = try XCTUnwrap(model), vault = try XCTUnwrap(vault), client = fake.client
        await cleanUp(removeStore: { _ in
            XCTAssertNotNil(try? vault.restoreBackup(backupPath: backup.path, password: "password-123"))
            model.useVault(vault, demo: true)  // as `restoreBackup` does, with the same vault object
            XCTAssertNotNil(try? AdvanziaLocalSecrets.save(password: "new", for: profile, using: client))
            return true
        })
        XCTAssertEqual(try vault.advanziaProfile(connectionId: id).profileId, profile)
        XCTAssertEqual(try listed(), [])
        await cleanUp()
        XCTAssertEqual(try password(profile), "new")
    }

    /// The login is back in the open vault while WebKit removes its data, and nothing tells the
    /// run so: a sync, or a restore the app has not taken over yet.
    func testALoginBackInTheSameVaultKeepsItsPassword() async throws {
        let (id, profile) = try login()
        let backup = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString).bak")
        defer { try? FileManager.default.removeItem(at: backup) }
        try vault.writeBackup(destPath: backup.path, password: "password-123")
        try vault.deleteBankConnection(connectionId: id)

        let vault = try XCTUnwrap(vault), revision = model.vaultRevision
        await cleanUp(removeStore: { _ in
            XCTAssertNotNil(try? vault.restoreBackup(backupPath: backup.path, password: "password-123"))
            return true
        })
        XCTAssertEqual(model.vaultRevision, revision)
        XCTAssertEqual(try vault.advanziaProfile(connectionId: id).profileId, profile)
        XCTAssertEqual(try password(profile), "fictional")
        XCTAssertEqual(try listed(), [])
    }

    /// Two logins wait for their removal; both are back before the second one's turn. An Advanzia
    /// login and one of another portal keep their browser data, and neither is listed again.
    func testLoginsBackBeforeTheirTurnKeepTheirBrowserData() async throws {
        let (id, profile) = try login()
        let portal = UUID().uuidString, first = UUID().uuidString
        try vault.setSetting(key: AppModel.portalStoreKey(id), value: portal)
        let backup = FileManager.default.temporaryDirectory.appendingPathComponent("\(UUID().uuidString).bak")
        defer { try? FileManager.default.removeItem(at: backup) }
        try vault.writeBackup(destPath: backup.path, password: "password-123")
        try vault.queuePortalStoreRemoval(storeId: first)
        try vault.deleteBankConnection(connectionId: id)
        XCTAssertEqual(Set(try listed()), [first, profile, portal])

        let vault = try XCTUnwrap(vault)
        var removed: [String] = []
        await cleanUp(removeStore: { store in
            if removed.isEmpty {
                XCTAssertNotNil(try? vault.restoreBackup(backupPath: backup.path, password: "password-123"))
            }
            removed.append(store.uuidString)
            return true
        })
        XCTAssertEqual(removed, [first])
        XCTAssertEqual(try password(profile), "fictional")
        XCTAssertEqual(try listed(), [])
    }

    /// WebKit still holds the data of a login deleted during a save: the password waits with it.
    func testASaveForADeletedLoginRemovesTheBrowserDataFirst() async throws {
        let gone = try deletedLogin()
        let kept = try await model.keepsAdvanziaPassword(
            profile: gone, pin: try XCTUnwrap(model.pinVault()), keychain: fake.client, removeStore: { _ in false })
        XCTAssertFalse(kept)
        XCTAssertEqual(try password(gone), "fictional")
        XCTAssertEqual(try listed(), [gone])
    }

    /// Setting up a login again while it is deleted elsewhere: the form says so, the list follows.
    func testALoginDeletedDuringTheSetupLeavesTheList() async throws {
        let (id, profile) = try login()
        await model.advanziaSettingsDidSave(pin: try XCTUnwrap(model.pinVault()))
        XCTAssertTrue(model.connections.contains { $0.id == id })
        let vault = try XCTUnwrap(vault)
        var client = fake.client
        let update = client.update
        client.update = { query, attributes in
            try? vault.deleteBankConnection(connectionId: id)
            return update(query, attributes)
        }
        let state = AdvanziaAddState(keychain: client)
        state.login = "demo"; state.password = "another"
        let saved = await state.save(pin: try XCTUnwrap(model.pinVault()), model: model)
        XCTAssertNil(saved)
        XCTAssertEqual(state.error, AdvanziaConnectionSettingsState.loginDeleted)
        XCTAssertFalse(model.connections.contains { $0.id == id })
        XCTAssertNil(try password(profile))
    }

    /// The vault cannot tell whether the login still exists: the password stays, the form says
    /// that the save failed.
    func testAnUnansweredCheckKeepsThePasswordAndReportsTheFailure() async throws {
        let (id, profile) = try login()
        model.useVault(UnansweringVault(unsafeFromHandle: vault.uniffiCloneHandle()), demo: true)
        let connection = try XCTUnwrap(vault.listBankConnections().first { $0.id == id })
        let settings = AdvanziaConnectionSettingsState(keychain: fake.client)
        await settings.load(connectionID: id, model: model)
        settings.password = "another"
        let saved = await settings.save(connection: connection, name: "", login: "demo", model: model)
        XCTAssertNil(saved)
        XCTAssertNotNil(settings.error)
        XCTAssertNotEqual(settings.error, AdvanziaConnectionSettingsState.loginDeleted)
        XCTAssertEqual(try password(profile), "another")
        XCTAssertEqual(try listed(), [])
    }
}

private final class UnansweringVault: Vault, @unchecked Sendable {
    override func advanziaPasswordWritten(profileId: String) throws -> Bool {
        throw CoreError.NotFound(what: "test")
    }
}

private final class CancellingVault: Vault, @unchecked Sendable {
    var onForget: () -> Void = {}
    override func forgetPortalStoreRemovals(storeIds: [String]) throws {
        try super.forgetPortalStoreRemovals(storeIds: storeIds)
        onForget()
    }
}
