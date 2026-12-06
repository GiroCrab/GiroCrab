import XCTest
@testable import GiroCrabUI

final class AccountHolderLineTests: XCTestCase {
    func testMissingHolderKeepsOneLineOfPlaceholder() {
        XCTAssertEqual(holderLineText(nil), " ")
    }

    func testHolderIsShownUnchanged() {
        XCTAssertEqual(holderLineText("Erika Mustermann"), "Erika Mustermann")
    }
}
