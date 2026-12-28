import XCTest
import PDFKit
import GiroCrabCore
@testable import GiroCrabUI

/// The PDF preview replaces its document only for another file (#3257).
@MainActor
final class PDFPreviewCoordinatorTests: XCTestCase {
    private func pdf(pages: Int) throws -> Data {
        let doc = PDFDocument()
        for i in 0..<pages { doc.insert(PDFPage(), at: i) }
        return try XCTUnwrap(doc.dataRepresentation())
    }

    func testKeepsDocumentOnUpdateAndSwitchesToNextStatement() async throws {
        let first = try pdf(pages: 1)
        let second = try pdf(pages: 2)
        let view = PDFView()
        let coordinator = PDFPreviewCoordinator()

        coordinator.show(first, in: view)
        let shown = try XCTUnwrap(view.document)
        XCTAssertEqual(shown.pageCount, 1)

        // a view update without another document
        coordinator.show(first, in: view)
        XCTAssertTrue(view.document === shown)

        // the next statement in the same view, replaced only after the view update (#2669)
        coordinator.show(second, in: view)
        XCTAssertTrue(view.document === shown)
        await coordinator.replacement?.value
        XCTAssertEqual(view.document?.pageCount, 2)

        // and back again
        coordinator.show(first, in: view)
        await coordinator.replacement?.value
        XCTAssertEqual(view.document?.pageCount, 1)

        // switching on before the replacement ran: the last choice wins
        coordinator.show(second, in: view)
        let skipped = coordinator.replacement
        coordinator.show(first, in: view)
        await skipped?.value
        await coordinator.replacement?.value
        XCTAssertEqual(view.document?.pageCount, 1)
    }
}

final class DocumentFiltersTests: XCTestCase {
    private func doc(_ id: Int64, _ type: String, _ date: String, seen: Bool = true) -> DocumentInfo {
        DocumentInfo(id: id, bookingId: nil, accountId: 1, title: "t\(id)", docType: type, mimeType: "application/pdf", fileName: "f.pdf",
                     sizeBytes: 1, sourceUrl: "", docDate: date, createdAt: 0, bookingLabel: "", accountName: "", seen: seen)
    }

    private var docs: [DocumentInfo] {
        [doc(1, "abrechnung", "2026-03-01"), doc(2, "abrechnung", "2025-12-31"), doc(3, "steuer", "2025-01-15"),
         doc(4, "postbox", "2024-06-01"), doc(5, "sonst", "")]
    }

    func testOnlyExistingTypesAndYearsAreOffered() {
        XCTAssertEqual(DocumentFilters.types(of: docs), ["abrechnung", "steuer", "postbox", "sonst"])
        XCTAssertEqual(DocumentFilters.years(of: docs), [2026, 2025, 2024])
    }

    /// A picker needs an item for its selection: the type or year being filtered by stays offered when a
    /// new search, account or bank connection no longer has a document of it (#1543).
    func testActiveTypeAndYearStayOfferedWhenTheFoundDocumentsLackThem() {
        let found = [doc(1, "abrechnung", "2026-03-01"), doc(2, "kontoauszug", "2026-02-01")]
        XCTAssertEqual(DocumentFilters.years(of: found), [2026])
        XCTAssertEqual(DocumentFilters.years(of: found, active: 2025), [2026, 2025])
        XCTAssertEqual(DocumentFilters.years(of: found, active: 2027), [2027, 2026])
        // already there: not twice
        XCTAssertEqual(DocumentFilters.years(of: found, active: 2026), [2026])
        // known types keep their reading order, an unknown active one follows alphabetically
        XCTAssertEqual(DocumentFilters.types(of: found, active: "steuer"), ["abrechnung", "steuer", "kontoauszug"])
        XCTAssertEqual(DocumentFilters.types(of: found, active: "zzz"), ["abrechnung", "kontoauszug", "zzz"])
        XCTAssertEqual(DocumentFilters.types(of: found, active: "abrechnung"), ["abrechnung", "kontoauszug"])
        // nothing found at all: the active value is the only choice
        XCTAssertEqual(DocumentFilters.types(of: [], active: "steuer"), ["steuer"])
        XCTAssertEqual(DocumentFilters.years(of: [], active: 2025), [2025])
        XCTAssertEqual(DocumentFilters.types(of: [], active: nil), [])
    }

    func testTypeAndYearNarrowTheListTogether() {
        XCTAssertEqual(DocumentFilters.apply(docs, type: "abrechnung", year: nil).map(\.id), [1, 2])
        XCTAssertEqual(DocumentFilters.apply(docs, type: nil, year: 2025).map(\.id), [2, 3])
        XCTAssertEqual(DocumentFilters.apply(docs, type: "abrechnung", year: 2025).map(\.id), [2])
        XCTAssertEqual(DocumentFilters.apply(docs, type: nil, year: nil).count, 5)
    }

    func testUnseenOnlyKeepsTheOpenDocument() {
        let list = [doc(1, "abrechnung", "2026-03-01", seen: false), doc(2, "abrechnung", "2026-02-01"),
                    doc(3, "steuer", "2026-01-01", seen: false)]
        XCTAssertEqual(DocumentFilters.apply(list, type: nil, year: nil, unseenOnly: true).map(\.id), [1, 3])
        // the open (just read) document stays in the list
        XCTAssertEqual(DocumentFilters.apply(list, type: nil, year: nil, unseenOnly: true, keeping: [2]).map(\.id), [1, 2, 3])
        XCTAssertEqual(DocumentFilters.apply(list, type: "steuer", year: nil, unseenOnly: true).map(\.id), [3])
        XCTAssertEqual(DocumentFilters.apply(list, type: nil, year: nil).count, 3)
    }
}

/// Bank connection filter of "Belege & Postbox" (#1042).
@MainActor
final class DocumentsConnectionFilterTests: XCTestCase {
    private func model() -> AppModel {
        AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }

    func testConnectionFilterNarrowsAccountMenuAndResetsForeignAccount() throws {
        let model = model()
        let withConnection = model.accountsByID.values.filter { $0.connectionId != nil }
        let first = try XCTUnwrap(withConnection.first)
        let cid = try XCTUnwrap(first.connectionId)
        model.selectDocumentsConnection(cid)
        let offered = model.documentsAccountSections.flatMap(\.accounts)
        XCTAssertFalse(offered.isEmpty)
        XCTAssertTrue(offered.allSatisfy { $0.connectionId == cid })

        // an account of the chosen connection stays selected …
        model.documentsAccountFilter = first.id
        model.selectDocumentsConnection(cid)
        XCTAssertEqual(model.documentsAccountFilter, first.id)
        // … one of another connection (or "Ohne Konto") is reset
        if let other = withConnection.first(where: { $0.connectionId != cid }) {
            model.documentsAccountFilter = other.id
            model.selectDocumentsConnection(cid)
            XCTAssertNil(model.documentsAccountFilter)
        }
        model.documentsAccountFilter = AppModel.documentsWithoutAccount
        model.selectDocumentsConnection(cid)
        XCTAssertNil(model.documentsAccountFilter)
    }

    func testWithoutAccountEntryShowsOnlyDocumentsWithoutAccount() {
        let model = model()
        model.selectDocumentsConnection(AppModel.documentsWithoutAccount)
        XCTAssertTrue(model.allDocuments(connectionId: model.documentsConnectionFilter).allSatisfy { $0.accountId == nil })
        // the full account menu is untouched by "Ohne Konto"
        XCTAssertEqual(model.documentsAccountSections.count, model.accountMenuSections.count)
    }

    func testListOnlyHoldsDocumentsOfTheChosenConnection() throws {
        let model = model()
        let cid = try XCTUnwrap(model.accountsByID.values.compactMap(\.connectionId).first)
        let docs = model.allDocuments(connectionId: cid)
        XCTAssertTrue(docs.allSatisfy { d in d.accountId.flatMap { model.accountsByID[$0]?.connectionId } == cid })
    }
}
