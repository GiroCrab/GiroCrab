// test: serial-defaults
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

@MainActor
final class ConnectionSecretTests: XCTestCase {
    func testBitvavoRenameKeepsTheCurrentSecretUnlessStorageWasSwitchedOff() {
        let secret = ConnectionEditSheet.bitvavoSecret
        XCTAssertEqual(secret(false, false, false, ""), "")
        XCTAssertEqual(secret(false, true, true, ""), "")
        XCTAssertEqual(secret(false, false, true, "new"), "new")
        XCTAssertNil(secret(false, true, false, ""))
        XCTAssertNil(secret(true, false, false, ""))
    }

    func testBitvavoKeyRotationNormalizesPastedKeysAndReportsRejectedChanges() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        let id = try vault.addBankConnection(connector: .bitvavo, displayName: "Demo", loginName: "demo")
        let login = ConnectionEditSheet.normalizedLogin(" fixture-two\r\n", for: .bitvavo)
        XCTAssertEqual(login, "fixture-two")
        XCTAssertEqual(ConnectionEditSheet.normalizedLogin("demo\n", for: .bitvavo), "demo")
        let first = try XCTUnwrap(model.connectionEditGuard(id))
        XCTAssertTrue(model.updateConnectionWithSecret(id, name: "Demo", login: login, expected: first, secret: "invented-secret", history: "365"))
        let second = try XCTUnwrap(model.connectionEditGuard(id))
        XCTAssertEqual(model.pendingFullHistory(id), "365")
        XCTAssertEqual(model.connections.first { $0.id == id }?.loginName, login)
        XCTAssertTrue(try vault.connectionStatus(connectionId: id).hasPin)
        XCTAssertFalse(model.updateConnectionWithSecret(id, name: "Old", login: "demo", expected: first, secret: "", history: ""))
        XCTAssertTrue(model.updateConnectionWithSecret(id, name: "New", login: login, expected: second, secret: "", history: nil))
        XCTAssertEqual(model.pendingFullHistory(id), "365")
        XCTAssertEqual(model.connections.first { $0.id == id }?.loginName, login)
        XCTAssertFalse(model.setConnectionPin(id, nil, expected: first))
        XCTAssertTrue(try vault.connectionStatus(connectionId: id).hasPin)
        XCTAssertFalse(model.updateConnectionWithSecret(id, name: "Demo", login: "", expected: second, secret: nil, history: nil))
        XCTAssertNotNil(model.errorMessage)
        XCTAssertTrue(try vault.connectionStatus(connectionId: id).hasPin)
        XCTAssertTrue(model.updateConnectionWithSecret(id, name: "Demo", login: "fixture-three", expected: second, secret: nil, history: ""))
        XCTAssertEqual(model.pendingFullHistory(id), "")
        let third = try XCTUnwrap(model.connectionEditGuard(id))
        XCTAssertFalse(model.setConnectionPin(id, "stale", expected: second))
        XCTAssertFalse(try vault.connectionStatus(connectionId: id).hasPin)
        XCTAssertTrue(model.setConnectionPin(id, "current", expected: third))
        XCTAssertTrue(try vault.connectionStatus(connectionId: id).hasPin)
        XCTAssertTrue(model.setConnectionPin(id, nil, expected: third))
        XCTAssertFalse(try vault.connectionStatus(connectionId: id).hasPin)
    }

    func testRemovingStoredSecretReportsFailureAndKeepsTheConnectionLogin() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        let connection = try XCTUnwrap(vault.listBankConnections().first { !$0.loginName.isEmpty })
        let id = connection.id
        XCTAssertTrue(model.saveConnectionSecret(id, store: true, entered: "invented-secret"))
        XCTAssertTrue(model.saveConnectionSecret(id, store: true, entered: ""))

        model.releaseVaultState()
        XCTAssertFalse(model.saveConnectionSecret(id, store: false, entered: ""))
        XCTAssertNotNil(model.errorMessage)
        XCTAssertTrue(try vault.connectionStatus(connectionId: id).hasPin)

        model.useVault(vault, demo: true)
        XCTAssertTrue(model.saveConnectionSecret(id, store: false, entered: ""))
        XCTAssertFalse(try vault.connectionStatus(connectionId: id).hasPin)
        XCTAssertEqual(try vault.listBankConnections().first { $0.id == id }?.loginName, connection.loginName)
    }
}
