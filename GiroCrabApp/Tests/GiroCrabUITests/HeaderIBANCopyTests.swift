import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// „IBAN kopieren“ next to the account title in the stream header.
@MainActor
final class HeaderIBANCopyTests: XCTestCase {
    private func demoAccount() throws -> Account {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        return try XCTUnwrap(model.allAccounts.first { !$0.iban.isEmpty })
    }

    func testCopiesTheShownAccountsIBANWithoutSpaces() throws {
        var account = try demoAccount()
        account.iban = "DE89 3704 0044 0532 0130 00"
        XCTAssertEqual(HeaderIBANCopy.iban(account: account, redaction: [], unlocked: true), "DE89370400440532013000")
    }

    func testHiddenWithoutASingleAccountWithIBAN() throws {
        // „Alle Konten“, groups and categories show no single account
        XCTAssertNil(HeaderIBANCopy.iban(account: nil, redaction: [], unlocked: true))
        var depot = try demoAccount()
        depot.iban = "  "
        XCTAssertNil(HeaderIBANCopy.iban(account: depot, redaction: [], unlocked: true))
    }

    func testHiddenInPrivacyModeAndWhileLocked() throws {
        let account = try demoAccount()
        XCTAssertNil(HeaderIBANCopy.iban(account: account, redaction: [], unlocked: false))
        XCTAssertNil(HeaderIBANCopy.iban(account: account, redaction: PrivacyMode.Scope.personal.redaction, unlocked: true))
        XCTAssertNil(HeaderIBANCopy.iban(account: account, redaction: PrivacyMode.Scope.amounts.redaction, unlocked: true))
    }
}
