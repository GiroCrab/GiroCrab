import XCTest
import WebKit
@testable import GiroCrabUI

/// The postbox list of the Sharinbox portal, read by the page script (fictional entries).
@MainActor
final class SharinboxPostboxTests: XCTestCase {
    private func entry(_ id: String, _ date: String, _ label: String, link: String) -> String {
        """
        <li><div class="doc" data-category="1">
        <div class="doc-icon"><a href="\(link)?idSgdocs=\(id)"><em class="fa"></em></a></div>
        <div class="doc-info"><div class="doc-label">\(label)</div></div>
        <div class="doc-date"><em>\(date)</em></div></div></li>
        """
    }

    /// Runs `documents()` against a page whose same-origin `fetch` returns `html`.
    private func documents(html: String) async throws -> [[String: Any]] {
        let web = WKWebView(frame: .zero)
        let page = "<script>window.fetch = async () => new Response(\(jsString(html)), {status: 200});</script>"
        web.loadHTMLString(page, baseURL: URL(string: "https://sharinbox.sgmarkets.com/SharinBox/")!)
        for _ in 0..<100 {
            if !web.isLoading, (try? await web.evaluateJavaScript("location.origin")) as? String == "https://sharinbox.sgmarkets.com" { break }
            try await Task.sleep(nanoseconds: 50_000_000)
        }
        _ = try await web.evaluateJavaScript(SharinboxScripts.hook)
        let json = try await web.callAsyncJavaScript(
            "return await window.__gcSharinbox.documents();", contentWorld: .page) as? String
        return try XCTUnwrap(JSONSerialization.jsonObject(with: Data(try XCTUnwrap(json).utf8)) as? [[String: Any]])
    }

    private func jsString(_ s: String) -> String {
        let data = try! JSONSerialization.data(withJSONObject: [s])
        let array = String(data: data, encoding: .utf8)!
        return String(array.dropFirst().dropLast())
    }

    private let idA = "11111111-2222-4333-8444-555555555555"
    private let idB = "66666666-7777-4888-8999-000000000000"

    func testListsDocumentsWithTheLinkWithoutDoSuffix() async throws {
        let html = "<ul id=\"documents-documentation\">"
            + entry(idA, "20.11.2026", "Beispiel A", link: "/SharinBox/sgdocs/download")
            + entry(idB, "01.10.2026", "Beispiel B", link: "/SharinBox/sgdocs/download") + "</ul>"
        let docs = try await documents(html: html)
        XCTAssertEqual(docs.count, 2)
        XCTAssertEqual(docs[0]["id"] as? String, idA)
        XCTAssertEqual(docs[0]["sentDate"] as? String, "2026-11-20")
        XCTAssertEqual(docs[0]["path"] as? String, "/SharinBox/sgdocs/download?idSgdocs=\(idA)")
    }

    func testStillReadsTheOldLinkWithDoSuffix() async throws {
        let html = "<ul id=\"documents-documentation\">"
            + entry(idA, "20.11.2026", "Beispiel A", link: "/SharinBox/sgdocs/download.do") + "</ul>"
        let docs = try await documents(html: html)
        XCTAssertEqual(docs.map { $0["id"] as? String }, [idA])
    }
}
