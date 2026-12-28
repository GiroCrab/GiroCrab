import XCTest
import GiroCrabCore
@testable import GiroCrabUI

@MainActor
final class WealthHistoryChartTests: XCTestCase {
    private func point(_ date: String, cash: Int64 = 0, securities: Int64 = 0, tangibles: Int64 = 0, credit: Int64 = 0,
                       liabilities: Int64 = 0, changed: Bool = false) -> WealthHistoryPoint {
        let gross = cash + securities + tangibles + credit
        return WealthHistoryPoint(date: date, cashCents: cash, securitiesCents: securities, tangiblesCents: tangibles,
                                  cardCreditCents: credit, liabilitiesCents: liabilities, grossCents: gross,
                                  netCents: gross + liabilities, coveredDepots: 1, totalDepots: 2, coverageChanged: changed)
    }

    func testSeriesSelectionAndLine() {
        let points = [point("2026-01-01", cash: 1_000, tangibles: 500, liabilities: -300)]
        XCTAssertEqual(WealthHistoryChoice.series(selected: "all", includeLiabilities: true, in: points).map(\.rawValue),
                       ["cash", "securities", "tangibles", "liabilities"])
        // without the debts no debts area; no card credit in the data: no such series
        XCTAssertEqual(WealthHistoryChoice.series(selected: "all", includeLiabilities: false, in: points).map(\.rawValue),
                       ["cash", "securities", "tangibles"])
        XCTAssertEqual(WealthHistoryChoice.series(selected: "securities", includeLiabilities: true, in: points), [.securities])
        // "Nur Summe" (the default) draws only the line; its label follows the debts switch
        XCTAssertEqual(WealthHistoryChoice.series(style: .total, selected: "cash", includeLiabilities: true, in: points), [])
        XCTAssertEqual(WealthScope.all.totalLabel(includingLiabilities: true, propertyHidden: false), "Nettovermögen")
        XCTAssertEqual(WealthScope.all.totalLabel(includingLiabilities: false, propertyHidden: false), "Vermögenswerte")
        XCTAssertTrue(WealthHistoryChoice.series(selected: "all", includeLiabilities: true, in: [point("d", credit: 10)]).contains(.credit))
        // the ids are those of the donut slices; a second click lifts the selection
        XCTAssertEqual(WealthHistorySeries.securities.rawValue, "\(WealthBucket.securities)")
        XCTAssertEqual(WealthHistorySeries.tangibles.rawValue, "\(WealthBucket.tangibles)")
        XCTAssertEqual(WealthHistoryChoice.toggled("cash", current: "all"), "cash")
        XCTAssertEqual(WealthHistoryChoice.toggled("cash", current: "cash"), "all")
        XCTAssertEqual(WealthHistoryChoice.lineCents(points[0], includeLiabilities: true), 1_200)
        XCTAssertEqual(WealthHistoryChoice.lineCents(points[0], includeLiabilities: false), 1_500)
        XCTAssertNotNil(DepotValueHistory.coverageNote(WealthHistoryChoice.coveragePoints(points)))
    }

    /// "Zusätzlich": per currency the value on the Stichtag (else the last day), net or gross; no 0, no
    /// day before the first. The note stays unless the line names every foreign-currency account.
    func testOtherCurrencyLine() throws {
        let usd = CurrencyWealthHistory(currency: "USD", points: [point("2026-01-01", cash: 100_000), point("2026-01-03", cash: 150_000, liabilities: -30_000)])
        let chf = CurrencyWealthHistory(currency: "CHF", points: [point("2026-01-02", securities: 30_000)])
        let text = { (day: String?, net: Bool) in
            WealthHistoryChoice.otherCurrencyText(WealthHistoryChoice.otherCurrencies([chf, usd], on: day, includeLiabilities: net))
        }
        XCTAssertEqual(text(nil, true), "\(Money.format(30_000, currency: "CHF")) · \(Money.format(120_000, currency: "USD"))")
        XCTAssertEqual(text(nil, false), "\(Money.format(30_000, currency: "CHF")) · \(Money.format(150_000, currency: "USD"))")
        XCTAssertEqual(text("2026-01-01", true), Money.format(100_000, currency: "USD"))
        XCTAssertNil(text("2025-12-31", true))
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        account.id = 900; account.currency = "USD"
        let covers = { (ids: WealthHistoryIds, histories: [CurrencyWealthHistory], day: String?) in
            WealthHistoryChoice.covers([account], ids: ids, histories: histories, on: day, includeLiabilities: true)
        }
        let full = { (p: WealthHistoryPoint) in
            var p = p; p.coveredDepots = 0; p.totalDepots = 0; return p
        }
        let usdCash = CurrencyWealthHistory(currency: "USD", points: usd.points.map(full))
        XCTAssertTrue(covers(WealthHistoryIds(cash: [900]), [usdCash], nil))
        XCTAssertFalse(covers(WealthHistoryIds(), [usdCash], nil), "not passed (not in the history)")
        XCTAssertFalse(covers(WealthHistoryIds(cash: [900]), [], nil), "no value in that currency")
        XCTAssertFalse(covers(WealthHistoryIds(cash: [900]), [usdCash], "2025-12-31"), "no value on that day")
        // a USD cash amount does not stand for a USD depot without values on that day (1 of 2 depots)
        XCTAssertFalse(covers(WealthHistoryIds(cash: [900]), [usd], nil))
    }

    /// A series of the Gesamtverlauf filters the lists although its class has no slice today.
    func testHistorySeriesFiltersWithoutTodaysSlice() {
        let cash = WealthSlice(id: "cash", label: "Cash", cents: 100, color: .blue)
        XCTAssertFalse(WealthView.SliceFilter(selected: "securities", slices: [cash]).isActive)
        let kept = WealthView.SliceFilter(selected: "securities", slices: [cash], alsoKept: ["securities"])
        XCTAssertTrue(kept.keeps("securities"))
        XCTAssertFalse(kept.keeps("cash"))
    }

    func testThinningKeepsLastPointAndCoverageChanges() {
        let points = (0..<1_000).map { point(String(format: "d%04d", $0), cash: Int64($0), changed: $0 == 501) }
        let thinned = WealthHistoryChoice.thinned(points, maxPoints: 100)
        XCTAssertLessThan(thinned.count, 130)
        XCTAssertEqual(thinned.last?.date, points.last?.date)
        XCTAssertTrue(thinned.contains { $0.coverageChanged })
        XCTAssertEqual(WealthHistoryChoice.thinned(Array(points.prefix(50)), maxPoints: 100).count, 50)
    }

    /// The demo vault: every list is filled, hidden property leaves only its items out, and the core delivers the days.
    func testDemoVaultDeliversAGesamtverlauf() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let accounts = model.allAccounts
        let tangibleIds = Set(accounts.map(\.id).filter { model.isTangible($0) })
        let depots = WealthSummary(accounts: accounts, tangibleIds: tangibleIds).depots
        let make = { (hidden: Set<Int64>) in
            WealthHistoryIds.make(accounts: accounts, depots: depots, tangibleIds: tangibleIds, items: { model.assetItems($0) }, hiddenItems: hidden)
        }
        let ids = make([])
        XCTAssertFalse(ids.cash.isEmpty || ids.depots.isEmpty || ids.items.isEmpty || ids.liabilities.isEmpty, "\(ids)")
        XCTAssertTrue(Set(ids.cash).isDisjoint(with: tangibleIds))
        let without = make([ids.items[0]])
        XCTAssertEqual(without.items, Array(ids.items.dropFirst()))
        XCTAssertEqual(without.cash, ids.cash)
        let points = try await model.vaultOffMain {
            try $0.wealthHistory(cashIds: ids.cash, depotIds: ids.depots, itemIds: ids.items, liabilityIds: ids.liabilities, days: 90)
        }
        XCTAssertEqual(points?.count, 90)
        XCTAssertTrue(points?.contains { $0.cashCents != 0 && $0.liabilitiesCents < 0 && $0.tangiblesCents > 0 } ?? false)
    }

    /// Hand-made accounts: which lists each account lands in. The debts list does not depend on the
    /// "Kredite und Karten abziehen" switch (`make` has none): the card credit needs it either way.
    func testIdsPerBucketCurrencyArchiveAndOwner() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let base = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking && $0.currency == "EUR" && $0.inHistory })
        let tangible = try XCTUnwrap(model.allAccounts.first { model.isTangible($0.id) })
        let demoItems = model.assetItems(tangible.id).map(\.id)
        func account(_ id: Int64, _ kind: AccountKind, currency: String = "EUR", history: Bool = true, archived: Bool = false, owner: String = "A") -> Account {
            var a = base
            a.id = id; a.kind = kind; a.currency = currency; a.inHistory = history
            a.archivedUnix = archived ? 1 : nil; a.owner = owner
            return a
        }
        let accounts = [account(1, .checking), account(2, .savings, currency: "USD"), account(3, .checking, history: false),
                        account(4, .brokerage), account(5, .brokerage, archived: true), account(tangible.id, .brokerage),
                        account(7, .creditCard), account(8, .loan, owner: "B")]
        let make = { (list: [Account], hidden: Set<Int64>, any: Bool) in
            WealthHistoryIds.make(accounts: list, depots: list.filter { $0.id == 4 }, tangibleIds: [tangible.id],
                                  items: { $0 == tangible.id ? model.assetItems($0) : [] }, hiddenItems: hidden, anyCurrency: any)
        }
        let ids = make(accounts, [], false)
        XCTAssertEqual(ids.cash, [1])
        XCTAssertEqual(ids.depots, [4, 5])
        XCTAssertEqual(ids.items, demoItems)
        XCTAssertEqual(ids.liabilities, [7, 8])
        // "Immobilien ausblenden": only the hidden items leave
        let hidden = make(accounts, Set(demoItems.prefix(1)), false)
        XCTAssertEqual(hidden.items, Array(demoItems.dropFirst()))
        XCTAssertEqual(hidden.cash, ids.cash)
        // other currencies: the same buckets without the EUR filter
        XCTAssertEqual(make(accounts, [], true).cash, [1, 2])
        // owner filter: the view passes only the owner's accounts
        let owned = make(accounts.filter(WealthOwnerFilter.owner("B").keeps), [], false)
        XCTAssertEqual(owned.liabilities, [8])
        XCTAssertTrue(owned.cash.isEmpty && owned.depots.isEmpty)
    }

    func testSelectionAfterSwitches() {
        XCTAssertEqual(WealthHistoryChoice.kept("liabilities", style: .split, includeLiabilities: false), "all")
        XCTAssertEqual(WealthHistoryChoice.kept("liabilities", style: .split, includeLiabilities: true), "liabilities")
        XCTAssertEqual(WealthHistoryChoice.kept("cash", style: .total, includeLiabilities: true), "all")
        XCTAssertEqual(WealthHistoryChoice.kept("cash", style: .split, includeLiabilities: false), "cash")
        // a donut slice that is no series (an owner's account) stays
        XCTAssertEqual(WealthHistoryChoice.kept("42", style: .total, includeLiabilities: true), "42")
    }
}
