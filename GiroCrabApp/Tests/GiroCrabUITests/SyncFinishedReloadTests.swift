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

    /// Pull-to-refresh keeps its spinner until the synced bookings are shown, not only until the sync ends.
    func testRefreshWaitsForTheReloadAfterTheSync() async throws {
        var started = 0
        model.refreshSyncOverride = { _ in started += 1 }
        model.sidebarSelection = .allAccounts
        model.syncingConnectionID = 1
        // the reload a finished sync starts, still running
        let reload = Task<Void, Never> { try? await Task.sleep(for: .seconds(60)) }
        model.selectionLoadTask = reload
        var returned = false
        let refresh = Task { await model.refreshCurrentView(); returned = true }
        try await Task.sleep(for: .milliseconds(100))
        model.syncingConnectionID = nil   // the sync ends, its reload still runs
        try await Task.sleep(for: .milliseconds(600))
        XCTAssertFalse(returned, "the spinner ended before the list was reloaded")
        model.selectionLoadTask = nil
        reload.cancel()
        await refresh.value
        XCTAssertTrue(returned)
        XCTAssertEqual(started, 0, "a running sync is only waited for")
    }
}
