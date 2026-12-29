import XCTest
@testable import GiroCrabUI

/// Downloads in the portal browser (#2379): only files the portal itself serves are taken.
final class PortalDownloadsTests: XCTestCase {
    private let norisbank = PortalDomains(["meine.norisbank.de"])

    private func taken(_ s: String) -> Bool { PortalDownloads.fromPortal(URL(string: s), domains: norisbank) }

    func testPortalFilesAndBlobsOfItsPagesAreTaken() {
        XCTAssertTrue(taken("https://postfach.norisbank.de/api/gateway/wemo/file/v1/getContent"))
        XCTAssertTrue(taken("blob:https://postfach.norisbank.de/0f6c2d4e-1111-4222-8333-944455556666"))
    }

    func testOtherSourcesAreRefused() {
        XCTAssertFalse(taken("http://postfach.norisbank.de/file.pdf"))
        XCTAssertFalse(taken("https://norisbank.de.example.com/file.pdf"))
        XCTAssertFalse(taken("blob:https://example.com/0f6c2d4e-1111-4222-8333-944455556666"))
        XCTAssertFalse(taken("blob:null/0f6c2d4e"))
        XCTAssertFalse(taken("data:application/pdf;base64,JVBERi0="))
        XCTAssertFalse(PortalDownloads.fromPortal(nil, domains: norisbank))
    }

    /// Website data of a deleted portal login is found by the record's domain, which
    /// WebKit shortens to the registrable one.
    func testPortalRecordsAreFoundByTheirDomain() {
        let hosts = ["www.schwaebisch-hall.de", "login.schwaebisch-hall.de", "openbankpay.com"]
        XCTAssertTrue(portalRecord("schwaebisch-hall.de", belongsTo: hosts))
        XCTAssertTrue(portalRecord("www.schwaebisch-hall.de", belongsTo: hosts))
        XCTAssertTrue(portalRecord("kunden.openbankpay.com", belongsTo: hosts))
        XCTAssertFalse(portalRecord("hall.de", belongsTo: hosts))
        XCTAssertFalse(portalRecord("de", belongsTo: hosts))
        XCTAssertFalse(portalRecord("example.com", belongsTo: hosts))
    }

    /// A record whose name merely contains a portal host (e.g. `openbankpay.com.evil.io`)
    /// is a different site and must never have its data deleted with the portal's session.
    func testPortalRecordsMatchOnlyOnLabelBoundaries() {
        let hosts = ["openbankpay.com", "www.schwaebisch-hall.de"]
        XCTAssertTrue(portalRecord("openbankpay.com", belongsTo: hosts))
        XCTAssertTrue(portalRecord("KUNDEN.OPENBANKPAY.COM", belongsTo: hosts))
        XCTAssertTrue(portalRecord("schwaebisch-hall.de", belongsTo: hosts))
        XCTAssertFalse(portalRecord("openbankpay.com.evil.io", belongsTo: hosts))
        XCTAssertFalse(portalRecord("notopenbankpay.com", belongsTo: hosts))
        XCTAssertFalse(portalRecord("evil-openbankpay.com", belongsTo: hosts))
        XCTAssertFalse(portalRecord("schwaebisch-hall.de.evil.io", belongsTo: hosts))
        XCTAssertFalse(portalRecord("hall.de", belongsTo: hosts))
    }
}
