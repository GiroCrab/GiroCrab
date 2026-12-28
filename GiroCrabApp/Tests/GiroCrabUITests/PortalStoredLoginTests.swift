import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Autofill of the stored portal login (#1500): a restart may catch the vault while
/// it is still opening — that must be retried, not mistaken for "nothing stored",
/// or the login form stays empty for the whole session.
@MainActor
final class PortalStoredLoginTests: XCTestCase {
    private func step(autofillDisabled: Bool = false, vaultAnswered: Bool = true,
                      storedLogin: String = "", password: String = "",
                      amazonVisa: Bool = false,
                      tryCount: Int = 0) -> PortalWebSheet.StoredLoginStep {
        PortalWebSheet.storedLoginStep(autofillDisabled: autofillDisabled, vaultAnswered: vaultAnswered,
                                       storedUser: storedLogin, password: password,
                                       connectionIsAmazonVisa: amazonVisa,
                                       tryCount: tryCount)
    }

    func testVaultThatHasNotAnsweredYetIsRetried() {
        // Restart + first poll while the vault is still opening – even with
        // credentials stored: only an answered vault decides "nothing stored".
        if case .retry = step(vaultAnswered: false) { } else { XCTFail("soll wiederholen") }
        if case .retry = step(vaultAnswered: false, storedLogin: "max@example.com", password: "x") { }
        else { XCTFail("gespeicherte Daten bleiben beim ersten Poll unversucht") }
    }

    func testNothingStoredStopsThePoll() {
        if case .done = step() { } else { XCTFail("nichts gespeichert: fertig") }
        if case .done = step(autofillDisabled: true, storedLogin: "max@example.com", password: "x") { }
        else { XCTFail("Autofilling aus: fertig") }
    }

    func testAVaultThatStaysClosedStopsThePollAfterAWhile() {
        // a real read error (or a vault that never opens) must not poll and log
        // forever: after 20 tries the autofill is dropped
        if case .retry = step(vaultAnswered: false, tryCount: 19) { }
        else { XCTFail("unter der Grenze wird noch gelesen") }
        if case .done = step(vaultAnswered: false, tryCount: 20) { }
        else { XCTFail("bei dem Grenzwert endet das Poll") }
        if case .done = step(autofillDisabled: true, vaultAnswered: false, tryCount: 19) { }
        else { XCTFail("Autofilling aus: ohne Versuche fertig") }
    }

    func testAmazonVisaUsesTheStoredEmailAndCode() {
        if case let .fill(user, pw) = step(storedLogin: "max@example.com", password: "code", amazonVisa: true) {
            XCTAssertEqual(user, "max@example.com")
            XCTAssertEqual(pw, "code")
        } else { XCTFail("Gespeicherte E-Mail und Zugangscode werden benutzt") }
    }

    func testAmazonVisaRejectsMissingEmailAndLegacyCardLabels() {
        for user in ["", "Meine Karte", "max@", "@example.com", "max@@example.com", "max mustermann@example.com"] {
            if case .done = step(storedLogin: user, password: "code", amazonVisa: true) { }
            else { XCTFail("Ohne gültige E-Mail wird kein Zugangscode eingesetzt") }
            XCTAssertNil(AppModel.amazonVisaPortalEmail(user))
        }
        XCTAssertEqual(AppModel.amazonVisaPortalEmail("  max@example.com "), "max@example.com")
    }

    func testAmazonVisaWithoutStoredCodeFillsNothing() {
        if case .done = step(storedLogin: "max@example.com", amazonVisa: true) { }
        else { XCTFail("Ohne gespeicherten Zugangscode bleibt Autofill aus") }
        if case .done = step(autofillDisabled: true, storedLogin: "max@example.com", password: "code", amazonVisa: true) { }
        else { XCTFail("Deaktivierter Autofill bleibt aus") }
    }

    func testAmazonVisaEmailIsStoredSeparatelyAndPreservesCode() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        let id = try vault.addBankConnection(connector: .amazonVisa, displayName: "Test", loginName: "demo")
        model.updateConnection(id, name: "Test", login: "Meine Karte")
        XCTAssertTrue(model.setConnectionPin(id, "code"))
        XCTAssertTrue(model.setPortalLoginUser(id, "max@example.com"))
        model.updateConnection(id, name: "Test", login: "Neue Kartenbezeichnung")

        XCTAssertEqual(model.connections.first { $0.id == id }?.loginName, "Neue Kartenbezeichnung")
        let user = try vault.getSetting(key: AppModel.portalLoginKey(id)) ?? ""
        let code = try vault.getSetting(key: "pin.conn.\(id)") ?? ""
        if case let .fill(email, password) = step(storedLogin: user, password: code, amazonVisa: true) {
            XCTAssertEqual(email, "max@example.com")
            XCTAssertEqual(password, "code")
        } else { XCTFail("Kartenbezeichnung darf die Tresor-Anmeldedaten nicht beeinflussen") }
        XCTAssertTrue(model.connectionStatus(id)?.hasPin == true)
        XCTAssertTrue(model.setPortalLoginUser(id, ""))
        XCTAssertNil(try vault.getSetting(key: AppModel.portalLoginKey(id)))
        XCTAssertTrue(model.connectionStatus(id)?.hasPin == true)
    }

    func testStoredUserWithoutPasswordStillFillsTheName() {
        if case let .fill(user, pw) = step(storedLogin: "max@example.com") {
            XCTAssertEqual(user, "max@example.com")
            XCTAssertEqual(pw, "")
        } else { XCTFail("auch der gespeicherte Name wird eingetragen") }
    }

    func testAnAnsweredVaultAfterRetriesStillFills() {
        // a recovered vault fills even after earlier unanswered polls (the caller
        // resets the counter once the vault answers)
        if case let .fill(user, pw) = step(storedLogin: "max@example.com", password: "x", tryCount: 19) {
            XCTAssertEqual(user, "max@example.com")
            XCTAssertEqual(pw, "x")
        } else { XCTFail("ein beantworteter Tresor füllt trotz früherer Versuche") }
    }

    func testNewLoginResetsAttemptButLoadingDoesNot() {
        var attempt = PortalWebSheet.StoredLoginAttempt()
        XCTAssertTrue(attempt.shouldFill(loginPage: true, settled: true))
        attempt.missingTries = 20
        attempt.finished = true
        XCTAssertFalse(attempt.shouldFill(loginPage: true, settled: true))
        XCTAssertFalse(attempt.shouldFill(loginPage: false, settled: false))
        XCTAssertTrue(attempt.finished)
        XCTAssertEqual(attempt.missingTries, 20)
        XCTAssertFalse(attempt.shouldFill(loginPage: false, settled: true))
        XCTAssertFalse(attempt.finished)
        XCTAssertEqual(attempt.missingTries, 0)
        XCTAssertTrue(attempt.shouldFill(loginPage: true, settled: true))
    }
}
