import XCTest
import GiroCrabCore
@testable import GiroCrabUI

#if os(macOS)
/// Bookings the database import did not bring over as in the imported data: each kind
/// the core reports has its own reason on the result page.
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
}
#endif
