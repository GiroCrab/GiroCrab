import SwiftUI
import XCTest
@testable import GiroCrabUI

/// The budget bar shows how much of a budget is spent: its length and its colour are hidden with the amounts.
@MainActor
final class BudgetBarPrivacyTests: XCTestCase {
    func testTheBarIsHiddenWithTheAmounts() throws {
        for percent in [40.0, 90, 130] {
            try assertHidesColor(BudgetBar(percent: percent).frame(width: 200))
        }
    }

    func testTheSpokenShareIsHiddenWithTheAmounts() {
        for percent in [40.0, 90, 130] {
            let shown = BudgetBar.spokenValue(percent, redaction: [])
            XCTAssertTrue(shown.contains("\(Int(percent))"), shown)
            XCTAssertEqual(BudgetBar.spokenValue(percent, redaction: .labels), shown)
            for redaction in [ReportRedaction.amounts, .personal] {
                XCTAssertEqual(BudgetBar.spokenValue(percent, redaction: redaction), ReportRedaction.placeholder)
            }
        }
    }

    /// Over budget is never spoken as 100 %, almost used up never as over budget.
    func testTheSpokenShareNearTheLimit() {
        XCTAssertTrue(BudgetBar.spokenValue(100.2, redaction: []).contains("101"))
        XCTAssertTrue(BudgetBar.spokenValue(99.9, redaction: []).contains("100"))
    }
}
