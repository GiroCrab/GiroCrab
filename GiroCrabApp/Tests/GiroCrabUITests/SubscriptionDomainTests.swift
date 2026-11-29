import XCTest
@testable import GiroCrabUI

/// `ManualSubscription.normalizedDomain` must store a typed domain like the core's
/// `normalise_domain` (insights.rs), so the logo of a manual entry is found under the same key.
final class SubscriptionDomainTests: XCTestCase {
    func testMatchesCoreNormalisation() {
        XCTAssertEqual(ManualSubscription.normalizedDomain("https://www.EnBW.com/privat"), "enbw.com")
        XCTAssertEqual(ManualSubscription.normalizedDomain("  Example.DE?x=1 "), "example.de")
        XCTAssertEqual(ManualSubscription.normalizedDomain("https://shop.example.de#top"), "shop.example.de")
        XCTAssertEqual(ManualSubscription.normalizedDomain(".example.de."), "example.de")
    }

    func testRemovesRepeatedWwwPrefixLikeCore() {
        // core: trim_start_matches("www.")
        XCTAssertEqual(ManualSubscription.normalizedDomain("www.www.example.de"), "example.de")
        XCTAssertEqual(ManualSubscription.normalizedDomain("http://WWW.www.Example.de/"), "example.de")
    }

    func testWithoutDotNoDomain() {
        XCTAssertNil(ManualSubscription.normalizedDomain(nil))
        XCTAssertNil(ManualSubscription.normalizedDomain(""))
        XCTAssertNil(ManualSubscription.normalizedDomain("localhost"))
        XCTAssertNil(ManualSubscription.normalizedDomain("www."))
    }

    func testManualEntryLogoMerchantUsesNormalisedDomain() {
        let entry = ManualSubscription(
            id: "m1", name: "Beispiel", amountCents: -999, group: SubscriptionGroup.monthly.rawValue,
            currency: "EUR", startDate: "2026-01-15", symbol: nil, domain: "https://www.www.Example.de/abo")
        XCTAssertEqual(entry.logoMerchant?.domain, "example.de")
        XCTAssertEqual(entry.logoMerchant?.domainCandidates, ["example.de"])

        var noDomain = entry
        noDomain.domain = "kein-punkt"
        XCTAssertNil(noDomain.logoMerchant)
    }
}
