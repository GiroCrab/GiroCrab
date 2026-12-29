#if os(macOS)
import AppKit
import SwiftUI
#endif
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Einstellungen › Händler (#1373): a change reaches the booking list in the background; what
/// counts as consumption or investment and the recurring series stay as they were.
@MainActor
final class MerchantRecognitionTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertNil(model.errorMessage)
    }

    override func tearDown() async throws { model = nil }

    /// Waits for the background reload to publish bookings that pass `done`.
    private func awaitBookings(_ done: ([Booking]) -> Bool,
                               file: StaticString = #filePath, line: UInt = #line) async throws {
        for _ in 0..<2500 {
            if done(model.bookings) { return }
            try await Task.sleep(for: .milliseconds(2))
        }
        XCTFail("the background reload did not publish the changed merchants", file: file, line: line)
    }

    /// A demo booking of a bundled supermarket or streaming brand.
    private func brandBooking() throws -> Booking {
        try XCTUnwrap(model.bookings.first { ["rewe", "lidl", "edeka", "netflix"].contains($0.merchant.key) })
    }

    func testRecognitionOffShowsTheCounterpartyAndKeepsTheAnalysis() async throws {
        let brand = try brandBooking()
        let consumption = model.selectionFlow?.consumption
        XCTAssertTrue(model.merchantRecognitionEnabled)

        let revision = model.merchantSettingsRevision
        try await model.setMerchantRecognitionEnabled(false)
        XCTAssertFalse(model.merchantRecognitionEnabled, "the inspector hides the logo domain at once")
        XCTAssertGreaterThan(model.merchantSettingsRevision, revision, "the settings list reads again")
        try await awaitBookings { $0.allSatisfy { !$0.merchant.known } }
        let off = try XCTUnwrap(model.bookings.first { $0.id == brand.id })
        XCTAssertTrue(off.merchant.key.hasPrefix("x:"), off.merchant.key)
        XCTAssertTrue(off.merchant.svgPath.isEmpty)
        XCTAssertTrue(off.merchant.domainCandidates.isEmpty)
        XCTAssertNil(off.merchantDomain)
        XCTAssertEqual(off.flow, brand.flow)
        XCTAssertEqual(off.recurrenceKey, brand.recurrenceKey)
        XCTAssertEqual(model.selectionFlow?.consumption, consumption)
        XCTAssertNil(model.errorMessage)

        try await model.setMerchantRecognitionEnabled(true)
        XCTAssertTrue(model.merchantRecognitionEnabled)
        try await awaitBookings { $0.contains { $0.id == brand.id && $0.merchant.key == brand.merchant.key } }
    }

    func testACopyReplacesTheOriginalAndDeletingItBringsTheOriginalBack() async throws {
        let brand = try brandBooking()
        let before = try await model.merchantRecognition()
        let original = try XCTUnwrap(before?.builtin.first { $0.key == brand.merchant.key })
        XCTAssertTrue(original.enabled)

        try await model.saveCustomMerchant(uuid: nil, name: "Eckladen", needles: original.needles, basedOn: original.key)
        try await awaitBookings { $0.contains { $0.id == brand.id && $0.merchantName == "Eckladen" } }
        let shown = try XCTUnwrap(model.bookings.first { $0.id == brand.id })
        XCTAssertTrue(shown.merchant.key.hasPrefix("u:"), shown.merchant.key)
        XCTAssertEqual(shown.merchant.svgPath, brand.merchant.svgPath, "the copy keeps the logo")
        XCTAssertEqual(shown.merchant.colorHex, brand.merchant.colorHex)
        XCTAssertEqual(shown.flow, brand.flow)
        XCTAssertEqual(shown.recurrenceKey, brand.recurrenceKey)
        let loaded = try await model.merchantRecognition()
        let after = try XCTUnwrap(loaded)
        let replaced = try XCTUnwrap(after.builtin.first { $0.key == original.key })
        XCTAssertTrue(replaced.replaced, "the copy replaces the original")
        XCTAssertTrue(replaced.enabled, "without touching its switch")
        let copy = try XCTUnwrap(after.custom.first)
        XCTAssertEqual(copy.basedOn, original.key)
        XCTAssertEqual(copy.merchant.key, shown.merchant.key)

        try await model.deleteCustomMerchant(copy.uuid)
        try await awaitBookings { $0.contains { $0.id == brand.id && $0.merchant.key == brand.merchant.key } }
        let reloaded = try await model.merchantRecognition()
        let restored = try XCTUnwrap(reloaded)
        XCTAssertEqual(restored.builtin.first { $0.key == original.key }?.replaced, false)
        XCTAssertEqual(restored.builtin.first { $0.key == original.key }?.enabled, true)
        XCTAssertTrue(restored.custom.isEmpty)
        XCTAssertNil(model.errorMessage)
    }

    func testSwitchingABundledMerchantOffAndOn() async throws {
        let brand = try brandBooking()
        try await model.setBuiltinMerchantEnabled(brand.merchant.key, false)
        try await awaitBookings { $0.contains { $0.id == brand.id && $0.merchant.key != brand.merchant.key } }
        let off = try await model.merchantRecognition()
        XCTAssertEqual(off?.builtin.first { $0.key == brand.merchant.key }?.enabled, false)
        try await model.setBuiltinMerchantEnabled(brand.merchant.key, true)
        try await awaitBookings { $0.contains { $0.id == brand.id && $0.merchant.key == brand.merchant.key } }
    }

    /// The editor shows the core's message itself: no alert, nothing stored.
    func testAnInvalidMerchantThrowsWithoutAnAlert() async throws {
        do {
            try await model.saveCustomMerchant(uuid: nil, name: "  ", needles: ["muster"], basedOn: nil)
            XCTFail("a merchant without a name was stored")
        } catch {}
        do {
            try await model.saveCustomMerchant(uuid: nil, name: "Laden", needles: ["- / *"], basedOn: nil)
            XCTFail("a merchant without a usable search word was stored")
        } catch {}
        XCTAssertNil(model.errorMessage)
        let stored = try await model.merchantRecognition()
        XCTAssertEqual(stored?.custom.isEmpty, true)
    }

    /// The settings pane shows the message itself: an alert of the main window would hide
    /// behind the Settings window.
    func testAFailedSwitchThrowsWithoutAnAlert() async throws {
        do {
            try await model.setBuiltinMerchantEnabled("gibt-es-nicht", false)
            XCTFail("an unknown merchant was switched")
        } catch {}
        XCTAssertNil(model.errorMessage)
    }

    /// A merchant filter that names nobody after a change (a copy has its own key, the
    /// recognition off gives `x:` keys) is left; one that still names bookings stays.
    func testAChangeLeavesAMerchantFilterThatNamesNobody() async throws {
        let brand = try brandBooking()
        let other = try XCTUnwrap(model.bookings.first { $0.merchant.known && $0.merchant.key != brand.merchant.key })
        model.focusMerchant(of: brand)
        XCTAssertEqual(model.merchantFocus?.key, brand.merchant.key)
        try await model.setBuiltinMerchantEnabled(other.merchant.key, false)
        try await awaitBookings { _ in model.selectionLoadTask == nil }
        XCTAssertEqual(model.merchantFocus?.key, brand.merchant.key, "its merchant is still there")
        try await model.setMerchantRecognitionEnabled(false)
        for _ in 0..<2500 where model.merchantFocus != nil { try await Task.sleep(for: .milliseconds(2)) }
        XCTAssertNil(model.merchantFocus)
    }

    /// The booking search finds the name the user gave a merchant (it is in no booking text).
    func testTheSearchFindsAnOwnMerchantName() async throws {
        let brand = try brandBooking()
        let loaded = try await model.merchantRecognition()
        let original = try XCTUnwrap(loaded?.builtin.first { $0.key == brand.merchant.key })
        try await model.saveCustomMerchant(uuid: nil, name: "Supermarkt Ecke", needles: original.needles, basedOn: original.key)
        let vault = try XCTUnwrap(model.vault)
        let found = try vault.listTransactions(filter: BookingFilter(
            accountIds: [], categoryId: nil, includeSubcategories: true, uncategorizedOnly: false,
            search: "Supermarkt Ecke", dateFrom: nil, dateTo: nil, limit: 0, offset: 0,
            scope: .all, merchantKey: nil, direction: .all, checked: nil, wholeDays: false
        )).transactions
        XCTAssertTrue(found.contains { $0.id == brand.id })
        XCTAssertTrue(found.allSatisfy { $0.merchantName == "Supermarkt Ecke" })
    }

    /// Quick toggles reach the vault in the order they were made.
    func testQuickTogglesKeepTheirOrder() async throws {
        let key = try brandBooking().merchant.key
        // each call queues its write before its first suspension, in call order
        let first = Task { try await model.setBuiltinMerchantEnabled(key, false) }
        let second = Task { try await model.setBuiltinMerchantEnabled(key, true) }
        let third = Task { try await model.setBuiltinMerchantEnabled(key, false) }
        for task in [first, second, third] { try await task.value }
        let loaded = try await model.merchantRecognition()
        XCTAssertEqual(loaded?.builtin.first { $0.key == key }?.enabled, false)
    }

    func testSearchWordsAreSplitAtCommasAndLineBreaks() {
        XCTAssertEqual(AppModel.merchantNeedles(" muster gmbh, muster shop;\nmuster-laden ,, "),
                       ["muster gmbh", "muster shop", "muster-laden"])
        XCTAssertEqual(AppModel.merchantNeedles(AppModel.merchantNeedlesText(["a b", "c"])), ["a b", "c"])
        XCTAssertEqual(AppModel.merchantNeedles(" , \n"), [])
    }

    #if os(macOS)
    /// The list knows all merchants from the start (scroll bar, VoiceOver, arrow keys) but builds only
    /// the rows in view: building all of them blocked the window for seconds.
    func testTheListHoldsAllMerchantsAndBuildsOnlyTheRowsInView() async throws {
        let loaded = try await model.merchantRecognition()
        let merchants = try XCTUnwrap(loaded).builtin.count
        XCTAssertGreaterThan(merchants, 200)
        for size in AppTextSize.allCases {
            let (window, content, table) = try await openSettings(size)
            defer { window.orderOut(nil) }
            XCTAssertLessThan(all(NSSwitch.self, in: content).count, 60)
            // one more row holds the headings and „Eigenen Händler hinzufügen …“
            XCTAssertEqual(table.numberOfRows, merchants + 1)

            // the scroll bar is right from the start: a row never built counts as much as one in view
            XCTAssertEqual(table.rect(ofRow: 200).height, table.rect(ofRow: 3).height, accuracy: 0.5, "\(size)")
        }
    }

    /// The scroll bar stays right and the list stays where it is when its rows change while it is scrolled
    /// down, with both headings out of view: a search and back, new own merchants.
    func testTheListKeepsItsLengthAndPositionWhenItsRowsChangeWhileScrolledDown() async throws {
        let (window, content, table) = try await openSettings(.standard)
        defer { window.orderOut(nil) }
        let (rows, height) = (table.numberOfRows, table.frame.height)
        func position() -> CGFloat { table.enclosingScrollView?.contentView.bounds.minY ?? -1 }
        func settle(_ done: (Int) -> Bool) async throws {
            for _ in 0..<300 where !done(table.numberOfRows) { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertTrue(done(table.numberOfRows))
            try await Task.sleep(for: .milliseconds(400))
        }

        table.scrollRowToVisible(150)
        try await Task.sleep(for: .milliseconds(400))
        let resting = position()
        XCTAssertGreaterThan(resting, 5000)
        let search = try XCTUnwrap(all(NSTextField.self, in: content).first { $0.isEditable })
        for text in ["e", ""] {
            window.makeFirstResponder(search)
            let editor = try XCTUnwrap(search.currentEditor() as? NSTextView)
            editor.selectAll(nil)
            editor.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
            try await settle { text.isEmpty ? $0 == rows : $0 < rows }
        }
        XCTAssertEqual(table.frame.height, height, accuracy: height / 100, "after a search")
        XCTAssertEqual(position(), resting, accuracy: 65, "after a search") // one row

        for i in 0..<5 { try await model.saveCustomMerchant(uuid: nil, name: "Eigen \(i)", needles: ["eigen\(i)"], basedOn: nil) }
        try await settle { $0 == rows + 5 }
        XCTAssertEqual(table.frame.height, height + 5 * 65, accuracy: height / 100, "own merchants added above the rows in view")
        XCTAssertEqual(position(), resting, accuracy: 65, "after own merchants were added") // one row
    }

    /// A domain typed but not saved stays while its row is scrolled out of view or another settings tab shows,
    /// for own and bundled merchants. Another vault has the same bundled merchants and starts without it.
    func testAnUnsavedDomainSurvivesScrollingAndTabsButNotAnotherVault() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--fresh-vault"], environment: [:]))
        try await model.saveCustomMerchant(uuid: nil, name: "Eigen", needles: ["eigen"], basedOn: nil)
        model.settingsTab = .merchants
        let (window, content, _) = try await openSettings(.standard, SettingsView())
        defer { window.orderOut(nil) }
        func list() -> NSTableView? { all(NSTableView.self, in: content).first { $0.numberOfRows > 100 } }
        func show(_ tab: SettingsTab) async throws {
            model.settingsTab = tab
            for _ in 0..<500 where (list() != nil) != (tab == .merchants) { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertEqual(list() != nil, tab == .merchants)
            try await Task.sleep(for: .milliseconds(500)) // the rows and the task of the pane
        }
        func drafts() -> [String] {
            list().map { all(NSTextField.self, in: $0) }?.filter(\.isEditable).map(\.stringValue) ?? ["no list"]
        }
        try await show(.merchants)
        let table = try XCTUnwrap(list())
        for (row, text) in [(0, "eigen.example"), (3, "eingebaut.example")] {
            try await editDomain(inRow: row, of: table)
            let field = try XCTUnwrap(all(NSTextField.self, in: table).first { $0.isEditable && $0.stringValue != "eigen.example" })
            window.makeFirstResponder(field)
            try await Task.sleep(for: .milliseconds(200)) // SwiftUI follows the focus and the text in later passes
            let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
            editor.selectAll(nil)
            editor.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
            try await Task.sleep(for: .milliseconds(200))
            window.makeFirstResponder(table)
            try await Task.sleep(for: .milliseconds(100))
        }
        XCTAssertEqual(Set(drafts()), ["eigen.example", "eingebaut.example"])

        table.scrollRowToVisible(200)
        for _ in 0..<300 where !drafts().isEmpty { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(drafts(), [], "the rows are gone")
        table.scrollRowToVisible(0)
        for _ in 0..<300 where drafts().count < 2 { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(Set(drafts()), ["eigen.example", "eingebaut.example"])

        try await show(.general)
        try await show(.merchants)
        XCTAssertEqual(Set(drafts()), ["eigen.example", "eingebaut.example"], "another settings tab")

        try await show(.general)
        model.showDemo()
        try await show(.merchants)
        XCTAssertTrue(model.isDemo)
        XCTAssertEqual(drafts(), [], "another vault")
        XCTAssertGreaterThan(all(NSSwitch.self, in: content).count, 2)
    }

    /// The detail pane keeps its views from booking to booking: a domain typed for one merchant must not
    /// be there for the next one, whose logo it would set.
    func testAnUnsavedDomainInTheDetailPaneGoesWithItsMerchant() async throws {
        struct Pane: View {
            @Environment(AppModel.self) private var model
            var body: some View {
                if let booking = model.selectedBooking {
                    InspectorSectionCard(section: .receipt, booking: booking, standardLayout: true)
                }
            }
        }
        let first = try brandBooking()
        let same = try XCTUnwrap(model.bookings.first { $0.merchant.key == first.merchant.key && $0.id != first.id })
        let other = try XCTUnwrap(model.bookings.first { $0.merchant.key != first.merchant.key && !$0.merchant.domain.isEmpty })
        model.selectBooking(first.id)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 350, height: 500), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        window.orderFront(nil)
        defer { window.orderOut(nil) }
        let content = NSHostingView(rootView: Pane().environment(model))
        window.contentView = content
        func drafts() -> [String] { all(NSTextField.self, in: content).filter(\.isEditable).map(\.stringValue) }
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(drafts(), [])
        // the pencil is the button that opens a text field
        for button in all(NSButton.self, in: content) where drafts().isEmpty {
            button.performClick(nil)
            try await Task.sleep(for: .milliseconds(200))
        }
        XCTAssertEqual(drafts(), [first.merchant.domain])

        model.selectBooking(same.id)
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(drafts(), [first.merchant.domain], "another booking of the same merchant")
        model.selectBooking(other.id)
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertEqual(drafts(), [], "another merchant")
    }

    /// Presses the pencil next to the domain, the lowest button of the row.
    private func editDomain(inRow row: Int, of table: NSTableView) async throws {
        let buttons = all(NSButton.self, in: try XCTUnwrap(table.rowView(atRow: row, makeIfNecessary: false)))
        let pencil = try XCTUnwrap(buttons.max { $0.convert($0.bounds, to: table).midY < $1.convert($1.bounds, to: table).midY })
        pencil.performClick(nil)
        try await Task.sleep(for: .milliseconds(200))
    }

    /// The heading above the own merchants stands in the row of the first one, but the menu is the merchant's.
    func testOnlyAMerchantHasTheContextMenuNotTheHeadings() async throws {
        for name in ["Eigen 0", "Eigen 1"] {
            try await model.saveCustomMerchant(uuid: nil, name: name, needles: [name], basedOn: nil)
        }
        for size in AppTextSize.allCases {
            let (window, _, table) = try await openSettings(size)
            defer { window.orderOut(nil) }
            let first = table.rect(ofRow: 0), second = table.rect(ofRow: 1), headings = table.rect(ofRow: 2)
            let (top, bottom) = (first.maxY - second.height, headings.maxY)
            for flags in [NSEvent.ModifierFlags(), .control] {
                for (y, items) in [(first.minY + 3, 0), (top - 14, 0), (top + 20, 2), (first.maxY - 10, 2), (second.midY, 2),
                                   (headings.minY + 15, 0), (bottom - 15, 0)] {
                    for x in [first.minX + 40, first.midX] {
                        let shown = try menuItems(at: NSPoint(x: x, y: y), flags, in: table)
                        XCTAssertEqual(shown, items, "\(size) \(flags) x \(x) y \(y)")
                    }
                }
            }
        }
    }

    /// How many items the menu of a right click (or a control click) has; 0 without a menu.
    private func menuItems(at point: NSPoint, _ flags: NSEvent.ModifierFlags, in table: NSTableView) throws -> Int {
        nonisolated(unsafe) var items = 0
        let observer = NotificationCenter.default.addObserver(forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil) { note in
            MainActor.assumeIsolated {
                guard let menu = note.object as? NSMenu else { return }
                items = menu.items.count
                RunLoop.main.perform(inModes: [.eventTracking, .common]) { menu.cancelTrackingWithoutAnimation() }
            }
        }
        defer { NotificationCenter.default.removeObserver(observer) }
        try send(flags.isEmpty ? .rightMouseDown : .leftMouseDown, flags, at: point, in: table)
        try send(flags.isEmpty ? .rightMouseUp : .leftMouseUp, flags, at: point, in: table)
        return items
    }

    /// Through the event queue: SwiftUI and the list read `NSApp.currentEvent`.
    private func send(_ type: NSEvent.EventType, _ flags: NSEvent.ModifierFlags = [], at point: NSPoint, in table: NSTableView) throws {
        let event = try XCTUnwrap(NSEvent.mouseEvent(
            with: type, location: table.convert(point, to: nil), modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: XCTUnwrap(table.window).windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
        NSApp.postEvent(event, atStart: true)
        let next = NSApp.nextEvent(matching: NSEvent.EventTypeMask(rawValue: 1 << type.rawValue), until: .distantPast, inMode: .default, dequeue: true)
        NSApp.sendEvent(try XCTUnwrap(next))
    }

    private func openSettings(_ size: AppTextSize, _ view: some View = MerchantRecognitionSettings()) async throws -> (NSWindow, NSView, NSTableView) {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 680, height: 640),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        window.orderFront(nil)
        let content = NSHostingView(rootView: view.appTextSize(size).environment(model))
        window.contentView = content
        for _ in 0..<500 where all(NSSwitch.self, in: content).count < 3 { // the master switch and the first rows
            try await Task.sleep(for: .milliseconds(10))
        }
        try await Task.sleep(for: .milliseconds(200))
        return (window, content, try XCTUnwrap(all(NSTableView.self, in: content).first))
    }

    private func all<V: NSView>(_ type: V.Type, in view: NSView) -> [V] {
        (view as? V).map { [$0] } ?? view.subviews.flatMap { all(type, in: $0) }
    }
    #endif

    func testTheLogoSettingsOpenOnTheAppearanceTab() {
        // The old demo route still reaches the shared logo provider (docs/LOGOS_UI.md).
        XCTAssertEqual(SettingsTab(demoName: "merchants"), .merchants)
        XCTAssertEqual(SettingsTab(demoName: "appearance"), .appearance)
        XCTAssertEqual(SettingsTab(demoName: "logos"), .appearance)
    }
}
