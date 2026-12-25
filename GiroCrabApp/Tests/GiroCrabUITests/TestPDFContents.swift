import PDFKit
import XCTest

/// Inspect the in-memory Core Graphics PDFs produced by DrawnContent. PDFKit decodes glyph
/// mappings. Also search the original bytes, PDF strings and decoded streams, including
/// nested forms. This is a regression check for known values, not a general PDF sanitizer.
final class TestPDFContents {
    private var buffers: [Data]
    private var strings: [String]
    private var visited = Set<CGPDFObjectRef>()
    private var forms: [CGPDFStreamRef] = []
    private(set) var hasTextOperators = false

    init(_ data: Data) throws {
        let pdf = try XCTUnwrap(PDFDocument(data: data))
        let provider = try XCTUnwrap(CGDataProvider(data: data as CFData))
        let document = try XCTUnwrap(CGPDFDocument(provider))
        buffers = [data]
        strings = [pdf.string ?? ""]
        try withExtendedLifetime(document) {
            visit(try XCTUnwrap(document.catalog))
            if let info = document.info { visit(info) }
            let table = try XCTUnwrap(CGPDFOperatorTableCreate())
            defer { CGPDFOperatorTableRelease(table) }
            for op in ["Tj", "TJ", "'", "\""] {
                CGPDFOperatorTableSetCallback(table, op, { scanner, context in
                    guard let context else { return }
                    let audit = Unmanaged<TestPDFContents>.fromOpaque(context).takeUnretainedValue()
                    audit.recordText(scanner)
                })
            }
            for index in 0..<document.numberOfPages {
                let page = try XCTUnwrap(document.page(at: index + 1))
                let content = CGPDFContentStreamCreateWithPage(page)
                defer { CGPDFContentStreamRelease(content) }
                scan(content, table)
                // The catalog walk above collected forms from all pages. Scan each once.
                // Reading text operands does not require resolving fonts through the parent.
                if index == 0 {
                    for form in forms {
                        let dictionary = try XCTUnwrap(CGPDFStreamGetDictionary(form))
                        var resources: CGPDFDictionaryRef?
                        CGPDFDictionaryGetDictionary(dictionary, "Resources", &resources)
                        let nested = CGPDFContentStreamCreateWithStream(form, resources ?? dictionary, content)
                        defer { CGPDFContentStreamRelease(nested) }
                        scan(nested, table)
                    }
                }
            }
            forms.removeAll()
            visited.removeAll()
        }
    }

    private func visit(_ dictionary: CGPDFDictionaryRef) {
        CGPDFDictionaryApplyBlock(dictionary, { key, object, _ in
            let name = String(cString: key)
            self.strings.append(name)
            self.read(object)
            return true
        }, nil)
    }

    private func read(_ object: CGPDFObjectRef) {
        // Page dictionaries link back to their parents and resources may be shared.
        guard visited.insert(object).inserted else { return }
        let type = CGPDFObjectGetType(object)
        switch type {
        case .dictionary:
            var dictionary: CGPDFDictionaryRef?
            guard CGPDFObjectGetValue(object, type, &dictionary), let dictionary else { return XCTFail("PDF dictionary") }
            visit(dictionary)
        case .array:
            var array: CGPDFArrayRef?
            guard CGPDFObjectGetValue(object, type, &array), let array else { return XCTFail("PDF array") }
            for index in 0..<CGPDFArrayGetCount(array) {
                var item: CGPDFObjectRef?
                guard CGPDFArrayGetObject(array, index, &item), let item else { return XCTFail("PDF item") }
                read(item)
            }
        case .stream:
            var stream: CGPDFStreamRef?
            var format = CGPDFDataFormat.raw
            guard CGPDFObjectGetValue(object, type, &stream), let stream,
                  let bytes = CGPDFStreamCopyData(stream, &format),
                  let dictionary = CGPDFStreamGetDictionary(stream) else { return XCTFail("PDF stream") }
            var subtype: UnsafePointer<CChar>?
            if CGPDFDictionaryGetName(dictionary, "Subtype", &subtype), let subtype, String(cString: subtype) == "Form" {
                forms.append(stream)
            }
            buffers.append(bytes as Data)
            visit(dictionary)
        case .string:
            var value: CGPDFStringRef?
            guard CGPDFObjectGetValue(object, type, &value), let value else { return XCTFail("PDF string") }
            if let text = CGPDFStringCopyTextString(value) { strings.append(text as String) }
        case .name:
            var value: UnsafePointer<CChar>?
            guard CGPDFObjectGetValue(object, type, &value), let value else { return XCTFail("PDF name") }
            strings.append(String(cString: value))
        default: break
        }
    }

    private func scan(_ content: CGPDFContentStreamRef, _ table: CGPDFOperatorTableRef) {
        let scanner = CGPDFScannerCreate(content, table, Unmanaged.passUnretained(self).toOpaque())
        defer { CGPDFScannerRelease(scanner) }
        XCTAssertTrue(CGPDFScannerScan(scanner), "Cannot inspect PDF content stream")
    }

    private var runs = ""

    /// Detect even clipped, invisible or custom-encoded glyphs on a fully masked page.
    /// On mixed pages also collect decodable operands, including kerning arrays.
    private func recordText(_ scanner: CGPDFScannerRef) {
        hasTextOperators = true
        var string: CGPDFStringRef?
        var array: CGPDFArrayRef?
        if CGPDFScannerPopString(scanner, &string), let string {
            appendRun(string)
        } else if CGPDFScannerPopArray(scanner, &array), let array {
            for index in 0..<CGPDFArrayGetCount(array) {
                var item: CGPDFStringRef?
                if CGPDFArrayGetString(array, index, &item), let item { appendRun(item) }
            }
        }
    }

    private func appendRun(_ string: CGPDFStringRef) {
        if let text = CGPDFStringCopyTextString(string) { runs += text as String }
    }

    static func compact(_ value: String) -> String {
        value.replacingOccurrences(of: "−", with: "-").filter { !$0.isWhitespace && $0 != "\u{a0}" && $0 != "\u{202f}" }
    }

    func contains(_ secret: String) -> Bool {
        let compact = Self.compact(secret)
        guard !compact.isEmpty else { return true }
        if Self.compact(runs).contains(compact) || strings.contains(where: { Self.compact($0).contains(compact) }) {
            return true
        }
        let variants = Set([secret, secret.map { $0.isWhitespace ? " " : String($0) }.joined(), compact,
                            secret.replacingOccurrences(of: "−", with: "-")])
        for variant in variants {
            for encoding: String.Encoding in [.utf8, .utf16LittleEndian, .utf16BigEndian] {
                guard let needle = variant.data(using: encoding) else { continue }
                if buffers.contains(where: { $0.range(of: needle) != nil }) { return true }
            }
        }
        return false
    }
}
