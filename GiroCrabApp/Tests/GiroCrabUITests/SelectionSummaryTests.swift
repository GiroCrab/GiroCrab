import XCTest
import SwiftUI
import GiroCrabCore
@testable import GiroCrabUI

/// #878: count and sum of the selected bookings, over all accounts, one sum per currency.
@MainActor
final class SelectionSummaryTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws { model = nil }

    func testNoTotalsWithoutSelection() {
        model.selectedBookingIDs = []
        XCTAssertTrue(model.selectionTotals.isEmpty)
        XCTAssertFalse(model.isMultiSelection)
    }

    func testTotalsSumSelectionPerCurrency() throws {
        let bookings = Array(model.visibleBookings.prefix(5))
        try XCTSkipIf(bookings.count < 2, "demo vault has too few bookings")
        model.selectedBookingIDs = Set(bookings.map(\.id))
        XCTAssertTrue(model.isMultiSelection)
        let totals = model.selectionTotals
        for t in totals {
            let expected = bookings.filter { $0.currency == t.currency }.reduce(Int64(0)) { $0 + $1.amountCents }
            XCTAssertEqual(t.cents, expected, t.currency)
        }
        XCTAssertEqual(totals.map(\.currency), totals.map(\.currency).sorted())
        XCTAssertEqual(Set(totals.map(\.currency)), Set(bookings.map(\.currency)))
    }

    func testTotalsUpdateWhenSelectionChanges() throws {
        let bookings = Array(model.visibleBookings.prefix(3))
        try XCTSkipIf(bookings.count < 3, "demo vault has too few bookings")
        model.selectedBookingIDs = Set(bookings.map(\.id))
        let all = model.selectionTotals.reduce(Int64(0)) { $0 + $1.cents }
        model.selectedBookingIDs.remove(bookings[0].id)
        let fewer = model.selectionTotals.reduce(Int64(0)) { $0 + $1.cents }
        XCTAssertEqual(all - fewer, bookings[0].amountCents)
    }

    func testCategorizerFormatsSingleAndGroupedAmountsInTheirOwnCurrency() throws {
        var usd = try XCTUnwrap(model.visibleBookings.first)
        usd.id = 1; usd.amountCents = -300; usd.currency = "USD"
        var eur = usd
        eur.id = 2; eur.amountCents = 1000; eur.currency = "EUR"
        var refund = usd
        refund.id = 3; refund.amountCents = 100; refund.currency = "usd"

        XCTAssertEqual(CategorizerAmounts([usd]).amounts, [Money.format(-300, currency: "USD")])
        XCTAssertEqual(CategorizerAmounts([usd, eur]).amounts, [
            Money.format(1000, currency: "EUR"), Money.format(-300, currency: "USD")
        ])
        XCTAssertEqual(CategorizerAmounts([usd, refund]).amounts, [Money.format(-200, currency: "USD")])
    }

    func testCategorizerWrapsAmountsAtLargeTextSize() throws {
        let view = try categorizerAmounts(-123_456_789).environment(\.textScale, AppTextSize.larger.scale)
        XCTAssertGreaterThan(try DrawnContent(view.frame(width: 150)).size.height,
                             try DrawnContent(view.frame(width: 520)).size.height)
    }

    /// Mask widths and line breaks must not depend on the hidden amounts either.
    func testCategorizerHiddenAmountsAreAllAlike() throws {
        func drawn(_ cents: Int64, _ redaction: ReportRedaction) throws -> DrawnContent {
            try DrawnContent(categorizerAmounts(cents).environment(\.reportRedaction, redaction))
        }
        XCTAssertTrue(try drawn(-123_456_789, []).contains(Money.format(-123_456_789, currency: "USD")))
        for mode: ReportRedaction in [.amounts, .personal] {
            let hidden = try drawn(-123_456_789, mode)
            for cents: Int64 in [-123_456_789, 1] {
                let amounts = try categorizerAmounts(cents)
                try assertMasked(amounts.environment(\.reportRedaction, mode), secrets: amounts.amounts)
            }
            try hidden.assertSameLayout(as: drawn(1, mode))
        }
    }

    private func categorizerAmounts(_ cents: Int64) throws -> CategorizerAmounts {
        var a = try XCTUnwrap(model.visibleBookings.first)
        a.id = 1; a.currency = "EUR"; a.amountCents = cents
        var b = a
        b.id = 2; b.currency = "USD"
        return CategorizerAmounts([a, b])
    }

    func testCoreFlowsAndBalanceStaySeparateByCurrency() throws {
        let row = try XCTUnwrap(model.visibleBookings.first)
        func booking(_ id: Int64, _ amount: Int64, _ currency: String) -> Booking {
            var b = row
            b.id = id; b.amountCents = amount; b.currency = currency
            return b
        }
        let rows = [booking(1, 900, ""), booking(2, 100, "eur"), booking(3, -300, "USD")]
        // A transfer, an expense refund and a split with both income and expenses.
        let shares: [Int64: BookingKpiShare] = [
            1: BookingKpiShare(bookingId: 1, currency: "EUR", incomeCents: 0, expenseCents: 0),
            2: BookingKpiShare(bookingId: 2, currency: "EUR", incomeCents: 0, expenseCents: 100),
            3: BookingKpiShare(bookingId: 3, currency: "USD", incomeCents: 200, expenseCents: -500)
        ]
        XCTAssertEqual(SelectionTotal.grouped(rows, shares: shares), [
            SelectionTotal(currency: "EUR", cents: 1000, flow: .init(income: 0, expense: 100)),
            SelectionTotal(currency: "USD", cents: -300, flow: .init(income: 200, expense: -500))
        ])
        var partial = shares
        partial[2] = nil
        partial[3]?.currency = "EUR"
        XCTAssertEqual(SelectionTotal.grouped(rows, shares: partial), [
            SelectionTotal(currency: "EUR", cents: 1000, flow: nil),
            SelectionTotal(currency: "USD", cents: -300, flow: nil)
        ])
    }

    func testSelectionChangesDiscardOldSharesAndReloadAfterEdits() async throws {
        let ids = model.visibleBookings.prefix(3).map(\.id)
        XCTAssertEqual(ids.count, 3)
        model.selectedBookingIDs = Set(ids)
        let first = try XCTUnwrap(model.selectionKpiTask)
        model.selectedBookingIDs = Set(ids.prefix(2))
        XCTAssertTrue(first.isCancelled)
        await model.selectionKpiTask?.value
        XCTAssertEqual(Set(model.selectionShares.keys), model.selectedBookingIDs)
        XCTAssertTrue(model.selectionTotals.allSatisfy { $0.flow != nil })

        let index = try XCTUnwrap(model.bookings.firstIndex { $0.id == ids.first })
        model.bookings[index].amountCents += 1
        XCTAssertTrue(model.selectionShares.isEmpty)
        let reload = try XCTUnwrap(model.selectionKpiTask)
        model.selectedBookingIDs = []
        await reload.value
        XCTAssertTrue(reload.isCancelled)
        XCTAssertTrue(model.selectionShares.isEmpty)
    }

    func testRedactedAmountsKeepTheSameLayoutAtNarrowAndWideWidths() throws {
        func drawn(_ totals: [SelectionTotal], _ width: CGFloat?, _ redaction: ReportRedaction) throws -> DrawnContent {
            try DrawnContent(SelectionSummaryContent(count: 4, totals: totals)
                .frame(width: width).environment(\.reportRedaction, redaction))
        }
        // Same net totals in both currencies, very different widths for the subtotals.
        func mixed(_ cents: Int64) -> [SelectionTotal] {
            [
                SelectionTotal(currency: "EUR", cents: 0, flow: .init(income: cents, expense: -cents)),
                SelectionTotal(currency: "USD", cents: 0, flow: .init(income: cents, expense: -cents))
            ]
        }
        // The balance is already visible while the core shares are still loading.
        let small = [SelectionTotal(currency: "EUR", cents: 1, flow: nil)]
        let large = [SelectionTotal(currency: "EUR", cents: -123_456_789, flow: nil)]
        // nil: the ideal width, which gives away the width of every mask
        for width: CGFloat? in [280, 1000, nil] {
            for (a, b, amount) in [(mixed(100), mixed(123_456_789), Int64(123_456_789)), (small, large, -123_456_789)] {
                XCTAssertTrue(try drawn(b, width, []).contains(Money.format(amount, currency: "EUR")))
                for mode: ReportRedaction in [.amounts, .personal] {
                    let hidden = try drawn(b, width, mode)
                    XCTAssertTrue(hidden.contains(String(localized: "Summe")))
                    XCTAssertFalse(hidden.contains(Money.symbol("EUR")))
                    let smallHidden = try drawn(a, width, mode)
                    for (drawing, totals) in [(hidden, b), (smallHidden, a)] {
                        for total in totals {
                            var cents = [total.cents]
                            if let flow = total.flow { cents += [flow.income, flow.expense] }
                            try drawing.assertAbsentFromPDF(cents.map { Money.format($0, currency: total.currency) })
                        }
                    }
                    hidden.assertSameLayout(as: smallHidden)
                }
            }
        }
    }
}
