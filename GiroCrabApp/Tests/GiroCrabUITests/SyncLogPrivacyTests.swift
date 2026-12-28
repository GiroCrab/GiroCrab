// test: serial-defaults
// (privacy mode is read from the standard defaults, as in the app)
#if os(macOS)
import AppKit
import GiroCrabCore
import SwiftUI
import Vision
import XCTest
@testable import GiroCrabUI

/// The fetch log in privacy mode: a stored message can name accounts and their owners.
@MainActor
final class SyncLogPrivacyTests: XCTestCase {
    private static let keys = [PrivacyMode.enabledKey, PrivacyMode.scopeKey]
    private var saved: [String: Any] = [:]
    private var window: NSWindow?

    override func setUp() async throws {
        saved = Self.keys.reduce(into: [:]) { $0[$1] = UserDefaults.standard.object(forKey: $1) }
        UserDefaults.standard.set(PrivacyMode.Scope.personal.rawValue, forKey: PrivacyMode.scopeKey)
    }

    override func tearDown() async throws {
        window?.orderOut(nil)
        window?.contentView = nil
        window = nil
        for key in Self.keys {
            if let value = saved[key] { UserDefaults.standard.set(value, forKey: key) } else { UserDefaults.standard.removeObject(forKey: key) }
        }
    }

    /// The text a person can read in the drawn log window.
    private func readableLog(privacy: Bool) async throws -> String {
        UserDefaults.standard.set(privacy, forKey: PrivacyMode.enabledKey)
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.bootstrap()
        try await XCTUnwrap(model.vault).clearSyncLog()
        model.logSync(connectionID: nil, source: .manual, outcome: .partial, message: "Tagesgeld Zebrakonto")
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 300),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0 // nothing flashes up on the developer's screen
        let view = NSHostingView(rootView: SyncLogView().environment(model).privacyModeEnvironment())
        window.contentView = view
        self.window = window
        window.orderFront(nil)
        var text = ""
        // the row loads off the main thread; its outcome is visible in both modes
        for _ in 0..<100 where !text.contains("Teilweise") {
            try await Task.sleep(for: .milliseconds(100))
            text = try recognized(view)
        }
        return text
    }

    private func recognized(_ view: NSView) throws -> String {
        // twice the size on every display, so small text is read on a CI Mac too
        let rep = try XCTUnwrap(NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: Int(view.bounds.width) * 2, pixelsHigh: Int(view.bounds.height) * 2,
            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
        rep.size = view.bounds.size
        view.cacheDisplay(in: view.bounds, to: rep)
        let request = VNRecognizeTextRequest()
        request.recognitionLanguages = ["de-DE"]
        try VNImageRequestHandler(cgImage: XCTUnwrap(rep.cgImage)).perform([request])
        return (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: "\n")
    }

    func testPrivacyModeCoversTheStoredMessage() async throws {
        let text = try await readableLog(privacy: true)
        XCTAssertTrue(text.contains("Teilweise"), text)
        XCTAssertFalse(text.contains("Zebrakonto"), text)
    }

    func testWithPrivacyModeOffTheMessageIsShown() async throws {
        let text = try await readableLog(privacy: false)
        XCTAssertTrue(text.contains("Zebrakonto"), text)
    }

    func testSearchHitsAreHiddenOnlyWhilePersonalDataIs() {
        let personal = PrivacyMode.Scope.personal.redaction
        XCTAssertTrue(SyncLogView.hidesSearchHits("Zebra", loaded: "", personal))
        // the search is cleared, the rows still are the hits of the old one
        XCTAssertTrue(SyncLogView.hidesSearchHits("", loaded: "Zebra", personal))
        XCTAssertFalse(SyncLogView.hidesSearchHits("", loaded: "", personal))
        XCTAssertFalse(SyncLogView.hidesSearchHits("Zebra", loaded: "Zebra", PrivacyMode.Scope.amounts.redaction))
        XCTAssertFalse(SyncLogView.hidesSearchHits("Zebra", loaded: "Zebra", []))
    }
}
#endif
