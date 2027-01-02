import XCTest
import GiroCrabCore
@testable import GiroCrabUI

@MainActor
final class WealthSummaryTests: XCTestCase {
    func testDemoVaultSplitsCashAssetsAndLiabilities() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        let s = WealthSummary(accounts: model.allAccounts)
        XCTAssertEqual(s.netCents, s.cashCents + s.assetsCents + s.creditCents + s.liabilitiesCents)
        let included = s.cash + s.depots + s.liabilities
        XCTAssertTrue(included.allSatisfy { $0.archivedUnix == nil && $0.inTotal && $0.currency == "EUR" })
        XCTAssertTrue(s.cash.allSatisfy { [.checking, .savings, .timeDeposit, .cash, .paymentService].contains($0.kind) })
        XCTAssertTrue(s.depots.allSatisfy { $0.kind == .brokerage })
        XCTAssertTrue(s.liabilities.allSatisfy { $0.kind == .creditCard || $0.kind == .loan })
    }

    func testPositionsAreSummedAcrossDepotsByIsin() {
        func h(_ isin: String, _ q: Double, _ v: Int64) -> Holding {
            Holding(isin: isin, wkn: "", name: isin, quantity: q, currentPriceCents: 0, purchasePriceCents: 0, valueCents: v)
        }
        let p = WealthPosition.aggregate([[h("A", 1, 100), h("B", 2, 600)], [h("A", 3, 400)]])
        XCTAssertEqual(p.map(\.isin), ["B", "A"])
        XCTAssertEqual(p.first { $0.isin == "A" }?.quantity, 4)
        XCTAssertEqual(p.first { $0.isin == "A" }?.valueCents, 500)
    }

    func testNetWorthCanExcludeLiabilities() {
        var s = WealthSummary()
        s.buckets[.cash] = []
        XCTAssertEqual(s.netCents(includingLiabilities: false), s.cashCents + s.assetsCents + s.creditCents)
        XCTAssertEqual(s.netCents(includingLiabilities: true), s.netCents)
    }

    func testUnknownBalancesMarkOnlyTheSumsTheyBelongTo() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        func summary(unknown kind: AccountKind?) -> WealthSummary {
            WealthSummary(accounts: model.allAccounts.map { account in
                var a = account
                a.balanceUnknown = a.kind == kind
                return a
            })
        }
        XCTAssertTrue(model.allAccounts.contains { $0.kind == .loan && $0.inTotal && $0.currency == "EUR" })
        let known = summary(unknown: nil)
        XCTAssertFalse(known.unknownNet(includingLiabilities: true))

        let cash = summary(unknown: .checking)
        XCTAssertTrue(cash.unknownGross)
        XCTAssertFalse(cash.unknownLiabilities)
        XCTAssertTrue(cash.unknownNet(includingLiabilities: false))
        XCTAssertFalse(cash.scoped(to: .securities).unknownNet(includingLiabilities: true))

        let debts = summary(unknown: .loan)
        XCTAssertFalse(debts.unknownGross)
        XCTAssertTrue(debts.unknownNet(includingLiabilities: true))
        XCTAssertFalse(debts.unknownNet(includingLiabilities: false), "debts left out cannot make the total incomplete")

        // the debt list and its switch keep a loan whose 0 is only a placeholder
        XCTAssertTrue(debts.debtAccounts.contains { $0.kind == .loan })
        let zero = WealthSummary(accounts: model.allAccounts.map { var a = $0; a.balanceCents = 0; return a })
        XCTAssertTrue(zero.debtAccounts.isEmpty)
        let open = WealthSummary(accounts: model.allAccounts.map { var a = $0; a.balanceCents = 0; a.balanceUnknown = a.kind == .loan; return a })
        XCTAssertEqual(Set(open.debtAccounts.map(\.kind)), [.loan])

        // a card can hold credit, which counts as an asset also while the debts are left out
        XCTAssertTrue(model.allAccounts.contains { $0.kind == .creditCard && $0.inTotal && $0.currency == "EUR" })
        let card = summary(unknown: .creditCard)
        XCTAssertTrue(card.unknownGross)
        XCTAssertTrue(card.unknownNet(includingLiabilities: false))
    }

    func testOverallTotalLabelRespondsToBothSwitches() {
        let scope = WealthScope.all
        XCTAssertEqual(scope.totalLabel(includingLiabilities: true, propertyHidden: false), "Nettovermögen")
        XCTAssertEqual(scope.totalLabel(includingLiabilities: true, propertyHidden: true), "Nettovermögen ohne Immobilien")
        XCTAssertEqual(scope.totalLabel(includingLiabilities: false, propertyHidden: false), "Vermögenswerte")
        XCTAssertEqual(scope.totalLabel(includingLiabilities: false, propertyHidden: true), "Vermögenswerte ohne Immobilien")
    }

    func testTabbedTotalsKeepTheirOwnLabelsWithOverallFilters() {
        XCTAssertEqual(WealthScope.cash.totalLabel(includingLiabilities: false, propertyHidden: true), "Cash gesamt")
        XCTAssertEqual(WealthScope.securities.totalLabel(includingLiabilities: false, propertyHidden: true), "Depotwert gesamt")
        XCTAssertEqual(WealthScope.tangibles.totalLabel(includingLiabilities: false, propertyHidden: true), "Sachwert gesamt")
    }

    func testDayChangeAndGainAreSummedOnlyWhereReported() {
        func h(_ v: Int64, prev: Int64?, gain: Int64?) -> Holding {
            Holding(isin: "A", wkn: "", name: "A", quantity: 1, currentPriceCents: 0, purchasePriceCents: 0, valueCents: v,
                    prevDayPriceCents: nil, prevDayValueCents: prev, profitLossPurchaseCents: gain,
                    profitLossPurchaseRel: nil, profitLossPrevDayCents: nil, profitLossPrevDayRel: nil, custodyType: "")
        }
        let p = WealthPosition.aggregate([[h(1000, prev: 900, gain: 50)], [h(500, prev: nil, gain: nil)]])
        XCTAssertEqual(p.first?.dayChangeCents, 100) // only the depot that reports the previous day
        XCTAssertEqual(p.first?.gainCents, 50)
        XCTAssertNil(WealthPosition.aggregate([[h(10, prev: nil, gain: nil)]]).first?.dayChangeCents)
    }

    func testIncomeSumsLastYearOnlyAndCountsTradeCosts() {
        func t(_ d: SecurityDirection, _ date: String, value: Int64, fees: Int64 = 0, taxes: Int64 = 0, cur: String = "EUR") -> SecurityTransaction {
            SecurityTransaction(id: 0, accountId: 1, externalId: UUID().uuidString, bookingDate: date, settlementDate: "",
                                isin: "", wkn: "", name: "", direction: d, quantity: 0, priceCents: 0, currency: cur,
                                valueCents: value, feesCents: fees, taxesCents: taxes, accruedInterestCents: 0,
                                fxRate: nil, bookingText: "", cashTransactionId: nil)
        }
        let r = WealthIncome.make([
            t(.dividend, "2026-06-01", value: 4000),
            t(.dividend, "2025-01-01", value: 9999), // older than a year
            t(.fee, "2026-05-01", value: -1250),
            t(.buy, "2026-04-01", value: 10000, fees: 100),
            t(.tax, "2026-03-01", value: 500),
            t(.dividend, "2026-02-01", value: 700, cur: "USD"), // foreign currency is skipped
        ], since: "2025-11-14")
        XCTAssertEqual(r, WealthIncome(dividendsCents: 4000, feesCents: 1350, taxesCents: 500))
        XCTAssertTrue(WealthIncome.make([], since: "2025-11-14").isEmpty)
    }

    func testTangibleAccountsAreNotSecurities() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let tangible = Set(model.allAccounts.map(\.id).filter { model.isTangible($0) })
        XCTAssertFalse(tangible.isEmpty)
        let s = WealthSummary(accounts: model.allAccounts, tangibleIds: tangible)
        XCTAssertEqual(Set(s.tangibles.map(\.id)), tangible)
        XCTAssertTrue(s.depots.allSatisfy { !tangible.contains($0.id) })
        // moving an account between asset buckets does not change the total
        XCTAssertEqual(s.assetsCents, WealthSummary(accounts: model.allAccounts).assetsCents)
    }

    func testGainFallsBackToCostPriceWhenTheBankReportsNone() {
        // Quirion: cost price and quantity, no profit/loss field (value 1200 against 10 × 100 cost)
        let h = Holding(isin: "A", wkn: "", name: "A", quantity: 10, currentPriceCents: 120, purchasePriceCents: 100, valueCents: 1200)
        XCTAssertEqual(WealthPosition.aggregate([[h]]).first?.gainCents, 200)
        let none = Holding(isin: "B", wkn: "", name: "B", quantity: 10, currentPriceCents: 120, purchasePriceCents: 0, valueCents: 1200)
        XCTAssertNil(WealthPosition.aggregate([[none]]).first?.gainCents) // no cost price: stays unknown
    }

    func testCashIsGroupedByKindWithSubtotals() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let base = try XCTUnwrap(model.allAccounts.first {
            $0.kind == .checking && $0.inTotal && $0.archivedUnix == nil && $0.currency == "EUR"
        })
        func account(_ id: Int64, _ kind: AccountKind, _ cents: Int64) -> Account {
            var a = base
            a.id = id
            a.kind = kind
            a.balanceCents = cents
            return a
        }
        let s = WealthSummary(accounts: [
            account(1, .checking, 1_000), account(2, .timeDeposit, 5_000), account(3, .checking, 2_000),
            account(7, .paymentService, 3_000), account(4, .savings, 3_000), account(5, .cash, 3_000),
            account(6, .brokerage, 9_999),
        ])
        let groups = s.cashByKind
        // largest subtotal first, equal ones in the order of the "Kontoart" sidebar sections (#1620):
        // Bargeld before Zahlungsdienste; the depot is no cash
        XCTAssertEqual(groups.map(\.kind), [.timeDeposit, .checking, .savings, .cash, .paymentService])
        XCTAssertEqual(groups.map(\.cents), [5_000, 3_000, 3_000, 3_000, 3_000])
        // each heading is the name of the kind's section in the "Kontoart" sidebar view (#1620):
        // a demo cash account sits in exactly that section
        let cashAccounts = model.allAccounts.filter { WealthBucket.bucket(for: $0) == .cash && $0.archivedUnix == nil }
        XCTAssertFalse(cashAccounts.isEmpty)
        for a in cashAccounts {
            let section = try XCTUnwrap(model.groups.first { $0.id == a.groupId }, a.name)
            XCTAssertEqual(CashKindGroup(kind: a.kind, accounts: [a]).title, section.name, a.name)
        }
        XCTAssertEqual(groups.first { $0.kind == .checking }?.accounts.map(\.id).sorted(), [1, 3])
        XCTAssertEqual(groups.reduce(0) { $0 + $1.cents }, s.cashCents)
        XCTAssertEqual(Set(groups.map(\.id)).count, groups.count)
        XCTAssertTrue(WealthSummary(accounts: []).cashByKind.isEmpty)
    }

    /// #1630: a Bausparvertrag is cash in "Vermögen" (a credit, no debt) but not money at hand, so
    /// "Verfügbar" leaves it out; "Kontoart ändern" puts it into its own section.
    func testBuildingSavingsIsCashButNotAtHand() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let savings = try XCTUnwrap(model.allAccounts.first { $0.kind == .savings && $0.inTotal })
        XCTAssertTrue(model.liquidAccounts.map(\.id).contains(savings.id))
        XCTAssertTrue(AccountKind.importChoices.contains(.buildingSavings))

        let totalsBefore = model.totalsVersion
        model.setAccountKind(savings.id, to: .buildingSavings)
        // "Verfügbar" and its history count other accounts now: the totals reload
        XCTAssertGreaterThan(model.totalsVersion, totalsBefore)
        let contract = try XCTUnwrap(model.allAccounts.first { $0.id == savings.id })
        XCTAssertEqual(contract.kind, .buildingSavings)
        XCTAssertEqual(WealthBucket.bucket(for: contract), .cash)
        XCTAssertFalse(model.liquidAccounts.map(\.id).contains(contract.id), "„Verfügbar“ counts money at hand only")
        XCTAssertTrue(WealthSummary(accounts: model.allAccounts).cashByKind.contains { $0.kind == .buildingSavings })
        let section = try XCTUnwrap(model.groups.first { $0.id == contract.groupId })
        XCTAssertEqual(section.name, accountKindSection(kind: .buildingSavings).name)
    }

    /// Review of #1650: when the last account of the selected section takes another kind, the
    /// selection does not widen to all accounts under the old section's name.
    func testAnEmptiedSectionIsNotLeftSelected() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let single = try XCTUnwrap(model.groups.first { $0.accounts.count == 1 && $0.accounts[0].kind != .buildingSavings })
        model.sidebarSelection = .group(single.id)
        model.setAccountKind(single.accounts[0].id, to: .buildingSavings)
        XCTAssertEqual(model.sidebarSelection, .allAccounts)
    }

    func testPositiveCardBalanceStaysAnAssetWhenDebtsAreLeftOut() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var card = try XCTUnwrap(model.allAccounts.first { $0.kind == .creditCard })
        card.balanceCents = 5_000
        let s = WealthSummary(accounts: [card])
        XCTAssertEqual(s.creditCents, 5_000)
        XCTAssertEqual(s.liabilitiesCents, 0)
        XCTAssertEqual(s.netCents(includingLiabilities: false), 5_000)
        XCTAssertEqual(s.netCents(includingLiabilities: true), 5_000)
        card.balanceCents = -3_000
        let debt = WealthSummary(accounts: [card])
        XCTAssertEqual(debt.netCents(includingLiabilities: true), -3_000)
        XCTAssertEqual(debt.netCents(includingLiabilities: false), 0)
    }

    // MARK: Sachwerte in the wealth view

    private func tangible(source: String = "manual", quantity: Double = 1, bought: Double? = nil, paid: Int64? = nil,
                          unitCost: Int64 = 0, unit: Int64 = 0, value: Int64, symbol: String = "", sold: Bool = false) -> AssetItem {
        AssetItem(id: 7, accountId: 3,
                  setup: AssetItemSetup(name: "Item", priceSource: source, weightGrams: 0, purityPermille: 1000,
                                        interpolation: .step, purchaseDate: "2024-01-01", quantity: bought ?? quantity,
                                        purchasePriceCents: paid, startValueCents: nil, note: "", symbol: symbol),
                  holding: Holding(isin: "", wkn: "", name: "Item", quantity: quantity, currentPriceCents: unit,
                                   purchasePriceCents: unitCost, valueCents: value),
                  quantities: [], values: [], valueDate: "2026-11-14", missingPriceDate: nil, sold: sold)
    }

    func testTangibleGainUsesTheTotalPaidWhileTheQuantityIsUnchanged() throws {
        // 3 pieces for 1000,00 in total: 333,33 per piece would lose a cent
        let item = tangible(quantity: 3, paid: 100_000, unitCost: 33_333, unit: 40_000, value: 120_000)
        let gain = try XCTUnwrap(WealthView.tangibleGain(item))
        XCTAssertEqual(gain.cents, 20_000)
        XCTAssertEqual(gain.percent, 20, accuracy: 0.0001)
        // one piece sold: the per-piece purchase price of the holding applies
        let rest = tangible(quantity: 2, bought: 3, paid: 100_000, unitCost: 33_333, unit: 40_000, value: 80_000)
        XCTAssertEqual(WealthView.tangibleGain(rest)?.cents, 80_000 - 66_666)
        // no purchase price at all: unknown, not zero
        XCTAssertNil(WealthView.tangibleGain(tangible(value: 5_000)))
        let loss = try XCTUnwrap(WealthView.tangibleGain(tangible(paid: 10_000, unitCost: 10_000, value: 7_500)))
        XCTAssertEqual(loss.cents, -2_500)
        XCTAssertEqual(loss.percent, -25, accuracy: 0.0001)
    }

    func testTangibleDayChangeOnlyForAutomaticPrices() {
        let gold = tangible(source: "XAU", quantity: 2, unit: 250_000, value: 500_000)
        XCTAssertEqual(WealthView.tangibleDayChange(gold, previousUnitCents: 248_000), 4_000)
        XCTAssertEqual(WealthView.tangibleDayChange(gold, previousUnitCents: 250_000), 0) // no new price
        XCTAssertNil(WealthView.tangibleDayChange(gold, previousUnitCents: nil))
        let car = tangible(unit: 1_500_000, value: 1_500_000)
        XCTAssertNil(WealthView.tangibleDayChange(car, previousUnitCents: 1_400_000))
    }

    func testTangibleRowCarriesSymbolGainAndItem() {
        let car = tangible(paid: 2_000_000, unitCost: 2_000_000, unit: 1_500_000, value: 1_500_000, symbol: "car.side.fill")
        let row = WealthView.TangibleRow(item: car)
        XCTAssertEqual(row.id, "i7")
        XCTAssertEqual(row.symbol, "car.side.fill")
        XCTAssertEqual(row.item.accountId, 3)
        XCTAssertEqual(row.gainCents, -500_000)
        XCTAssertNil(row.dayChangeCents)
        XCTAssertFalse(row.automatic)
        // without an own icon: the default of the price source
        XCTAssertEqual(WealthView.TangibleRow(item: tangible(source: "XAU", value: 1)).symbol,
                       AssetSymbols.defaultSymbol(source: "XAU"))
        XCTAssertEqual(WealthView.TangibleRow(item: tangible(value: 1)).symbol, AssetSymbols.defaultSymbol(source: "manual"))
    }

    func testGainTextIsSignedOnBothFigures() {
        XCTAssertTrue(WealthView.gainText(cents: 12_345, percent: 5.5).hasPrefix("+"))
        XCTAssertTrue(WealthView.gainText(cents: 12_345, percent: 5.5).contains("(+"))
        XCTAssertFalse(WealthView.gainText(cents: -12_345, percent: -5.5).contains("+"))
        XCTAssertFalse(WealthView.gainText(cents: 0, percent: 0).contains("+"))
    }

    func testDemoTangiblesOpenTheirAccountWithTheItemSelected() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let account = try XCTUnwrap(model.allAccounts.first { model.isTangible($0.id) })
        let item = try XCTUnwrap(model.assetItems(account.id).first { !$0.sold })
        // the demo items carry a purchase price: the wealth rows show a gain
        XCTAssertNotNil(WealthView.TangibleRow(item: item).gainCents)
        model.interactiveSidebarSelection = .account(item.accountId)
        if model.assetStore.selected != item.id { model.selectAssetItem(item.id) }
        XCTAssertEqual(model.sidebarSelection, .account(account.id))
        XCTAssertEqual(model.selectedAssetItem(in: account.id)?.id, item.id)
        model.openAssetEditor(accountId: item.accountId, itemId: item.id)
        XCTAssertEqual(model.assetStore.editor?.itemId, item.id)
    }

    func testCoverageIsCountedBeforePositionsAreMerged() {
        func h(_ gain: Int64?, prev: Int64?) -> Holding {
            Holding(isin: "A", wkn: "", name: "A", quantity: 1, currentPriceCents: 0, purchasePriceCents: 0, valueCents: 100,
                    prevDayPriceCents: nil, prevDayValueCents: prev, profitLossPurchaseCents: gain,
                    profitLossPurchaseRel: nil, profitLossPrevDayCents: nil, profitLossPrevDayRel: nil, custodyType: "")
        }
        // the same ISIN in two depots: only the first one reports
        let p = WealthPosition.aggregate([[h(10, prev: 90)], [h(nil, prev: nil)]])
        XCTAssertEqual(p.count, 1)
        let c = WealthPosition.coverage(p)
        XCTAssertEqual(c.lines, 2)
        XCTAssertEqual(c.day, 1)
        XCTAssertEqual(c.gain, 1)
    }

    // MARK: Historical Stichtag snapshot (#2782)

    func testSnapshotDisplayModeNeverFallsBackToLiveWhileLoadingOrFailed() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let baseCash = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking && $0.inTotal && $0.currency == "EUR" })
        let snapA = WealthSnapshotViewData(
            snapshot: WealthSnapshot(
                date: "2026-10-01",
                accounts: [WealthAccountSnapshot(accountId: baseCash.id, currency: "EUR", balanceCents: 100_000, hasData: true,
                                                 valuationDate: "2026-10-01", positionsItemized: false, positionsComplete: false,
                                                 positions: [], tangibleItems: [])],
                missingAccountIds: [], unitemizedDepotIds: [], partiallyItemizedDepotIds: []
            ),
            liveAccounts: [baseCash]
        )

        // Live mode
        let live = WealthDisplayMode.resolve(selectedDate: nil, loaded: nil, error: nil)
        XCTAssertTrue(live.showsBreakdown)
        if case .live = live {} else { XCTFail("nil selectedDate must resolve to .live") }
        // Live -> Date A initial fast load: keep live cards mounted (no unmount flicker) and never show historical banner over live data!
        let loading = WealthDisplayMode.resolve(selectedDate: "2026-10-01", loaded: nil, error: nil)
        XCTAssertTrue(loading.showsBreakdown)
        XCTAssertFalse(loading.showsHistoricalContent)
        XCTAssertNil(loading.snapshot)
        if case .live = loading {} else {
            XCTFail("initial load before first snapshot arrives must keep live cards mounted without historical banner")
        }
        // Date A -> Date B switching: keep Date A smoothly visible (never live!), banner stays on Date A until B arrives.
        let switching = WealthDisplayMode.resolve(selectedDate: "2026-09-01", loaded: snapA, error: nil)
        XCTAssertTrue(switching.showsBreakdown)
        XCTAssertTrue(switching.showsHistoricalContent)
        XCTAssertTrue(switching.isStale)
        XCTAssertEqual(switching.snapshot?.date, "2026-10-01")
        // Loaded exact date
        let ready = WealthDisplayMode.resolve(selectedDate: "2026-10-01", loaded: snapA, error: nil)
        XCTAssertTrue(ready.showsBreakdown)
        XCTAssertTrue(ready.showsHistoricalContent)
        XCTAssertFalse(ready.isStale)
        XCTAssertEqual(ready.snapshot?.date, "2026-10-01")
        // Error / locked vault: must resolve to .failedHistorical (never live!)
        let failed = WealthDisplayMode.resolve(selectedDate: "2026-10-01", loaded: nil, error: "Fehler")
        XCTAssertFalse(failed.showsBreakdown)
        XCTAssertFalse(failed.showsHistoricalContent)
        if case .failedHistorical(let msg) = failed {
            XCTAssertEqual(msg, "Fehler")
        } else {
            XCTFail("error must resolve to .failedHistorical")
        }
    }

    func testAccountsFingerprintChangesOnLocalBalanceOrBookingEdits() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var acc = try XCTUnwrap(model.allAccounts.first)
        let f1 = WealthSnapshotViewData.accountsFingerprint([acc])
        acc.transactionCount += 1
        let f2 = WealthSnapshotViewData.accountsFingerprint([acc])
        acc.balanceCents += 500
        let f3 = WealthSnapshotViewData.accountsFingerprint([acc])
        acc.balanceDate = "2026-12-01"
        let f4 = WealthSnapshotViewData.accountsFingerprint([acc])
        XCTAssertEqual(Set([f1, f2, f3, f4]).count, 4, "every local ledger mutation must invalidate the snapshot reload key")
    }

    func testAccountsFingerprintChangesOnAccountSettingsTheSnapshotCopies() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let base = try XCTUnwrap(model.allAccounts.first { $0.archivedUnix == nil && $0.inTotal })
        let edits: [(String, (inout Account) -> Void)] = [
            ("name", { $0.name += " (neu)" }),
            ("bankName", { $0.bankName += " (neu)" }),
            ("owner", { $0.owner += " Mustermann" }),
            ("inTotal", { $0.inTotal.toggle() }),
            ("inHistory", { $0.inHistory.toggle() }),
            ("archivedUnix", { $0.archivedUnix = 1_700_000_000 }),
            ("userGroupUuid", { $0.userGroupUuid = "group-neu" }),
            ("kind", { $0.kind = $0.kind == .cash ? .savings : .cash }),
            // a computed balance is known from its opening date on: moving it across the Stichtag
            ("openingBalanceDate", { $0.openingBalanceDate = "2020-01-01" }),
            ("openingBalanceCents", { $0.openingBalanceCents = ($0.openingBalanceCents ?? 0) + 1 }),
        ]
        let before = WealthSnapshotViewData.accountsFingerprint([base])
        for (what, edit) in edits {
            var edited = base
            edit(&edited)
            XCTAssertNotEqual(WealthSnapshotViewData.accountsFingerprint([edited]), before,
                              "an edit of \(what) must reload a pinned snapshot")
        }
        // Structured key prevents delimiter collisions when owner/name contain colons
        var splitA = base; splitA.owner = "A"; splitA.name = "B:C"
        var splitB = base; splitB.owner = "A:B"; splitB.name = "C"
        XCTAssertNotEqual(WealthSnapshotViewData.accountsFingerprint([splitA]),
                          WealthSnapshotViewData.accountsFingerprint([splitB]),
                          "owner and name must be compared as separate fields")
    }

    func testEditingAnOlderSachwertValuationReloadsAPinnedSnapshot() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let account = try XCTUnwrap(model.allAccounts.first { model.isTangible($0.id) })
        let house = try XCTUnwrap(model.assetItems(account.id).first { $0.setup.priceSource == "manual" && $0.values.count > 2 })
        // a valuation beneath the newest one: today's value and the account balance stay
        let older = house.values[1]
        let stichtag = older.date
        let fingerprint = WealthSnapshotViewData.accountsFingerprint(model.allAccounts)
        let keyBefore = WealthSnapshotTaskKey.make(selectedDate: stichtag, model: model, syncStamp: "", retryToken: 0)
        let loadedBefore = try await WealthSnapshotViewData.load(date: stichtag, from: model)
        var shown = try XCTUnwrap(loadedBefore)
        let beforeBalance = try XCTUnwrap(shown.accounts.first { $0.id == account.id }).balanceCents

        try model.changeAssets { try $0.setAssetValue(itemId: house.id, date: older.date, valueCents: older.valueCents + 1_000_00) }
        XCTAssertEqual(model.assetItems(account.id).first { $0.id == house.id }?.holding.valueCents, house.holding.valueCents)
        XCTAssertEqual(WealthSnapshotViewData.accountsFingerprint(model.allAccounts), fingerprint,
                       "today's balance stays: the accounts alone do not show the edit")
        let keyAfter = WealthSnapshotTaskKey.make(selectedDate: stichtag, model: model, syncStamp: "", retryToken: 0)
        XCTAssertNotEqual(keyAfter, keyBefore, "the production snapshot task key must change so WealthView reloads")
        if keyAfter != keyBefore {
            let loadedAfter = try await WealthSnapshotViewData.load(date: stichtag, from: model)
            shown = try XCTUnwrap(loadedAfter)
        }
        let afterBalance = try XCTUnwrap(shown.accounts.first { $0.id == account.id }).balanceCents
        XCTAssertEqual(afterBalance, beforeBalance + 1_000_00, "the reloaded pinned snapshot reflects the edited valuation")
    }

    func testAStichtagWithoutAnyKnownValueShowsNoTotalInsteadOfZero() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var account = try XCTUnwrap(model.allAccounts.first { model.isTangible($0.id) && $0.inTotal && $0.currency == "EUR" })
        account.id = 50
        func snapshot(hasData: Bool) -> WealthSnapshotViewData {
            WealthSnapshotViewData(
                snapshot: WealthSnapshot(date: "2025-06-15", accounts: [
                    WealthAccountSnapshot(accountId: 50, currency: "EUR", balanceCents: 0, hasData: hasData, valuationDate: hasData ? "2025-06-15" : "",
                                          positionsItemized: hasData, positionsComplete: hasData, positions: [], tangibleItems: []),
                ], missingAccountIds: hasData ? [] : [50], unitemizedDepotIds: [], partiallyItemizedDepotIds: []),
                liveAccounts: [account])
        }
        // every Sachwerte account is missing on the day: the tab has no total
        let missing = snapshot(hasData: false)
        let none = WealthSummary(accounts: missing.accounts, tangibleIds: [50]).scoped(to: .tangibles)
        XCTAssertTrue(missing.lacksAllData(none, owner: .all, scope: .tangibles, tangibleIds: [50]))
        XCTAssertFalse(missing.lacksAllData(none, owner: .all, scope: .cash, tangibleIds: [50]), "nothing is missing in another tab")
        // an account that held nothing that day is a known 0,00 €
        let empty = snapshot(hasData: true)
        let known = WealthSummary(accounts: empty.accounts, tangibleIds: [50]).scoped(to: .tangibles)
        XCTAssertFalse(empty.lacksAllData(known, owner: .all, scope: .tangibles, tangibleIds: [50]))

        // class cards: a group of unvalued Sachwerte only has no sum, any valued row gives one
        let cls = AssetClassification(securityKey: nil, assetClass: .commodity, assetClassSource: .rule, instrument: .directHolding, instrumentSource: .rule)
        func row(_ cents: Int64, known: Bool) -> WealthClassRow {
            WealthClassRow(id: "r\(cents)\(known)", name: "Gold", accountName: "Sachwerte", cents: cents, scope: .tangibles, classification: cls, valueKnown: known)
        }
        XCTAssertNil(WealthClassRow.knownCents([row(0, known: false), row(0, known: false)]))
        XCTAssertEqual(WealthClassRow.knownCents([row(0, known: false), row(500, known: true)]), 500)
        XCTAssertEqual(WealthClassRow.knownCents([row(0, known: true)]), 0, "a genuine 0 stays a figure")
        XCTAssertEqual(WealthClassRow.knownCents([]), 0)
        // the class total of a tab whose accounts are all missing: no rows and no sum
        XCTAssertNil(WealthClassRow.knownCents([], allMissing: true))
    }

    func testAnOwnerWhoseAccountsAreAllMissingOnTheStichtagShowsNoTotal() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let base = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage && !model.isTangible($0.id) && $0.inTotal && $0.currency == "EUR" })
        var alice = base; alice.id = 60; alice.owner = "Alice"
        var bob = base; bob.id = 61; bob.owner = "Bob"
        func depot(_ id: Int64, known: Bool) -> WealthAccountSnapshot {
            WealthAccountSnapshot(accountId: id, currency: "EUR", balanceCents: 0, hasData: known, valuationDate: known ? "2025-06-13" : "",
                                  positionsItemized: known, positionsComplete: known, positions: [], tangibleItems: [])
        }
        // Alice's depot has no value on the day, Bob's is known and empty (a genuine 0,00 €)
        let data = WealthSnapshotViewData(
            snapshot: WealthSnapshot(date: "2025-06-15", accounts: [depot(60, known: false), depot(61, known: true)],
                                     missingAccountIds: [60], unitemizedDepotIds: [], partiallyItemizedDepotIds: []),
            liveAccounts: [alice, bob])
        func shown(_ owner: WealthOwnerFilter, _ scope: WealthScope) -> WealthSummary {
            WealthSummary(accounts: data.accounts.filter(owner.keeps)).scoped(to: scope)
        }
        for scope in [WealthScope.all, .securities] {
            XCTAssertTrue(data.lacksAllData(shown(.owner("Alice"), scope), owner: .owner("Alice"), scope: scope, tangibleIds: []),
                          "Alice's chip: Keine Daten")
            XCTAssertFalse(data.lacksAllData(shown(.owner("Bob"), scope), owner: .owner("Bob"), scope: scope, tangibleIds: []),
                           "Bob's chip keeps its 0,00 €")
            XCTAssertFalse(data.lacksAllData(shown(.all, scope), owner: .all, scope: scope, tangibleIds: []), "one known account is a total")
        }
        XCTAssertFalse(data.lacksAllData(shown(.owner("Alice"), .cash), owner: .owner("Alice"), scope: .cash, tangibleIds: []),
                       "nothing of hers is missing in the cash tab")
    }

    func testMovingAManualBookingToAnotherDayReloadsAPinnedSnapshot() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let cash = try XCTUnwrap(model.allAccounts.first { $0.name == "Bargeld" })
        func day(_ ago: Int) -> String { DateText.iso(Calendar.current.date(byAdding: .day, value: -ago, to: Date())!) }
        func setup(_ date: String) -> ManualBookingSetup {
            ManualBookingSetup(bookingDate: date, amountCents: -10_00, counterparty: "Kiosk", purpose: "", categoryId: nil, note: "")
        }
        let stichtag = day(2)
        let id = try model.saveManualBooking(accountId: cash.id, bookingId: nil, setup: setup(day(0)))
        for _ in 0..<300 where model.account(for: cash.id)?.balanceCents != cash.balanceCents - 10_00 {
            try await Task.sleep(for: .milliseconds(10))
        }
        let fingerprint = WealthSnapshotViewData.accountsFingerprint(model.allAccounts)
        let keyBefore = WealthSnapshotTaskKey.make(selectedDate: stichtag, model: model, syncStamp: "", retryToken: 0)
        let loadedBefore = try await WealthSnapshotViewData.load(date: stichtag, from: model)
        var shown = try XCTUnwrap(loadedBefore)
        let before = try XCTUnwrap(shown.accounts.first { $0.id == cash.id }).balanceCents

        // only the date changes: the booking moves from today to before the Stichtag
        try model.saveManualBooking(accountId: cash.id, bookingId: id, setup: setup(day(4)))
        XCTAssertEqual(WealthSnapshotViewData.accountsFingerprint(model.allAccounts), fingerprint,
                       "balance, booking count and balance date stay: the accounts alone do not show the edit")
        let keyAfter = WealthSnapshotTaskKey.make(selectedDate: stichtag, model: model, syncStamp: "", retryToken: 0)
        XCTAssertNotEqual(keyAfter, keyBefore, "the production snapshot task key must change so WealthView reloads")
        if keyAfter != keyBefore {
            let loadedAfter = try await WealthSnapshotViewData.load(date: stichtag, from: model)
            shown = try XCTUnwrap(loadedAfter)
        }
        let after = try XCTUnwrap(shown.accounts.first { $0.id == cash.id }).balanceCents
        XCTAssertEqual(after, before - 10_00, "the reloaded pinned snapshot reflects the moved booking")
    }

    func testSnapshotToggleAndBarRangeToggleBehavior() throws {
        let today = "2026-12-07"
        XCTAssertEqual(WealthSnapshotViewData.toggleSelection(clicked: "2026-11-15", current: nil, today: today), "2026-11-15")
        XCTAssertNil(WealthSnapshotViewData.toggleSelection(clicked: "2026-11-15", current: "2026-11-15", today: today),
                     "clicking the already-selected date resets to today")
        XCTAssertNil(WealthSnapshotViewData.toggleSelection(clicked: today, current: nil, today: today),
                     "clicking today stays in live mode")
        XCTAssertEqual(WealthSnapshotViewData.toggleSelection(clicked: "2026-10-01", current: "2026-11-15", today: today), "2026-10-01")
        XCTAssertEqual(WealthSnapshotViewData.oneYearBefore("2026-11-15"), "2025-11-15")
        XCTAssertEqual(WealthSnapshotViewData.oneYearBefore("2024-02-29"), "2023-02-28")

        // Monthly bars across 3 months: clicking a bar selects its last day; clicking the highlighted bar
        // containing a mid-month selection (e.g. chosen in line mode) toggles off back to today!
        var points: [DailyBalance] = []
        for day in 1...31 { points.append(DailyBalance(date: String(format: "2026-10-%02d", day), balanceCents: 100_000)) }
        for day in 1...30 { points.append(DailyBalance(date: String(format: "2026-11-%02d", day), balanceCents: 120_000)) }
        for day in 1...7  { points.append(DailyBalance(date: String(format: "2026-12-%02d", day), balanceCents: 130_000)) }
        let buckets = BalanceBuckets.make(points, unit: .month)
        XCTAssertEqual(buckets.count, 3)

        let octBar = try XCTUnwrap(BalanceChart.bar(at: try XCTUnwrap(DateText.parseISODay("2026-10-12")), in: buckets, unit: .month))
        let novBar = try XCTUnwrap(BalanceChart.bar(at: try XCTUnwrap(DateText.parseISODay("2026-11-05")), in: buckets, unit: .month))
        let decBar = try XCTUnwrap(BalanceChart.bar(at: try XCTUnwrap(DateText.parseISODay("2026-12-02")), in: buckets, unit: .month))

        XCTAssertEqual(WealthSnapshotViewData.toggleRangeSelection(start: DateText.iso(octBar.start), last: DateText.iso(octBar.last), current: nil, today: today), "2026-10-31")
        XCTAssertEqual(WealthSnapshotViewData.toggleRangeSelection(start: DateText.iso(novBar.start), last: DateText.iso(novBar.last), current: "2026-10-31", today: today), "2026-11-30")
        // Mid-month selection inside October bar -> clicking October bar toggles OFF instead of shifting to Oct 31!
        XCTAssertNil(WealthSnapshotViewData.toggleRangeSelection(start: DateText.iso(octBar.start), last: DateText.iso(octBar.last), current: "2026-10-15", today: today))
        // Current-month bar whose last day is today -> resets to live mode (nil)
        XCTAssertNil(WealthSnapshotViewData.toggleRangeSelection(start: DateText.iso(decBar.start), last: DateText.iso(decBar.last), current: nil, today: today))
    }

    func testSnapshotViewDataTransformsSummaryClassificationsAndMissingNotices() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let baseCash = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking && $0.inTotal && $0.currency == "EUR" })
        let baseDepot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage && !model.isTangible($0.id) && $0.inTotal && $0.currency == "EUR" })

        var cash = baseCash; cash.id = 10; cash.balanceCents = 999_999
        var depotCovered = baseDepot; depotCovered.id = 20; depotCovered.balanceCents = 888_888; depotCovered.name = "Depot Alt"
        var depotMissing = baseDepot; depotMissing.id = 21; depotMissing.balanceCents = 777_777; depotMissing.name = "Depot Neu"
        var depotTotalOnly = baseDepot; depotTotalOnly.id = 22; depotTotalOnly.balanceCents = 666_666; depotTotalOnly.name = "Depot Total"
        var depotPartial = baseDepot; depotPartial.id = 23; depotPartial.balanceCents = 555_555; depotPartial.name = "Depot Teilweise"

        let soldClass = AssetClassification(
            securityKey: "isin:IE00BKM4GZ66",
            assetClass: .equity, assetClassSource: .rule,
            instrument: .etf, instrumentSource: .rule
        )
        let snapshot = WealthSnapshot(
            date: "2025-06-15",
            accounts: [
                WealthAccountSnapshot(accountId: 10, currency: "EUR", balanceCents: 250_000, hasData: true,
                                      valuationDate: "2025-06-15", positionsItemized: false, positionsComplete: false,
                                      positions: [], tangibleItems: []),
                WealthAccountSnapshot(accountId: 20, currency: "EUR", balanceCents: 400_000, hasData: true,
                                      valuationDate: "2025-06-13", positionsItemized: true, positionsComplete: true,
                                      positions: [
                                          WealthPositionSnapshot(positionKey: "IE00BKM4GZ66", isin: "IE00BKM4GZ66", wkn: "",
                                                                 name: "EM ETF", currency: "EUR", valueCents: 400_000,
                                                                 quantity: nil, priceCents: nil,
                                                                 classification: soldClass, assetItemId: nil)
                                      ],
                                      tangibleItems: []),
                WealthAccountSnapshot(accountId: 21, currency: "EUR", balanceCents: 0, hasData: false,
                                      valuationDate: "", positionsItemized: false, positionsComplete: false,
                                      positions: [], tangibleItems: []),
                WealthAccountSnapshot(accountId: 22, currency: "EUR", balanceCents: 150_000, hasData: true,
                                      valuationDate: "2025-06-13", positionsItemized: false, positionsComplete: false,
                                      positions: [], tangibleItems: []),
                WealthAccountSnapshot(accountId: 23, currency: "EUR", balanceCents: 100_000, hasData: true,
                                      valuationDate: "2025-06-13", positionsItemized: true, positionsComplete: false,
                                      positions: [
                                          WealthPositionSnapshot(positionKey: "IE00B4L5Y983", isin: "IE00B4L5Y983", wkn: "",
                                                                 name: "World ETF", currency: "EUR", valueCents: 60_000,
                                                                 quantity: 1, priceCents: 60_000,
                                                                 classification: soldClass, assetItemId: nil)
                                      ],
                                      tangibleItems: []),
            ],
            missingAccountIds: [21],
            unitemizedDepotIds: [22],
            partiallyItemizedDepotIds: [23]
        )

        let viewData = WealthSnapshotViewData(snapshot: snapshot, liveAccounts: [cash, depotCovered, depotMissing, depotTotalOnly, depotPartial])
        let summary = WealthSummary(accounts: viewData.accounts)

        // Missing depot (id 21) MUST NOT leak today's balance (777_777) into totals!
        XCTAssertEqual(summary.cashCents, 250_000)
        XCTAssertEqual(summary.cents(.securities), 650_000)
        XCTAssertEqual(summary.netCents, 900_000)
        XCTAssertEqual(viewData.visibleMissingAccounts(owner: .all, scope: .all, tangibleIds: []).map(\.id), [21])
        XCTAssertEqual(viewData.visibleMissingAccounts(owner: .all, scope: .all, tangibleIds: [], bucket: .securities).map(\.id), [21])
        XCTAssertEqual(viewData.visibleMissingAccounts(owner: .all, scope: .cash, tangibleIds: []).map(\.id), [])
        XCTAssertEqual(viewData.visibleUnitemizedDepots(owner: .all, scope: .securities, tangibleIds: []).map(\.id), [22])
        XCTAssertEqual(viewData.visiblePartiallyItemizedDepots(owner: .all, scope: .securities, tangibleIds: []).map(\.id), [23])

        // Historical positions carry classifications and mark unknown quantity/price cleanly (no today day-change)
        let rows = WealthClassRow.make(summary, assets: viewData.classified)
        XCTAssertTrue(rows.contains { $0.classification.assetClass == .equity && $0.cents == 400_000 })
        XCTAssertTrue(rows.contains { $0.classification.assetClass == .cash && $0.cents == 250_000 })
        XCTAssertTrue(rows.contains { $0.classification.assetClass == .unclassified && $0.cents == 150_000 },
                      "total-only depot enters class breakdown as unclassified remainder")
        XCTAssertTrue(rows.contains { $0.classification.assetClass == .unclassified && $0.cents == 40_000 },
                      "partially-itemized depot gap enters class breakdown as unclassified remainder")
        let positions = WealthPosition.aggregate(summary.depots.map { (viewData.classified[$0.id] ?? []).map(\.holding) })
        XCTAssertEqual(positions.count, 2)
        XCTAssertTrue(positions.allSatisfy { $0.dayChangeCents == nil }, "historical snapshot must never fabricate today's day change")
        XCTAssertEqual(viewData.unknownQuantityKeys, [20: ["IE00BKM4GZ66"]])
        XCTAssertEqual(viewData.unknownPriceKeys, [20: ["IE00BKM4GZ66"]])
    }

    func testSnapshotValueIsKnownAlsoWhileTheLiveBalanceIsNot() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var live = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage && !model.isTangible($0.id) })
        live.balanceCents = 0; live.balanceUnknown = true; live.currency = "EUR"; live.inTotal = true; live.archivedUnix = nil
        func day(hasData: Bool) -> WealthSnapshotViewData {
            WealthSnapshotViewData(snapshot: WealthSnapshot(
                date: "2026-06-01",
                accounts: [WealthAccountSnapshot(accountId: live.id, currency: "EUR", balanceCents: hasData ? 50_000 : 0, hasData: hasData,
                                                 valuationDate: hasData ? "2026-05-31" : "", positionsItemized: false, positionsComplete: false,
                                                 positions: [], tangibleItems: [])],
                missingAccountIds: hasData ? [] : [live.id], unitemizedDepotIds: [], partiallyItemizedDepotIds: []), liveAccounts: [live])
        }
        let known = WealthSummary(accounts: day(hasData: true).accounts)
        XCTAssertEqual(known.netCents, 50_000)
        XCTAssertFalse(known.unknownNet(includingLiabilities: true))
        XCTAssertEqual(day(hasData: false).missingAccounts.map(\.balanceUnknown), [true])
    }

    func testSnapshotQuantityAndPriceGapsStayWithTheirDepotAndHideMergedFigures() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let baseDepot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage && !model.isTangible($0.id) && $0.inTotal && $0.currency == "EUR" })
        var alice = baseDepot; alice.id = 30; alice.owner = "Alice"; alice.name = "Depot Alice"
        var bob = baseDepot; bob.id = 31; bob.owner = "Bob"; bob.name = "Depot Bob"
        let world = "IE00B4L5Y983", em = "IE00BKM4GZ66"
        func position(_ isin: String, value: Int64, quantity: Double?, price: Int64?) -> WealthPositionSnapshot {
            WealthPositionSnapshot(positionKey: isin, isin: isin, wkn: "", name: isin == world ? "World ETF" : "EM ETF", currency: "EUR",
                                   valueCents: value, quantity: quantity, priceCents: price,
                                   classification: AssetClassification(securityKey: "isin:\(isin)", assetClass: .equity, assetClassSource: .rule,
                                                                       instrument: .etf, instrumentSource: .rule),
                                   assetItemId: nil)
        }
        func depot(_ id: Int64, _ positions: [WealthPositionSnapshot]) -> WealthAccountSnapshot {
            WealthAccountSnapshot(accountId: id, currency: "EUR", balanceCents: positions.reduce(0) { $0 + $1.valueCents }, hasData: true,
                                  valuationDate: "2025-06-13", positionsItemized: true, positionsComplete: true,
                                  positions: positions, tangibleItems: [])
        }
        // Alice's depot knows quantity and price of the World ETF, Bob's has its value only; both know the EM ETF
        let data = WealthSnapshotViewData(
            snapshot: WealthSnapshot(date: "2025-06-15", accounts: [
                depot(30, [position(world, value: 50_000, quantity: 5, price: 10_000), position(em, value: 20_000, quantity: 2, price: 10_000)]),
                depot(31, [position(world, value: 30_000, quantity: nil, price: nil), position(em, value: 30_000, quantity: 3, price: 10_000)]),
            ], missingAccountIds: [], unitemizedDepotIds: [], partiallyItemizedDepotIds: []),
            liveAccounts: [alice, bob])
        func table(_ owner: WealthOwnerFilter) -> [String: DepotPosition] {
            let rows = WealthSnapshotViewData.securitiesPositions(depots: data.accounts.filter(owner.keeps), assets: data.classified, snapshot: data)
            return Dictionary(uniqueKeysWithValues: rows.map { ($0.holding.isin, $0) })
        }
        func list(_ owner: WealthOwnerFilter) -> [String: WealthPosition] {
            let depots = data.accounts.filter(owner.keeps)
            let rows = WealthPosition.aggregate(depots.map { (data.classified[$0.id] ?? []).map(\.holding) },
                                                lacksQuantity: { data.lacksQuantity(depots[$0].id, $1) })
            return Dictionary(uniqueKeysWithValues: rows.map { ($0.isin, $0) })
        }

        // Alice alone: Bob's gap must not hide her figures
        let hers = try XCTUnwrap(table(.owner("Alice"))[world])
        XCTAssertFalse(hers.hidesQuantity)
        XCTAssertFalse(hers.hidesPrice)
        XCTAssertEqual(hers.holding.quantity, 5)
        XCTAssertEqual(list(.owner("Alice"))[world]?.quantityKnown, true)
        // Bob alone: unknown
        let his = try XCTUnwrap(table(.owner("Bob"))[world])
        XCTAssertTrue(his.hidesQuantity)
        XCTAssertTrue(his.hidesPrice)
        XCTAssertEqual(list(.owner("Bob"))[world]?.quantityKnown, false)

        // Alle: 5 pieces next to the value of both depots would be wrong, so the merged row hides them
        let merged = try XCTUnwrap(table(.all)[world])
        XCTAssertEqual(merged.holding.valueCents, 80_000)
        XCTAssertTrue(merged.hidesQuantity)
        XCTAssertTrue(merged.hidesPrice)
        XCTAssertEqual(merged.clipboardLine, ["World ETF", world, Money.format(80_000)].joined(separator: " · "),
                       "an unknown quantity or price is left out, not copied as 0")
        XCTAssertEqual(list(.all)[world]?.quantityKnown, false)
        XCTAssertEqual(list(.all)[world]?.valueCents, 80_000)
        // both depots report the EM ETF: its quantities add up and stay visible
        let both = try XCTUnwrap(table(.all)[em])
        XCTAssertFalse(both.hidesQuantity)
        XCTAssertFalse(both.hidesPrice)
        XCTAssertEqual(both.holding.quantity, 5)
        XCTAssertEqual(list(.all)[em]?.quantityKnown, true)
        XCTAssertEqual(list(.all)[em]?.quantity, 5)
        // today (no snapshot) nothing is hidden
        let live = WealthSnapshotViewData.securitiesPositions(depots: data.accounts, assets: data.classified, snapshot: nil)
        XCTAssertFalse(live.contains { $0.hidesQuantity || $0.hidesPrice })
    }

    func testSnapshotSachwertWithoutAValuationShowsNoValueAndMarksItsAccountPartial() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var account = try XCTUnwrap(model.allAccounts.first { model.isTangible($0.id) && $0.inTotal && $0.currency == "EUR" })
        account.id = 40
        func item(_ id: Int64, _ name: String, source: String, quantity: Double, unit: Int64, valueDate: String) -> AssetItem {
            AssetItem(id: id, accountId: 40,
                      setup: AssetItemSetup(name: name, priceSource: source, weightGrams: 31.1, purityPermille: 999.9,
                                            interpolation: .step, purchaseDate: "2024-01-01", quantity: quantity,
                                            purchasePriceCents: 400_000, startValueCents: nil, note: "", symbol: ""),
                      holding: Holding(isin: "", wkn: "", name: name, quantity: quantity, currentPriceCents: unit,
                                       purchasePriceCents: 200_000, valueCents: Int64(quantity * Double(unit))),
                      quantities: [], values: [], valueDate: valueDate, missingPriceDate: nil, sold: false)
        }
        let art = item(1, "Bild", source: "manual", quantity: 2, unit: 50_000, valueDate: "2025-01-01")
        // held, but the vault has no gold price on or before the day
        let gold = item(2, "Goldmünze", source: "XAU", quantity: 2, unit: 0, valueDate: "")
        let cls = AssetClassification(securityKey: nil, assetClass: .commodity, assetClassSource: .rule, instrument: .directHolding, instrumentSource: .rule)
        func position(_ item: AssetItem, price: Int64?) -> WealthPositionSnapshot {
            WealthPositionSnapshot(positionKey: "asset:\(item.id)", isin: "", wkn: "", name: item.setup.name, currency: "EUR",
                                   valueCents: item.holding.valueCents, quantity: item.holding.quantity, priceCents: price,
                                   classification: cls, assetItemId: item.id)
        }
        let data = WealthSnapshotViewData(
            snapshot: WealthSnapshot(date: "2025-06-15", accounts: [
                WealthAccountSnapshot(accountId: 40, currency: "EUR", balanceCents: 100_000, hasData: true, valuationDate: "2025-06-15",
                                      positionsItemized: true, positionsComplete: false,
                                      positions: [position(art, price: 50_000), position(gold, price: nil)], tangibleItems: [art, gold]),
            ], missingAccountIds: [], unitemizedDepotIds: [], partiallyItemizedDepotIds: [40]),
            liveAccounts: [account])

        // the banner names the account under Sachwerte, not as a depot with a position gap
        XCTAssertEqual(data.unvaluedTangibleItemIds, [2])
        XCTAssertEqual(data.visiblePartiallyValuedTangibles(owner: .all, scope: .all, tangibleIds: [40]).map(\.id), [40])
        XCTAssertEqual(data.visiblePartiallyValuedTangibles(owner: .all, scope: .tangibles, tangibleIds: [40]).map(\.id), [40])
        XCTAssertTrue(data.visiblePartiallyValuedTangibles(owner: .all, scope: .securities, tangibleIds: [40]).isEmpty)
        XCTAssertTrue(data.visiblePartiallyItemizedDepots(owner: .all, scope: .all, tangibleIds: [40]).isEmpty)
        XCTAssertTrue(data.visibleMissingAccounts(owner: .all, scope: .all, tangibleIds: [40]).isEmpty)

        let rows = TangiblePositions.positions(items: data.tangibleItems[40] ?? [], classified: data.classified[40] ?? [],
                                               unvalued: data.unvaluedTangibleItemIds)
        let unvalued = try XCTUnwrap(rows.first { $0.asset.assetItemId == 2 })
        XCTAssertTrue(unvalued.hidesValue, "no valuation is unknown, not 0,00 €")
        XCTAssertTrue(unvalued.hidesPrice)
        XCTAssertFalse(unvalued.hidesQuantity)
        XCTAssertNil(unvalued.gain, "a value of 0 must not turn into a total loss")
        XCTAssertNil(unvalued.share)
        XCTAssertEqual(unvalued.clipboardLine, "Goldmünze · 2")
        let valued = try XCTUnwrap(rows.first { $0.asset.assetItemId == 1 })
        XCTAssertFalse(valued.hidesValue)
        XCTAssertEqual(valued.holding.valueCents, 100_000)
        XCTAssertNotNil(valued.share)
        // "Direkt gehaltene Immobilien ausblenden" hides the only valued item: headline, owner chip
        // and class total all say "Keine Daten", none of them 0,00 €
        let property = AssetClassification(securityKey: nil, assetClass: .realEstate, assetClassSource: .rule, instrument: .directHolding, instrumentSource: .rule)
        let house = item(3, "Haus", source: "manual", quantity: 1, unit: 100_000, valueDate: "2025-01-01")
        let homeSnapshot = WealthSnapshot(date: "2025-06-15", accounts: [
            WealthAccountSnapshot(accountId: 40, currency: "EUR", balanceCents: 100_000, hasData: true, valuationDate: "2025-06-15",
                                  positionsItemized: true, positionsComplete: false,
                                  positions: [WealthPositionSnapshot(positionKey: "asset:3", isin: "", wkn: "", name: "Haus", currency: "EUR",
                                                                     valueCents: 100_000, quantity: 1, priceCents: 100_000,
                                                                     classification: property, assetItemId: 3),
                                              position(gold, price: nil)],
                                  tangibleItems: [house, gold]),
        ], missingAccountIds: [], unitemizedDepotIds: [], partiallyItemizedDepotIds: [40])
        let home = WealthSnapshotViewData(snapshot: homeSnapshot, liveAccounts: [account])
        for (hidden, expected) in [(true, true), (false, false)] {
            let selection = WealthAssetSelection(summary: WealthSummary(accounts: home.accounts, tangibleIds: [40]), assets: home.classified,
                                                 hideDirectProperty: hidden)
            for scope in [WealthScope.all, .tangibles] {
                let shown = selection.summary.scoped(to: scope)
                XCTAssertEqual(home.lacksAllData(shown, assets: selection.assets, owner: .all, scope: scope, tangibleIds: [40]), expected,
                               "house hidden: \(hidden), \(scope)")
            }
            let rows = WealthClassRow.make(selection.summary, assets: selection.assets, unvalued: home.unvaluedTangibleItemIds)
            XCTAssertEqual(WealthClassRow.knownCents(rows) == nil, expected, "the class total agrees")
        }
        // a known card debt the total leaves out ("Kredite und Karten abziehen" off) is no known
        // contributor: with the house hidden the headline says "Keine Daten" as well, not 0,00 €;
        // with the debt deducted the card keeps its figure
        var card = account
        card.id = 41
        card.kind = .creditCard
        card.balanceCents = -200_000
        let cardRow = WealthAccountSnapshot(accountId: 41, currency: "EUR", balanceCents: -200_000, hasData: true, valuationDate: "2025-06-15",
                                            positionsItemized: true, positionsComplete: true, positions: [], tangibleItems: [])
        let carded = WealthSnapshotViewData(
            snapshot: WealthSnapshot(date: "2025-06-15", accounts: homeSnapshot.accounts + [cardRow],
                                     missingAccountIds: [], unitemizedDepotIds: [], partiallyItemizedDepotIds: [40]),
            liveAccounts: [account, card])
        let cardSelection = WealthAssetSelection(summary: WealthSummary(accounts: carded.accounts, tangibleIds: [40]),
                                                 assets: carded.classified, hideDirectProperty: true)
        XCTAssertTrue(carded.lacksAllData(cardSelection.summary, assets: cardSelection.assets, owner: .all, scope: .all,
                                          tangibleIds: [40], includingLiabilities: false),
                      "the excluded card is no known value, like the unvalued gold")
        XCTAssertFalse(carded.lacksAllData(cardSelection.summary, assets: cardSelection.assets, owner: .all, scope: .all,
                                           tangibleIds: [40], includingLiabilities: true),
                       "with its debt deducted the card is a known contributor")
        // the class view lists the same item: no 0,00 € there either
        let classRows = WealthClassRow.make(WealthSummary(accounts: data.accounts, tangibleIds: [40]), assets: data.classified,
                                            unvalued: data.unvaluedTangibleItemIds)
        XCTAssertEqual(classRows.filter { !$0.valueKnown }.map(\.name), ["Goldmünze"])
        // an unknown value sorts behind every known one, in both directions
        XCTAssertEqual(DepotPosition.sorted(rows, by: DepotSort(key: .value, ascending: true)).last?.asset.assetItemId, 2)
        XCTAssertEqual(DepotPosition.sorted(rows, by: DepotSort(key: .value, ascending: false)).last?.asset.assetItemId, 2)
        // today's view of the same items keeps its figures
        XCTAssertFalse(TangiblePositions.positions(items: [art, gold], classified: []).contains(where: \.hidesValue))
    }

    func testDemoVaultHistoricalSnapshotIncludesSoldPositionAndFlagsMissingDepot() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let tangible = Set(model.allAccounts.map(\.id).filter { model.isTangible($0) })

        // 65 days ago: Welt-Depot still held the EM ETF (sold 60 days ago)
        let d65 = DateText.iso(Calendar.current.date(byAdding: .day, value: -65, to: Date())!)
        let raw65 = try await model.vaultOffMain { try $0.wealthSnapshotOn(date: d65, accountIds: []) }
        let snap65 = try XCTUnwrap(raw65)
        let data65 = WealthSnapshotViewData(snapshot: snap65, liveAccounts: model.allAccounts)
        let heldIsins65 = Set(data65.classified.values.flatMap { $0 }.map(\.holding.isin))
        XCTAssertTrue(heldIsins65.contains("IE00BKM4GZ66"), "since-sold ETF must appear in historical snapshot")
        // (partial: a Sachwerte account with gold the vault has no price for, and the Einzeltitel-Depot,
        // whose total covers the Xetra-Gold it never itemizes; the other depots match their totals)
        let einzeltitel = try XCTUnwrap(model.allAccounts.first { $0.name == "Einzeltitel-Depot" }).id
        XCTAssertTrue(snap65.partiallyItemizedDepotIds.contains(einzeltitel))
        XCTAssertTrue(snap65.partiallyItemizedDepotIds.allSatisfy { $0 == einzeltitel || tangible.contains($0) },
                      "itemized demo depots must match their totals")

        // 1550 days ago: Einzeltitel-Depot (first buy about 1470 days ago, the Welt-Depot already runs) must be flagged missing
        let d180 = DateText.iso(Calendar.current.date(byAdding: .day, value: -1550, to: Date())!)
        let raw180 = try await model.vaultOffMain { try $0.wealthSnapshotOn(date: d180, accountIds: []) }
        let snap180 = try XCTUnwrap(raw180)
        XCTAssertTrue(snap180.partiallyItemizedDepotIds.allSatisfy(tangible.contains), "itemized demo depots must match their totals")
        let data180 = WealthSnapshotViewData(snapshot: snap180, liveAccounts: model.allAccounts)
        let missingDepots180 = data180.visibleMissingAccounts(owner: .all, scope: .securities, tangibleIds: tangible)
        XCTAssertTrue(missingDepots180.contains { $0.id == einzeltitel }, "depot without observations 1550d ago must be flagged missing")
        let summary180 = WealthSummary(accounts: data180.accounts, tangibleIds: tangible)
        XCTAssertFalse(summary180.depots.contains { $0.id == einzeltitel }, "a missing depot must not enter the totals")
        XCTAssertTrue(summary180.depots.allSatisfy { d in !missingDepots180.contains(where: { $0.id == d.id }) })
    }

    func testGrossAssetAvailabilityExcludesDebtWhileKeepingGenuineZeroCash() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let baseCash = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking && $0.inTotal && $0.currency == "EUR" })
        var missingCash = baseCash; missingCash.id = 70; missingCash.name = "Giro"
        var card = baseCash; card.id = 71; card.kind = .creditCard; card.name = "Karte"; card.balanceCents = -20_000

        // Known card debt + missing cash: net worth is known (-200 €), gross assets are unknown ("Keine Daten")
        let debtOnly = WealthSnapshotViewData(
            snapshot: WealthSnapshot(date: "2025-06-15", accounts: [
                WealthAccountSnapshot(accountId: 70, currency: "EUR", balanceCents: 0, hasData: false, valuationDate: "",
                                      positionsItemized: false, positionsComplete: false, positions: [], tangibleItems: []),
                WealthAccountSnapshot(accountId: 71, currency: "EUR", balanceCents: -20_000, hasData: true, valuationDate: "2025-06-15",
                                      positionsItemized: false, positionsComplete: false, positions: [], tangibleItems: []),
            ], missingAccountIds: [70], unitemizedDepotIds: [], partiallyItemizedDepotIds: []),
            liveAccounts: [missingCash, card])
        let debtSummary = WealthSummary(accounts: debtOnly.accounts)
        XCTAssertFalse(debtOnly.lacksAllData(debtSummary, owner: .all, scope: .all, tangibleIds: [], includingLiabilities: true),
                       "known debt keeps net worth visible")
        XCTAssertTrue(debtOnly.lacksAllGrossData(debtSummary, owner: .all, scope: .all, tangibleIds: []),
                      "gross assets must show Keine Daten when only debt is known")

        // Positive card credit counts as a gross asset
        let creditData = WealthSnapshotViewData(
            snapshot: WealthSnapshot(date: "2025-06-15", accounts: [
                WealthAccountSnapshot(accountId: 70, currency: "EUR", balanceCents: 0, hasData: false, valuationDate: "",
                                      positionsItemized: false, positionsComplete: false, positions: [], tangibleItems: []),
                WealthAccountSnapshot(accountId: 71, currency: "EUR", balanceCents: 5_000, hasData: true, valuationDate: "2025-06-15",
                                      positionsItemized: false, positionsComplete: false, positions: [], tangibleItems: []),
            ], missingAccountIds: [70], unitemizedDepotIds: [], partiallyItemizedDepotIds: []),
            liveAccounts: [missingCash, card])
        XCTAssertFalse(creditData.lacksAllGrossData(WealthSummary(accounts: creditData.accounts), owner: .all, scope: .all, tangibleIds: []),
                       "positive card credit is a known gross asset")

        // Genuine zero cash balance remains visible as 0,00 € even alongside a missing cash account
        var zeroCash = baseCash; zeroCash.id = 72; zeroCash.name = "Leer"
        let zeroData = WealthSnapshotViewData(
            snapshot: WealthSnapshot(date: "2025-06-15", accounts: [
                WealthAccountSnapshot(accountId: 70, currency: "EUR", balanceCents: 0, hasData: false, valuationDate: "",
                                      positionsItemized: false, positionsComplete: false, positions: [], tangibleItems: []),
                WealthAccountSnapshot(accountId: 72, currency: "EUR", balanceCents: 0, hasData: true, valuationDate: "2025-06-15",
                                      positionsItemized: false, positionsComplete: false, positions: [], tangibleItems: []),
            ], missingAccountIds: [70], unitemizedDepotIds: [], partiallyItemizedDepotIds: []),
            liveAccounts: [missingCash, zeroCash])
        XCTAssertFalse(zeroData.lacksAllGrossData(WealthSummary(accounts: zeroData.accounts), owner: .all, scope: .all, tangibleIds: []),
                       "a genuine zero cash balance stays visible as zero")
    }

    func testCashByKindIncludesMissingAccountsWithoutAffectingSubtotals() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let baseCash = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking && $0.inTotal && $0.currency == "EUR" })
        var checkingKnown = baseCash; checkingKnown.id = 80; checkingKnown.kind = .checking; checkingKnown.balanceCents = 100_000
        var checkingMissing = baseCash; checkingMissing.id = 81; checkingMissing.kind = .checking; checkingMissing.balanceCents = 50_000
        var savingsMissing = baseCash; savingsMissing.id = 82; savingsMissing.kind = .savings; savingsMissing.balanceCents = 25_000

        let summary = WealthSummary(accounts: [checkingKnown])
        let groups = summary.cashByKind(includingMissing: [checkingMissing, savingsMissing])
        XCTAssertEqual(groups.count, 2)
        // Valued kind sorts first, keeps exact valued subtotal, and carries missing account of same kind
        XCTAssertEqual(groups[0].kind, .checking)
        XCTAssertEqual(groups[0].cents, 100_000, "missing account balance must stay out of subtotal")
        XCTAssertEqual(groups[0].accounts.map(\.id), [80])
        XCTAssertEqual(groups[0].missingAccounts.map(\.id), [81])
        // Missing-only kind sorts after valued kinds with empty accounts (renders "Keine Daten")
        XCTAssertEqual(groups[1].kind, .savings)
        XCTAssertTrue(groups[1].accounts.isEmpty)
        XCTAssertEqual(groups[1].cents, 0)
        XCTAssertEqual(groups[1].missingAccounts.map(\.id), [82])
    }

    func testUnvaluedOnlyTangibleSubtotalIsUnknownWhileGenuineZeroStaysKnown() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var account = try XCTUnwrap(model.allAccounts.first { model.isTangible($0.id) && $0.inTotal && $0.currency == "EUR" })
        account.id = 90
        func makeItem(_ id: Int64, _ name: String, unit: Int64, valueDate: String) -> AssetItem {
            AssetItem(id: id, accountId: 90,
                      setup: AssetItemSetup(name: name, priceSource: "manual", weightGrams: 0, purityPermille: 1000,
                                            interpolation: .step, purchaseDate: "2024-01-01", quantity: 1,
                                            purchasePriceCents: 0, startValueCents: nil, note: "", symbol: ""),
                      holding: Holding(isin: "", wkn: "", name: name, quantity: 1, currentPriceCents: unit,
                                       purchasePriceCents: 0, valueCents: unit),
                      quantities: [], values: [], valueDate: valueDate, missingPriceDate: nil, sold: false)
        }
        let property = AssetClassification(securityKey: nil, assetClass: .realEstate, assetClassSource: .rule, instrument: .directHolding, instrumentSource: .rule)
        let commodity = AssetClassification(securityKey: nil, assetClass: .commodity, assetClassSource: .rule, instrument: .directHolding, instrumentSource: .rule)
        let house = makeItem(1, "Haus", unit: 100_000, valueDate: "2025-01-01")
        let goldUnvalued = makeItem(2, "Gold", unit: 0, valueDate: "")
        let knownZero = makeItem(3, "Restwert", unit: 0, valueDate: "2025-01-01")

        let hiddenHouseData = WealthSnapshotViewData(
            snapshot: WealthSnapshot(date: "2025-06-15", accounts: [
                WealthAccountSnapshot(accountId: 90, currency: "EUR", balanceCents: 100_000, hasData: true, valuationDate: "2025-06-15",
                                      positionsItemized: true, positionsComplete: false,
                                      positions: [
                                          WealthPositionSnapshot(positionKey: "asset:1", isin: "", wkn: "", name: "Haus", currency: "EUR",
                                                                 valueCents: 100_000, quantity: 1, priceCents: 100_000, classification: property, assetItemId: 1),
                                          WealthPositionSnapshot(positionKey: "asset:2", isin: "", wkn: "", name: "Gold", currency: "EUR",
                                                                 valueCents: 0, quantity: 1, priceCents: nil, classification: commodity, assetItemId: 2),
                                      ],
                                      tangibleItems: [house, goldUnvalued]),
            ], missingAccountIds: [], unitemizedDepotIds: [], partiallyItemizedDepotIds: [90]),
            liveAccounts: [account])
        let hiddenSel = WealthAssetSelection(summary: WealthSummary(accounts: hiddenHouseData.accounts, tangibleIds: [90]),
                                             assets: hiddenHouseData.classified, hideDirectProperty: true)
        XCTAssertEqual(hiddenSel.summary.tangibles.map(\.id), [90], "account remains with unvalued gold")
        XCTAssertEqual(hiddenHouseData.unvaluedOnlyTangibleIds(hiddenSel.summary, assets: hiddenSel.assets), [90],
                       "tangible card must treat subtotal as unknown rather than 0,00 €")

        // Known 0,00 € item (priceCents: 0, not nil) stays known
        let zeroData = WealthSnapshotViewData(
            snapshot: WealthSnapshot(date: "2025-06-15", accounts: [
                WealthAccountSnapshot(accountId: 90, currency: "EUR", balanceCents: 0, hasData: true, valuationDate: "2025-06-15",
                                      positionsItemized: true, positionsComplete: true,
                                      positions: [
                                          WealthPositionSnapshot(positionKey: "asset:3", isin: "", wkn: "", name: "Restwert", currency: "EUR",
                                                                 valueCents: 0, quantity: 1, priceCents: 0, classification: commodity, assetItemId: 3),
                                      ],
                                      tangibleItems: [knownZero]),
            ], missingAccountIds: [], unitemizedDepotIds: [], partiallyItemizedDepotIds: []),
            liveAccounts: [account])
        let zeroSel = WealthAssetSelection(summary: WealthSummary(accounts: zeroData.accounts, tangibleIds: [90]),
                                           assets: zeroData.classified, hideDirectProperty: false)
        XCTAssertTrue(zeroData.unvaluedOnlyTangibleIds(zeroSel.summary, assets: zeroSel.assets).isEmpty,
                      "genuine zero valuation must stay formatted as 0,00 €")
    }

    func testDepotValueYValueUsesFullSeriesOnThinnedHistory() throws {
        // Build >900 daily changing points so DepotValueHistory.drawn thins intermediate days
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0)!
        let start = try XCTUnwrap(cal.date(from: DateComponents(year: 2022, month: 1, day: 1)))
        let points: [DepotValuePoint] = (0..<1200).map { i in
            let d = cal.date(byAdding: .day, value: i, to: start)!
            let iso = String(format: "%04d-%02d-%02d", cal.component(.year, from: d), cal.component(.month, from: d), cal.component(.day, from: d))
            return DepotValuePoint(date: iso, valueCents: Int64(100_000 + i * 100), coveredDepots: 1, totalDepots: 1)
        }
        let drawn = DepotValueHistory.drawn(points)
        XCTAssertLessThan(drawn.count, points.count, "series must be thinned for this test")
        let drawnDates = Set(drawn.map(\.date))
        let dropped = try XCTUnwrap(points.first { !drawnDates.contains($0.date) })
        let expectedAmount = Double(dropped.valueCents) / 100
        let expectedPercent = (Double(dropped.valueCents) / 100_000.0 - 1.0) * 100.0
        XCTAssertEqual(DepotValueHistory.yValue(on: dropped.date, in: points, unit: .amount), expectedAmount)
        XCTAssertEqual(try XCTUnwrap(DepotValueHistory.yValue(on: dropped.date, in: points, unit: .percent)), expectedPercent, accuracy: 1e-9)
    }

    func testPositionsFooterTotalsHideUnavailableRowsAndKeepGenuineZero() throws {
        let cls = AssetClassification(securityKey: nil, assetClass: .commodity, assetClassSource: .rule,
                                      instrument: .directHolding, instrumentSource: .rule)
        func pos(_ id: Int64, _ name: String, value: Int64, hidden: Bool) -> DepotPosition {
            let h = Holding(isin: "", wkn: "", name: name, quantity: 1, currentPriceCents: value,
                            purchasePriceCents: 0, valueCents: value)
            let a = ClassifiedAsset(holding: h, classification: cls, assetItemId: id)
            return DepotPosition(id: "\(id)", asset: a, basis: .perUnit, gain: nil,
                                 share: hidden || value == 0 ? nil : 1.0, hidesPrice: hidden, hidesValue: hidden)
        }

        // Only unvalued historical row remains (e.g. direct property hidden): footer shows unavailable ("–"), not 0,00 € / 0.0%
        let unvaluedOnly = DepotPosition.footerTotals([pos(1, "Gold", value: 0, hidden: true)])
        XCTAssertNil(unvaluedOnly.valueCents)
        XCTAssertNil(unvaluedOnly.share)

        // Genuine zero-valued holding stays 0,00 €
        let genuineZero = DepotPosition.footerTotals([pos(2, "Restwert", value: 0, hidden: false)])
        XCTAssertEqual(genuineZero.valueCents, 0)
        XCTAssertNil(genuineZero.share)

        // Mix of valued + unvalued sums only the valued rows
        let mixed = DepotPosition.footerTotals([pos(3, "Bild", value: 50_000, hidden: false), pos(1, "Gold", value: 0, hidden: true)])
        XCTAssertEqual(mixed.valueCents, 50_000)
        XCTAssertEqual(try XCTUnwrap(mixed.share), 1.0, accuracy: 1e-9)
    }

    func testArchivedAccountsLeaveCurrentSummaryButStayInHistorySelectionUnlessExcluded() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let cash = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking && $0.inTotal && $0.currency == "EUR" })
        let depot = try XCTUnwrap(model.allAccounts.first { $0.kind == .brokerage && !model.isTangible($0.id) && $0.inTotal && $0.currency == "EUR" })

        model.setAccountArchived(cash, true)
        model.setAccountArchived(depot, true)

        let tangibleIds = Set(model.allAccounts.map(\.id).filter { model.isTangible($0) })
        let summary = WealthSummary(accounts: model.allAccounts, tangibleIds: tangibleIds)
        XCTAssertFalse(summary.cash.contains { $0.id == cash.id }, "archived cash leaves current wealth summary")
        XCTAssertFalse(summary.depots.contains { $0.id == depot.id }, "archived depot leaves current wealth summary")

        let cashHistory = WealthSummary.historyAccounts(in: model.allAccounts, bucket: .cash, tangibleIds: tangibleIds)
        let depotHistory = WealthSummary.historyAccounts(in: model.allAccounts, bucket: .securities, tangibleIds: tangibleIds)
        XCTAssertTrue(cashHistory.contains { $0.id == cash.id }, "archived cash stays in historical chart accounts")
        XCTAssertTrue(depotHistory.contains { $0.id == depot.id }, "archived depot stays in historical chart accounts")

        // Toggling includeInTotal = false removes the archived accounts from history too.
        let archivedCash = try XCTUnwrap(model.allAccounts.first { $0.id == cash.id })
        let archivedDepot = try XCTUnwrap(model.allAccounts.first { $0.id == depot.id })
        model.setAccountIncludeInTotal(archivedCash, false)
        model.setAccountIncludeInTotal(archivedDepot, false)
        let cashHistoryAfter = WealthSummary.historyAccounts(in: model.allAccounts, bucket: .cash, tangibleIds: tangibleIds)
        let depotHistoryAfter = WealthSummary.historyAccounts(in: model.allAccounts, bucket: .securities, tangibleIds: tangibleIds)
        XCTAssertFalse(cashHistoryAfter.contains { $0.id == cash.id })
        XCTAssertFalse(depotHistoryAfter.contains { $0.id == depot.id })
    }

    /// #3835: the core lists an archived account on the days it still counted; the Stichtag shows it.
    func testArchivedAccountsCountOnAStichtagBeforeTheirArchiveDay() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let base = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking && $0.inTotal && $0.currency == "EUR" })
        func account(_ id: Int64, _ kind: AccountKind, archived: Bool) -> Account {
            var a = base
            a.id = id
            a.kind = kind
            a.inHistory = true
            a.archivedUnix = archived ? 1_750_000_000 : nil
            a.inTotal = !archived
            return a
        }
        func row(_ id: Int64, _ cents: Int64, known: Bool = true) -> WealthAccountSnapshot {
            WealthAccountSnapshot(accountId: id, currency: "EUR", balanceCents: cents, hasData: known,
                                  valuationDate: known ? "2025-06-01" : "", positionsItemized: false, positionsComplete: false,
                                  positions: [], tangibleItems: [])
        }
        let live = [account(1, .checking, archived: false), account(2, .checking, archived: true), account(3, .loan, archived: true),
                    account(4, .brokerage, archived: true), account(5, .loan, archived: true), account(6, .checking, archived: true)]
        // account 6 was archived before the Stichtag: the core leaves it out
        let data = WealthSnapshotViewData(
            snapshot: WealthSnapshot(date: "2025-06-01",
                                     accounts: [row(1, 100_000), row(2, 20_000), row(3, -500_000), row(4, 50_000), row(5, 0, known: false)],
                                     missingAccountIds: [5], unitemizedDepotIds: [4], partiallyItemizedDepotIds: []),
            liveAccounts: live)

        let summary = WealthSummary(accounts: data.accounts)
        XCTAssertEqual(summary.cents(.cash), 120_000)
        XCTAssertEqual(summary.cents(.liabilities), -500_000)
        XCTAssertEqual(summary.cents(.securities), 50_000)
        XCTAssertFalse(data.accounts.contains { $0.id == 6 })
        XCTAssertEqual(data.visibleMissingAccounts(owner: .all, scope: .all, tangibleIds: []).map(\.id), [5],
                       "the banner names an archived account without data on the day")
        XCTAssertEqual(data.visibleUnitemizedDepots(owner: .all, scope: .all, tangibleIds: []).map(\.id), [4])
        // the distributions page loads the transactions of the depot archived since
        XCTAssertEqual(data.archivedDepots(live: live, tangibleIds: []).map(\.id), [4])
        XCTAssertTrue(data.archivedDepots(live: live, tangibleIds: [4]).isEmpty)
        // their transactions count once they are read: pending or failed is unknown, not "no payments"
        func dividend(_ id: Int64, depot: Int64) -> SecurityTransaction {
            SecurityTransaction(id: id, accountId: depot, externalId: "e\(id)", bookingDate: "2025-03-01", settlementDate: "", isin: "", wkn: "",
                                name: "", direction: .dividend, quantity: 0, priceCents: 0, currency: "EUR", valueCents: 1_000, feesCents: 0,
                                taxesCents: 0, accruedInterestCents: 0, fxRate: nil, bookingText: "", cashTransactionId: nil)
        }
        var loaded = ArchivedDepotTransactions()
        XCTAssertFalse(loaded.covers([4, 7], archived: [4]))
        XCTAssertTrue(loaded.covers([7], archived: [4]), "another owner's depot does not matter")
        XCTAssertEqual(loaded.feed([dividend(1, depot: 7)], archived: [4]).map(\.id), [1])
        loaded.byDepot = [4: [dividend(2, depot: 4)]]
        XCTAssertTrue(loaded.covers([4, 7], archived: [4]))
        let feed = loaded.feed([dividend(1, depot: 7)], archived: [4])
        XCTAssertEqual(WealthIncome.make(feed, accountIds: [4], since: "2024-06-01", to: "2025-06-01").dividendsCents, 1_000)
        XCTAssertEqual(loaded.feed([dividend(1, depot: 7)], archived: []).map(\.id), [1], "today without them")
        // archived a moment ago, today's rows not reloaded yet: counted once
        XCTAssertEqual(loaded.feed([dividend(1, depot: 7), dividend(2, depot: 4)], archived: [4]).map(\.id), [1, 2])
        // an owner who only has archived accounts can be chosen on that day, not today
        var owned = live
        for i in owned.indices { owned[i].owner = owned[i].id == 5 ? "Bob" : "Alice" }
        let day = WealthSnapshotViewData(
            snapshot: WealthSnapshot(date: "2025-06-01", accounts: [row(1, 100_000), row(5, 0, known: false)],
                                     missingAccountIds: [5], unitemizedDepotIds: [], partiallyItemizedDepotIds: []),
            liveAccounts: owned)
        func options(_ accounts: [Account]) -> [WealthOwnerFilter] {
            let counted = WealthSummary(accounts: accounts)
            return WealthOwnerFilter.options(for: WealthBucket.allCases.flatMap { counted.accounts($0) })
        }
        XCTAssertTrue(options(day.listedAccounts).contains(.owner("Bob")))
        XCTAssertTrue(options(owned).isEmpty)
        // today's figures stay without them
        XCTAssertEqual(WealthSummary(accounts: live).cash.map(\.id), [1])
        XCTAssertTrue(WealthSummary(accounts: live).liabilities.isEmpty)
    }

    func testMixedCurrencyGroupKeepsSingleNonEurAccountWhenArchivedEurAccountExists() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let base = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking && $0.inTotal })
        var activeUSD = base
        activeUSD.id = 901; activeUSD.currency = "USD"; activeUSD.archivedUnix = nil; activeUSD.inTotal = true; activeUSD.inHistory = true
        var activeEUR = base
        activeEUR.id = 902; activeEUR.currency = "EUR"; activeEUR.archivedUnix = nil; activeEUR.inTotal = true; activeEUR.inHistory = true
        var archivedEUR = base
        archivedEUR.id = 903; archivedEUR.currency = "EUR"; archivedEUR.archivedUnix = 1_700_000_000; archivedEUR.inTotal = false; archivedEUR.inHistory = true

        // 1 active USD + 1 archived EUR: stays [activeUSD] so core does not drop USD by switching to multi-account EUR mode.
        XCTAssertEqual(
            AppModel.historySelectionIDs(active: [activeUSD], historyEligible: [activeUSD, archivedEUR]),
            [activeUSD.id]
        )
        // Active EUR + archived EUR: combines both.
        XCTAssertEqual(
            AppModel.historySelectionIDs(active: [activeEUR], historyEligible: [activeEUR, archivedEUR]),
            [activeEUR.id, archivedEUR.id]
        )
        // All-archived single non-EUR group still plots its single account,
        // while the EUR overview (`allowForeignFallback: false`) returns empty so USD is never labelled as EUR.
        var archivedUSD = activeUSD
        archivedUSD.archivedUnix = 1_700_000_000; archivedUSD.inTotal = false
        XCTAssertEqual(
            AppModel.historySelectionIDs(active: [], historyEligible: [archivedUSD]),
            [archivedUSD.id]
        )
        XCTAssertEqual(
            AppModel.historySelectionIDs(active: [], historyEligible: [archivedUSD], allowForeignFallback: false),
            []
        )
    }

    /// #2781: the EUR overview plots EUR accounts only. One dollar account alone would be drawn in
    /// dollars under the EUR label, and with two of them the archived EUR account must not get lost.
    func testEurOverviewHistoryNeverTakesAnotherCurrency() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let base = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking && $0.inTotal })
        func account(_ id: Int64, _ currency: String, archived: Bool = false) -> Account {
            var a = base
            a.id = id; a.currency = currency; a.archivedUnix = archived ? 1_700_000_000 : nil; a.inTotal = !archived; a.inHistory = true
            return a
        }
        let usd = account(901, "USD"), usd2 = account(904, "USD"), eur = account(902, "EUR")
        let archivedEUR = account(903, "EUR", archived: true)
        func overview(_ active: [Account], _ eligible: [Account]) -> [Int64] {
            AppModel.historySelectionIDs(active: active, historyEligible: eligible, allowForeignFallback: false)
        }
        XCTAssertEqual(overview([usd], [usd, archivedEUR]), [archivedEUR.id])
        XCTAssertEqual(overview([usd, usd2], [usd, usd2, archivedEUR]), [archivedEUR.id])
        XCTAssertEqual(overview([usd], [usd]), [])
        XCTAssertEqual(overview([usd, eur], [usd, eur, archivedEUR]), [eur.id, archivedEUR.id])
        // a group keeps its one dollar account (the chart is then labelled in dollars, `historyCurrency`)
        XCTAssertEqual(AppModel.historySelectionIDs(active: [usd], historyEligible: [usd, archivedEUR]), [usd.id])
        // but not two accounts in other currencies: the core would drop both and with them the archived EUR history
        let gbp = account(905, "GBP")
        XCTAssertEqual(AppModel.historySelectionIDs(active: [usd, gbp], historyEligible: [usd, gbp, archivedEUR]), [archivedEUR.id])
        XCTAssertEqual(AppModel.historySelectionIDs(active: [usd, gbp], historyEligible: [usd, gbp]), [])
        XCTAssertEqual(AppModel.historySelectionIDs(active: [usd, eur], historyEligible: [usd, eur]), [eur.id])
    }
}
