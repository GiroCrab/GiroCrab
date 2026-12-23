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
        func notice(_ exception: String) -> String {
            EquatePlusFetchFailure.portalNotice(NSError(domain: "WKErrorDomain", code: 4,
                userInfo: ["WKJavaScriptExceptionMessage": exception]))
        }
        let general = notice("")
        XCTAssertEqual(notice("Error: https://portal.example/?csrfpId=geheim"), general)
        XCTAssertEqual(notice("Error: EquatePlus: Abruf fehlgeschlagen (HTTP 500). geheim"), general + " (HTTP 500)")
        let causes = ["Bitte erneut anmelden.", "Keine vollständige Programmübersicht erhalten.", "Unvollständige Programmdetails.",
                      "Programm ohne eindeutige Kennung.", "Keine gültigen Bestandsdaten erhalten."].map { notice("Error: EquatePlus: \($0) geheim") }
        XCTAssertEqual(Set(causes + [general]).count, 6)
        XCTAssertFalse(causes.contains { $0.contains("geheim") })
    }
}
