import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// PayPal via API signature (classic NVP API, #752): the setup is complete only
/// with all three fields, and the secrets are entered masked.
@MainActor
final class PayPalSignatureSetupTests: XCTestCase {
    private var model: AppModel!
    private let connection = BankConnection(
        id: 1, connector: .payPal, displayName: "PayPal", loginName: "paypal-test", bankCode: "",
        sfSymbol: "p.circle", lastSyncUnix: nil, allAccountsArchived: false)

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws { model = nil }

    func testWithoutSignatureTheRestAppIsRequired() {
        XCTAssertFalse(model.payPalUsesSignature)
        let missing = model.missingSettings(for: connection)
        XCTAssertTrue(missing.contains("paypal.client_id"), "\(missing)")
        XCTAssertFalse(missing.contains("paypal.api_signature"), "\(missing)")
    }

    func testASignatureAloneIsNotComplete() {
        model.saveSetting("paypal.api_signature", "fiktive-signatur")
        XCTAssertTrue(model.payPalUsesSignature)
        XCTAssertEqual(model.missingSettings(for: connection), ["paypal.api_username", "paypal.api_password"])
    }

    func testAllThreeFieldsComplete() {
        model.saveSetting("paypal.api_username", "api1.example")
        XCTAssertEqual(model.missingSettings(for: connection), ["paypal.api_password", "paypal.api_signature"])
        model.saveSetting("paypal.api_password", "fiktives-passwort")
        model.saveSetting("paypal.api_signature", "fiktive-signatur")
        XCTAssertEqual(model.missingSettings(for: connection), [])
    }

    // MARK: credentials per login (#1846)

    private func saveSignature(_ user: String, own connectionID: Int64? = nil) {
        for (key, value) in [("paypal.api_username", user), ("paypal.api_password", "pw-\(user)"),
                             ("paypal.api_signature", "sig-\(user)")] {
            model.saveSetting(connectionID.map { AppModel.payPalOwnKey(key, $0) } ?? key, value)
        }
    }

    func testALoginsOwnCredentialsWinOverTheDefault() {
        saveSignature("default")
        saveSignature("own", own: connection.id)
        XCTAssertEqual(model.payPalCredentials(connection.id)["paypal.api_username"], "own")
        XCTAssertEqual(model.payPalCredentials(connection.id + 1)["paypal.api_username"], "default")
        XCTAssertEqual(model.missingSettings(for: connection), [])
    }

    func testAnIncompleteOwnSetIsNotFilledFromTheDefault() {
        saveSignature("default")
        model.saveSetting(AppModel.payPalOwnKey("paypal.api_signature", connection.id), "sig-own")
        XCTAssertEqual(model.missingSettings(for: connection), ["paypal.api_username", "paypal.api_password"])
    }

    func testSavingALoginsCredentialsLeavesTheDefaultAlone() {
        saveSignature("default")
        model.savePayPalCredentials(["paypal.api_username": "own", "paypal.api_password": "pw-own",
                                     "paypal.api_signature": "sig-own"], for: connection.id)
        XCTAssertEqual(model.revealSetting("paypal.api_username"), "default")
        XCTAssertEqual(model.revealSetting(AppModel.payPalOwnKey("paypal.api_username", connection.id)), "own")
    }

    func testExistingLoginsKeepTheirCredentialsWhenAnotherAccountIsAdded() throws {
        saveSignature("eur")
        let vault = try XCTUnwrap(model.vault)
        let eur = try vault.addBankConnection(connector: .payPal, displayName: "EUR", loginName: "demo")
        model.reloadAccounts()
        model.keepPayPalCredentialsOfExistingLogins()
        // the second account's credentials go to the default keys, as the assistant stores them
        saveSignature("usd")
        XCTAssertEqual(model.payPalCredentials(eur)["paypal.api_username"], "eur")
        XCTAssertEqual(model.payPalCredentials(eur)["paypal.api_signature"], "sig-eur")
        XCTAssertEqual(model.payPalCredentials(eur + 1)["paypal.api_username"], "usd")
    }

    func testTheSetupFormFillsTheLoginsOwnSet() {
        model.saveSetting(AppModel.payPalOwnKey("paypal.api_signature", connection.id), "sig-own")
        model.completeSetup(SetupRequest(connection: connection, keys: ["paypal.api_username", "paypal.api_password"]),
                            values: ["paypal.api_username": "own"])
        XCTAssertEqual(model.missingSettings(for: connection), ["paypal.api_password"])
        XCTAssertEqual(model.revealSetting(AppModel.payPalOwnKey("paypal.api_username", connection.id)), "own")
        XCTAssertEqual(model.revealSetting("paypal.api_username"), "")
    }

    func testPasswordAndSignatureAreEnteredMasked() {
        for key in ["paypal.api_password", "paypal.api_signature"] {
            XCTAssertTrue(AppModel.isSecretSetting(key, model.settingEntry(key)), key)
            XCTAssertTrue(AppModel.isSecretSetting(key, nil), "\(key) before the settings are loaded")
        }
        XCTAssertFalse(AppModel.isSecretSetting("paypal.api_username", model.settingEntry("paypal.api_username")))
    }
}
