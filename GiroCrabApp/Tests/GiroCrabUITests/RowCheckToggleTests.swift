// test: serial-defaults (shares UserDefaults.standard across xctest processes)
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The check circle in a Mac booking row (Golden Gate, #1866): a click flips "Geprüft" for that
/// booking and leaves the selection alone.
@MainActor
final class RowCheckToggleTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        AppDefaults.store.removeObject(forKey: AutoReviewDelay.defaultsKey)
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        model.statusFilter = .all
    }

    override func tearDown() async throws { model = nil }

    private func row(_ id: Int64) -> Booking? { model.visibleBookings.first { $0.id == id } }

    private func storedChecked(_ id: Int64) throws -> Bool {
        var filter = model.currentFilter
        filter.limit = 0; filter.offset = 0
        let rows = try XCTUnwrap(model.vault).listTransactions(filter: filter).transactions
        return try XCTUnwrap(rows.first { $0.id == id }).checked
    }

    func testClickChecksAndUnchecksWithoutChangingTheSelection() throws {
        let list = Array(model.visibleBookings.prefix(2))
        XCTAssertEqual(list.count, 2)
        let (selected, other) = (list[0], list[1])
        if other.checked { model.setChecked(false, for: other) }
        model.selectedBookingIDs = [selected.id]
        model.selectedBookingID = selected.id

        model.toggleChecked(other)
        XCTAssertEqual(row(other.id)?.checked, true)
        XCTAssertTrue(try storedChecked(other.id))
        XCTAssertEqual(model.selectedBookingID, selected.id, "the click does not select the row")
        XCTAssertEqual(model.selectedBookingIDs, [selected.id])

        model.toggleChecked(other)
        XCTAssertEqual(row(other.id)?.checked, false)
        XCTAssertFalse(try storedChecked(other.id))
    }

    /// The row's copy can be older than the list (a redraw not yet happened): the list's state counts.
    func testStaleRowCopyFlipsTheCurrentState() throws {
        let b = try XCTUnwrap(model.visibleBookings.first)
        if b.checked { model.setChecked(false, for: b) }
        let stale = try XCTUnwrap(row(b.id))
        model.setChecked(true, for: stale)

        model.toggleChecked(stale)
        XCTAssertEqual(row(b.id)?.checked, false, "unchecked, not checked a second time")
    }

    /// A row just checked in "Neu" stays in place with its ring (#470); a click marks it as new again.
    func testLingeringRowBecomesNewAgain() throws {
        model.statusFilter = .new
        let b = try XCTUnwrap(model.visibleBookings.first { !$0.checked })
        model.selectedBookingID = b.id
        model.setChecked(true, for: b)
        XCTAssertEqual(model.lingeringBookingID, b.id)

        model.toggleChecked(b)
        XCTAssertNil(model.lingeringBookingID)
        XCTAssertFalse(try storedChecked(b.id))
        XCTAssertEqual(model.selectedBookingID, b.id)
    }
}
