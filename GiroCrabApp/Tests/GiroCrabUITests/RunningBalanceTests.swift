import XCTest
@testable import GiroCrabUI
import GiroCrabCore

/// Ansicht › Saldo anzeigen (#577): the list loads balances only for account selections.
@MainActor
final class RunningBalanceTests: XCTestCase {
    private var model: AppModel!
    private var saved: Any?

    override func setUp() async throws {
        saved = AppDefaults.store.object(forKey: ViewLayout.runningBalanceKey)
        AppDefaults.store.set(false, forKey: ViewLayout.runningBalanceKey)
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws {
        AppDefaults.store.set(saved, forKey: ViewLayout.runningBalanceKey)
        model = nil
    }

    /// The setting is observed, so a change from the settings window reloads too.
    private func waitUntil(_ condition: () -> Bool) async throws {
        for _ in 0..<300 where !condition() {
            try await Task.sleep(for: .milliseconds(10))
        }
    }

    func testSettingLoadsBalancesForAccountsOnly() async throws {
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.sidebarSelection = .account(account.id)
        XCTAssertTrue(model.listBalances.bookings.isEmpty, "off by default")
        XCTAssertFalse(model.currentFilter.withBalances)

        AppDefaults.store.set(true, forKey: ViewLayout.runningBalanceKey)
        try await waitUntil { !model.listBalances.bookings.isEmpty }
        XCTAssertFalse(model.listBalances.days.isEmpty)
        // the newest booked row carries today's balance of the account
        let newest = try XCTUnwrap(model.bookings.first { !$0.isPending })
        let balance = try XCTUnwrap(model.listBalances.bookings[newest.id])
        XCTAssertEqual(balance.text, Money.format(balance.cents, currency: account.currency))
        XCTAssertEqual(model.listBalances.currency, account.currency)
        // only the list's own pages pay for the balances
        XCTAssertTrue(model.listFilter.withBalances)
        XCTAssertFalse(model.currentFilter.withBalances)

        // a category lists rows of accounts it does not name: no balances, also not in the CSV
        let category = try XCTUnwrap(model.categories.first)
        model.sidebarSelection = .category(category.id)
        XCTAssertTrue(model.listBalances.bookings.isEmpty)
        XCTAssertFalse(model.listFilter.withBalances)
        let categoryExport = try await model.loadExportPage(
            accountIDs: nil, period: .all, bookingIDs: nil, options: nil, withBalances: true)
        XCTAssertTrue(try XCTUnwrap(categoryExport).balances.isEmpty)

        model.sidebarSelection = .account(account.id)
        XCTAssertFalse(model.listBalances.bookings.isEmpty)
        let accountExport = try await model.loadExportPage(
            accountIDs: nil, period: .all, bookingIDs: nil, options: nil, withBalances: true)
        XCTAssertFalse(try XCTUnwrap(accountExport).balances.isEmpty)
        AppDefaults.store.set(false, forKey: ViewLayout.runningBalanceKey)
        try await waitUntil { model.listBalances.bookings.isEmpty }
        XCTAssertTrue(model.listBalances.bookings.isEmpty)
        XCTAssertTrue(model.listBalances.days.isEmpty)
    }

    #if os(macOS)
    /// An account opened as a group of „Alle Konten“ shows its own balance in its own currency.
    func testAnOpenedAccountShowsItsOwnBalance() async throws {
        let dollars = try XCTUnwrap(model.vault).createOfflineAccount(name: "Reise", kind: .cash, currency: "USD", openingCents: 200_00)
        model.offlineStore.accountIDs.insert(dollars)
        model.reloadAccounts()
        let booking = try model.saveManualBooking(accountId: dollars, bookingId: nil, setup: ManualBookingSetup(
            bookingDate: DateText.iso(Date()), amountCents: -99_00, counterparty: "Diner", purpose: "", categoryId: nil, note: ""))
        AppDefaults.store.set(true, forKey: ViewLayout.runningBalanceKey)
        try await waitUntil { !model.listBalances.bookings.isEmpty }
        XCTAssertFalse(model.listBalances.bookings.isEmpty)
        XCTAssertEqual(model.listBalances.currency, "EUR", "all accounts together")

        model.showGroups(true)
        model.groupBookings(by: .account)
        await model.loadGroupedPage()
        let page = try XCTUnwrap(model.groupedPage)
        // the chart itself offers no account without bookings in euros
        let group = BookingGroup(key: .account(accountId: dollars), name: "Reise", bookingCount: 1, sumCents: 99_00)
        model.openGroup(group, in: page, uncategorized: "")
        try await waitUntil { !model.isReloadingList && model.bookings.map(\.id) == [booking] }
        XCTAssertEqual(model.bookings.map(\.id), [booking])
        XCTAssertEqual(model.listBalances.currency, "USD")
        XCTAssertEqual(model.listBalances.bookings[booking]?.text, Money.format(101_00, currency: "USD"))
    }
    #endif
}
