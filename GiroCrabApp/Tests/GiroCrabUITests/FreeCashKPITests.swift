import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// „Frei verfügbar“ in the stream header: income less consumption and investments of the shown selection.
@MainActor
final class FreeCashKPITests: XCTestCase {
    func testIncomeLessSpendingAndInvestments() {
        // the workbench example: +3.650,00 € income, −1.842,30 € spending
        XCTAssertEqual(FreeCash.cents(income: 365_000, consumption: 184_230, invested: 0), 180_770)
        XCTAssertEqual(FreeCash.cents(income: 365_000, consumption: 184_230, invested: 50_000), 130_770)
        // overspent: negative, shown red without a plus sign
        XCTAssertEqual(FreeCash.cents(income: 100_000, consumption: 150_000, invested: 0), -50_000)
        XCTAssertEqual(Money.signed(180_770), "+" + Money.format(180_770))
        XCTAssertFalse(Money.signed(-50_000).hasPrefix("+"))
    }

    func testDemoSelectionUsesTheEuroKPIsOfTheSelection() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let account = try XCTUnwrap(model.allAccounts.first { $0.kind == .checking })
        model.sidebarSelection = .account(account.id)
        let flow = try XCTUnwrap(model.selectionFlow)
        XCTAssertTrue(flow.income != 0 || flow.consumption != 0, "the demo account has bookings in the period")
        XCTAssertEqual(model.freeThisMonth, flow.income - flow.consumption - flow.invested)
    }

    func testOtherCurrenciesStayOutOfTheEuroFigure() {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let euro = model.freeThisMonth
        model.otherCurrencyFlows = [CurrencyFlow(currency: "USD", consumptionCents: 2_000, investedCents: 0, incomeCents: 10_000)]
        XCTAssertEqual(model.freeThisMonth, euro, "a dollar flow never changes the EUR total")
        let extra = model.otherCurrencyText { FreeCash.cents(income: $0.incomeCents, consumption: $0.consumptionCents, invested: $0.investedCents) }
        XCTAssertEqual(extra, Money.format(8_000, currency: "USD"))
    }
}
