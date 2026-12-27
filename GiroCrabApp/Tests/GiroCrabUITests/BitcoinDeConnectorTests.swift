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
}
