import XCTest
import GiroCrabCore
@testable import GiroCrabUI

final class EquatePlusTests: XCTestCase {
    func testCatalogAndPortalRouting() throws {
        let bank = try XCTUnwrap(bankCatalog().first { $0.kind == .equatePlus })
        XCTAssertEqual(bank.name, "EquatePlus")
        XCTAssertTrue(bank.requiredSettings.isEmpty)
        XCTAssertEqual(ConnectorKind.equatePlus.portalURL?.scheme, "https")
        XCTAssertEqual(ConnectorKind.equatePlus.portalURL?.host, "www.equateplus.com")
        XCTAssertTrue(ConnectorKind.equatePlus.portalHosts.contains("www.emea.equateplus.com"))
        XCTAssertTrue(ConnectorKind.equatePlus.portalHosts.contains("www.na.equateplus.com"))
    }

    func testATurnedDownSnapshotShowsTheReasonOfTheCore() {
        let reason = CoreError.Bank(code: "EQUATEPLUS_PRICE_MISSING", message: "Testgrund")
        XCTAssertEqual(EquatePlusFetchFailure.importNotice(reason), "Testgrund")
        let other = EquatePlusFetchFailure.importNotice(CoreError.Bank(code: "OTHER", message: "Testgrund"))
        XCTAssertFalse(other.contains("Testgrund"))
    }

    func testAPortalFailureShowsOnlyAFixedCause() {
        let notice = EquatePlusFetchFailure.portalNotice
        let general = notice(nil)
        for unknown in ["", "failure:unknown", "failure:http-12", "failure:http-1234", "failure:http-500 geheim",
                        "SyntaxError: \"HTTP 123 anmelden Programmdetails failure:http-123\" is not valid JSON"] {
            XCTAssertEqual(notice(unknown), general)
        }
        XCTAssertEqual(notice("failure:http-500"), general + " (HTTP 500)")
        let causes = ["signed-out", "summary", "details", "plan-id", "response"].map { notice("failure:" + $0) }
        XCTAssertEqual(Set(causes + [general]).count, 6)
    }
}
