import XCTest
@testable import GiroCrabUI

/// A save goes on after the rule editor was closed: its error shows once, in the editor or in the main view.
@MainActor
final class RuleSaveErrorTests: XCTestCase {
    private func modelWithOpenEditor() -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.openRuleEditor()
        return model
    }

    func testAnOpenEditorShowsTheErrorItself() {
        let model = modelWithOpenEditor()
        model.ruleSaveFailed("Titel", "Grund")
        XCTAssertEqual(model.ruleSaveError?.title, "Titel")
        XCTAssertNil(model.errorMessage)

        model.ruleSaveError = nil // „OK“
        model.showRuleEditor = false
        XCTAssertNil(model.errorMessage, "already seen in the editor")
    }

    func testAfterClosingTheMainViewShowsTheError() {
        let model = modelWithOpenEditor()
        model.showRuleEditor = false
        model.ruleSaveFailed("Titel", "Grund")
        XCTAssertEqual(model.errorTitle, "Titel")
        XCTAssertEqual(model.errorMessage, "Grund")
        XCTAssertNil(model.ruleSaveError, "the next editor would show it again")
    }

    func testAnErrorTheClosingEditorTakesAlongFollowsInTheMainView() {
        let model = modelWithOpenEditor()
        model.ruleSaveFailed("Titel", "Grund")
        model.showRuleEditor = false // swiped down: false only once the sheet is gone, without „OK“
        XCTAssertEqual(model.errorMessage, "Grund")
        XCTAssertNil(model.ruleSaveError)
    }
}
