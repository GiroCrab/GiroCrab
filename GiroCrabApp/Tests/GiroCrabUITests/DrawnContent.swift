import PDFKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// What a view really draws, for tests of redaction and layout. Two rendered pictures are never compared
/// (`scripts/lint-picture-tests.sh`): the same view is not reliably drawn into the same bytes, so "equal"
/// fails at random, "not equal" passes at random, and neither says what is wrong.
///
/// PDF text alone cannot establish that a graphic or a rasterized label is hidden.
/// Some effects (materials, the standard `DisclosureGroup`) turn all of it into pixels, without any text. So a
/// test that expects a text to be missing also checks that it is there while visible.
/// Colours: `drawsColor`, on one picture.
@MainActor
struct DrawnContent {
    struct Line {
        let text: String
        let frame: CGRect
    }

    /// The view's own size (without a `frame`: its ideal size).
    let size: CGSize
    let pdfData: Data
    private let document: PDFDocument
    let lines: [Line]
    var text: String { lines.map(\.text).joined(separator: "\n") }

    init(_ view: some View) throws {
        let data = NSMutableData()
        var size = CGSize.zero
        ImageRenderer(content: view).render { drawnSize, draw in
            size = drawnSize
            var box = CGRect(origin: .zero, size: drawnSize)
            guard let consumer = CGDataConsumer(data: data), let pdf = CGContext(consumer: consumer, mediaBox: &box, nil) else { return }
            pdf.beginPDFPage(nil)
            draw(pdf)
            pdf.endPDFPage()
            pdf.closePDF()
        }
        pdfData = data as Data
        let pdf = try XCTUnwrap(PDFDocument(data: pdfData))
        document = pdf
        let page = try XCTUnwrap(pdf.page(at: 0), "the view was not drawn")
        self.size = size
        lines = (page.selection(for: page.bounds(for: .mediaBox))?.selectionsByLine() ?? []).map {
            let frame = $0.bounds(for: page)
            return Line(text: Self.plain($0.string ?? ""),
                        frame: frame)
        }
    }

    func assertAbsentFromPDF(_ secrets: [String], file: StaticString = #filePath, line: UInt = #line) throws {
        let audit = try TestPDFContents(pdfData)
        for secret in secrets {
            XCTAssertFalse(audit.contains(secret), "Value found in PDF text, strings or bytes", file: file, line: line)
        }
    }

    func frame(of text: String) throws -> CGRect {
        let page = try XCTUnwrap(document.page(at: 0))
        let hit = try XCTUnwrap(document.findString(Self.plain(text), withOptions: []).first, self.text)
        return hit.bounds(for: page)
    }

    func assertSameLayout(as other: Self, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(size.width, other.size.width, accuracy: 0.5, file: file, line: line)
        XCTAssertEqual(size.height, other.size.height, accuracy: 0.5, file: file, line: line)
        var remaining = other.lines
        for item in lines {
            guard let index = remaining.firstIndex(where: {
                $0.text == item.text && abs($0.frame.minX - item.frame.minX) <= 0.5 &&
                abs($0.frame.maxX - item.frame.maxX) <= 0.5 && abs($0.frame.minY - item.frame.minY) <= 0.5 &&
                abs($0.frame.maxY - item.frame.maxY) <= 0.5
            }) else {
                XCTFail("Missing or moved \(item) in \(other.lines)", file: file, line: line)
                return
            }
            remaining.remove(at: index)
        }
        XCTAssertTrue(remaining.isEmpty, "\(remaining)", file: file, line: line)
    }

    func contains(_ text: String) -> Bool { Self.plain(self.text).contains(Self.plain(text)) }

    func occurrences(of text: String) -> Int {
        Self.plain(self.text).components(separatedBy: Self.plain(text)).count - 1
    }

    private static func plain(_ text: String) -> String {
        text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }
}

/// Label and open content, without the effect that turns the PDF into pixels.
struct PlainDisclosureGroupStyle: DisclosureGroupStyle {
    func makeBody(configuration: Configuration) -> some View {
        VStack(alignment: .leading) {
            configuration.label
            if configuration.isExpanded { configuration.content }
        }
    }
}

/// A colour that stands for content in a test. The smudge of `.sensitive()` has none.
enum MarkerColor {
    static let red = Color(red: 1, green: 0, blue: 0)
    /// Chromatic pixels, the marker red, or ink denser than the mask.
    case any, markerRed, opaqueInk, nontransparent

    func matches(_ r: Int, _ g: Int, _ b: Int, _ alpha: Int) -> Bool {
        switch self {
        case .any: alpha > 5 && (max(r, g, b) - min(r, g, b)) * 10 > alpha
        case .nontransparent: alpha != 0
        // The redaction gradient peaks at 60% opacity on a transparent surface.
        case .opaqueInk: alpha > 170
        case .markerRed: r - max(g, b) > 200
        }
    }
}

@MainActor
func drawsColor(_ view: some View, _ color: MarkerColor = .any) throws -> Bool {
    try drawsColor(in: XCTUnwrap(ImageRenderer(content: view).cgImage), color)
}

func drawsColor(in image: CGImage, _ color: MarkerColor = .any) throws -> Bool {
    let context = try XCTUnwrap(CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8,
                                          bytesPerRow: image.width * 4, space: XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB)),
                                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
    let bytes = UnsafeRawBufferPointer(start: try XCTUnwrap(context.data), count: image.width * image.height * 4)
    return stride(from: 0, to: bytes.count, by: 4).contains {
        color.matches(Int(bytes[$0]), Int(bytes[$0 + 1]), Int(bytes[$0 + 2]), Int(bytes[$0 + 3]))
    }
}

/// Only for isolated content whose entire surface (including backgrounds) is masked.
@MainActor
func assertMasked(_ view: some View, secrets: [String] = [], file: StaticString = #filePath, line: UInt = #line) throws {
    let drawn = try DrawnContent(view)
    XCTAssertEqual(drawn.text, "", file: file, line: line)
    let audit = try TestPDFContents(drawn.pdfData)
    XCTAssertFalse(audit.hasTextOperators, "PDF text commands in a fully masked view", file: file, line: line)
    for secret in secrets {
        XCTAssertFalse(audit.contains(secret), "Value found in PDF text, strings or bytes", file: file, line: line)
    }
    // Keep redaction enabled. Removing just the decorative ink exposes even faint gray pixels.
    let bare = view.environment(\.omitRedactionSmudge, true)
    XCTAssertFalse(try drawsColor(bare, .nontransparent), "Pixels under mask", file: file, line: line)
    XCTAssertFalse(try drawsColor(view, .opaqueInk), "Opaque content under mask", file: file, line: line)
    XCTAssertFalse(try drawsColor(view), "Tint under mask", file: file, line: line)
}

@MainActor
func assertHidesColor(_ view: some View, file: StaticString = #filePath, line: UInt = #line) throws {
    XCTAssertTrue(try drawsColor(view), file: file, line: line)
    let hidden = view.environment(\.reportRedaction, .amounts)
    try assertMasked(hidden, file: file, line: line)
}
