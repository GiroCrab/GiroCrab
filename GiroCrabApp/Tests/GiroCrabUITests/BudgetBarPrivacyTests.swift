import SwiftUI
import XCTest
@testable import GiroCrabUI

/// The budget bar shows how much of a budget is spent: its length and its colour are hidden with the amounts,
/// like the budget in the editor.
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

    /// A picture does not draw the text field itself; its unit stands under the same cover.
    func testTheBudgetInTheEditorIsHiddenWithTheAmounts() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let category = try XCTUnwrap(model.categories.first { $0.budgetCents != nil })
        let editor = BudgetEditorSheet(categoryID: category.id).environment(model)
        XCTAssertTrue(try DrawnContent(editor).text.contains("pro Monat"))
        let hidden = try DrawnContent(editor.environment(\.reportRedaction, .amounts)).text
        XCTAssertFalse(hidden.contains("pro Monat"), hidden)
        XCTAssertTrue(hidden.contains("Monatsbudget"), "control: the rest of the editor stays")
    }
}
