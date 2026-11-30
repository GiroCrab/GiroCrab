import XCTest
@testable import GiroCrabUI

/// #1566: the FinTS add form explains that "PIN" may mean the web-login password.
final class FinTsSecretHintTests: XCTestCase {
    func testPasswordBankGetsHint() {
        let hint = FinTsAddForm.secretHint(blz: "50010517", bankName: "ING-DiBa")
        XCTAssertTrue(hint.contains("Passwort"))
        XCTAssertTrue(hint.contains("Banking-App"))
    }

    func testOtherFinTsBankGetsSameGenericHint() {
        XCTAssertEqual(
            FinTsAddForm.secretHint(blz: "12345678", bankName: "Beispiel Sparkasse"),
            FinTsAddForm.secretHint(blz: "50010517", bankName: "ING-DiBa"))
    }

    func testDeutscheBankAndMilesAndMoreKeepTheirOwnLine() {
        XCTAssertEqual(FinTsAddForm.secretHint(blz: "10070000", bankName: "Deutsche Bank"), "")
        XCTAssertEqual(FinTsAddForm.secretHint(blz: "50070439", bankName: "Kreditkarte"), "")
    }
}
