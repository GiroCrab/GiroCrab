import SwiftUI
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The header band's figure and the one „Diagramm“ setting (`docs/KOPFBAND_UI.md`).
@MainActor
final class BandTests: XCTestCase {
    private func demoModel() -> AppModel {
        AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }

    func testNewBookingsStateTheirFilteredCount() async throws {
        let model = demoModel()
        model.sidebarSelection = .newBookings
        let allCount = model.newCount
        let first = try XCTUnwrap(model.bookings.first)
        model.categoryAccountFilter = [first.accountId]
        let matchingCount = try XCTUnwrap(model.page?.totalCount)
        XCTAssertGreaterThan(matchingCount, 0)
        XCTAssertLessThan(Int(matchingCount), allCount)
        XCTAssertEqual(model.bookingBandFigure?.value, "\(matchingCount)")
        XCTAssertEqual(model.newCount, allCount)

        model.startSelectionLoad()
        XCTAssertNil(model.bookingBandFigure, "the previous page is still visible during the reload")
        await model.selectionLoadTask?.value
        XCTAssertEqual(model.bookingBandFigure?.value, "\(matchingCount)")
    }

    func testBandCategoryTotalIncludesNeutralBookingsWithAccountFilter() throws {
        let model = demoModel()
        let booking = try XCTUnwrap(model.bookings.first { $0.categoryId != nil && $0.flow == .consumption })
        let categoryID = try XCTUnwrap(booking.categoryId)
        model.setCategoryRole(categoryID, .neutral)
        model.sidebarSelection = .category(categoryID)
        model.categoryAccountFilter = [booking.accountId]
        let category = try XCTUnwrap(model.categories.first { $0.id == categoryID })
        let page = try XCTUnwrap(model.page)
        XCTAssertNotEqual(category.totalCents, page.incomeCents + page.expenseCents)
        XCTAssertEqual(model.bookingBandFigure?.value, Money.format(category.totalCents, currency: model.categorySumCurrency))
    }

    func testOverviewBandNamesTheSelectedBookingScope() {
        let model = demoModel()
        XCTAssertEqual(model.bookingBandTitle, model.title)
        model.scope = .everyday
        XCTAssertEqual(model.bookingBandTitle, BookingScope.everyday.title)
        model.scope = .investments
        XCTAssertEqual(model.bookingBandTitle, BookingScope.investments.title)
    }

    func testAccountFilterStatesTheSumOfTheChosenAccounts() throws {
        let model = demoModel()
        model.sidebarSelection = .allAccounts
        let chosen = Array(model.allAccounts.filter { $0.currency == "EUR" }.prefix(2))
        XCTAssertEqual(chosen.count, 2)
        model.categoryAccountFilter = Set(chosen.map(\.id))
        let figure = try XCTUnwrap(model.bookingBandFigure)
        XCTAssertEqual(figure.value, Money.format(chosen[0].balanceCents + chosen[1].balanceCents, currency: "EUR"))
    }

    func testEmptyAccountFilterStillMarksScopeWithUnknownBalanceIncomplete() throws {
        let model = demoModel()
        model.sidebarSelection = .allAccounts
        XCTAssertTrue(model.categoryAccountIDs.isEmpty)
        let known = Money.format(model.liquidBalance, currency: "EUR")
        var unknown = try XCTUnwrap(model.liquidAccounts.first { $0.currency == "EUR" })
        let group = try XCTUnwrap(model.groups.firstIndex { $0.accounts.contains { $0.id == unknown.id } })
        let index = try XCTUnwrap(model.groups[group].accounts.firstIndex { $0.id == unknown.id })
        unknown.balanceUnknown = true
        unknown.balanceCents = 0
        model.groups[group].accounts[index] = unknown
        model.accountsByID[unknown.id] = unknown
        XCTAssertEqual(model.bookingBandFigure?.value, "—")
        XCTAssertEqual(model.bookingBandFigure?.caption, String(localized: "Saldo unbekannt"))

        // An explicitly reported zero is a known balance, not an unknown one.
        let before = try XCTUnwrap(demoModel().account(for: unknown.id)).balanceCents
        XCTAssertNotEqual(before, 0)
        unknown.balanceUnknown = false
        model.groups[group].accounts[index] = unknown
        model.accountsByID[unknown.id] = unknown
        let value = try XCTUnwrap(model.bookingBandFigure).value
        XCTAssertEqual(value, Money.format(eurSum(model.liquidAccounts), currency: "EUR"))
        XCTAssertNotEqual(value, known, "the account counts with its 0 now")
    }

    private func eurSum(_ accounts: [Account]) -> Int64 {
        accounts.filter { $0.currency == "EUR" }.reduce(0) { $0 + $1.balanceCents }
    }

    func testUnknownBalanceIsNoFigureInAnyLineOfTheHeader() throws {
        let model = demoModel()
        func mark(_ account: Account, currency: String? = nil) throws {
            let g = try XCTUnwrap(model.groups.firstIndex { $0.accounts.contains { $0.id == account.id } })
            let i = try XCTUnwrap(model.groups[g].accounts.firstIndex { $0.id == account.id })
            model.groups[g].accounts[i].balanceUnknown = true
            model.groups[g].accounts[i].balanceCents = 0
            if let currency { model.groups[g].accounts[i].currency = currency }
            model.accountsByID[account.id] = model.groups[g].accounts[i]
        }
        model.sidebarSelection = .allAccounts
        XCTAssertNotNil(model.headerOverallTotal)
        // outside „Verfügbar“: its figure stays, the total of all accounts below it is incomplete
        let liquid = Set(model.liquidAccounts.map(\.id))
        try mark(try XCTUnwrap(model.allAccounts.first { $0.inTotal && $0.currency == "EUR" && !liquid.contains($0.id) }))
        XCTAssertEqual(try XCTUnwrap(model.bookingBandFigure).value, Money.format(eurSum(model.liquidAccounts), currency: "EUR"))
        XCTAssertNil(model.headerOverallTotal)

        // a foreign account only marks its own currency
        try mark(try XCTUnwrap(model.liquidAccounts.first { $0.currency == "EUR" }), currency: "USD")
        XCTAssertEqual(model.headerUnknownCurrencies, ["USD"])
        XCTAssertEqual(try XCTUnwrap(model.bookingBandFigure).value, Money.format(eurSum(model.liquidAccounts), currency: "EUR"))

        // without a selection the header sums the same accounts
        try mark(try XCTUnwrap(model.liquidAccounts.first { $0.currency == "EUR" }))
        model.sidebarSelection = nil
        XCTAssertEqual(model.bookingBandFigure?.value, "—")
    }

    func testFoldedChartStaysHiddenAfterTheUpdate() {
        let defaults = UserDefaults(suiteName: testDefaultsSuite("BandTests"))!
        defaults.set(true, forKey: ViewLayout.headerChartCollapsedKey)
        ViewLayout.migrateDiagramSwitch(defaults)
        XCTAssertTrue(defaults.bool(forKey: ViewLayout.compactHeaderKey))
        XCTAssertNil(defaults.object(forKey: ViewLayout.headerChartCollapsedKey))
        // switched on again by the user: a later start leaves it on
        defaults.set(false, forKey: ViewLayout.compactHeaderKey)
        ViewLayout.migrateDiagramSwitch(defaults)
        XCTAssertFalse(defaults.bool(forKey: ViewLayout.compactHeaderKey))
    }

    #if os(macOS)
    /// The band of a depot is built like an account's and no higher: figure, label, one more line.
    func testTheBandHasTheSameHeightWithTwoAndThreeLines() throws {
        let two = ViewBand { Text(verbatim: "Depot") } value: { Text(verbatim: "1,00 €") } caption: { Text(verbatim: "Depotwert") } extra: { EmptyView() }
        let three = ViewBand { Text(verbatim: "Karte") } value: { Text(verbatim: "1,00 €") } caption: { Text(verbatim: "Kontostand") }
            extra: { Text(verbatim: "Verfügbar") }
        XCTAssertEqual(try DrawnContent(two.frame(width: 700)).size.height, ViewLayout.bandHeight)
        XCTAssertEqual(try DrawnContent(three.frame(width: 700)).size.height, ViewLayout.bandHeight)
    }
    #endif
}
