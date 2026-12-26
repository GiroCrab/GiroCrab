import SwiftUI
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Booking tags in the app model (#228): the rows show a change at once and match the vault.
@MainActor
final class TagsModelTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertNil(model.errorMessage)
        // every demo booking in the list (synchronous: not an interactive change)
        model.period = .all
        XCTAssertFalse(model.bookings.isEmpty)
    }

    override func tearDown() async throws { model = nil }

    private func row(_ id: Int64) throws -> Booking {
        try XCTUnwrap(model.bookings.first { $0.id == id })
    }

    /// Tag names of the booking as the vault has them.
    private func stored(_ id: Int64) throws -> [String] {
        let page = try XCTUnwrap(model.vault).listTransactions(filter: model.currentFilter)
        return try XCTUnwrap(page.transactions.first { $0.id == id }).tags.map(\.name)
    }

    /// Untagged bookings that are not split (a split booking's tags are on its parts, #2773).
    private func untagged(_ n: Int) throws -> [Booking] {
        let found = Array(model.bookings.filter { $0.tags.isEmpty && $0.splitCount == 0 }.prefix(n))
        XCTAssertEqual(found.count, n)
        return found
    }

    func testDemoTagsAreLoadedAndShownOnTheRows() throws {
        XCTAssertEqual(Array(model.tags.map(\.name).prefix(3)), ["Auto", "Urlaub", "Familie"])
        XCTAssertEqual(model.tags.filter { $0.bookingCount == 0 }.count, 2, "two demo tags stay unused")
        XCTAssertTrue(model.bookings.contains { $0.tags.map(\.name) == ["Auto", "Urlaub"] },
                      "the rental car carries two tags, in tag list order")
    }

    func testNewTagGoesOnTheRowsWithoutAReload() throws {
        let picked = try untagged(2)
        model.addTag(named: "  Steuer ", to: picked)
        XCTAssertNil(model.errorMessage)
        let steuer = try XCTUnwrap(model.tags.first { $0.name == "Steuer" })
        XCTAssertEqual(steuer.bookingCount, 2)
        XCTAssertFalse(steuer.colorHex.isEmpty, "a new tag gets a palette colour")
        for b in picked {
            XCTAssertEqual(try row(b.id).tags.map(\.name), ["Steuer"])
            XCTAssertEqual(try stored(b.id), ["Steuer"])
        }
    }

    func testKnownNameIsReusedWhateverTheCase() throws {
        let b = try untagged(1)[0]
        let count = model.tags.count
        model.addTag(named: "auto", to: [b])
        XCTAssertEqual(model.tags.count, count)
        XCTAssertEqual(try row(b.id).tags.map(\.name), ["Auto"])
    }

    func testToggleOnAMixedSelectionGivesItToAllThenTakesItFromAll() throws {
        let auto = try XCTUnwrap(model.tags.first { $0.name == "Auto" })
        let carrier = try XCTUnwrap(model.bookings.first { $0.tags.contains { $0.id == auto.id } })
        let other = try untagged(1)[0]
        let before = auto.bookingCount

        let usage = model.tagUsage(of: [carrier, other])
        XCTAssertEqual(usage.first { $0.tag.id == auto.id }?.all, false)

        model.toggleTag(auto.id, on: [carrier, other])
        XCTAssertTrue(try row(other.id).tags.contains { $0.id == auto.id })
        XCTAssertEqual(model.tags.first { $0.id == auto.id }?.bookingCount, before + 1)

        model.toggleTag(auto.id, on: [try row(carrier.id), try row(other.id)])
        XCTAssertFalse(try row(carrier.id).tags.contains { $0.id == auto.id })
        XCTAssertFalse(try row(other.id).tags.contains { $0.id == auto.id })
        XCTAssertEqual(try stored(other.id), [])
        XCTAssertEqual(model.tags.first { $0.id == auto.id }?.bookingCount, before - 1)
    }

    func testRemoveFromOneBooking() throws {
        let rental = try XCTUnwrap(model.bookings.first { $0.tags.count == 2 })
        let urlaub = try XCTUnwrap(rental.tags.first { $0.name == "Urlaub" })
        model.removeTag(urlaub.id, from: [rental.id])
        XCTAssertEqual(try row(rental.id).tags.map(\.name), ["Auto"])
        XCTAssertEqual(try stored(rental.id), ["Auto"])
    }

    func testEditTagsKeepsAMultipleSelection() throws {
        let picked = try untagged(2)
        model.selectedBookingID = picked[0].id
        model.selectedBookingIDs = Set(picked.map(\.id))
        model.editTags(for: picked[1])
        XCTAssertEqual(model.selectedBookingIDs, Set(picked.map(\.id)))
        XCTAssertEqual(model.pendingTagFocus, picked[1].id)
    }

    /// What Return in the tag field will do: the hint below the field says the same.
    func testEntryIntentMatchesTheCoreNameRules() throws {
        let urlaub = try XCTUnwrap(model.tags.first { $0.name == "Urlaub" })
        let tags = model.tags
        XCTAssertEqual(AppModel.tagEntryIntent("   ", tags: tags, carried: []), .none)
        XCTAssertEqual(AppModel.tagEntryIntent("  Urlaub   2027 ", tags: tags, carried: []), .create("Urlaub 2027"))
        XCTAssertEqual(AppModel.tagEntryIntent("URLAUB", tags: tags, carried: []), .add(urlaub.id, "Urlaub"))
        XCTAssertEqual(AppModel.tagEntryIntent(" urlaub ", tags: tags, carried: [urlaub.id]), .already("Urlaub"))
        // look-alikes: a warning, Return still creates the new name
        let test1 = try XCTUnwrap(model.tag(named: "test-1"))
        let all = model.tags
        for typed in ["test 1", "Test_1", "TEST1", "tést.1"] {
            XCTAssertEqual(AppModel.tagEntryIntent(typed, tags: all, carried: []),
                           .similar(new: AppModel.cleanTagName(typed), existingID: test1.id, existing: "test-1"), typed)
        }
        XCTAssertEqual(AppModel.tagEntryIntent("test 2", tags: all, carried: []), .create("test 2"))
        XCTAssertEqual(AppModel.tagEntryIntent("Urlaub 2026", tags: all, carried: []), .create("Urlaub 2026"))
        XCTAssertEqual(AppModel.tagEntryIntent("Test-1", tags: all, carried: []), .add(test1.id, "test-1"),
                       "the same name (case aside) is the tag itself, not a look-alike")
        let limit = String(repeating: "ä", count: AppModel.maxTagNameLength)
        XCTAssertEqual(AppModel.tagEntryIntent(limit, tags: tags, carried: []), .create(limit))
        XCTAssertEqual(AppModel.tagEntryIntent(limit + "x", tags: tags, carried: []), .tooLong)
    }

    /// The Swift length check agrees with the core: 64 characters are accepted, 65 are not.
    func testLengthLimitIsTheCoresLimit() throws {
        let vault = try XCTUnwrap(model.vault)
        XCTAssertNoThrow(try vault.createTag(name: String(repeating: "é", count: AppModel.maxTagNameLength), colorHex: ""))
        XCTAssertThrowsError(try vault.createTag(name: String(repeating: "é", count: AppModel.maxTagNameLength + 1), colorHex: ""))
    }

    /// The expanded row (compact density, #542) lists the tags, hidden like personal data.
    func testInlineDetailsListTheTags() throws {
        let rental = try XCTUnwrap(model.bookings.first { $0.tags.count == 2 })
        let field = try XCTUnwrap(BookingInlineDetails.fields(for: rental).first { $0.id == "tags" })
        XCTAssertEqual(field.value, "Auto, Urlaub")
        XCTAssertEqual(field.redaction, .personal)
        let plain = try untagged(1)[0]
        XCTAssertNil(BookingInlineDetails.fields(for: plain).first { $0.id == "tags" })
    }

    // MARK: Split bookings (#2773): their tags are on their parts

    private func splitRow() throws -> Booking {
        try XCTUnwrap(model.bookings.first { $0.splitCount > 1 && $0.parts.count == Int($0.splitCount) })
    }

    func testWholeBookingChangesLeaveASplitBookingAloneAndSaySo() throws {
        let split = try splitRow()
        let plain = try untagged(1)[0]
        let auto = try XCTUnwrap(model.tags.first { $0.name == "Auto" })
        model.addTag(auto.id, to: [split.id, plain.id])
        XCTAssertNil(model.errorMessage)
        XCTAssertEqual(model.toast, AppModel.splitSkippedNotice(skipped: 1, total: 2))
        XCTAssertFalse(try row(split.id).tags.contains { $0.id == auto.id })
        XCTAssertTrue(try row(plain.id).tags.contains { $0.id == auto.id })

        // only the split booking: the core changes nothing, no alert
        model.toast = nil
        model.toggleTag(auto.id, on: [try row(split.id)])
        XCTAssertNil(model.errorMessage)
        XCTAssertEqual(model.toast, AppModel.splitSkippedNotice(skipped: 1, total: 1))
        XCTAssertFalse(try stored(split.id).contains("Auto"))
    }

    /// The menu's tick and what a click does come from the bookings that can take a tag: the split
    /// booking stays in the request (notice), but no longer turns every click into "add" again.
    func testToggleWithASplitBookingInTheSelectionAddsThenRemoves() throws {
        let split = try splitRow()
        let plain = try untagged(1)[0]
        let auto = try XCTUnwrap(model.tags.first { $0.name == "Auto" })
        XCTAssertFalse(split.tags.contains { $0.id == auto.id })
        let notice = AppModel.splitSkippedNotice(skipped: 1, total: 2)

        model.toggleTag(auto.id, on: [split, plain])
        XCTAssertEqual(try stored(plain.id), ["Auto"])
        XCTAssertEqual(model.toast, notice)

        model.toast = nil
        model.toggleTag(auto.id, on: [try row(split.id), try row(plain.id)])
        XCTAssertEqual(try stored(plain.id), [], "the second click takes the tag off again")
        XCTAssertEqual(model.toast, notice)
    }

    /// Nothing but split bookings: the tick says what the rows show, a click changes nothing.
    func testOnlySplitBookingsShowTheTagsOfTheirParts() throws {
        let split = try splitRow()
        let auto = try XCTUnwrap(model.tags.first { $0.name == "Auto" })
        XCTAssertFalse(AppModel.carriesTag(auto.id, []))
        XCTAssertFalse(AppModel.carriesTag(auto.id, [split]))
        model.addPartTag(named: "Auto", to: split.parts[0], of: split)
        let tagged = try row(split.id)
        XCTAssertTrue(AppModel.carriesTag(auto.id, [tagged]))

        model.toggleTag(auto.id, on: [tagged])
        XCTAssertEqual(model.toast, AppModel.splitSkippedNotice(skipped: 1, total: 1))
        XCTAssertTrue(try stored(split.id).contains("Auto"), "the part keeps its tag")
    }

    /// The inspector card of the selection says the same as the menu.
    func testUsageOfASelectionLeavesSplitBookingsOut() throws {
        let split = try splitRow()
        let plain = try untagged(1)[0]
        let auto = try XCTUnwrap(model.tags.first { $0.name == "Auto" })
        model.addTag(auto.id, to: [plain.id])
        let usage = model.tagUsage(of: [split, try row(plain.id)])
        XCTAssertEqual(usage.first { $0.tag.id == auto.id }?.all, true)
    }

    /// Nothing was tagged: the toast has no success checkmark, and it names nobody, so
    /// hidden personal data leaves it readable.
    func testTheSkippedSplitToastIsANoticeAndStaysReadableWhenRedacted() throws {
        let split = try splitRow()
        let auto = try XCTUnwrap(model.tags.first { $0.name == "Auto" })
        model.addTag(auto.id, to: [split.id])
        let toast = try XCTUnwrap(model.toast)
        XCTAssertEqual(model.toastSymbol, "info.circle.fill")
        XCTAssertEqual(ToastText.shown(toast, hiding: model.toastHiding, redaction: .personal), toast)

        model.toast = "Gespeichert"
        XCTAssertEqual(model.toastSymbol, "checkmark.circle.fill", "the next toast is a success again")
    }

    func testAPartTagShowsOnThatPartAndOnTheBooking() throws {
        let split = try splitRow()
        let part = split.parts[0]
        model.addPartTag(named: "Steuer", to: part, of: split)
        XCTAssertNil(model.errorMessage)
        let tagged = try row(split.id)
        XCTAssertEqual(tagged.parts.first { $0.uuid == part.uuid }?.tags.contains { $0.name == "Steuer" }, true)
        XCTAssertFalse(tagged.parts.contains { $0.uuid != part.uuid && $0.tags.contains { $0.name == "Steuer" } })
        XCTAssertTrue(tagged.tags.contains { $0.name == "Steuer" }, "the booking shows the tags of its parts")
        XCTAssertTrue(try stored(split.id).contains("Steuer"))

        let steuer = try XCTUnwrap(model.tags.first { $0.name == "Steuer" })
        let taggedPart = try XCTUnwrap(tagged.parts.first { $0.uuid == part.uuid })
        model.removePartTag(steuer.id, from: taggedPart, of: tagged)
        XCTAssertFalse(try row(split.id).tags.contains { $0.name == "Steuer" })
        XCTAssertFalse(try stored(split.id).contains("Steuer"))
    }

    #if os(macOS)
    /// Submenus of a booking row that list names have no submenu while those names are hidden.
    func testMenusWithNamesHaveNoSubmenuWhileTheNamesAreHidden() throws {
        let b = try untagged(1)[0]
        XCTAssertFalse(model.offlineAccounts.filter { $0.id != b.accountId }.isEmpty)
        for menu in [AnyView(TagsMenu(model: model, booking: b)), AnyView(OfflineBookingMenu(model: model, booking: b))] {
            XCTAssertTrue(hasMenu(menu, []))
            XCTAssertTrue(hasMenu(menu, .amounts))
            XCTAssertFalse(hasMenu(menu, PrivacyMode.defaultScope.redaction))
        }
    }

    private func hasMenu(_ view: AnyView, _ hidden: ReportRedaction) -> Bool {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 300, height: 60), styleMask: .borderless,
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: view.environment(\.reportRedaction, hidden).frame(width: 300, height: 60))
        window.layoutIfNeeded()
        defer { window.close() }
        func popUp(_ v: NSView) -> Bool { v is NSPopUpButton || v.subviews.contains(where: popUp) }
        return window.contentView.map(popUp) ?? false
    }

    /// Runs `body` with the undo manager of a window; `step` makes one undo step.
    private func withUndo(_ body: (UndoManager, _ step: (() throws -> Void) throws -> Void) throws -> Void) throws {
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 160, height: 100),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.makeKeyAndOrderFront(nil)
        defer { window.close() }
        let undo = try XCTUnwrap(model.windowUndoManager)
        undo.removeAllActions()
        undo.groupsByEvent = false
        defer { undo.groupsByEvent = true; undo.removeAllActions() }
        try body(undo) { change in
            undo.beginUndoGrouping()
            defer { undo.endUndoGrouping() }
            try change()
        }
    }

    func testUndoAndRedoOfAPartTag() throws {
        let split = try splitRow()
        try withUndo { undo, step in
            try step { model.addPartTag(named: "Auto", to: split.parts[0], of: split) }
            XCTAssertTrue(try stored(split.id).contains("Auto"))
            undo.undo()
            XCTAssertFalse(try stored(split.id).contains("Auto"))
            undo.redo()
            XCTAssertTrue(try stored(split.id).contains("Auto"))

            let auto = try XCTUnwrap(model.tags.first { $0.name == "Auto" })
            try step { model.removePartTag(auto.id, from: split.parts[0], of: split) }
            XCTAssertFalse(try stored(split.id).contains("Auto"))
            undo.undo()
            XCTAssertTrue(try stored(split.id).contains("Auto"))
            XCTAssertTrue(try row(split.id).parts[0].tags.contains { $0.name == "Auto" })
        }
        XCTAssertNil(model.errorMessage)
    }

    /// Undo takes back its own tag only: the tag it was merged into in „Tags verwalten“ stays.
    func testUndoOfAPartTagKeepsTheTagItWasMergedInto() throws {
        try checkUndoAfterMerge {}
    }

    func testUndoOfAPartTagKeepsTheMergedTagWhenTheListNoLongerShowsTheBooking() throws {
        try checkUndoAfterMerge {
            model.searchText = "gibt es nicht"
            model.reloadBookings()
            XCTAssertTrue(model.bookings.isEmpty)
        }
    }

    private func checkUndoAfterMerge(_ beforeUndo: () -> Void) throws {
        let split = try splitRow()
        let target = try XCTUnwrap(model.tags.first { $0.name == "Auto" })
        try withUndo { undo, step in
            try step { model.addPartTag(named: "Quelle", to: split.parts[0], of: split) }
            let source = try XCTUnwrap(model.tags.first { $0.name == "Quelle" })
            model.mergeTags([source.id], into: target.id)
            XCTAssertTrue(try stored(split.id).contains("Auto"))
            beforeUndo()
            undo.undo()
        }
        XCTAssertNil(model.errorMessage)
        let booking = try XCTUnwrap(model.vault).listBookingsByIds(ids: [split.id]).first
        XCTAssertEqual(booking?.parts[0].tags.contains { $0.name == "Auto" }, true)
    }
    #endif

    func testNoNewTagWhenEveryTargetIsSplit() throws {
        let split = try splitRow()
        let count = model.tags.count
        model.addTag(named: "Nur Teile", to: [split])
        XCTAssertEqual(model.tags.count, count, "no tag that nothing would carry")
        XCTAssertEqual(model.toast, AppModel.splitSkippedNotice(skipped: 1, total: 1))
    }

    func testATypedNewTagReachesTheOthersOfAMixedSelection() throws {
        let split = try splitRow()
        let plain = try untagged(1)[0]
        model.addTag(named: " Ausflug ", to: [split, plain])
        XCTAssertNil(model.errorMessage)
        XCTAssertEqual(model.toast, AppModel.splitSkippedNotice(skipped: 1, total: 2))
        XCTAssertTrue(model.tags.contains { $0.name == "Ausflug" })
        XCTAssertTrue(try row(plain.id).tags.contains { $0.name == "Ausflug" }, "the row shows the new tag at once")
        XCTAssertFalse(try stored(split.id).contains("Ausflug"))
    }

}
