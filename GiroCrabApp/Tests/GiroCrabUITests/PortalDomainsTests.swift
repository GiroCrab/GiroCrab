import GiroCrabCore
import XCTest
@testable import GiroCrabUI

/// Which hosts a portal browser may show and read (`PortalDomains`).
final class PortalDomainsTests: XCTestCase {
    func testHostAllowsItsBaseDomain() {
        let domains = PortalDomains(["kunden.openbankpay.com"])
        XCTAssertTrue(domains.allows("kunden.openbankpay.com"))
        XCTAssertTrue(domains.allows("login.openbankpay.com"))
        XCTAssertFalse(domains.allows("openbankpay.com.example.io"))
    }

    /// Anyone can host a page under a shared hosting domain: only the portal's own host counts.
    func testHostOnASharedHostingDomainStandsForItselfOnly() {
        XCTAssertEqual(PortalDomains.baseDomain("bc-cms.herokuapp.com"), "bc-cms.herokuapp.com")
        let domains = PortalDomains(kind: .berghausCie)
        XCTAssertTrue(domains.allows("my.berghauscie.de"))
        XCTAssertTrue(domains.allows("bc-cms.herokuapp.com"))
        XCTAssertFalse(domains.allows("another-app.herokuapp.com"))
        XCTAssertFalse(domains.allows("herokuapp.com"))
    }
}
