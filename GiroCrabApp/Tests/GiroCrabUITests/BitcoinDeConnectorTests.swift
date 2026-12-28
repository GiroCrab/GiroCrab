import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Bitcoin.de via the official Trading API v4 (read-only API key + API secret).
final class BitcoinDeConnectorTests: XCTestCase {
    func testCatalogEntryRequiresApiKeyAndSecretWithoutGlobalSettings() throws {
        let bank = try XCTUnwrap(bankCatalog().first { $0.kind == .bitcoinDe })
        XCTAssertEqual(bank.name, "Bitcoin.de")
        XCTAssertTrue(bank.requiredSettings.isEmpty, "API key and secret live on the connection itself")
        XCTAssertFalse(bank.secretLabel.hasPrefix("("))
        XCTAssertEqual(bank.sfSymbol, "bitcoinsign.circle")
        XCTAssertTrue(KindAddForm.loginRequired(.bitcoinDe))
        let link = try XCTUnwrap(KindAddForm.credentialsLink(.bitcoinDe))
        XCTAssertEqual(link.url.host, "www.bitcoin.de")
    }

    func testConnectorPresentationAndSearch() {
        XCTAssertNil(ConnectorKind.bitcoinDe.portalURL)
        XCTAssertEqual(ConnectorKind.bitcoinDe.displayName, "Bitcoin.de")
        XCTAssertEqual(ConnectorKind.bitcoinDe.tintHex, "#1B4F72")
        XCTAssertEqual(ConnectorKind.bitcoinDe.monogram, "BD")
        let hits = searchBanks(query: "bitcoin.de", livePsd2: [], perGroupLimit: 10)
        XCTAssertTrue(hits.contains { $0.connector == .bitcoinDe })
    }

    func testApplyStoredSecretPreservesDraftWhenVaultWriteFails() {
        var written: String?? = nil
        XCTAssertFalse(ConnectionEditSheet.applyStoredSecret(store: true, entered: "draft-secret") {
            written = .some($0)
            return false
        })
        XCTAssertEqual(written, .some("draft-secret"))

        written = nil
        XCTAssertFalse(ConnectionEditSheet.applyStoredSecret(store: false, entered: "draft-secret") {
            written = .some($0)
            return false
        })
        XCTAssertEqual(written, .some(nil))

        // Blank secret leaves an existing stored secret untouched without writing.
        XCTAssertTrue(ConnectionEditSheet.applyStoredSecret(store: true, entered: "") { _ in
            XCTFail("Blank field must not overwrite an existing stored secret")
            return false
        })

        written = nil
        XCTAssertTrue(ConnectionEditSheet.applyStoredSecret(store: true, entered: "new-secret") {
            written = .some($0)
            return true
        })
        XCTAssertEqual(written, .some("new-secret"))
    }

    @MainActor
    func testSetConnectionPinReportsSuccessAndFailure() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        let vault = try XCTUnwrap(model.vault)
        let cid = try vault.addBankConnection(connector: .bitcoinDe, displayName: "Bitcoin.de", loginName: "demo")
        XCTAssertTrue(model.setConnectionPin(cid, "demo-api-secret"))
        XCTAssertTrue(model.connectionStatus(cid)?.hasPin == true)
        XCTAssertTrue(model.setConnectionPin(cid, nil))
        XCTAssertTrue(model.connectionStatus(cid)?.hasPin == false)
        model.releaseVaultState()
        XCTAssertFalse(model.setConnectionPin(cid, "unsaved-draft"))
    }
}
