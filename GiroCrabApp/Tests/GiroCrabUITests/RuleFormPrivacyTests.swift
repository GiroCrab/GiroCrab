// test: serial-defaults
// (privacy mode is read from the standard defaults, as in the app)
#if os(macOS)
import AppKit
import GiroCrabCore
import SwiftUI
import Vision
import XCTest
@testable import GiroCrabUI

/// The rule form in privacy mode: a rule's name and pattern are mostly payees ("Miete Müller").
@MainActor
final class RuleFormPrivacyTests: XCTestCase {
    private static let keys = [PrivacyMode.enabledKey, PrivacyMode.scopeKey]
    private var saved: [String: Any] = [:]
    private var model: AppModel!
    private var windows: [NSWindow] = []

    override func setUp() async throws {
        saved = Self.keys.reduce(into: [:]) { $0[$1] = UserDefaults.standard.object(forKey: $1) }
        UserDefaults.standard.set(PrivacyMode.Scope.personal.rawValue, forKey: PrivacyMode.scopeKey)
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }

    override func tearDown() async throws {
        for window in windows {
            window.orderOut(nil)
            window.contentView = nil
        }
        windows = []
        model = nil
        for key in Self.keys {
            if let value = saved[key] { UserDefaults.standard.set(value, forKey: key) } else { UserDefaults.standard.removeObject(forKey: key) }
        }
    }

    /// The form as the rule window shows it, laid out.
    private func form(name: String, pattern: String, kind: MatchKind = .keyword, privacy: Bool) async throws -> NSView {
        UserDefaults.standard.set(privacy, forKey: PrivacyMode.enabledKey)
        var rule = model.newRuleDraft()
        rule.name = name
        rule.pattern = pattern
        rule.matchKind = kind
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 640, height: 1100),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0 // nothing flashes up on the developer's screen
        let view = NSHostingView(rootView: RuleForm(rule: .constant(rule), onSave: { _, _ in }, onDelete: { _ in })
            .environment(model).reportCapturable())
        window.contentView = view
        windows.append(window)
        window.orderFront(nil)
        for _ in 0..<500 where field(name, in: view) == nil || field(pattern, in: view) == nil {
            try await Task.sleep(for: .milliseconds(10))
        }
        try await Task.sleep(for: .milliseconds(300)) // preview rows and scrollers settle
        return view
    }

    private func field(_ text: String, in view: NSView) -> NSTextField? {
        func all(_ v: NSView) -> [NSTextField] { ((v as? NSTextField).map { [$0] } ?? []) + v.subviews.flatMap(all) }
        return all(view).first { $0.isEditable && $0.stringValue == text }
    }

    /// `.sensitive()` draws a field at opacity 0: SwiftUI puts it in a transparent view.
    private func hidden(_ field: NSTextField) -> Bool {
        sequence(first: field as NSView) { $0.superview }.contains { $0.alphaValue == 0 }
    }

    /// The text a person can read in the drawn form. Not a comparison of two pictures, which can differ in a pixel.
    private func readable(_ view: NSView) throws -> String {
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

    func test_name_and_pattern_are_hidden_and_locked_only_in_privacy_mode() async throws {
        for privacy in [false, true] {
            let view = try await form(name: "Miete Erika", pattern: "Mustermann", privacy: privacy)
            for text in ["Miete Erika", "Mustermann"] {
                let field = try XCTUnwrap(field(text, in: view), text)
                XCTAssertEqual(hidden(field), privacy, "\(text), privacy mode \(privacy)")
                XCTAssertEqual(field.isEnabled, !privacy, "\(text), privacy mode \(privacy)")
            }
        }
    }

    /// A search expression can name amounts, and its text stays when the kind is switched.
    func test_amounts_only_hides_the_pattern_of_every_kind_but_not_the_name() async throws {
        UserDefaults.standard.set(PrivacyMode.Scope.amounts.rawValue, forKey: PrivacyMode.scopeKey)
        for kind in [MatchKind.expression, .keyword, .regex] {
            let view = try await form(name: "Miete Erika", pattern: "amount=-1234.56", kind: kind, privacy: true)
            XCTAssertTrue(hidden(try XCTUnwrap(field("amount=-1234.56", in: view))), "\(kind)")
            XCTAssertFalse(hidden(try XCTUnwrap(field("Miete Erika", in: view))), "\(kind)")
        }
    }

    /// The message about an invalid expression quotes the pattern.
    func test_error_does_not_show_the_pattern_in_privacy_mode() async throws {
        var rule = model.newRuleDraft()
        rule.matchKind = .regex
        rule.pattern = "(Erika"
        let error = try XCTUnwrap(model.preview(rule).error)
        XCTAssertTrue(error.contains("(Erika"), "precondition: the message quotes the pattern")
        for privacy in [false, true] {
            let view = try await form(name: "Miete", pattern: "(Erika", kind: .regex, privacy: privacy)
            let text = try readable(view)
            XCTAssertTrue(text.contains("Muster"), "control: the form can be read: \(text)")
            // in the field and in the message
            XCTAssertEqual(text.components(separatedBy: "Erika").count - 1, privacy ? 0 : 2, "privacy mode \(privacy): \(text)")
        }
    }
}
#endif
