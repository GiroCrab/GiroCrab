import PDFKit
import SwiftUI
import XCTest

@MainActor
final class TestPDFContentsTests: XCTestCase {
    func testVisibleTextUsesDrawingCommands() throws {
        let drawn = try DrawnContent(Text(verbatim: "GlyphCanary8731"))
        let audit = try TestPDFContents(drawn.pdfData)
        XCTAssertTrue(audit.hasTextOperators)
        XCTAssertTrue(audit.contains("GlyphCanary8731"))
    }

    /// The page is blank. The markers are in a compressed comment, an escaped title and
    /// a file comment outside the object graph. None is discoverable by selecting text.
    func testHiddenMarkersOutsideThePageSelection() throws {
        // zlib-compressed "% GCStreamCanary9427\n"
        let stream = try XCTUnwrap(Data(base64Encoded: "eJxTVXB3Di4pSk3MdU7MSyyqtDQxMucCAEkZBno="))
        let bytes = fixture(stream, filter: "/Filter /FlateDecode")
        let page = try XCTUnwrap(PDFDocument(data: bytes)?.page(at: 0))
        XCTAssertTrue((page.string ?? "").isEmpty)
        let audit = try TestPDFContents(bytes)
        for marker in ["GCStreamCanary9427", "TitleCanary7914"] {
            XCTAssertNil(bytes.range(of: Data(marker.utf8)))
            XCTAssertTrue(audit.contains(marker))
        }
        XCTAssertFalse(audit.hasTextOperators)
        XCTAssertTrue(audit.contains("RawCanary5832"))
        XCTAssertFalse(audit.contains("AbsentCanary1774"))
    }

    func testSplitInvisibleTextAndAlternateMinus() throws {
        // Invisible text, with positioning adjustments and a hex-encoded digit.
        let bytes = fixture(Data("BT /F1 12 Tf 3 Tr 0 50 Td [(-12) 5 <33> (,) -5 (45)] TJ ET\n".utf8))
        let audit = try TestPDFContents(bytes)
        XCTAssertTrue(audit.hasTextOperators)
        XCTAssertTrue(audit.contains("−123,45"))
        XCTAssertEqual(TestPDFContents.compact("−1\u{202f}234,56\u{a0}€"), "-1234,56€")
    }

    private func fixture(_ stream: Data, filter: String = "") -> Data {
        var bytes = Data("%PDF-1.4\n% RawCanary5832\n".utf8)
        var offsets = [Int]()
        func append(_ body: String, payload: Data? = nil) {
            offsets.append(bytes.count)
            bytes.append(Data("\(offsets.count) 0 obj\n\(body)\n".utf8))
            if let payload {
                bytes.append(Data("stream\n".utf8))
                bytes.append(payload)
                bytes.append(Data("\nendstream\n".utf8))
            }
            bytes.append(Data("endobj\n".utf8))
        }
        append("<< /Type /Catalog /Pages 2 0 R >>")
        append("<< /Type /Pages /Count 1 /Kids [3 0 R] >>")
        append("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> /Contents 4 0 R >>")
        append("<< /Length \(stream.count) \(filter) >>", payload: stream)
        append(#"<< /Title (Title\103anary7914) >>"#)
        let xref = bytes.count
        bytes.append(Data("xref\n0 6\n0000000000 65535 f \n".utf8))
        for offset in offsets {
            bytes.append(Data(String(format: "%010d 00000 n \n", offset).utf8))
        }
        bytes.append(Data("trailer\n<< /Size 6 /Root 1 0 R /Info 5 0 R >>\nstartxref\n\(xref)\n%%EOF\n".utf8))
        return bytes
    }
}
