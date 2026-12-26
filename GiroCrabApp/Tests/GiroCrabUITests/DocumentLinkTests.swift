import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Linked receipts in the inspector (#590): a receipt that stays in the user's own archive
/// hangs on a booking with its address only, no file enters the vault.
@MainActor
final class DocumentLinkTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertNil(model.errorMessage)
    }

    override func tearDown() async throws { model = nil }

    private func bookingWithoutDocuments() throws -> Booking {
        try XCTUnwrap(model.bookings.first { model.documents(for: $0).isEmpty })
    }

    func testALinkHangsOnTheBookingWithoutAFile() throws {
        let booking = try bookingWithoutDocuments()
        XCTAssertTrue(model.attachLink("  https://archiv.example/documents/42  ", title: "Rechnung Werkstatt", to: booking))
        XCTAssertNil(model.errorMessage)

        let doc = try XCTUnwrap(model.documents(for: booking).first)
        XCTAssertEqual(doc.linkUrl, "https://archiv.example/documents/42", "stored trimmed")
        XCTAssertEqual(doc.title, "Rechnung Werkstatt")
        XCTAssertEqual(doc.sizeBytes, 0)
        XCTAssertEqual(model.linkURL(doc)?.host(), "archiv.example")
        XCTAssertEqual(docSymbol(doc), "link")
        XCTAssertNil(model.documentData(doc), "a link has no file to preview")

        model.deleteDocument(doc)
        XCTAssertTrue(model.documents(for: booking).isEmpty)
    }

    func testOnlyWebAddressesAreLinked() throws {
        let booking = try bookingWithoutDocuments()
        XCTAssertFalse(model.attachLink("file:///Users/test/Rechnung.pdf", to: booking))
        XCTAssertNotNil(model.errorMessage, "the core's reason is shown")
        XCTAssertTrue(model.documents(for: booking).isEmpty)
        XCTAssertFalse(AppModel.isWebLink(URL(string: "girocrab-bookings:1,2")!))
        XCTAssertTrue(AppModel.isWebLink(URL(string: "HTTPS://archiv.example/x")!))
    }

    func testTheSameLinkHangsOnABookingOnlyOnce() throws {
        let booking = try bookingWithoutDocuments()
        XCTAssertTrue(model.attachLink("https://archiv.example/documents/9", to: booking))
        XCTAssertFalse(model.attachLink("https://archiv.example/documents/9", to: booking))
        XCTAssertNotNil(model.errorMessage)
        XCTAssertEqual(model.documents(for: booking).count, 1)
    }
}
