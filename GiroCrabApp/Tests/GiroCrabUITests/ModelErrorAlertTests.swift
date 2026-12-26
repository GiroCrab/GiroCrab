#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// The error alert on a real window: one error after the other. iOS presents alerts its own way; no test here sees that.
@MainActor
final class ModelErrorAlertTests: XCTestCase {
    private let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    private var window: NSWindow!

    override func setUp() async throws {
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        window.contentView = NSHostingView(rootView: Color.clear.frame(width: 300, height: 200)
            .modifier(ModelErrorAlert(enabled: true)).environment(model))
        window.orderFront(nil)
    }

    override func tearDown() async throws {
        window.contentView = nil
        window.close()
    }

    private func all(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(all) }

    private var text: String {
        (window.attachedSheet?.contentView).map { all($0).compactMap { ($0 as? NSTextField)?.stringValue }.joined(separator: " ") } ?? ""
    }

    private var buttons: [NSButton] { (window.attachedSheet?.contentView).map { all($0).compactMap { $0 as? NSButton } } ?? [] }

    private func press(_ title: String) throws {
        try XCTUnwrap(buttons.first { $0.title == title }, title).performClick(nil)
    }

    private func waitFor(_ word: String) async throws {
        for _ in 0..<1000 where !text.contains(word) { try await Task.sleep(for: .milliseconds(5)) }
        XCTAssertTrue(text.contains(word), "waiting for \(word): \(text)")
    }

    private func waitUntilClosed() async throws {
        for _ in 0..<1000 where window.attachedSheet != nil { try await Task.sleep(for: .milliseconds(5)) }
        XCTAssertNil(window.attachedSheet)
        XCTAssertNil(model.errorMessage)
    }

    /// "Erneut versuchen" fails again at once, first with another text, then with the same.
    func testARetryThatFailsAtOnceShowsItsError() async throws {
        model.showError("Abruf", "erster", retry: { self.model.showError("Abruf", "zweiter", retry: { self.model.showError("Abruf", "zweiter") }) })
        try await waitFor("erster")
        try press("Erneut versuchen")
        try await waitFor("zweiter")
        try press("Erneut versuchen")
        try await Task.sleep(for: .milliseconds(500))
        try await waitFor("zweiter")
        XCTAssertNil(model.errorRetry, "the third error")
        try press("OK")
        try await waitUntilClosed()
    }

    /// An error the closing button brings up (the next login of "Alle abrufen"), and one that arrives while another is open: it follows.
    func testTheNextErrorShows() async throws {
        model.showError("Abruf", "erster")
        model.errorOnClose = { self.model.showError("Abruf", "zweiter") }
        try await waitFor("erster")
        try press("OK")
        try await waitFor("zweiter")
        model.showError("Übertragung", "dritter")
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertTrue(text.contains("zweiter"), "the open one stays: \(text)")
        try press("OK")
        try await waitFor("dritter")
        XCTAssertTrue(text.contains("Übertragung"), text)
        try press("OK")
        try await waitUntilClosed()
    }

    /// The open alert keeps its own buttons when another error arrives; that one follows without them.
    func testAnErrorKeepsItsOwnButtons() async throws {
        var ran: [String] = []
        for button in ["Erneut versuchen", "Andere Registrierung"] {
            model.showError("Abruf", "erster", retry: { ran.append("Erneut versuchen") })
            model.errorAlternatives = [("Andere Registrierung", { ran.append("Andere Registrierung") })]
            try await waitFor("erster")
            model.errorMessage = "zweiter"
            try await Task.sleep(for: .milliseconds(300))
            XCTAssertTrue(text.contains("erster"), text)
            try press(button)
            try await waitFor("zweiter")
            XCTAssertEqual(ran.last, button)
            XCTAssertFalse(text.contains("Abruf"), text)
            XCTAssertEqual(buttons.map(\.title), ["OK"])
            try press("OK")
            try await waitUntilClosed()
        }
        XCTAssertEqual(ran.count, 2)
    }

    /// The same text again while the first one is open: it is shown twice.
    func testTheSameErrorTwiceShowsTwice() async throws {
        model.showError("Abruf", "gleich")
        try await waitFor("gleich")
        let first = window.attachedSheet
        model.showError("Abruf", "gleich")
        try await Task.sleep(for: .milliseconds(300))
        try press("OK")
        for _ in 0..<1000 where window.attachedSheet == nil || window.attachedSheet === first { try await Task.sleep(for: .milliseconds(5)) }
        XCTAssertTrue(text.contains("gleich"), text)
        try press("OK")
        try await waitUntilClosed()
    }
}
#endif
