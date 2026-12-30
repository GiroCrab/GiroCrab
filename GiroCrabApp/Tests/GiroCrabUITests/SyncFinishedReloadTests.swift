import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// After a finished sync the booking list, the sums and the „Ohne Kategorie“ badge load off the
/// main thread (#2128): the first booking scan after a write classifies every booking of the
/// vault, which held the main thread for seconds after each sync.
@MainActor
final class SyncFinishedReloadTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        // These tests inject a finished step without creating a bank session.
        model.syncVaultRevision = model.vaultRevision
        try await awaitSelectionLoaded()
    }

    override func tearDown() async throws { model = nil }

    private func awaitSelectionLoaded() async throws {
        for _ in 0..<1500 where model.selectionLoadTask != nil { try await Task.sleep(for: .milliseconds(2)) }
        XCTAssertNil(model.selectionLoadTask, "the selection load did not finish")
    }

    private func finished(imported: UInt32) -> SyncStep {
        .finished(summary: SyncSummary(accountsUpdated: 1, transactionsImported: imported, transactionsCategorized: 0,
                                       transactionsSkippedArchived: 0, newAccounts: [], revokedAccounts: [],
                                       postboxDocuments: nil, warnings: [], hints: []))
    }

    func testFinishedSyncShowsTheNewBookingAfterABackgroundLoad() async throws {
        let vault = try XCTUnwrap(model.vault)
        let connection = try XCTUnwrap(model.connections.first)
        let cash = try XCTUnwrap(model.allAccounts.first { $0.name == "Bargeld" })
        let badge = try XCTUnwrap(model.uncategorizedFilteredCount)
        // what the sync stored: a new uncategorised booking the model has not read yet
        let id = try vault.saveManualBooking(
            accountId: cash.id, bookingId: nil,
            setup: ManualBookingSetup(bookingDate: DateText.iso(Date()), amountCents: -12_34,
                                      counterparty: "Zebrapinguin Kiosk", purpose: "", categoryId: nil, note: ""))

        model.handle(finished(imported: 1), connection: connection)

        // nothing scanned on the main thread: the shown list stays until the new one arrives
        XCTAssertNotNil(model.selectionLoadTask)
        XCTAssertFalse(model.bookings.contains { $0.id == id })
        XCTAssertEqual(model.uncategorizedFilteredCount, badge)
        try await awaitSelectionLoaded()
        XCTAssertTrue(model.bookings.contains { $0.id == id })
        XCTAssertEqual(model.uncategorizedFilteredCount, badge + 1)
    }

    /// The selected booking stays selected through the reload: its category suggestion follows the reloaded
    /// booking, here one whose category the sync (or a merge) removed.
    func testFinishedSyncRefreshesTheSuggestionOfTheSelectedBooking() async throws {
        try await assertSuggestionFollowsTheSync(searchMeanwhile: false)
    }

    /// A search typed while the sync's reload runs replaces it with a plain selection load: that one
    /// brings the suggestion as well.
    func testSearchDuringTheSyncReloadStillRefreshesTheSuggestion() async throws {
        try await assertSuggestionFollowsTheSync(searchMeanwhile: true)
    }

    private func assertSuggestionFollowsTheSync(searchMeanwhile: Bool) async throws {
        let vault = try XCTUnwrap(model.vault)
        let connection = try XCTUnwrap(model.connections.first)
        // a categorised booking that gets a suggestion once it is uncategorised
        var picked: Booking?
        for b in model.bookings.prefix(200) where b.categoryId != nil {
            try vault.setTransactionCategory(transactionId: b.id, categoryId: nil)
            let suggested = try vault.suggestCategories(bookingIds: [b.id]).first != nil
            try vault.setTransactionCategory(transactionId: b.id, categoryId: b.categoryId)
            if suggested { picked = b; break }
        }
        let booking = try XCTUnwrap(picked, "the demo vault has a categorised booking with a suggestion")
        model.selectedBookingID = booking.id
        XCTAssertNil(model.categorySuggestion)
        // the category goes away behind the model's back, as in the stored sync
        try vault.setTransactionCategory(transactionId: booking.id, categoryId: nil)

        model.handle(finished(imported: 0), connection: connection)
        if searchMeanwhile {
            XCTAssertNotNil(model.selectionLoadTask)
            model.reloadListInBackground()
        }
        try await awaitSelectionLoaded()

        XCTAssertEqual(model.selectedBookingID, booking.id)
        for _ in 0..<500 where model.categorySuggestion == nil { try await Task.sleep(for: .milliseconds(2)) }
        XCTAssertEqual(model.categorySuggestion?.bookingId, booking.id)
    }

    /// The scope filter's category set follows the sync, also when a search replaced the sync's reload:
    /// a category the sync filled outside the shown period must not stay hidden in the sidebar.
    func testSearchDuringTheSyncReloadStillRefreshesTheScopeCategories() async throws {
        let connection = try XCTUnwrap(model.connections.first)
        model.selectScope(.investments)
        for _ in 0..<1500 where model.scopeCategoryIDs == nil { try await Task.sleep(for: .milliseconds(2)) }
        try await awaitSelectionLoaded()
        let expected = try XCTUnwrap(model.scopeCategoryIDs)
        XCTAssertFalse(expected.isEmpty)
        // a stale set, as before the sync filled further categories
        model.scopeCategoryIDs = []

        model.handle(finished(imported: 1), connection: connection)
        XCTAssertNotNil(model.selectionLoadTask)
        model.reloadListInBackground()
        try await awaitSelectionLoaded()

        for _ in 0..<1500 where model.scopeCategoryIDs != expected { try await Task.sleep(for: .milliseconds(2)) }
        XCTAssertEqual(model.scopeCategoryIDs, expected)
    }

    /// Pull-to-refresh keeps its spinner until the synced bookings are shown, not only until the sync ends.
    func testRefreshWaitsForTheReloadAfterTheSync() async throws {
        // the sync is over, the reload it started still runs: set before the wait starts, so
        // the result does not depend on when the waiting task runs
        model.syncingConnectionID = nil
        model.syncQueue = []
        let reload = Task<Void, Never> { try? await Task.sleep(for: .seconds(60)) }
        model.selectionLoadTask = reload
        var returned = false
        let wait = Task { await model.awaitSyncSettled(); returned = true }
        try await Task.sleep(for: .milliseconds(600))
        XCTAssertFalse(returned, "the spinner ended before the list was reloaded")
        model.selectionLoadTask = nil
        reload.cancel()
        await wait.value
        XCTAssertTrue(returned)
    }
}
