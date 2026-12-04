import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Depot positions kept by hand (#867): the depot is a securities depot without a connection, and
/// its price comes from the vault's own depot that reports the same ISIN — nothing is fetched.
@MainActor
final class ManualDepotTests: XCTestCase {
    func testANewDepotIsSelectedAndKnownAsAManualDepot() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        model.depotTab = .activities
        model.manualDepotCreated(try XCTUnwrap(model.vault).createManualDepot(name: "Depot im Ausland"))
        XCTAssertEqual(model.depotTab, .positions, "opens where a position can be added")
        guard case .account(let id) = model.sidebarSelection else { return XCTFail("not selected") }
        XCTAssertTrue(model.isManualDepot(id))
        XCTAssertFalse(model.isCrypto(id), "a manual depot is not a crypto holding")
        XCTAssertEqual(model.account(for: id)?.kind, .brokerage)
        XCTAssertEqual(model.depotKind(of: id), .securities)
    }

    func testThePriceOfADepotWithTheSameIsinValuesThePosition() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        let id = try vault.createManualDepot(name: "Depot im Ausland")
        // the demo depot holds VWCE at 107,00 €: the price entered by hand does not win
        try vault.saveManualPosition(accountId: id, previousIsin: nil, isin: "ie00bk5bqt80",
                                     name: "Vanguard FTSE All-World", quantity: 10,
                                     purchasePriceCents: 90_00, priceCents: 120_00)
        let positions = try vault.listManualPositions(accountId: id)
        XCTAssertEqual(positions.count, 1)
        let p = positions[0]
        XCTAssertEqual(p.isin, "IE00BK5BQT80", "the ISIN is stored normalized")
        XCTAssertEqual(p.priceCents, 107_00, "the connected depot's price is used")
        XCTAssertEqual(p.valueCents, 1_070_00)
        XCTAssertEqual(p.priceSource, "Trade Republic", "the connection that holds VWCE")
        let holdings = try vault.listHoldings(accountId: id)
        XCTAssertEqual(holdings.count, 1)
        XCTAssertEqual(holdings[0].currentPriceCents, 107_00)
        XCTAssertEqual(holdings[0].quantity, 10)

        let revision = model.manualStore.revision
        model.manualChanged()
        XCTAssertEqual(model.manualStore.revision, revision + 1, "the views reload without a new balance")
    }

    func testAnIsinNoDepotHasKeepsThePriceEnteredByHand() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        let id = try vault.createManualDepot(name: "Depot im Ausland")
        try vault.saveManualPosition(accountId: id, previousIsin: nil, isin: "IE00B3YLTY66",
                                     name: "S&P 500 ETF", quantity: 4,
                                     purchasePriceCents: nil, priceCents: 168_00)
        let p = try vault.listManualPositions(accountId: id)[0]
        XCTAssertEqual(p.priceCents, 168_00)
        XCTAssertEqual(p.priceSource, "", "no depot of the vault reported this ISIN")
        XCTAssertEqual(p.valueCents, 672_00)
        // "Kurse übernehmen" leaves it alone: no connected depot has IE00B3YLTY66
        XCTAssertEqual(try vault.refreshManualPrices(), 0)
        XCTAssertEqual(try vault.listManualPositions(accountId: id)[0].priceCents, 168_00)
    }

    func testAnUnnamedPositionTakesTheNameOfTheDepotHoldingTheIsin() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        let id = try vault.createManualDepot(name: "Depot")
        try vault.saveManualPosition(accountId: id, previousIsin: nil, isin: "IE00BK5BQT80",
                                     name: "", quantity: 2, purchasePriceCents: nil, priceCents: nil)
        let p = try vault.listManualPositions(accountId: id)[0]
        XCTAssertEqual(p.name, "Vanguard FTSE All-World UCITS ETF", "the name the depot uses")
        XCTAssertEqual(p.priceCents, 107_00)
        // the price is stored, not the value: the value follows the quantity
        XCTAssertEqual(p.valueCents, 214_00)
    }

    func testAnInvalidIsinIsRefusedByName() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        let id = try vault.createManualDepot(name: "Depot")
        do {
            try vault.saveManualPosition(accountId: id, previousIsin: nil, isin: "Vanguard",
                                        name: "", quantity: 1, purchasePriceCents: nil, priceCents: nil)
            XCTFail("a name is not an ISIN")
        } catch let error as CoreError {
            switch error {
            case CoreError.InvalidInput(let message):
                XCTAssertTrue(message.contains("ISIN"), message)
            default:
                XCTFail("unexpected error: \(error)")
            }
        }
    }

    func testDeletingAPositionRemovesItFromTheDepot() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        let id = try vault.createManualDepot(name: "Depot")
        try vault.saveManualPosition(accountId: id, previousIsin: nil, isin: "IE00BK5BQT80",
                                     name: "VWCE", quantity: 3, purchasePriceCents: nil, priceCents: nil)
        model.deleteManualPosition(ManualPositionRequest(accountId: id, previousIsin: "IE00BK5BQT80"))
        XCTAssertNil(model.errorMessage)
        XCTAssertTrue(try vault.listManualPositions(accountId: id).isEmpty)
        XCTAssertTrue(try vault.listHoldings(accountId: id).isEmpty)
        XCTAssertEqual(try vault.listAccounts().first { $0.id == id }?.balanceCents, 0)
    }
}
