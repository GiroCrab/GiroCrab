import XCTest
@testable import GiroCrabUI

/// #1745: a sync or account fetch must make an open „Geplant“ page reload
/// (its `.task` is keyed on `plannedVersion`).
@MainActor
final class PlannedReloadTests: XCTestCase {
    private func demoModel() -> AppModel {
        AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }

    func testBackgroundReloadAfterSyncReloadsPlanned() {
        let model = demoModel()
        XCTAssertTrue(model.isUnlocked)
        let before = model.plannedVersion
        model.reloadAllInBackground()
        XCTAssertGreaterThan(model.plannedVersion, before)
    }

    func testReloadAllAfterAccountFetchReloadsPlanned() {
        let model = demoModel()
        XCTAssertTrue(model.isUnlocked)
        let before = model.plannedVersion
        model.reloadAll()
        XCTAssertGreaterThan(model.plannedVersion, before)
    }

    /// #2124: a merge can bring or delete stored documents; an open list is keyed on `documentsVersion`.
    func testBackgroundReloadAfterSyncReloadsDocuments() {
        let model = demoModel()
        XCTAssertTrue(model.isUnlocked)
        let before = model.documentsVersion
        model.reloadAllInBackground()
        XCTAssertGreaterThan(model.documentsVersion, before)
    }

    func testBandTotalsBelongToTheCurrentFilters() async throws {
        let model = demoModel()
        await model.reloadPlanned()
        XCTAssertNotNil(model.currentPlannedTotals)
        model.plannedHorizon = .days30
        XCTAssertNil(model.currentPlannedTotals)
        await model.reloadPlanned()
        XCTAssertNotNil(model.currentPlannedTotals)
        model.plannedAccountFilter = try XCTUnwrap(model.allAccounts.first?.id)
        XCTAssertNil(model.currentPlannedTotals)
        await model.reloadPlanned()
        XCTAssertNotNil(model.currentPlannedTotals)
        model.plannedVersion += 1
        XCTAssertNil(model.currentPlannedTotals)
    }
}
