// test: serial-defaults
import XCTest
@testable import GiroCrabUI
import GiroCrabCore

/// The tile in front of a securities position: which domain it asks for and which symbol it keeps.
/// The mapping itself is tested in the core (`institutions.rs`).
@MainActor
final class PositionLogoTests: XCTestCase {
    private func position(name: String, isin: String = "", instrument: InstrumentKind = .etf, assetClass: AssetClass = .equity,
                          assetItemId: Int64? = nil) -> DepotPosition {
        let h = Holding(isin: isin, wkn: "", name: name, quantity: 1, currentPriceCents: 100, purchasePriceCents: 100,
                        valueCents: 100, prevDayValueCents: nil, profitLossPurchaseCents: nil)
        let asset = ClassifiedAsset(holding: h, classification: AssetClassification(
            securityKey: isin, assetClass: assetClass, assetClassSource: .rule, instrument: instrument, instrumentSource: .rule),
            assetItemId: assetItemId)
        return DepotPosition.make([asset])[0]
    }

    func testAKnownIssuerGivesItsDomainOnlyWhileLogosAreOn() {
        let etf = position(name: "iShares Core MSCI World UCITS ETF (Acc)")
        XCTAssertEqual(PositionLogoDomain.domain(for: etf, enabled: true), "ishares.com")
        XCTAssertNil(PositionLogoDomain.domain(for: etf, enabled: false), "nothing is asked while off")
    }

    func testAStockIsFoundByItsIsin() {
        let siemens = position(name: "Siemens AG", isin: "DE0007236101", instrument: .singleSecurity)
        XCTAssertEqual(PositionLogoDomain.domain(for: siemens, enabled: true), "siemens.com")
    }

    func testAnUnknownFundKeepsTheSymbol() {
        XCTAssertNil(PositionLogoDomain.domain(for: position(name: "Musterfonds Welt"), enabled: true))
    }

    func testAnItemTheUserNamedNeverAsksForALogo() {
        let own = position(name: "Vanguard Sammlung", assetItemId: 7)
        XCTAssertNil(PositionLogoDomain.domain(for: own, enabled: true), "its name is personal data")
    }

    func testTheSymbolFollowsTheClass() {
        func symbol(_ p: DepotPosition) -> String { PositionLogoIcon.symbol(for: p.asset.classification) }
        XCTAssertEqual(symbol(position(name: "A")), "chart.line.uptrend.xyaxis")
        XCTAssertEqual(symbol(position(name: "B", instrument: .singleSecurity, assetClass: .equity)), "chart.bar.fill")
        XCTAssertEqual(symbol(position(name: "C", instrument: .etcEtn, assetClass: .crypto)), "bitcoinsign.circle")
        XCTAssertEqual(symbol(position(name: "D", instrument: .singleSecurity, assetClass: .bond)), "percent")
    }

    func testThePositionSwitchNeedsAProviderAndDefaultsToOn() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.logoProvider = "duckduckgo"
        XCTAssertTrue(model.positionLogos, "on by default once a provider is set")
        model.logoProvider = "off"
        XCTAssertFalse(model.positionLogos, "no provider, no logos")
    }
}
