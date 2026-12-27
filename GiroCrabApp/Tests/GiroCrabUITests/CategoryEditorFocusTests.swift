// test: serial-defaults (timing: waiting for the focus needs a machine that is not busy)
#if os(macOS)
import AppKit
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// Keyboard focus in the category editor and of `focusedOnAppear`, in a real window: `@FocusState` only works there.
@MainActor
final class CategoryEditorFocusTests: XCTestCase {
    /// SwiftUI moves the focus only in the key window; a test process does not get one reliably.
    private final class KeyWindow: NSWindow {
        override var isKeyWindow: Bool { true }
        override var isMainWindow: Bool { true }
        override var canBecomeKey: Bool { true }
    }

    private func show(_ view: some View) -> KeyWindow {
        let window = KeyWindow(contentRect: NSRect(x: 0, y: 0, width: 900, height: 700),
                               styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0 // nothing flashes up on the developer's screen
        window.contentView = NSHostingView(rootView: view)
        window.makeKeyAndOrderFront(nil)
        return window
    }

    private func fields(in window: NSWindow) -> [NSTextField] {
        func all(_ view: NSView) -> [NSTextField] {
            ((view as? NSTextField).map { $0.isEditable ? [$0] : [] } ?? []) + view.subviews.flatMap(all)
        }
        return window.contentView.map(all) ?? []
    }

    private func wait(for what: String, until condition: () -> Bool) async throws {
        for _ in 0..<500 where !condition() { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(condition(), what)
    }

    /// Of two fields the second one, which macOS would not pick by itself, takes the focus.
    func testFocusedOnAppearTakesTheFocus() async throws {
        let window = show(VStack {
            TextField("first", text: .constant("a"))
            TextField("second", text: .constant("b")).focusedOnAppear()
        })
        defer { window.orderOut(nil); window.contentView = nil }
        try await wait(for: "the second field has the focus") {
            fields(in: window).first { $0.placeholderString == "second" }?.currentEditor() != nil
        }
    }

    /// The editor of a category just created there starts in the name; any other one leaves the focus alone.
    func testOnlyACategoryCreatedHereStartsInItsName() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let category = try XCTUnwrap(model.categories.first { $0.parentId == nil })
        for created in [true, false] {
            let window = show(VStack {
                TextField("other", text: .constant(""))
                CategoryDetailEditor(id: category.id, focusesName: created)
            }.environment(model))
            defer { window.orderOut(nil); window.contentView = nil }
            var name: NSTextField? { fields(in: window).first { $0.stringValue == category.editName } }
            try await wait(for: "name field") { name != nil }
            if created {
                try await wait(for: "the name has the focus") { name?.currentEditor() != nil }
            } else {
                try await Task.sleep(for: .milliseconds(300)) // the focus moves an update later
                XCTAssertNil(name?.currentEditor())
            }
        }
    }

    /// A category that comes from a sync while the user types in the search gets selected, but the
    /// search keeps the focus: else the next letters would overwrite the new category's name.
    func testACategoryFromElsewhereLeavesTheFocusInTheSearch() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let window = show(CategoryManagerEditor().environment(model))
        defer { window.orderOut(nil); window.contentView = nil }

        var search: NSTextField? { fields(in: window).first { $0.placeholderString == "Kategorie suchen …" } }
        try await wait(for: "search field") { search != nil }
        let field = try XCTUnwrap(search)
        window.makeFirstResponder(field)
        XCTAssertNotNil(field.currentEditor(), "precondition")

        model.createCategory(name: "Fremd", parent: nil, symbol: "tag", color: "#7A808A")
        try await wait(for: "the new category is shown") { fields(in: window).contains { $0.stringValue == "Fremd" } }
        try await Task.sleep(for: .milliseconds(300)) // the focus moves an update later
        XCTAssertNotNil(field.currentEditor(), "\(String(describing: window.firstResponder))")
    }

    /// A sync added a category that the reload of the creating call brings along, listed before the new one.
    func testTheCategoryCreatedHereWinsOverOneFromASync() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault), root = try XCTUnwrap(model.categories.first { $0.parentId == nil })
        let old = model.categories.map(\.id)
        let synced = try vault.createCategory(name: "Fremd", parentId: root.id, sfSymbol: "tag", colorHex: "#7A808A")
        let created = try XCTUnwrap(model.createCategory(name: "Eigene", parent: nil, symbol: "tag", color: "#7A808A"))
        let new = model.categories.map(\.id)
        XCTAssertEqual(new.first { !old.contains($0) }, synced, "precondition: the synced one comes first")
        XCTAssertEqual(CategoryManagerEditor.added(old: old, new: new, created: created), created)
        XCTAssertEqual(CategoryManagerEditor.added(old: old, new: new, created: nil), synced)
        XCTAssertNil(CategoryManagerEditor.added(old: new, new: new, created: created))
    }
}
#endif
