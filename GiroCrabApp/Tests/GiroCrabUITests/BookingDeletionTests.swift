import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Deleting bookings by hand (#2502): what a context menu click deletes, and that bank
/// bookings go too, one or several at once. Runs against the demo vault.
@MainActor
final class BookingDeletionTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws { model = nil }

    private var giro: Account { model.allAccounts.first { $0.name == "Musterbank Girokonto" }! }

    private func bookings(of id: Int64) throws -> [Booking] {
        var filter = model.currentFilter
        filter.accountIds = [id]
        filter.limit = 1000
        return try XCTUnwrap(model.vault).listTransactions(filter: filter).transactions
    }

    func testClickInsideTheSelectionDeletesTheSelectionOutsideOnlyTheClickedBooking() throws {
        let list = try bookings(of: giro.id)
        let (a, b, c) = (list[0], list[1], list[2])
        model.selectedBookingIDs = [a.id, b.id]
        XCTAssertEqual(Set(model.bookingsToDelete(clicked: b)), [a.id, b.id])
        XCTAssertEqual(model.bookingsToDelete(clicked: c), [c.id])
        model.askDeleteBookings(clicked: a)
        XCTAssertEqual(model.bookingsToDelete.count, 2)
    }

    func testDeletingTheSelectedBookingsSelectsTheNextOneInsteadOfTheNewest() async throws {
        let list = model.visibleBookings
        XCTAssertGreaterThan(list.count, 6)
        model.selectedBookingID = list[3].id
        model.selectedBookingIDs = [list[3].id, list[4].id]
        await model.deleteBookings([list[3].id, list[4].id])
        XCTAssertNil(model.errorMessage)
        XCTAssertFalse(model.bookings.contains { $0.id == list[3].id })
        XCTAssertEqual(model.selectedBookingID, list[5].id)
        XCTAssertEqual(model.selectedBookingIDs, [list[5].id])
    }

    func testASelectionMadeWhileTheCoreDeletesIsKept() async throws {
        let list = model.visibleBookings
        model.selectedBookingID = list[3].id
        let deletion = Task { await model.deleteBookings([list[3].id]) }
        await Task.yield()
        model.selectedBookingID = list[1].id
        await deletion.value
        XCTAssertFalse(model.bookings.contains { $0.id == list[3].id })
        XCTAssertEqual(model.selectedBookingID, list[1].id)
    }

    /// What the question names is what the list shows as selected: a booking checked in „Neue Umsätze“ leaves the
    /// list with the next click.
    func testABookingThatLeftTheListIsNotDeletedWithTheOthers() async throws {
        for extend in [false, true] {
            model.sidebarSelection = .newBookings
            await model.selectionLoadTask?.value
            let list = model.visibleBookings
            XCTAssertGreaterThan(list.count, 3)
            model.selectBooking(list[0].id)
            model.setChecked(true, for: list[0])
            model.selectBooking(list[2].id, toggle: !extend, extend: extend)
            await model.scopeLoadTask?.value
            XCTAssertFalse(model.visibleBookings.contains { $0.id == list[0].id })
            let shown = extend ? [list[1].id, list[2].id] : [list[2].id]
            XCTAssertEqual(model.selectedBookingIDs, Set(shown))
            model.askDeleteSelectedBookings()
            XCTAssertEqual(model.bookingsToDelete, shown.sorted())
            model.bookingsToDelete = []
        }
    }

    /// The booking the list no longer shows is still in the vault afterwards.
    func testDeletingSeveralKeepsTheBookingThatLeftTheList() async throws {
        model.sidebarSelection = .newBookings
        await model.selectionLoadTask?.value
        let list = Array(model.visibleBookings.prefix(3))
        XCTAssertEqual(list.count, 3)
        model.selectBooking(list[0].id)
        model.setChecked(true, for: list[0])
        model.selectBooking(list[1].id, toggle: true)
        model.selectBooking(list[2].id, toggle: true)
        model.askDeleteSelectedBookings()
        await model.deleteBookings(model.bookingsToDelete)
        XCTAssertNil(model.errorMessage)
        // not through the filter of the view, which leaves checked bookings out
        let left = try Set(XCTUnwrap(model.vault).listBookingsByIds(ids: list.map(\.id)).map(\.id))
        XCTAssertEqual(list.map { left.contains($0.id) }, [true, false, false])
    }

    /// Several checked at once leave „Neue Umsätze“ at once, before they are written.
    func testBookingsCheckedTogetherAreNotDeletedTogether() async throws {
        model.sidebarSelection = .newBookings
        await model.selectionLoadTask?.value
        let list = Array(model.visibleBookings.prefix(3))
        XCTAssertEqual(list.count, 3)
        model.selectBooking(list[0].id)
        model.selectBooking(list[2].id, extend: true)
        model.setChecked(true, for: list[1])
        XCTAssertTrue(Set(model.visibleBookings.map(\.id)).isDisjoint(with: list.map(\.id)))
        model.askDeleteSelectedBookings()
        XCTAssertEqual(model.bookingsToDelete, [list[2].id], "the one in the inspector")
        await model.checkedWriteTask?.value
    }

    /// The focused one of several is gone after a reload, for example of a sync: the others stay selected.
    func testTheOthersStaySelectedWhenTheFocusedBookingIsGone() async throws {
        let list = model.visibleBookings
        XCTAssertGreaterThan(list.count, 6)
        model.selectBooking(list[3].id)
        model.selectBooking(list[5].id, toggle: true)
        model.selectBooking(list[4].id, toggle: true)
        _ = try XCTUnwrap(model.vault).deleteBookings(bookingIds: [list[4].id])
        model.reloadBookings()
        XCTAssertFalse(model.visibleBookings.contains { $0.id == list[4].id })
        XCTAssertEqual(model.selectedBookingIDs, [list[3].id, list[5].id])
        XCTAssertEqual(model.selectedBookingID, list[3].id)
    }

    /// The focused one of several leaves the period with its salary mark: the others stay selected.
    func testABookingThatLeftThePeriodIsNotDeletedWithTheOthers() async throws {
        let vault = try XCTUnwrap(model.vault)
        let account = try vault.createOfflineAccount(name: "Lohnkonto", kind: .cash, currency: "EUR", openingCents: 0)
        func add(daysAgo: Int, _ cents: Int64) throws -> Int64 {
            let day = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: -daysAgo, to: Date()))
            return try vault.saveManualBooking(accountId: account, bookingId: nil, setup: ManualBookingSetup(
                bookingDate: DateText.iso(day), amountCents: cents, counterparty: "Test", purpose: "", categoryId: nil, note: ""))
        }
        let salary = try add(daysAgo: 40, 2_000_00), (one, two) = (try add(daysAgo: 0, -5_00), try add(daysAgo: 0, -6_00))
        try vault.setBookingSalaryFlag(bookingId: salary, flag: true)
        model.reloadAccounts()
        model.sidebarSelection = .account(account)
        model.period = .sinceSalary
        await model.selectionLoadTask?.value
        XCTAssertEqual(Set(model.visibleBookings.map(\.id)), [salary, one, two])
        model.selectBooking(one)
        model.selectBooking(two, toggle: true)
        model.selectBooking(salary, toggle: true)
        XCTAssertEqual(model.selectedBookingID, salary)
        model.setSalaryFlag(try XCTUnwrap(model.selectedBooking), false)
        await model.selectionLoadTask?.value
        await model.scopeLoadTask?.value
        XCTAssertEqual(Set(model.visibleBookings.map(\.id)), [one, two])
        model.askDeleteSelectedBookings()
        XCTAssertEqual(Set(model.bookingsToDelete), [one, two])
        XCTAssertEqual(model.selectedBookingIDs, [one, two])
        XCTAssertTrue([one, two].contains(model.selectedBookingID))
    }

    /// Alone it stays in the inspector, where it can be deleted.
    func testTheBookingInTheInspectorCanBeDeletedAfterItLeftTheList() async throws {
        model.sidebarSelection = .newBookings
        await model.selectionLoadTask?.value
        let booking = try XCTUnwrap(model.visibleBookings.first)
        model.selectBooking(booking.id)
        model.setChecked(true, for: booking)
        model.reloadBookings()
        model.askDeleteSelectedBookings()
        XCTAssertEqual(model.bookingsToDelete, [booking.id])
    }

    func testDeletingTheLastBookingSelectsTheOneAbove() throws {
        let list = model.visibleBookings
        model.selectedBookingID = list[list.count - 1].id
        XCTAssertEqual(model.selectionAfterDeleting([list[list.count - 1].id]), list[list.count - 2].id)
        XCTAssertNil(model.selectionAfterDeleting([list[0].id]))
    }

    func testDeletingBankBookingsRemovesThemAndClearsTheSelection() async throws {
        let list = try bookings(of: giro.id)
        let ids = [list[0].id, list[1].id]
        model.selectedBookingIDs = Set(ids)
        await model.deleteBookings(ids)
        XCTAssertNil(model.errorMessage)
        XCTAssertTrue(model.selectedBookingIDs.isEmpty)
        let left = try bookings(of: giro.id).map(\.id)
        XCTAssertEqual(left.count, list.count - 2)
        XCTAssertFalse(left.contains(ids[0]) || left.contains(ids[1]))
    }
}
