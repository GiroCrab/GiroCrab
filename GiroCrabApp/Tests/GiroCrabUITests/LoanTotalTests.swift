import XCTest
import GiroCrabCore
@testable import GiroCrabUI

@MainActor
final class LoanTotalTests: XCTestCase {
    func testLoansOfOneUserGroupShowOneRepaymentTotal() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        var loan = try XCTUnwrap(model.allAccounts.first { $0.kind == .loan })
        loan.currency = "EUR"
        loan.initialBalanceCents = 10_000_00
        loan.balanceCents = -6_000_00
        var second = loan
        second.id += 1_000
        second.initialBalanceCents = -30_000_00
        second.balanceCents = -24_000_00
        var unknown = loan
        unknown.id += 2_000
        unknown.initialBalanceCents = nil
        var franc = loan
        franc.id += 3_000
        franc.currency = "CHF"

        let totals = LoanTotal.totals(of: [loan, second, unknown, franc], isOffline: { _ in false })

        XCTAssertEqual(totals.map(\.currency), ["CHF", "EUR"], "currencies are never added up")
        let euro = try XCTUnwrap(totals.last)
        XCTAssertEqual(euro.originalCents, 40_000_00)
        XCTAssertEqual(euro.outstandingCents, 30_000_00, "a loan without original amount adds no debt either")
        XCTAssertEqual(euro.repaid, 0.25)
        XCTAssertEqual(euro.missingCount, 1)
    }
}
