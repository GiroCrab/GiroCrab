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
