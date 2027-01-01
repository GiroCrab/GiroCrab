import XCTest
import GiroCrabCore
@testable import GiroCrabUI

final class AccountSelectionTests: XCTestCase {
    /// A save that switches an account off hides the archived ones; later tests in this process expect them shown.
    override func tearDown() {
        AppDefaults.store.removeObject(forKey: "sidebar.showArchived")
        super.tearDown()
    }

    private func choice(_ ref: String, enabled: Bool, pending: Bool = false) -> ConnectionAccountChoice {
        ConnectionAccountChoice(accountRef: ref, name: ref, number: "", owner: "", enabled: enabled, pending: pending, existingConnection: "")
    }

    func testSwitchingOffAnEnabledAccountIsDetected() {
        let rows = [choice("A", enabled: true), choice("B", enabled: true)]
        XCTAssertTrue(AccountSelectionList.switchesAnythingOff(rows, enabled: ["A"]))
    }

    func testUnchangedOrOnlySwitchedOnIsNotSwitchingOff() {
        let rows = [choice("A", enabled: true), choice("B", enabled: false)]
        XCTAssertFalse(AccountSelectionList.switchesAnythingOff(rows, enabled: ["A"]))
        XCTAssertFalse(AccountSelectionList.switchesAnythingOff(rows, enabled: ["A", "B"]))
    }

    func testAHeldBackAccountThatStaysOffIsNotSwitchingOff() {
        let rows = [choice("A", enabled: true), choice("KIND", enabled: false, pending: true)]
        XCTAssertFalse(AccountSelectionList.switchesAnythingOff(rows, enabled: ["A"]))
    }

    @MainActor
    func testTheDraftOnlyHasChangesAfterTheSelectionDiffersFromWhatWasLoaded() {
        let draft = AccountSelectionDraft()
        XCTAssertFalse(draft.hasChanges, "nothing loaded yet")
        draft.adopt([choice("A", enabled: true), choice("B", enabled: true)])
        XCTAssertFalse(draft.hasChanges)
        draft.enabled.remove("B")
        XCTAssertTrue(draft.hasChanges, "switched off")
        draft.enabled.insert("B")
        XCTAssertFalse(draft.hasChanges, "switched back on: nothing to save")
    }

    @MainActor
    func testAHeldBackAccountSwitchedOnIsAChange() {
        let draft = AccountSelectionDraft()
        draft.adopt([choice("A", enabled: true), choice("KIND", enabled: false, pending: true)])
        XCTAssertFalse(draft.hasChanges)
        draft.enabled.insert("KIND")
        XCTAssertTrue(draft.hasChanges)
    }

    @MainActor
    func testADraftCanBeSavedTwice() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let vault = try XCTUnwrap(model.vault)
        // Only a DAB login checks a draft against what is stored; the demo seed copies the first login.
        for connection in try vault.listBankConnections() { try vault.deleteBankConnection(connectionId: connection.id) }
        _ = try vault.addBankConnection(connector: .dab, displayName: "DAB", loginName: "demo")
        let id = try vault.seedDemoAccountSelection()
        XCTAssertNotNil(try vault.connectionAccountSelectionSnapshot(connectionId: id).dabIncarnation)
        let draft = AccountSelectionDraft()
        await draft.load(model: model, connectionId: id)
        let ref = try XCTUnwrap(draft.choices.first).accountRef
        draft.enabled.formSymmetricDifference([ref])
        let first = await draft.save(model: model, connectionId: id)
        XCTAssertTrue(first, draft.error ?? "")
        draft.enabled.formSymmetricDifference([ref])
        let second = await draft.save(model: model, connectionId: id)
        XCTAssertTrue(second, draft.error ?? "")
    }

    @MainActor
    func testASaveWithoutAStoredStateSaysSo() async throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let id = try XCTUnwrap(model.vault).seedDemoAccountSelection()
        let draft = AccountSelectionDraft()
        let saved = await draft.save(model: model, connectionId: id)
        XCTAssertFalse(saved)
        XCTAssertNotNil(draft.error)
        XCTAssertFalse(draft.saving)
    }
}
