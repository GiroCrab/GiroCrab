import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Stripe (#3535): set up with a restricted API key as the secret, the login is only a display name.
final class StripeConnectorTests: XCTestCase {
    func testCatalogEntryAsksForTheKeyAndNothingElse() throws {
        let bank = try XCTUnwrap(bankCatalog().first { $0.kind == .stripe })
        XCTAssertEqual(bank.name, "Stripe")
        XCTAssertEqual(bank.secretLabel, "API-Schlüssel")
        XCTAssertTrue(bank.requiredSettings.isEmpty)
        XCTAssertTrue(bank.note.contains("nur mit Leserechten"))
        XCTAssertFalse(KindAddForm.loginRequired(.stripe), "the name is optional")
    }

    func testStripeIsNoPortalLoginAndHasItsOwnLook() {
        XCTAssertNil(ConnectorKind.stripe.portalURL)
        XCTAssertEqual(ConnectorKind.stripe.displayName, "Stripe")
        XCTAssertEqual(ConnectorKind.stripe.tintHex, "#635BFF")
        XCTAssertEqual(ConnectorKind.stripe.monogram, "ST")
    }
}
