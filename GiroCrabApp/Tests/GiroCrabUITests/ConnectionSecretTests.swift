import XCTest
import GiroCrabCore
@testable import GiroCrabUI

@MainActor
final class ConnectionSecretTests: XCTestCase {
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
