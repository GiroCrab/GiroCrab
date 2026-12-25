import PDFKit
import SwiftUI
import XCTest

/// What a view really draws, for tests of redaction and layout. Two rendered pictures are never compared
/// (`scripts/lint-picture-tests.sh`): the same view is not reliably drawn into the same bytes, so "equal"
/// fails at random, "not equal" passes at random, and neither says what is wrong.
///
/// The view is drawn into a PDF, which keeps text as text: hidden text is missing, a cut-off one ends in "…".
/// Some effects (materials, the standard `DisclosureGroup`) turn all of it into pixels, without any text. So a
/// test that expects a text to be missing also checks that it is there while visible.
/// Colours: `drawsColor`, on one picture.
@MainActor
struct DrawnContent: Equatable {
    struct Line: Equatable {
        let text: String
        let frame: CGRect
    }

    /// The view's own size (without a `frame`: its ideal size).
    let size: CGSize
    let lines: [Line]
    var text: String { lines.map(\.text).joined(separator: "\n") }

    init(_ view: some View) throws {
        let data = NSMutableData()
        var size = CGSize.zero
        ImageRenderer(content: view.disclosureGroupStyle(PlainDisclosureGroupStyle())).render { drawnSize, draw in
            size = drawnSize
            var box = CGRect(origin: .zero, size: drawnSize)
            guard let consumer = CGDataConsumer(data: data), let pdf = CGContext(consumer: consumer, mediaBox: &box, nil) else { return }
            pdf.beginPDFPage(nil)
            draw(pdf)
            pdf.endPDFPage()
            pdf.closePDF()
        }
        let page = try XCTUnwrap(PDFDocument(data: data as Data)?.page(at: 0), "the view was not drawn")
        self.size = size
        lines = (page.selection(for: page.bounds(for: .mediaBox))?.selectionsByLine() ?? []).map {
            let frame = $0.bounds(for: page)
            return Line(text: Self.plain($0.string ?? ""),
                        frame: CGRect(x: frame.minX.rounded(), y: frame.minY.rounded(),
                                      width: frame.width.rounded(), height: frame.height.rounded()))
        }
    }

    func contains(_ text: String) -> Bool { self.text.contains(Self.plain(text)) }

    /// Amounts carry no-break spaces, the text of a PDF plain ones.
    private static func plain(_ text: String) -> String {
        String(text.map { $0.isWhitespace && !$0.isNewline ? " " : $0 })
    }
}

/// Label and open content, without the effect that turns the PDF into pixels.
private struct PlainDisclosureGroupStyle: DisclosureGroupStyle {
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
    /// Any tint at all, or only the marker red.
    case any, markerRed

    func matches(_ r: Int, _ g: Int, _ b: Int) -> Bool {
        switch self {
        case .any: max(r, g, b) - min(r, g, b) > 25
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
        color.matches(Int(bytes[$0]), Int(bytes[$0 + 1]), Int(bytes[$0 + 2]))
    }
}
