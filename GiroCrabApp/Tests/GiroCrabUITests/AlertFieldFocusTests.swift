// test: serial-defaults (timing: waits for real sheets and alerts)
#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// `focusesAlertField` with real SwiftUI alerts and sheets. A test process is not the active app, so the
/// tests post „became key“ themselves.
@MainActor
final class AlertFieldFocusTests: XCTestCase {
    @Observable final class State {
        var alert = false
        var sheet = false
        var name = "c"
    }

    private struct Host: View {
        @Bindable var state: State
        let helps: Bool

        var body: some View {
            Group {
                if helps { Color.clear.focusesAlertField(isPresented: state.alert) } else { Color.clear }
            }
            .frame(width: 300, height: 200)
            .sheet(isPresented: $state.sheet) {
                VStack {
                    TextField("first", text: .constant("a"))
                    TextField("second", text: .constant("b"))
                }.frame(width: 200)
            }
            .alert("Titel", isPresented: $state.alert) {
                TextField("name", text: $state.name)
                Button("OK") {}
                Button("Abbrechen", role: .cancel) {}
            }
        }
    }

    private func show(_ state: State, helps: Bool) -> NSWindow {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 200),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0 // nothing flashes up on the developer's screen
        window.contentView = NSHostingView(rootView: Host(state: state, helps: helps))
        window.orderFront(nil)
        return window
    }

    private func close(_ window: NSWindow) {
        if let sheet = window.attachedSheet { window.endSheet(sheet) }
        window.orderOut(nil)
        window.contentView = nil
    }

    private func field(_ placeholder: String, in window: NSWindow?) -> NSTextField? {
        func find(_ view: NSView) -> NSTextField? {
            if let field = view as? NSTextField, field.placeholderString == placeholder { return field }
            return view.subviews.lazy.compactMap(find).first
        }
        return window?.contentView.flatMap(find)
    }

    /// The field once it is up over `window`.
    private func wait(for placeholder: String, over window: NSWindow) async throws -> NSTextField {
        for _ in 0..<500 where field(placeholder, in: window.attachedSheet) == nil { try await Task.sleep(for: .milliseconds(10)) }
        try await Task.sleep(for: .milliseconds(200)) // macOS sets its own first focus meanwhile
        return try XCTUnwrap(field(placeholder, in: window.attachedSheet), placeholder)
    }

    /// Takes the focus out of every field, as keyboard navigation does, and lets the window become key.
    private func becomeKeyWithoutFocus(_ window: NSWindow) async throws {
        window.makeFirstResponder(nil)
        try await becomeKey(window)
    }

    private func becomeKey(_ window: NSWindow) async throws {
        NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: window)
        try await Task.sleep(for: .milliseconds(100)) // the helper acts one turn later
    }

    func testTheAlertsFieldGetsTheFocusOnce() async throws {
        for helps in [false, true] { // false: control, macOS alone leaves the focus where it is
            let state = State()
            let window = show(state, helps: helps)
            defer { close(window) }
            state.alert = true
            let name = try await wait(for: "name", over: window)
            let alert = try XCTUnwrap(name.window)
            try await becomeKeyWithoutFocus(alert)
            XCTAssertEqual(name.currentEditor() != nil, helps)
            try await becomeKeyWithoutFocus(alert)
            XCTAssertNil(name.currentEditor(), "back from another app: the focus stays where the user left it")
        }
    }

    /// „Umbenennen“ fills in the old name while the alert comes up: it is selected, so typing replaces it.
    func testANameFilledInMeanwhileIsSelected() async throws {
        let state = State()
        state.name = ""
        let window = show(state, helps: true)
        defer { close(window) }
        state.alert = true
        let name = try await wait(for: "name", over: window)
        let alert = try XCTUnwrap(name.window)
        alert.makeFirstResponder(name)
        NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: alert)
        state.name = "Home"
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertEqual(name.stringValue, "Home")
        XCTAssertEqual(name.currentEditor()?.selectedRange, NSRange(location: 0, length: 4))
    }

    /// The alert has to wait behind an open sheet. The focus in that sheet does not jump when it becomes key again,
    /// and the alert still gets its own when it comes up.
    func testAnotherSheetKeepsItsFocusWhileTheAlertWaits() async throws {
        let state = State()
        let window = show(state, helps: true)
        defer { close(window) }
        state.sheet = true
        let second = try await wait(for: "second", over: window)
        let sheet = try XCTUnwrap(second.window)
        sheet.makeFirstResponder(second)
        state.alert = true
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertTrue(window.attachedSheet === sheet, "precondition: the alert waits")
        try await becomeKey(sheet)
        // not „second still has it“: macOS itself can drop a sheet's focus when an alert is requested behind it
        XCTAssertNil(try XCTUnwrap(field("first", in: window.attachedSheet)).currentEditor(), "the focus does not jump to the first field")

        state.sheet = false
        let name = try await wait(for: "name", over: window)
        try await becomeKeyWithoutFocus(XCTUnwrap(name.window))
        XCTAssertNotNil(name.currentEditor(), "the alert gets its own")
    }

    /// Two windows, each with its alert (main window and settings): one does not act for the other.
    func testAnAlertOverAnotherWindowIsLeftAlone() async throws {
        let mine = State(), other = State()
        let window = show(mine, helps: true), otherWindow = show(other, helps: false)
        defer { close(window); close(otherWindow) }
        mine.alert = true
        other.alert = true
        let name = try await wait(for: "name", over: window), foreign = try await wait(for: "name", over: otherWindow)
        try await becomeKeyWithoutFocus(XCTUnwrap(foreign.window))
        XCTAssertNil(foreign.currentEditor())
        try await becomeKeyWithoutFocus(XCTUnwrap(name.window))
        XCTAssertNotNil(name.currentEditor())
    }
}
#endif
