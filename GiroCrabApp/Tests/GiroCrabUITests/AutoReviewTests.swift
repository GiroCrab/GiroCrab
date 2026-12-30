import XCTest
import GiroCrabCore
#if os(macOS)
import AppKit
#endif
@testable import GiroCrabUI

/// "Als geprüft markieren": a selected unchecked booking becomes checked
/// immediately, after 1 or 5 seconds, or only by hand (default).
@MainActor
final class AutoReviewTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        AppDefaults.store.removeObject(forKey: AutoReviewDelay.defaultsKey)
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        model.statusFilter = .all
    }

    override func tearDown() async throws {
        AppDefaults.store.removeObject(forKey: AutoReviewDelay.defaultsKey)
        model = nil
    }

    /// Two unchecked bookings of the demo list (made unchecked if needed);
    /// nothing selected yet (the demo selects its first booking on load).
    private func uncheckedBookings() throws -> (Booking, Booking) {
        model.selectedBookingID = nil
        let list = Array(model.visibleBookings.prefix(2))
        XCTAssertEqual(list.count, 2)
        for b in list where b.checked { model.setChecked(false, for: b) }
        let fresh = list.compactMap { b in model.visibleBookings.first { $0.id == b.id } }
        XCTAssertTrue(fresh.allSatisfy { !$0.checked })
        return (fresh[0], fresh[1])
    }

    private func isChecked(_ b: Booking) -> Bool {
        model.visibleBookings.first { $0.id == b.id }?.checked ?? false
    }

    func testDefaultIsManualAndNothingIsMarked() async throws {
        XCTAssertEqual(model.autoReviewDelay, .manual)
        let (a, _) = try uncheckedBookings()
        model.selectedBookingID = a.id
        await model.autoReviewTask?.value
        XCTAssertFalse(isChecked(a))
    }

    func testImmediatelyMarksTheSelectedBooking() async throws {
        model.autoReviewDelay = .immediately
        let (a, _) = try uncheckedBookings()
        model.selectedBookingID = a.id
        await model.autoReviewTask?.value
        XCTAssertTrue(isChecked(a))
    }

    func testMovingOnBeforeTheDelayLeavesTheBookingUnchecked() async throws {
        model.autoReviewDelay = .oneSecond
        let (a, b) = try uncheckedBookings()
        model.selectedBookingID = a.id
        model.selectedBookingID = b.id
        await model.autoReviewTask?.value
        XCTAssertFalse(isChecked(a), "left before the second was over")
        XCTAssertTrue(isChecked(b))
    }

    func testMultipleSelectionIsNeverMarked() async throws {
        model.autoReviewDelay = .immediately
        let (a, b) = try uncheckedBookings()
        model.selectedBookingIDs = [a.id, b.id]
        model.selectedBookingID = a.id
        await model.autoReviewTask?.value
        XCTAssertFalse(isChecked(a))
        XCTAssertFalse(isChecked(b))
    }

    // MARK: view switches (#1808)

    func testViewWithoutBookingListDropsSelectionAndPendingReview() throws {
        model.autoReviewDelay = .fiveSeconds
        let (a, _) = try uncheckedBookings()
        model.selectedBookingID = a.id
        XCTAssertNotNil(model.autoReviewTask)
        model.sidebarSelection = .wealth
        XCTAssertNil(model.selectedBookingID)
        XCTAssertTrue(model.selectedBookingIDs.isEmpty)
        XCTAssertNil(model.autoReviewTask, "the review of a booking nobody sees must not run")
    }

    func testSwitchKeepsWhatTheNewListShowsAndSelectsNothingUnasked() async throws {
        model.sidebarSelection = .allAccounts
        let a = try XCTUnwrap(model.visibleBookings.first)
        let other = try XCTUnwrap(model.visibleBookings.first { $0.accountId != a.accountId })
        model.setChecked(false, for: a)
        model.autoReviewDelay = .immediately
        model.selectedBookingID = a.id
        let pendingReview = try XCTUnwrap(model.autoReviewTask)
        // edited while selected: kept in the inspector although the list may no longer show it
        model.stickyBooking = a
        model.lingeringBookingID = a.id
        // not in the list: no first row (it would be marked as checked), no kept row
        model.sidebarSelection = .account(other.accountId)
        await pendingReview.value
        XCTAssertNil(model.selectedBookingID)
        XCTAssertNil(model.selectedBooking)
        XCTAssertFalse(model.bookings.contains { $0.id == a.id })
        // the destination's first row is the one the old fallback would have marked
        let first = try XCTUnwrap(model.bookings.first)
        model.setChecked(false, for: first)
        await model.autoReviewTask?.value
        XCTAssertFalse(model.bookings.first { $0.id == first.id }?.checked ?? true)
        model.sidebarSelection = .allAccounts
        XCTAssertFalse(isChecked(a), "the review pending for the old selection did not mark it")
        // partly in the list: the visible one stays
        model.autoReviewDelay = .manual
        model.selectedBookingIDs = [a.id, other.id]
        model.selectedBookingID = a.id
        model.sidebarSelection = .account(a.accountId)
        XCTAssertEqual(model.selectedBookingID, a.id)
        XCTAssertEqual(model.selectedBookingIDs, [a.id])
    }

    func testRefreshInTheSameViewStillFallsBackToTheFirstRow() {
        model.sidebarSelection = .allAccounts
        model.selectedBookingID = Int64.max
        model.reloadBookings()
        XCTAssertEqual(model.selectedBookingID, model.bookings.first?.id)
    }

    func testChoiceIsStoredPerDevice() {
        model.autoReviewDelay = .fiveSeconds
        XCTAssertEqual(AppDefaults.store.string(forKey: AutoReviewDelay.defaultsKey), "5s")
        XCTAssertEqual(AutoReviewDelay.stored, .fiveSeconds)
        XCTAssertEqual([AutoReviewDelay.manual, .immediately, .oneSecond, .fiveSeconds].map(\.seconds), [nil, 0, 1, 5])
    }

    #if os(macOS)
    /// A click checks its booking, which leaves „Neue Umsätze“ with the next click; ⌘ and ⇧ check nothing.
    func testSelectingSeveralNewBookingsChecksOnlyThePlainClick() async throws {
        model.autoReviewDelay = .onAccountSwitch
        model.sidebarSelection = .newBookings
        await model.selectionLoadTask?.value
        let list = Array(model.visibleBookings.prefix(4))
        XCTAssertEqual(list.count, 4)
        model.selectBooking(list[0].id, fromListClick: true)
        model.selectBooking(list[1].id, toggle: true, fromListClick: true)
        XCTAssertEqual(model.selectedBookingIDs, [list[1].id])
        model.selectBooking(list[2].id, toggle: true, fromListClick: true)
        XCTAssertEqual(model.selectedBookingIDs, [list[1].id, list[2].id])
        model.selectBooking(list[3].id, extend: true, fromListClick: true)
        XCTAssertEqual(model.selectedBookingIDs, [list[2].id, list[3].id])
        let open = Set(model.visibleBookings.filter { !$0.checked }.map(\.id))
        XCTAssertEqual(list.map { open.contains($0.id) }, [false, true, true, true])
    }

    func testAccountSwitchMarksPreviousAccountAndClickMarksOneBooking() async throws {
        let vault = try XCTUnwrap(model.vault)
        model.sidebarSelection = .allAccounts
        model.period = .all
        let allBookings = try vault.listTransactions(filter: model.currentFilter).transactions
        let byAccount = Dictionary(grouping: allBookings, by: \.accountId)
        let account = try XCTUnwrap(byAccount.values.first { $0.count >= 3 })
        let other = try XCTUnwrap(allBookings.first { $0.accountId != account[0].accountId })
        let third = try XCTUnwrap(allBookings.first { $0.accountId != account[0].accountId && $0.accountId != other.accountId })
        let target = SidebarItem.account(account[0].accountId)
        let next = SidebarItem.account(other.accountId)
        let alreadyChecked = account[0].id
        let unread = account.dropFirst().map(\.id)
        try vault.setCheckedForIds(ids: [alreadyChecked], checked: true)
        try vault.setCheckedForIds(ids: unread + [other.id, third.id], checked: false)
        let unfiltered = model.currentFilter

        func checkedIDs() throws -> Set<Int64> {
            Set(try vault.listTransactions(filter: unfiltered).transactions.filter(\.checked).map(\.id))
        }

        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 160, height: 100),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.makeKeyAndOrderFront(nil)
        defer { window.close() }
        let undo = try XCTUnwrap(model.windowUndoManager)
        undo.groupsByEvent = false
        defer { undo.groupsByEvent = true }

        model.selectFromSidebar(target)
        model.selectFromSidebar(next)
        XCTAssertNil(model.checkedWriteTask, "The default mode must not mark an account")
        XCTAssertTrue(try checkedIDs().isDisjoint(with: unread))

        model.autoReviewDelay = .onAccountSwitch
        XCTAssertEqual(AutoReviewDelay.stored, .onAccountSwitch)
        XCTAssertNil(model.autoReviewDelay.seconds)
        model.sidebarSelection = target
        XCTAssertNil(model.checkedWriteTask, "Programmatic navigation must not mark accounts")
        model.selectFromSidebar(.allAccounts)
        XCTAssertNil(model.checkedWriteTask, "An aggregate selection must not mark accounts")
        model.selectFromSidebar(target)
        await model.selectionLoadTask?.value
        XCTAssertNil(model.checkedWriteTask, "Opening a single account must leave it unread")
        model.selectFromSidebar(target)
        XCTAssertNil(model.checkedWriteTask, "Selecting the same account must not mark it")

        let clicked = try XCTUnwrap(model.visibleBookings.first { unread.contains($0.id) })
        model.selectBooking(clicked.id)
        XCTAssertTrue(try checkedIDs().isDisjoint(with: unread), "Programmatic selection stays unread")
        model.selectBooking(clicked.id, fromListClick: true)
        let remaining = unread.filter { $0 != clicked.id }
        XCTAssertTrue(try checkedIDs().contains(clicked.id))
        XCTAssertTrue(try checkedIDs().isDisjoint(with: remaining))

        model.period = .custom
        model.customPeriodFrom = "2000-01-01"
        model.customPeriodTo = "2000-01-02"
        model.amountFilter = AmountFilter(minCents: Int64.max)

        undo.beginUndoGrouping()
        model.selectFromSidebar(next)
        let write = model.checkedWriteTask
        await write?.value
        undo.endUndoGrouping()
        XCTAssertNotNil(write)
        let checked = try checkedIDs()
        XCTAssertTrue(checked.isSuperset(of: unread + [alreadyChecked]))
        XCTAssertFalse(checked.contains(other.id))
        XCTAssertFalse(checked.contains(third.id))
        XCTAssertTrue(undo.canUndo)
        undo.undo()
        let afterUndo = try checkedIDs()
        XCTAssertTrue(afterUndo.isDisjoint(with: remaining))
        XCTAssertTrue(afterUndo.isSuperset(of: [clicked.id, alreadyChecked]))
        XCTAssertFalse(afterUndo.contains(other.id))

        undo.beginUndoGrouping()
        model.selectFromSidebar(.account(third.accountId))
        await model.checkedWriteTask?.value
        undo.endUndoGrouping()
        let afterNextSwitch = try checkedIDs()
        XCTAssertTrue(afterNextSwitch.contains(other.id), "The next switch marks the account just left")
        XCTAssertFalse(afterNextSwitch.contains(third.id))
        XCTAssertTrue(afterNextSwitch.isDisjoint(with: remaining))
    }
    #endif

    /// Ende with „sofort“ reaches the oldest booking: no row on the way is selected and checked,
    /// whose edit would reload the list and drop the rest still loading (#2372).
    func testEndWithImmediateReviewReachesTheOldestBooking() async throws {
        model.autoReviewDelay = .immediately
        model.selectedBookingID = nil
        var filter = model.currentFilter
        filter.limit = 0
        let oldest = try XCTUnwrap(try XCTUnwrap(model.vault).listTransactions(filter: filter).transactions.last)
        model.appendPageSize = 7
        model.listLimit = 20
        model.reloadBookings()
        // unchecked: selecting the last loaded row on the way would check it
        if let last = model.bookings.last, last.checked { model.setChecked(false, for: last) }
        for _ in 0..<300 where model.isReloadingList { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(model.hasMoreBookings)
        model.moveSelectionToEnd()
        for _ in 0..<300 where model.selectedBookingID != oldest.id { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertEqual(model.selectedBookingID, oldest.id)
        XCTAssertFalse(model.hasMoreBookings)
    }
}
