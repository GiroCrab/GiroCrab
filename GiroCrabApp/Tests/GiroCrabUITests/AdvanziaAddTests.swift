import XCTest
import Security
import GiroCrabCore
@testable import GiroCrabUI

@MainActor
final class AdvanziaAddTests: XCTestCase {
    private var model: AppModel!
    private var pin: VaultPin!
    private var fake: FakeAdvanziaKeychain!
    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        await model.merchantStatsTask?.value
        pin = try XCTUnwrap(model.pinVault())
        fake = FakeAdvanziaKeychain()
    }
    override func tearDown() async throws { model = nil; pin = nil; fake = nil }
    private func draft() -> AdvanziaAddState {
        let state = AdvanziaAddState(keychain: fake.client)
        state.login = "demo"; state.password = "fictional-password"; state.method = .app
        state.storePassword = true  // off by default without a keychain
        return state
    }
    func testNewConnectionSavesPasswordAndMethodBeforeAnyFetchStarts() async throws {
        let state = draft()
        let saved = await state.save(pin: pin, model: model)
        let connection = try XCTUnwrap(saved)
        let profile = try await pin.run { try $0.advanziaProfile(connectionId: connection.id) }
        XCTAssertEqual(profile.authMethod, "app")
        XCTAssertEqual(try AdvanziaLocalSecrets.read(profile.profileId, using: fake.client), "fictional-password")
        XCTAssertEqual(state.password, ""); XCTAssertNil(state.error)
        XCTAssertNil(model.advanziaWorkflow); XCTAssertNil(model.webLoginConnection)
        XCTAssertTrue(model.connections.contains { $0.id == connection.id })
    }
    func testRepeatedSetupUpdatesOneConnectionAndCanDisablePasswordStorage() async throws {
        let first = draft()
        let saved = await first.save(pin: pin, model: model)
        let connection = try XCTUnwrap(saved)
        let second = draft(); second.storePassword = false; second.method = .sms
        let updated = await second.save(pin: pin, model: model)
        XCTAssertEqual(updated?.id, connection.id)
        let profile = try await pin.run { try $0.advanziaProfile(connectionId: connection.id) }
        XCTAssertEqual(profile.authMethod, "sms")
        XCTAssertFalse(try AdvanziaLocalSecrets.hasPassword(profile.profileId, using: fake.client))
        let connections = try await pin.run { try $0.listBankConnections() }
        XCTAssertEqual(connections.filter { $0.connector == .advanzia && $0.loginName == "demo" }.count, 1)
        XCTAssertNil(model.advanziaWorkflow)
    }
    func testKeychainFailureKeepsSetupOpenAndRetryDoesNotDuplicateTheLogin() async throws {
        let state = draft(); fake.forcedError = errSecAuthFailed
        let failed = await state.save(pin: pin, model: model)
        XCTAssertNil(failed); XCTAssertNotNil(state.error); XCTAssertFalse(state.busy)
        XCTAssertEqual(state.password, "fictional-password"); XCTAssertNil(model.advanziaWorkflow)
        fake.forcedError = nil
        let saved = await state.save(pin: pin, model: model)
        XCTAssertNotNil(saved); XCTAssertNil(state.error)
        let connections = try await pin.run { try $0.listBankConnections() }
        XCTAssertEqual(connections.filter { $0.connector == .advanzia && $0.loginName == "demo" }.count, 1)
    }
    /// The login is deleted (another device) while its settings are being saved: the
    /// password written last must not stay behind.
    func testPasswordOfALoginDeletedDuringTheSaveIsRemoved() async throws {
        let added = await draft().save(pin: pin, model: model)
        let connection = try XCTUnwrap(added)
        let profile = try await pin.run { try $0.advanziaProfile(connectionId: connection.id) }
        let vault = try XCTUnwrap(model.vault), id = connection.id
        var client = fake.client
        let update = client.update
        client.update = { query, attributes in
            try? vault.deleteBankConnection(connectionId: id)
            return update(query, attributes)
        }
        let settings = AdvanziaConnectionSettingsState(keychain: client)
        await settings.load(connectionID: id, model: model)
        settings.password = "another-password"
        let saved = await settings.save(connection: connection, name: "", login: "demo", model: model)
        XCTAssertNil(saved)
        await AppModel.heldPortalCleanupTask?.value
        XCTAssertFalse(try AdvanziaLocalSecrets.hasPassword(profile.profileId, using: fake.client))
        // the form says so and no longer claims a stored password
        XCTAssertEqual(settings.error, AdvanziaConnectionSettingsState.loginDeleted)
        XCTAssertFalse(settings.hasSavedPassword || settings.storePassword)
        XCTAssertEqual(settings.password, "")
    }
    /// Closing the form cancels the save; the password of a login deleted meanwhile goes all the same.
    func testACancelledSaveStillRemovesThePasswordOfADeletedLogin() async throws {
        let added = await draft().save(pin: pin, model: model)
        let connection = try XCTUnwrap(added)
        let profile = try await pin.run { try $0.advanziaProfile(connectionId: connection.id) }
        let vault = try XCTUnwrap(model.vault), model = try XCTUnwrap(model), pin = try XCTUnwrap(pin), client = fake.client
        try vault.deleteBankConnection(connectionId: connection.id)
        try AdvanziaLocalSecrets.save(password: "late-password", for: profile.profileId, using: client)
        let check = Task {
            withUnsafeCurrentTask { $0?.cancel() }
            return try await model.keepsAdvanziaPassword(profile: profile.profileId, pin: pin, keychain: client)
        }
        let kept = try await check.value
        XCTAssertFalse(kept)
        XCTAssertFalse(try AdvanziaLocalSecrets.hasPassword(profile.profileId, using: client))
    }
    func testTagesgeldPortalIsStoredBeforeTheFirstFetch() async throws {
        let state = draft(); state.portal = .tagesgeld
        let saved = await state.save(pin: pin, model: model)
        let connection = try XCTUnwrap(saved)
        let profile = try await pin.run { try $0.advanziaProfile(connectionId: connection.id) }
        XCTAssertEqual(profile.portal, "tagesgeld")
        XCTAssertNil(model.advanziaWorkflow)
    }
    func testGebuhrenfreiPortalIsStoredBeforeTheFirstFetch() async throws {
        let state = draft(); state.portal = .gebuhrenfrei
        let saved = await state.save(pin: pin, model: model)
        let connection = try XCTUnwrap(saved)
        let profile = try await pin.run { try $0.advanziaProfile(connectionId: connection.id) }
        XCTAssertEqual(profile.portalKind, .gebuhrenfrei)
        // The same user name at mein.advanzia.com is a login of its own.
        let other = draft(); other.portal = .card
        let otherSaved = await other.save(pin: pin, model: model)
        let card = try XCTUnwrap(otherSaved)
        XCTAssertNotEqual(card.id, connection.id)
        let kept = try await pin.run { try $0.advanziaProfile(connectionId: connection.id) }
        XCTAssertEqual(kept.portalKind, .gebuhrenfrei)
        XCTAssertEqual(kept.profileId, profile.profileId)
    }
    func testIncompleteInputDoesNotAddAConnection() async throws {
        let state = AdvanziaAddState(keychain: fake.client)
        state.login = "demo"
        XCTAssertFalse(state.canAdd)
        let saved = await state.save(pin: pin, model: model)
        XCTAssertNil(saved)
        let connections = try await pin.run { try $0.listBankConnections() }
        XCTAssertFalse(connections.contains { $0.connector == .advanzia })
    }
    func testCancelClearsTheEnteredPassword() {
        let state = draft(); state.cancel()
        XCTAssertEqual(state.password, ""); XCTAssertFalse(state.busy)
        XCTAssertFalse(state.canAdd)
    }
}
