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
