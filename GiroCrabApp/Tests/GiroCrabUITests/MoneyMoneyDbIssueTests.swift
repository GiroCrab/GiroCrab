import SwiftUI
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

#if os(macOS)
/// Bookings the database import did not bring over as in the imported data: each kind
/// the core reports has its own reason on the result page.
@MainActor
final class MoneyMoneyDbIssueTests: XCTestCase {
    func testEveryKindHasAReasonOfItsOwn() {
        let kinds: [MoneyMoneyDbIssueKind] = [
            .missingDateOrAmount, .splitSumDiffers, .splitCurrencyDiffers, .splitWithoutBooking,
            .oldPartsAmbiguous, .oldPartsChanged, .oldPartsLinked, .bookingChanged, .oldPartsTaken,
            .oldPartsIncomplete,
        ]
        let reasons = kinds.map(MoneyMoneyDatabaseImportView.issueReason)
        XCTAssertFalse(reasons.contains(""))
        XCTAssertEqual(Set(reasons).count, kinds.count)
    }

    private func issue(_ accountKey: String = "12", account: String = "Girokonto",
                       name: String = "A B", amount: Int64 = -12_345) -> MoneyMoneyDbBookingIssue {
        MoneyMoneyDbBookingIssue(mmAccountKey: accountKey, account: account, bookingDate: "2026-03-07",
                                 amountCents: amount, currency: "EUR", name: name, kind: .splitSumDiffers)
    }

    func testSameNamedAccountsKeepTheirOwnIssues() {
        let first = issue("12")
        let second = issue("34")
        let third = issue("56", account: "Sparkonto")
        let groups = MoneyMoneyDatabaseImportView.issueGroups([first, second, first, third])
        XCTAssertEqual(groups.map(\.key), ["12", "34", "56"])
        XCTAssertEqual(groups.map(\.title), ["Girokonto (1)", "Girokonto (2)", "Sparkonto"])
        XCTAssertEqual(groups.map { $0.issues.count }, [2, 1, 1])
    }

    func testBookingIssueMakesTheSummaryWarnEvenWhenAccountChecksPass() {
        let check = MoneyMoneyDbAccountCheck(mmId: 12, accountId: 3, name: "Girokonto", currency: "EUR",
                                           mmBookings: 1, foundBookings: 1, deletedBookings: 0, otherBookings: 0,
                                           mmBalanceCents: 0, mmBalanceShown: true, girocrabBalanceCents: 0,
                                           balanceFromBank: false, ok: true)
        XCTAssertTrue(MoneyMoneyDatabaseImportView.summaryChecksOK([check], issues: []))
        XCTAssertFalse(MoneyMoneyDatabaseImportView.summaryChecksOK([check], issues: [issue()]))
    }

    func testBookingIssueRowRedactsPersonalDataAndAmounts() throws {
        func shows(_ redaction: ReportRedaction) throws -> (name: Bool, amount: Bool, reason: Bool) {
            let row = try DrawnContent(MoneyMoneyDatabaseImportView.issueRow(issue())
                .frame(width: 520).environment(\.reportRedaction, redaction))
            return (row.contains("A B"), row.contains("123,45"),
                    row.contains(MoneyMoneyDatabaseImportView.issueReason(.splitSumDiffers)))
        }
        XCTAssertTrue(try shows([]) == (name: true, amount: true, reason: true))
        XCTAssertTrue(try shows(.amounts) == (name: true, amount: false, reason: true))
        XCTAssertTrue(try shows(.personal) == (name: false, amount: false, reason: true))
    }
}
#endif
