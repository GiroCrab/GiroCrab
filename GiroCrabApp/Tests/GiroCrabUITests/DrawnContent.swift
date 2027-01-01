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
        let pdf = try XCTUnwrap(PDFDocument(data: data as Data))
        document = pdf
        let page = try XCTUnwrap(pdf.page(at: 0), "the view was not drawn")
        self.size = size
        lines = (page.selection(for: page.bounds(for: .mediaBox))?.selectionsByLine() ?? []).map {
            let frame = $0.bounds(for: page)
            return Line(text: Self.plain($0.string ?? ""),
                        frame: frame)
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
    /// Chromatic pixels, the marker red, ink denser than the mask, or a chart's colour on a tinted background.
    case any, markerRed, opaqueInk, vivid

    func matches(_ r: Int, _ g: Int, _ b: Int, _ alpha: Int) -> Bool {
        switch self {
        case .any: alpha > 5 && (max(r, g, b) - min(r, g, b)) * 10 > alpha
        // The redaction gradient peaks at 60% opacity on a transparent surface.
        case .opaqueInk: alpha > 170
        case .markerRed: r - max(g, b) > 200
        case .vivid: max(r, g, b) - min(r, g, b) > 90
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

#if os(macOS)
/// One picture of a view in a window that is never shown, one pixel per point. Unlike `ImageRenderer` it
/// draws AppKit controls and drop areas, which are only a placeholder there.
@MainActor
func hostedPicture(_ view: some View) throws -> CGImage {
    let host = NSHostingView(rootView: view)
    let window = NSWindow(contentRect: CGRect(origin: .zero, size: host.fittingSize),
                          styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = host
    defer { window.contentView = nil }
    host.layoutSubtreeIfNeeded()
    let rep = try XCTUnwrap(NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: Int(host.bounds.width), pixelsHigh: Int(host.bounds.height),
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
    host.cacheDisplay(in: host.bounds, to: rep)
    return try XCTUnwrap(rep.cgImage)
}

extension CGImage {
    /// These columns in full height, for `drawsColor(in:)`.
    func columns(_ range: Range<Int>) throws -> CGImage {
        try XCTUnwrap(cropping(to: CGRect(x: range.lowerBound, y: 0, width: range.count, height: height)))
    }
}
#endif

@MainActor
func assertMasked(_ view: some View, file: StaticString = #filePath, line: UInt = #line) throws {
    XCTAssertEqual(try DrawnContent(view).text, "", file: file, line: line)
    XCTAssertFalse(try drawsColor(view, .opaqueInk), "Opaque content under mask", file: file, line: line)
    XCTAssertFalse(try drawsColor(view), "Tint under mask", file: file, line: line)
}

@MainActor
func assertHidesColor(_ view: some View, file: StaticString = #filePath, line: UInt = #line) throws {
    XCTAssertTrue(try drawsColor(view), file: file, line: line)
    let hidden = view.environment(\.reportRedaction, .amounts)
    XCTAssertFalse(try drawsColor(hidden), file: file, line: line)
    XCTAssertFalse(try drawsColor(hidden, .opaqueInk), file: file, line: line)
}
