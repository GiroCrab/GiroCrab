import XCTest
@testable import GiroCrabUI

/// The IBAN field of the transfer and standing order forms (#1475).
@MainActor
final class IBANInputTests: XCTestCase {

    func testIBANIsGroupedAtOnceOnlyWhenTypedAtTheEndOrChangedFromOutside() {
        // typing at the end: the grouping follows at once (the cursor is at the end anyway)
        XCTAssertTrue(IBANInput.regroupsAtOnce(old: "DE89 3704", new: "DE89 37045", focused: true))
        XCTAssertTrue(IBANInput.regroupsAtOnce(old: "DE89 37045", new: "DE89 3704", focused: true))
        // a correction in the middle keeps the text (and so the cursor) as typed
        XCTAssertFalse(IBANInput.regroupsAtOnce(old: "DE89 3704 0044", new: "DE89 3794 0044", focused: true))
        XCTAssertFalse(IBANInput.regroupsAtOnce(old: "DE89 3704 0044", new: "DE89 370 0044", focused: true))
        XCTAssertFalse(IBANInput.regroupsAtOnce(old: "DE89 3704 0044", new: "DE893704 0044", focused: true), "only a space removed")
        XCTAssertFalse(IBANInput.regroupsAtOnce(old: "DE89 3704 0000 0000", new: "DE89 3704 000 0000", focused: true),
                       "a zero deleted in the middle of a run of zeros")
        // a pick, a template or a paste into another field: grouped at once
        XCTAssertTrue(IBANInput.regroupsAtOnce(old: "DE89 3704 0044", new: "de12500105170648489890", focused: false))
    }

    func testIBANPastedOverASelectionInTheFocusedFieldIsGroupedAtOnce() {
        // the whole IBAN selected and another one pasted (#2432): neither text is a prefix of the other
        XCTAssertTrue(IBANInput.regroupsAtOnce(old: "DE89 3704 0044", new: "de89370400440532013000", focused: true))
        // a part in the middle selected and replaced by several characters
        XCTAssertTrue(IBANInput.regroupsAtOnce(old: "DE89 3704 0044 0532", new: "DE89 1234 0044 0532", focused: true))
    }
}
