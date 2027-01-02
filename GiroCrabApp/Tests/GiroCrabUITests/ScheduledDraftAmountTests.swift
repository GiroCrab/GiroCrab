import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// A draft loaded from an order keeps its amount even when the locale's grouping does not parse back.
final class ScheduledDraftAmountTests: XCTestCase {
    private func order(cents: Int64) -> ScheduledTransferInfo {
        ScheduledTransferInfo(
            id: 7, accountId: 1, orderId: "A1", recipientName: "Vermieter GmbH",
            recipientIban: "DE89370400440532013000", amountCents: cents, purpose: "Miete",
            executionDate: "2999-01-15", canChange: true, canDelete: true)
    }

    func testUnchangedAmountSurvivesIndianGrouping() throws {
        let cents: Int64 = 123_456_700
        let indian = "12,34,567.00"
        XCTAssertNil(Money.parseCents(indian))
        let draft = ScheduledDraft(order: order(cents: cents), action: .delete, amountText: indian)
        XCTAssertEqual(draft.amountText, indian)
        XCTAssertEqual(draft.cents, cents)
        XCTAssertEqual(try XCTUnwrap(draft.request()).amountCents, cents)
    }

    func testEditingTheAmountUpdatesCents() {
        var draft = ScheduledDraft(order: order(cents: 85_000), action: .change)
        draft.amountText = "85,00"
        XCTAssertEqual(draft.cents, 8_500)
        draft.amountText = ""
        XCTAssertNil(draft.cents)
    }
}
