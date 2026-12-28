import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// "Keine Buchungen geändert" names why when the rule matches bookings (#2376).
@MainActor
final class RuleSkipsTests: XCTestCase {
    private func model() -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.period = .all
        return model
    }

    /// The demo's own rule for REWE comes first: a new one behind it changes nothing, and says why.
    func testARuleBehindAHigherPriorityRuleNamesIt() async throws {
        let model = model()
        let booking = try XCTUnwrap(model.bookings.first { $0.counterparty.localizedCaseInsensitiveContains("REWE") })
        var rule = model.newRuleDraft(from: booking)
        rule.categoryId = try XCTUnwrap(model.categories.first { $0.id != booking.categoryId }).id
        rule.priority = 100_000
        let saved = try await model.saveRule(rule, onlyUncategorized: false)
        let result = try XCTUnwrap(saved)
        XCTAssertEqual(try result.application.get(), 0)
        XCTAssertGreaterThan(result.skips.higherPriority, 0)
        XCTAssertNotNil(result.skips.summary)
    }

    func testSavingARuleAgainSaysTheHitsWereAlreadyAssigned() async throws {
        let model = model()
        let booking = try XCTUnwrap(model.bookings.first { $0.counterparty.localizedCaseInsensitiveContains("REWE") })
        var rule = model.newRuleDraft(from: booking)
        rule.categoryId = try XCTUnwrap(model.categories.first { $0.id != booking.categoryId }).id
        rule.priority = 1 // ahead of the demo's own rules
        let firstSave = try await model.saveRule(rule, onlyUncategorized: false)
        let first = try XCTUnwrap(firstSave)
        let changed = try first.application.get()
        XCTAssertGreaterThan(changed, 0)
        XCTAssertNil(first.skips.summary, "a rule that changed something names nothing")

        rule.id = first.id
        let againSave = try await model.saveRule(rule, onlyUncategorized: false)
        let again = try XCTUnwrap(againSave)
        XCTAssertEqual(try again.application.get(), 0)
        XCTAssertEqual(again.skips.alreadyApplied, changed, "every hit is counted, none twice")
        XCTAssertNotNil(again.skips.summary)
    }

    func testSummaryListsOnlyTheReasonsThatApply() {
        let none = RuleSkips(archivedAccount: 0, split: 0, alreadyApplied: 0, alreadyCategorized: 0, higherPriority: 0)
        XCTAssertNil(none.summary)
        let some = RuleSkips(archivedAccount: 0, split: 3, alreadyApplied: 0, alreadyCategorized: 0, higherPriority: 12)
        let text = try? XCTUnwrap(some.summary)
        XCTAssertTrue(text?.contains("3") == true && text?.contains("12") == true)
        XCTAssertEqual(text?.components(separatedBy: ", ").count, 2)
    }
}
