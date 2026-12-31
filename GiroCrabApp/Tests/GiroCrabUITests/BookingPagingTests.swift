import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The list loads one page (whole days) and appends further pages in the background.
@MainActor
final class BookingPagingTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertNil(model.errorMessage)
    }

    override func tearDown() async throws { model = nil }

    /// Everything matching the current filter, as the core orders it.
    private func allMatching() throws -> [Booking] {
        var filter = model.currentFilter
        filter.limit = 0
        return try XCTUnwrap(model.vault).listTransactions(filter: filter).transactions
    }

    private func loadFirstPage(of size: UInt32) {
        model.appendPageSize = 7
        model.listLimit = size
        model.reloadBookings()
    }

    private func awaitCount(above count: Int) async throws {
        for _ in 0..<300 {
            if model.bookings.count > count, !model.isLoadingMoreBookings { return }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("The next page did not arrive")
    }

    func testFirstPageEndsOnAWholeDay() throws {
        let all = try allMatching()
        XCTAssertGreaterThan(all.count, 40)
        loadFirstPage(of: 20)
        XCTAssertGreaterThanOrEqual(model.bookings.count, 20)
        XCTAssertLessThan(model.bookings.count, all.count)
        XCTAssertEqual(model.bookings.map(\.id), Array(all.prefix(model.bookings.count)).map(\.id))
        XCTAssertNotEqual(all[model.bookings.count].bookingDate, model.bookings.last?.bookingDate, "a day is never split")
        XCTAssertTrue(model.hasMoreBookings)
        XCTAssertEqual(model.bookingCountLabel, all.count)
        // each day card sums the whole day
        for day in model.dayGroups {
            XCTAssertEqual(day.sum, all.filter { $0.bookingDate == day.date }.reduce(0) { $0 + $1.amountCents }, day.date)
        }
    }

    func testLoadMoreAppendsPagesUntilEverythingIsLoaded() async throws {
        let all = try allMatching()
        loadFirstPage(of: 20)
        var rounds = 0
        while model.hasMoreBookings {
            let before = model.bookings.count
            model.loadMoreBookings()
            XCTAssertTrue(model.isLoadingMoreBookings)
            XCTAssertEqual(model.bookings.count, before, "the page arrives in the background")
            try await awaitCount(above: before)
            XCTAssertEqual(model.listLimit, UInt32(model.bookings.count))
            rounds += 1
            XCTAssertLessThan(rounds, 100)
        }
        XCTAssertGreaterThan(rounds, 1, "several pages were appended")
        XCTAssertEqual(model.bookings.map(\.id), all.map(\.id), "same order, nothing twice, nothing missing")
        XCTAssertEqual(model.dayGroups.flatMap { $0.bookings.map(\.id) }, all.map(\.id))
        model.loadMoreBookings()
        XCTAssertFalse(model.isLoadingMoreBookings, "nothing left to load")
    }

    /// A row near the end of the loaded rows starts the next page before the footer comes into
    /// view, so scrolling on does not stop at the page boundary (#2372).
    func testARowNearTheEndFetchesTheNextPage() async throws {
        loadFirstPage(of: 20)
        let loaded = model.bookings.count
        // a page of 7: the last third of it, 2 rows, starts the next one
        model.bookingRowAppeared(loaded - 4)
        XCTAssertFalse(model.isLoadingMoreBookings, "not near the end yet")
        model.bookingRowAppeared(loaded - 2)
        XCTAssertTrue(model.isLoadingMoreBookings)
        try await awaitCount(above: loaded)
        XCTAssertTrue(model.hasMoreBookings, "one page, not the rest")
    }

    /// Scrolled to the very end by a jump (scroll bar): the whole rest loads at once and the
    /// stream is asked to stay at its end (#2372).
    func testReachingTheEndLoadsTheRestAndStaysThere() async throws {
        let all = try allMatching()
        loadFirstPage(of: 20)
        let loaded = model.bookings.count
        let request = model.streamEndRequest
        model.loadRestOfStream()
        try await awaitCount(above: loaded)
        XCTAssertFalse(model.hasMoreBookings)
        XCTAssertEqual(model.bookings.map(\.id), all.map(\.id))
        XCTAssertEqual(model.streamEndRequest, request &+ 1)
    }

    /// ⌘A still loading the rest when the end is reached: its load stays, so it still selects.
    func testReachingTheEndKeepsAPendingSelectAll() async throws {
        let all = try allMatching()
        loadFirstPage(of: 20)
        model.selectAllBookings()
        XCTAssertTrue(model.isSelectingAllBookings)
        model.loadRestOfStream()
        try await awaitSelectAll()
        XCTAssertEqual(model.selectedBookingIDs, Set(all.map(\.id)))
    }

    func testAnEditReloadsWhatIsOnScreen() async throws {
        loadFirstPage(of: 20)
        let first = model.bookings.count
        model.loadMoreBookings()
        try await awaitCount(above: first)
        let loaded = model.bookings.map(\.id)
        let booking = try XCTUnwrap(model.bookings.last)
        model.setChecked(!booking.checked, for: booking)
        XCTAssertEqual(model.bookings.map(\.id), loaded, "the list keeps its length after an edit")
        XCTAssertEqual(model.bookings.last?.checked, !booking.checked)
    }

    /// ⌘A selects every booking matching the filter, not only the loaded pages (#1696).
    func testSelectAllLoadsAndSelectsEveryBooking() async throws {
        let all = try allMatching()
        loadFirstPage(of: 20)
        XCTAssertTrue(model.hasMoreBookings)
        model.selectAllBookings()
        XCTAssertTrue(model.isSelectingAllBookings)
        XCTAssertFalse(model.isMultiSelection, "no partial selection while the rest loads")
        try await awaitSelectAll()
        XCTAssertFalse(model.hasMoreBookings)
        XCTAssertEqual(model.bookings.map(\.id), all.map(\.id))
        XCTAssertEqual(model.selectedBookingIDs, Set(all.map(\.id)))
        XCTAssertEqual(model.selectedBookingIDs.count, model.bookingCountLabel)
        // the sum and every action on the selection cover all bookings
        let sums = Dictionary(grouping: all, by: \.currency).mapValues { $0.reduce(Int64(0)) { $0 + $1.amountCents } }
        XCTAssertEqual(Dictionary(uniqueKeysWithValues: model.selectionTotals.map { ($0.currency, $0.cents) }), sums)
        let first = try XCTUnwrap(model.bookings.first)
        XCTAssertEqual(Set(model.categorizeTargets(for: first).map(\.id)), Set(all.map(\.id)))
        // an edit keeps the whole list loaded
        model.setChecked(!first.checked, for: first)
        XCTAssertEqual(model.bookings.count, all.count)
    }

    func testAFullReloadCancelsSelectAll() async throws {
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        loadFirstPage(of: 20)
        model.selectAllBookings()
        XCTAssertTrue(model.isSelectingAllBookings)
        model.sidebarSelection = .account(account.id) // synchronous full reload
        XCTAssertFalse(model.isSelectingAllBookings)
        try await Task.sleep(for: .milliseconds(200))
        XCTAssertFalse(model.isMultiSelection, "the old list's bookings are not selected")
    }

    private func awaitSelectAll() async throws {
        for _ in 0..<300 where model.isSelectingAllBookings || model.selectAllAfterReload {
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertFalse(model.isSelectingAllBookings)
        XCTAssertFalse(model.selectAllAfterReload)
    }

    func testANewerSelectionSupersedesSelectAll() async throws {
        loadFirstPage(of: 20)
        let row = try XCTUnwrap(model.bookings.dropFirst().first)
        model.selectAllBookings()
        XCTAssertTrue(model.isSelectingAllBookings)
        model.selectBooking(row.id) // click while the rest loads
        XCTAssertFalse(model.isSelectingAllBookings)
        try await Task.sleep(for: .milliseconds(200))
        XCTAssertEqual(model.selectedBookingIDs, [row.id], "the click is not overwritten")
    }

    func testCompactDetailsOnlyHaveATargetDuringSingleSelection() async throws {
        loadFirstPage(of: 20)
        let first = try XCTUnwrap(model.visibleBookings.first).id
        let second = try XCTUnwrap(model.visibleBookings.dropFirst().first).id
        model.selectBooking(first)
        XCTAssertEqual(model.singleSelectedBookingID, first)

        model.selectBooking(second, toggle: true)
        XCTAssertNil(model.singleSelectedBookingID)
        model.selectBooking(first, toggle: true) // same focus, back to a single row
        XCTAssertEqual(model.singleSelectedBookingID, second)

        model.selectBooking(first, extend: true)
        XCTAssertEqual(model.selectedBookingIDs, [first, second])
        XCTAssertNil(model.singleSelectedBookingID)
        model.selectBooking(first)
        XCTAssertEqual(model.singleSelectedBookingID, first)

        model.selectAllBookings()
        try await awaitSelectAll()
        XCTAssertTrue(model.isMultiSelection)
        XCTAssertNil(model.singleSelectedBookingID)
    }

    func testACommandClickSupersedesSelectAll() async throws {
        loadFirstPage(of: 20)
        let first = try XCTUnwrap(model.bookings.first)
        let second = try XCTUnwrap(model.bookings.dropFirst().first)
        model.selectBooking(first.id)
        model.selectBooking(second.id, toggle: true)
        XCTAssertEqual(model.selectedBookingIDs, [first.id, second.id])
        model.selectAllBookings()
        XCTAssertTrue(model.isSelectingAllBookings)
        // ⌘-click removes a row other than the one in the inspector: only the set changes
        let removed = model.selectedBookingID == first.id ? second.id : first.id
        model.selectBooking(removed, toggle: true)
        XCTAssertFalse(model.isSelectingAllBookings)
        try await Task.sleep(for: .milliseconds(200))
        XCTAssertEqual(model.selectedBookingIDs.count, 1, "the ⌘-click is not overwritten")
    }

    /// ⌘A while the search still loads: it waits for the new list instead of
    /// selecting the previous list's rows.
    func testSelectAllWaitsForAListStillLoading() async throws {
        loadFirstPage(of: 20)
        let name = try XCTUnwrap(model.bookings.first { !$0.counterparty.isEmpty }?.counterparty)
        model.searchText = name // the search reloads after a short pause
        XCTAssertTrue(model.isReloadingList)
        model.selectAllBookings()
        XCTAssertTrue(model.selectAllAfterReload)
        XCTAssertFalse(model.isMultiSelection, "the previous list's rows are not selected")
        try await awaitSelectAll()
        XCTAssertFalse(model.isReloadingList)
        let matching = try allMatching()
        XCTAssertFalse(matching.isEmpty)
        XCTAssertEqual(model.selectedBookingIDs, Set(matching.map(\.id)), "the new list's bookings")
    }

    /// The filter changed but its list has not arrived (or failed to load): further pages
    /// continue the list on screen instead of appending the new filter's rows to it.
    func testFurtherPagesContinueTheListOnScreen() async throws {
        let all = try allMatching()
        loadFirstPage(of: 20)
        let before = model.bookings.count
        model.suspendsFilterReloads = true // the new list is never loaded
        model.statusFilter = .new
        model.suspendsFilterReloads = false
        XCTAssertEqual(model.listFilter.checked, false)
        model.selectAllBookings()
        try await awaitSelectAll()
        XCTAssertGreaterThan(model.bookings.count, before)
        XCTAssertEqual(model.bookings.map(\.id), all.map(\.id), "one list, not two mixed")
        XCTAssertEqual(model.selectedBookingIDs, Set(all.map(\.id)))
    }

    /// A checked row kept in place in „Neu“ does not match the filter: the next page starts
    /// at the right booking and ⌘A selects exactly the matching ones.
    func testSelectAllSkipsTheLingeringRowAndNoMatchingBooking() async throws {
        model.statusFilter = .new
        loadFirstPage(of: 5)
        XCTAssertTrue(model.hasMoreBookings)
        let booking = try XCTUnwrap(model.bookings.first)
        model.selectedBookingID = booking.id
        model.setChecked(true, for: booking)
        XCTAssertTrue(model.bookings.contains { $0.id == booking.id }, "the row lingers")
        let matching = try allMatching()
        XCTAssertFalse(matching.contains { $0.id == booking.id })
        XCTAssertGreaterThan(matching.count, model.loadedMatchingCount)
        model.selectAllBookings()
        try await awaitSelectAll()
        XCTAssertEqual(model.selectedBookingIDs, Set(matching.map(\.id)))
        XCTAssertFalse(model.bookings.contains { $0.id == booking.id }, "the selection moved on")
        XCTAssertEqual(model.bookings.map(\.id), matching.map(\.id), "nothing skipped, nothing twice")
    }

    /// Another account or period ends a multiple selection: kept, it would cover only the
    /// rows the new list happens to share with the old one.
    func testChangingTheSidebarSelectionOrPeriodDropsTheMultipleSelection() async throws {
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.sidebarSelection = .account(account.id)
        loadFirstPage(of: 20)
        model.selectAllBookings()
        try await awaitSelectAll()
        XCTAssertTrue(model.isMultiSelection)
        model.sidebarSelection = .allAccounts
        XCTAssertFalse(model.isMultiSelection)
        XCTAssertLessThanOrEqual(model.selectedBookingIDs.count, 1)

        model.selectAllBookings()
        try await awaitSelectAll()
        XCTAssertTrue(model.isMultiSelection)
        model.period = model.period == .all ? .months12 : .all
        XCTAssertFalse(model.isMultiSelection)
    }

    func testAFullReloadDropsAPageStillOnItsWay() async throws {
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        loadFirstPage(of: 20)
        model.loadMoreBookings()
        XCTAssertTrue(model.isLoadingMoreBookings)
        model.sidebarSelection = .account(account.id) // synchronous full reload
        XCTAssertFalse(model.isLoadingMoreBookings)
        let expected = model.bookings.map(\.id)
        try await Task.sleep(for: .milliseconds(200))
        XCTAssertEqual(model.bookings.map(\.id), expected, "the old list's page is not appended")
        XCTAssertTrue(model.bookings.allSatisfy { $0.accountId == account.id })
    }

    func testStatusFilterIsAppliedByTheCore() throws {
        let all = try allMatching()
        let new = all.filter { !$0.checked }
        XCTAssertFalse(new.isEmpty)
        model.statusFilter = .new
        XCTAssertEqual(model.currentFilter.checked, false)
        XCTAssertTrue(model.bookings.allSatisfy { !$0.checked })
        XCTAssertEqual(model.bookingCountLabel, new.count, "the count covers all pages")
        XCTAssertEqual(model.bookings.map(\.id), Array(new.prefix(model.bookings.count)).map(\.id))

        // checking the selected booking: its row stays until the selection moves on
        let booking = try XCTUnwrap(model.bookings.first)
        let next = try XCTUnwrap(model.bookings.dropFirst().first)
        model.selectedBookingID = booking.id
        model.setChecked(true, for: booking)
        XCTAssertTrue(model.bookings.contains { $0.id == booking.id })
        XCTAssertEqual(model.selectedBooking?.id, booking.id)
        XCTAssertEqual(model.selectedBooking?.checked, true)
        model.selectedBookingID = next.id
        XCTAssertFalse(model.bookings.contains { $0.id == booking.id })

        model.statusFilter = .checked
        XCTAssertTrue(model.bookings.allSatisfy(\.checked))
        XCTAssertTrue(model.bookings.contains { $0.id == booking.id })
        model.statusFilter = .all
        XCTAssertNil(model.currentFilter.checked)
        XCTAssertEqual(model.bookingCountLabel, all.count)
    }

    func testRevealLoadsBackToAnOlderBooking() async throws {
        let all = try allMatching()
        let oldest = try XCTUnwrap(all.last)
        loadFirstPage(of: 20)
        XCTAssertFalse(model.bookings.contains { $0.id == oldest.id })
        model.revealBooking(oldest.id)
        for _ in 0..<200 where model.selectedBookingID != oldest.id {
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertEqual(model.selectedBookingID, oldest.id)
        XCTAssertEqual(model.selectedBooking?.id, oldest.id, "the booking is loaded")
        XCTAssertTrue(model.dayGroups.contains { $0.date == oldest.bookingDate })
    }

    /// Ende reaches the oldest booking of the whole list in one press, not the last of the
    /// first page (#2372).
    func testEndLoadsTheRestAndSelectsTheOldestBooking() async throws {
        let all = try allMatching()
        loadFirstPage(of: 20)
        let firstPage = model.bookings.count
        XCTAssertTrue(model.hasMoreBookings)
        let before = model.selectedBookingID
        let request = model.streamEndRequest
        model.moveSelectionToEnd()
        XCTAssertEqual(model.selectedBookingID, before, "no row on the way is selected")
        try await awaitCount(above: firstPage)
        XCTAssertFalse(model.hasMoreBookings, "one press loads the whole rest")
        XCTAssertEqual(model.bookings.map(\.id), all.map(\.id))
        XCTAssertEqual(model.selectedBookingID, all.last?.id)
        XCTAssertEqual(model.streamEndRequest, request, "no jump to the footer on the way: it makes the one to the last row slow")
    }

    /// Scrolled away from the end and back while Ende loads the rest: Ende's load stays, so it
    /// still selects the oldest booking (#2436).
    func testReachingTheEndWhileEndLoadsKeepsItsSelection() async throws {
        let all = try allMatching()
        loadFirstPage(of: 20)
        let firstPage = model.bookings.count
        model.moveSelectionToEnd()
        model.loadRestOfStream()
        try await awaitCount(above: firstPage)
        XCTAssertFalse(model.hasMoreBookings)
        XCTAssertEqual(model.selectedBookingID, all.last?.id)
    }

    /// A reload drops Ende's load before it is in: reaching the end afterwards loads the rest
    /// again instead of waiting for an Ende that never finishes (#2436).
    func testAReloadDuringEndLetsTheEndLoadTheRestAgain() async throws {
        loadFirstPage(of: 20)
        model.moveSelectionToEnd()
        model.reloadBookings()
        XCTAssertFalse(model.isLoadingMoreBookings, "the reload dropped Ende's load")
        let loaded = model.bookings.count
        XCTAssertTrue(model.hasMoreBookings)
        model.loadRestOfStream()
        XCTAssertTrue(model.isLoadingMoreBookings)
        try await awaitCount(above: loaded)
        XCTAssertFalse(model.hasMoreBookings)
    }

    /// Ende pressed again while it loads keeps its load instead of starting over.
    func testEndPressedAgainKeepsItsLoad() async throws {
        let all = try allMatching()
        loadFirstPage(of: 20)
        let firstPage = model.bookings.count
        model.moveSelectionToEnd()
        let load = try XCTUnwrap(model.loadMoreTask)
        model.moveSelectionToEnd()
        XCTAssertEqual(model.loadMoreTask, load)
        try await awaitCount(above: firstPage)
        XCTAssertEqual(model.selectedBookingID, all.last?.id)
    }

    /// The list aims for its top a second time only while nothing newer moved it.
    func testEveryWayToMoveTheListChangesItsPosition() throws {
        let all = try allMatching()
        let far = try XCTUnwrap(DateText.date(all[60].bookingDate))
        loadFirstPage(of: 20)
        let ways: [(String, () -> Void)] = [
            ("↓", { self.model.moveSelection(1) }),
            ("↓ on the last row", { self.model.moveSelection(1) }),
            ("a click", { self.model.selectedBookingID = self.model.bookings.first?.id }),
            ("a loaded day", { self.model.jumpToDay(DateText.date(self.model.bookings[0].bookingDate)!) }),
            ("a day not loaded yet", { self.model.jumpToDay(far) }),
            ("Ende, with more to load", { self.model.moveSelectionToEnd() }),
            ("another top", { self.model.requestStreamTop() })
        ]
        for (name, move) in ways {
            if name == "↓ on the last row" { model.moveSelection(Int.max) } // the selection stays the same then
            if name == "Ende, with more to load" { model.pendingDayJump = nil } // else Ende changes the position by clearing it
            let before = model.streamPosition
            move()
            XCTAssertNotEqual(model.streamPosition, before, name)
        }
    }

    /// A click in the balance chart while Ende loads the rest is the newer wish: the list goes to that
    /// day, and Ende works again afterwards.
    func testAJumpToADayDuringEndSupersedesIt() async throws {
        let all = try allMatching()
        let far = all[60].bookingDate // not loaded yet, and its load leaves bookings for the second Ende
        loadFirstPage(of: 20)
        let firstPage = model.bookings.count
        let before = model.selectedBookingID
        model.moveSelectionToEnd()
        model.jumpToDay(try XCTUnwrap(DateText.date(far)))
        try await awaitCount(above: firstPage)
        try await awaitJump()
        XCTAssertEqual(model.scrollToDay?.day, far)
        XCTAssertEqual(model.selectedBookingID, before)
        let loaded = model.bookings.count
        XCTAssertTrue(model.hasMoreBookings, "control")
        model.moveSelectionToEnd()
        try await awaitCount(above: loaded)
        XCTAssertEqual(model.selectedBookingID, all.last?.id)
    }

    /// ⌘A while Ende loads the rest takes over the load: Ende no longer waits for it, so reaching
    /// the end still loads the rest when ⌘A's own load does not bring it (#2461).
    func testSelectAllDuringEndTakesOverItsLoad() async throws {
        let all = try allMatching()
        loadFirstPage(of: 20)
        let firstPage = model.bookings.count
        model.selectedBookingID = model.bookings[5].id
        model.moveSelectionToEnd()
        model.selectAllBookings()
        XCTAssertTrue(model.isSelectingAllBookings)
        XCTAssertFalse(model.pendingEndMove, "Ende's load was cancelled with its final move")
        try await awaitCount(above: firstPage)
        try await awaitSelectAll()
        XCTAssertEqual(model.selectedBookingIDs, Set(all.map(\.id)), "⌘A wins over the earlier Ende")
    }

    func testASelectionWhileTheRestLoadsIsKept() async throws {
        loadFirstPage(of: 20)
        let firstPage = model.bookings.count
        model.selectedBookingID = model.bookings[5].id
        model.moveSelectionToEnd()
        model.moveSelection(-1)
        let chosen = try XCTUnwrap(model.selectedBookingID)
        try await awaitCount(above: firstPage)
        XCTAssertEqual(model.selectedBookingID, chosen, "no jump away from the newer selection")
    }

    /// ↑ then ↓ while the rest loads ends on the row selected before Ende: still a newer selection.
    func testUpAndDownWhileTheRestLoadsCancelsTheEndMove() async throws {
        loadFirstPage(of: 20)
        let firstPage = model.bookings.count
        let row = model.bookings[5].id
        model.selectedBookingID = row
        model.moveSelectionToEnd()
        model.moveSelection(-1)
        model.moveSelection(1)
        XCTAssertEqual(model.selectedBookingID, row, "back on the same row")
        try await awaitCount(above: firstPage)
        XCTAssertEqual(model.selectedBookingID, row, "the newer key presses win over the pending Ende")
    }

    // MARK: Click on a day in the balance chart

    /// A day further back than the loaded page: its bookings load in the background, then the jump
    /// goes to it, or to the nearest earlier day with bookings.
    func testJumpToAnUnloadedDayLoadsItInTheBackgroundFirst() async throws {
        let all = try allMatching()
        let day = all[all.count * 2 / 3].bookingDate
        loadFirstPage(of: 20)
        let firstPage = model.bookings.count
        model.jumpToDay(try XCTUnwrap(DateText.date(day)))
        XCTAssertTrue(model.isLoadingMoreBookings)
        XCTAssertEqual(model.bookings.count, firstPage, "nothing loads on the main thread")
        XCTAssertNil(model.scrollToDay)
        try await awaitCount(above: firstPage)
        XCTAssertEqual(model.scrollToDay?.day, day)
        XCTAssertEqual(model.bookings.map(\.id), Array(all.prefix(model.bookings.count)).map(\.id))
        let older = model.bookings.filter { $0.bookingDate < day }.count
        XCTAssertGreaterThanOrEqual(older, min(50, all.filter { $0.bookingDate < day }.count), "older rows below the day")
    }

    func testJumpToALoadedDayNeedsNoLoad() throws {
        loadFirstPage(of: 200)
        let day = model.dayGroups[3].date
        model.jumpToDay(try XCTUnwrap(DateText.date(day)))
        XCTAssertFalse(model.isLoadingMoreBookings)
        XCTAssertEqual(model.scrollToDay?.day, day)
    }

    /// Whatever the user does while the day loads wins over the pending jump.
    func testASelectionOrANewerJumpCancelsThePendingJump() async throws {
        let all = try allMatching()
        let far = try XCTUnwrap(DateText.date(all[all.count * 2 / 3].bookingDate))
        loadFirstPage(of: 60)
        var loaded = model.bookings.count
        model.jumpToDay(far)
        model.moveSelection(1)
        try await awaitCount(above: loaded)
        XCTAssertNil(model.scrollToDay)

        loadFirstPage(of: 100)
        loaded = model.bookings.count
        let near = model.dayGroups[1].date
        model.jumpToDay(far)
        model.jumpToDay(try XCTUnwrap(DateText.date(near)))
        XCTAssertEqual(model.scrollToDay?.day, near)
        try await awaitCount(above: loaded)
        XCTAssertEqual(model.scrollToDay?.day, near)
    }

    private func awaitJump() async throws {
        for _ in 0..<300 where model.scrollToDay == nil { try await Task.sleep(for: .milliseconds(10)) }
    }

    /// The same list loads again while the day loads (sync, edit) or is loading at the click: the day
    /// is still wanted and follows on the new list.
    func testAPendingJumpSurvivesAReloadOfTheSameList() async throws {
        let all = try allMatching()
        let day = all[all.count * 2 / 3].bookingDate
        let date = try XCTUnwrap(DateText.date(day))
        let reloads: [(String, () -> Void)] = [
            ("synchronous", { self.model.reloadBookings() }),
            ("background", { self.model.reloadScopeBookings() }),
            ("after a sync", { self.model.startSelectionLoad(keepingShown: true) }),
        ]
        for (name, reload) in reloads {
            for clickFirst in [true, false] {
                loadFirstPage(of: 20)
                model.scrollToDay = nil
                if clickFirst { model.jumpToDay(date); reload() } else { reload(); model.jumpToDay(date) }
                XCTAssertNil(model.scrollToDay, "\(name): the day is not loaded yet")
                try await awaitJump()
                XCTAssertEqual(model.scrollToDay?.day, day, "\(name), click first: \(clickFirst)")
                for _ in 0..<300 where model.isReloadingList || model.isLoadingMoreBookings { try await Task.sleep(for: .milliseconds(10)) }
                XCTAssertTrue(model.dayGroups.contains { $0.date == day }, "\(name), click first: \(clickFirst): the list still holds the day")
            }
        }
    }

    /// Any other list, another vault or a newer ⌘A: nothing jumps in it.
    func testAnotherListCancelsThePendingJump() async throws {
        let all = try allMatching()
        let far = try XCTUnwrap(DateText.date(all[all.count * 2 / 3].bookingDate))
        let account = try XCTUnwrap(model.allAccounts.first { !$0.isArchived }).id
        let merchant = try XCTUnwrap(all.first { !$0.merchant.key.isEmpty })
        let changes: [(String, () -> Void)] = [
            ("search", { self.model.searchText = "e" }),
            ("account", { self.model.sidebarSelection = .account(account) }),
            ("tags", { self.model.tagFilter = BookingTagFilter(untagged: true) }),
            ("account filter", { self.model.toggleCategoryAccount(account) }),
            ("merchant", { self.model.focusMerchant(of: merchant) }),
            ("vault", { self.model.useVault(StubVault(copying: self.model.vault!), demo: true) }),
            ("select all", { self.model.selectAllBookings(); self.model.startSelectionLoad(keepingShown: true) }),
            ("Ende", { self.model.moveSelectionToEnd(); self.model.startSelectionLoad(keepingShown: true) }),
        ]
        for (name, change) in changes {
            model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
            loadFirstPage(of: 20)
            model.selectedBookingID = nil // a cleared selection would cancel the jump by itself
            model.scrollToDay = nil
            model.jumpToDay(far)
            change()
            try await Task.sleep(for: .milliseconds(100))
            for _ in 0..<300 where model.isReloadingList || model.isLoadingMoreBookings { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertNil(model.scrollToDay, name)
        }
    }

    /// Another list is loading already at the click: the day is meant for that one and follows in it.
    func testAJumpWhileAnotherListLoadsGoesToTheDayInTheNewList() async throws {
        let all = try allMatching()
        let far = all[all.count * 2 / 3].bookingDate
        loadFirstPage(of: 20)
        model.scope = .everyday
        XCTAssertTrue(model.isReloadingList, "the new list is not there yet")
        model.jumpToDay(try XCTUnwrap(DateText.date(far)))
        XCTAssertNil(model.scrollToDay)
        try await awaitJump()
        let everyday = try allMatching()
        XCTAssertLessThan(everyday.count, all.count)
        let day = try XCTUnwrap(everyday.first { $0.bookingDate <= far }).bookingDate
        XCTAssertEqual(model.scrollToDay?.day, day)
        XCTAssertEqual(model.bookings.map(\.id), Array(everyday.prefix(model.bookings.count)).map(\.id))
    }

    /// No new list comes (locked, or the load fails): the wish ends there and does not run on the
    /// next list, which can come much later.
    func testALockOrAFailedLoadEndsThePendingJump() async throws {
        let all = try allMatching()
        let far = try XCTUnwrap(DateText.date(all[all.count * 2 / 3].bookingDate))
        let vault = StubVault(copying: try XCTUnwrap(model.vault))
        model.useVault(vault, demo: true)
        let ends: [(String, () -> Void)] = [
            ("failed selection load", { self.model.failSelectionLoad(StubVault.Failure()) }),
            ("failed reload", { vault.fails = true; self.model.reloadBookings(); vault.fails = false }),
            ("lock", { self.model.releaseVaultState() }),
        ]
        for (name, end) in ends {
            loadFirstPage(of: 20)
            model.jumpToDay(far)
            XCTAssertNotNil(model.pendingDayJump, name)
            end()
            XCTAssertNil(model.pendingDayJump, name)
        }
    }
}

/// A second object for the same vault whose booking list can fail.
private final class StubVault: Vault, @unchecked Sendable {
    struct Failure: Error {}
    var fails = false

    convenience init(copying vault: Vault) { self.init(unsafeFromHandle: vault.uniffiCloneHandle()) }

    override func listTransactions(filter: BookingFilter) throws -> BookingPage {
        if fails { throw Failure() }
        return try super.listTransactions(filter: filter)
    }
}
