import XCTest
@testable import GiroCrabUI

/// Which merchant logos are covered in bug-report pictures (#2127).
final class MerchantSignetRedactionTests: XCTestCase {
    func testHandSetLogoOfOwnMerchantIsPersonal() {
        XCTAssertTrue(MerchantSignet.logoIsPersonal(isPerson: false, known: false, domainSource: "override"))
    }

    func testLogoOfPersonIsPersonal() {
        XCTAssertTrue(MerchantSignet.logoIsPersonal(isPerson: true, known: false, domainSource: "override"))
    }

    func testKnownBrandLogoStaysVisible() {
        XCTAssertFalse(MerchantSignet.logoIsPersonal(isPerson: false, known: true, domainSource: "dictionary"))
        // a copy of a bundled merchant with a hand-set domain is still a brand
        XCTAssertFalse(MerchantSignet.logoIsPersonal(isPerson: false, known: true, domainSource: "override"))
    }
}
