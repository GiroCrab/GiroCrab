import XCTest
import GiroCrabCore
@testable import GiroCrabUI

@MainActor
final class TickerSymbolTests: XCTestCase {
    private let isin = "IE00B4L5Y983"

    private func classification(key: String?, asset: AssetClass = .equity,
                                instrument: InstrumentKind = .etf) -> AssetClassification {
        AssetClassification(securityKey: key, assetClass: asset, assetClassSource: .import,
                            instrument: instrument, instrumentSource: .import)
    }

    /// The field is offered for securities with an ISIN only, and gets the ISIN without the key prefix.
    func testTickerFieldOnlyForSecuritiesWithIsin() {
        XCTAssertEqual(AssetClassificationSheet.tickerIsin(classification(key: "isin:\(isin)")), isin)
        XCTAssertNil(AssetClassificationSheet.tickerIsin(classification(key: "crypto:BTC")))
        XCTAssertNil(AssetClassificationSheet.tickerIsin(classification(key: nil)))
        XCTAssertNil(AssetClassificationSheet.tickerIsin(classification(key: "asset:1")))
    }

    /// A coin held directly has no ticker field even with an ISIN; a crypto ETP does.
    func testDirectlyHeldCoinHasNoTickerField() {
        let key = "isin:XF000BTC0017"
        XCTAssertNil(AssetClassificationSheet.tickerIsin(
            classification(key: key, asset: .crypto, instrument: .directHolding)))
        XCTAssertNotNil(AssetClassificationSheet.tickerIsin(classification(key: key, asset: .crypto)))
    }

    /// A stored symbol shows however the bank wrote the ISIN, and goes away with the vault it belongs to.
    func testStoredSymbolIsShownAndLeavesWithTheVault() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertNil(model.ticker(for: isin))
        try XCTUnwrap(model.vault).setSecuritySymbol(isin: isin, symbol: "eunl.de")
        model.reloadAll()
        XCTAssertEqual(model.ticker(for: " \(isin.lowercased()) "), "EUNL.DE")
        model.releaseVaultState()   // what locking does; `lock()` ignores the demo vault
        XCTAssertNil(model.ticker(for: isin))
    }

    /// An iCloud merge while the sheet is open must not be undone by saving the untouched field.
    func testUntouchedFieldWritesNothingBack() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        try vault.setSecuritySymbol(isin: isin, symbol: "EUNL.DE")
        model.reloadAll()
        var draft = TickerDraft(try XCTUnwrap(model.ticker(for: isin)))
        try vault.setSecuritySymbol(isin: isin, symbol: "IWDA.AS") // arrives from the other device
        model.reloadAll()
        XCTAssertNil(draft.change)
        draft.text = " "
        XCTAssertEqual(draft.change, "", "clearing the field removes the symbol")
    }

    /// The core alone judges the input: letters that only upper-casing would turn into ASCII are refused.
    func testNonAsciiInputReachesTheCoreUnchanged() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var draft = TickerDraft()
        draft.text = "ﬁ.de"
        let typed = try XCTUnwrap(draft.change)
        XCTAssertThrowsError(try XCTUnwrap(model.vault).setSecuritySymbol(isin: isin, symbol: typed))
    }

    /// „Ermitteln“ never replaces a symbol in the field on its own, and alone saves nothing.
    func testProposalNeedsAYesWhereTheFieldHoldsAnotherSymbol() {
        let hit = SecuritySymbolHit(symbol: "EUNL.DE", exchange: "GER", currency: "EUR")
        var typed = TickerDraft()
        typed.text = "MINE"
        XCTAssertFalse(typed.offer(hit))
        XCTAssertEqual(typed.text, "MINE")
        XCTAssertNil(typed.foundChange)
        typed.take(hit) // the user's yes
        XCTAssertEqual(typed.foundChange, hit)

        var empty = TickerDraft()
        XCTAssertTrue(empty.offer(hit))
        XCTAssertEqual(empty.foundChange, hit)
        empty.text = "OTHER" // edited afterwards: a typed symbol, not the proposal
        XCTAssertNil(empty.foundChange)
    }

    /// The row's own currency, not the depot's, is what „Ermitteln“ looks for.
    func testWealthRowCarriesTheCurrencyOfItsPosition() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        var depot = try XCTUnwrap(model.allAccounts.first { $0.name.contains("Welt-Depot") })
        depot.currency = "EUR"
        var item = try XCTUnwrap(vault.classifiedAssets(accountId: depot.id).first)
        item.holding.currency = "USD"
        let rows = WealthClassRow.make(WealthSummary(accounts: [depot]), assets: [depot.id: [item]])
        XCTAssertEqual(rows.first?.currency, "USD")
    }

    func testRefreshReadsTheStoredSymbols() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let pin = try XCTUnwrap(model.pinVault())
        try XCTUnwrap(model.vault).setSecuritySymbol(isin: isin, symbol: "EUNL.DE")
        await model.refreshSecuritySymbols(pin)
        XCTAssertEqual(model.ticker(for: isin), "EUNL.DE")
    }

    func testRefreshOlderThanAReloadIsDropped() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let pin = try XCTUnwrap(model.pinVault())
        let vault = try XCTUnwrap(model.vault)
        try vault.setSecuritySymbol(isin: isin, symbol: "EUNL.DE")
        model.reloadSecuritySymbols()
        try vault.setSecuritySymbol(isin: isin, symbol: "IWDA.AS")
        let refresh = Task { await model.refreshSecuritySymbols(pin) }
        await Task.yield() // the refresh is now reading off the main actor
        try vault.setSecuritySymbol(isin: isin, symbol: "EUNL.DE") // as a merge would
        model.reloadSecuritySymbols()
        await refresh.value
        XCTAssertEqual(model.ticker(for: isin), "EUNL.DE")
    }
}
