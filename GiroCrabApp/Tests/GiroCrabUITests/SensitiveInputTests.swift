// test: serial-defaults
// (privacy mode is read from the standard defaults, as in the app)
#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// Privacy mode and a field marked `.sensitive()` that holds the focus and a selection when it is
/// switched on (#2717): ⌘C must copy nothing it covers, typing must change nothing unseen, and the
/// draft stays. A bug report capture leaves the focus alone. In a real window: only there is a focus.
@MainActor
final class SensitiveInputTests: XCTestCase {
    /// SwiftUI moves the focus only in the key window; a test process does not get one reliably.
    private final class KeyWindow: NSWindow {
        override var isKeyWindow: Bool { true }
        override var isMainWindow: Bool { true }
        override var canBecomeKey: Bool { true }
    }

    @Observable final class Form {
        var owner = "Erika Mustermann"
        /// What a running bug report capture hides (`AppModel.reportRedaction`).
        var capture: ReportRedaction = []
    }

    /// An owner field like the account settings' next to a field that is not sensitive, in the main
    /// window (scene root `privacyModeEnvironment`) or in a dialog (`reportCapturable`).
    private struct Host: View {
        @Bindable var form: Form
        let dialog: Bool

        var body: some View {
            let fields = VStack {
                TextField("Kontoinhaber", text: $form.owner).sensitive()
                TextField("Suche", text: .constant("frei"))
            }
            .padding()
            .frame(width: 320)
            if dialog {
                fields.reportCapturable()
            } else {
                // as `RootView` adds the capture to the main window
                fields.transformEnvironment(\.reportRedaction) { $0.formUnion(form.capture) }.privacyModeEnvironment()
            }
        }
    }

    private static let keys = [PrivacyMode.enabledKey, PrivacyMode.scopeKey]
    private var saved: [String: Any] = [:]
    private var form: Form!
    private var window: NSWindow!
    private var owner: NSTextField!

    override func setUp() async throws {
        saved = Self.keys.reduce(into: [:]) { $0[$1] = UserDefaults.standard.object(forKey: $1) }
        UserDefaults.standard.set(false, forKey: PrivacyMode.enabledKey)
        UserDefaults.standard.set(PrivacyMode.Scope.personal.rawValue, forKey: PrivacyMode.scopeKey)
        form = Form()
    }

    override func tearDown() async throws {
        window?.orderOut(nil)
        window?.contentView = nil
        window = nil
        owner = nil
        form = nil
        for key in Self.keys {
            if let value = saved[key] { UserDefaults.standard.set(value, forKey: key) } else { UserDefaults.standard.removeObject(forKey: key) }
        }
    }

    /// Shows the fields and puts the focus in the owner field with all its text selected.
    private func show(dialog: Bool) async throws {
        window = KeyWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 200),
                           styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0 // nothing flashes up on the developer's screen
        window.contentView = NSHostingView(rootView: Host(form: form, dialog: dialog))
        window.makeKeyAndOrderFront(nil)
        try await wait(for: "owner field") { self.field("Erika Mustermann") != nil }
        owner = try XCTUnwrap(field("Erika Mustermann"))
        XCTAssertTrue(window.makeFirstResponder(owner))
        (window.firstResponder as? NSTextView)?.selectAll(nil)
        XCTAssertTrue(ownerHasFocus && canCopy, "precondition: selected in the field")
    }

    private func field(_ text: String) -> NSTextField? {
        func all(_ view: NSView) -> [NSTextField] { ((view as? NSTextField).map { [$0] } ?? []) + view.subviews.flatMap(all) }
        return window.contentView.flatMap { all($0).first { $0.isEditable && $0.stringValue == text } }
    }

    /// The field editor that takes the keys is the owner field's.
    private var ownerHasFocus: Bool { (window.firstResponder as? NSTextView)?.delegate === owner }

    /// Whether ⌘C (Bearbeiten › Kopieren) would copy something: the first responder up the chain that
    /// handles `copy:` enables the menu item.
    private var canCopy: Bool {
        let item = NSMenuItem(title: "", action: #selector(NSText.copy(_:)), keyEquivalent: "")
        let target = sequence(first: window.firstResponder) { $0?.nextResponder }.lazy.compactMap { $0 }
            .first { $0.responds(to: #selector(NSText.copy(_:))) }
        return target.map { ($0 as? NSMenuItemValidation)?.validateMenuItem(item) ?? true } ?? false
    }

    /// `.sensitive()` draws the field at opacity 0: SwiftUI puts it in a transparent view.
    private var ownerHidden: Bool { sequence(first: owner as NSView) { $0.superview }.contains { $0.alphaValue == 0 } }

    private func setPrivacyMode(_ on: Bool) {
        UserDefaults.standard.set(on, forKey: PrivacyMode.enabledKey)
    }

    private func wait(for what: String, file: StaticString = #filePath, line: UInt = #line,
                      until condition: () -> Bool) async throws {
        for _ in 0..<500 {
            if condition() { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("timeout: \(what)", file: file, line: line)
    }

    func test_privacy_mode_takes_focus_and_input_from_hidden_field_and_keeps_draft() async throws {
        try await show(dialog: false)
        setPrivacyMode(true)
        try await wait(for: "focus leaves the hidden field") { !self.ownerHasFocus }
        XCTAssertTrue(ownerHidden)
        XCTAssertFalse(canCopy, "⌘C would copy the hidden text")
        window.firstResponder?.tryToPerform(#selector(NSResponder.insertText(_:)), with: "X")
        for _ in 0..<2 {
            window.selectNextKeyView(nil) // Tab
            XCTAssertFalse(ownerHasFocus, "Tab moves into the hidden field")
        }
        XCTAssertEqual(form.owner, "Erika Mustermann")
        // the bug report still covers it (`BugReport.inputRects` takes editable fields)
        XCTAssertTrue(owner.isEditable)

        setPrivacyMode(false)
        try await wait(for: "field editable again") { self.owner.isEnabled }
        XCTAssertTrue(window.makeFirstResponder(owner))
        XCTAssertTrue(ownerHasFocus)
        XCTAssertEqual(owner.stringValue, "Erika Mustermann")
    }

    func test_privacy_mode_takes_focus_from_hidden_field_in_dialog() async throws {
        try await show(dialog: true)
        setPrivacyMode(true)
        try await wait(for: "focus leaves the hidden field") { !self.ownerHasFocus }
        XCTAssertFalse(canCopy, "⌘C would copy the hidden text")
    }

    /// The capture lasts a moment and must not change what it shows: the focus stays.
    func test_bug_report_capture_leaves_focus_in_hidden_field() async throws {
        try await show(dialog: false)
        form.capture = .personal
        try await wait(for: "field hidden") { self.ownerHidden }
        try await Task.sleep(for: .milliseconds(100)) // a focus change would follow the update
        XCTAssertTrue(ownerHasFocus)
        XCTAssertTrue(canCopy)
    }
}
#endif
