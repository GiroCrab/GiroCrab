import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Batch deletion stays on the vault it was confirmed for (#1968).
@MainActor
final class DocumentsBatchPinTests: XCTestCase {
    private func demoModel() -> AppModel {
        AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
    }

    private func allIDs(_ model: AppModel) -> Set<Int64> {
        Set(model.allDocuments(search: "", unlinkedOnly: false, accountId: nil, connectionId: nil, scope: .all).map(\.id))
    }

    func testDeletionConfirmedForAnotherVaultDeletesNothing() async {
        let model = demoModel()
        let other = demoModel()
        let before = allIDs(model)
        let otherBefore = allIDs(other)
        let ids = Array(before.prefix(2))
        XCTAssertFalse(ids.isEmpty, "demo vault has documents")

        // confirmed while `other` was open: neither vault may lose a document
        await model.deleteDocuments(ids, in: other.pinVault())

        XCTAssertEqual(allIDs(model), before)
        XCTAssertEqual(allIDs(other), otherBefore)
    }

    func testDeletionConfirmedWithoutOpenVaultDeletesNothing() async {
        let model = demoModel()
        let before = allIDs(model)
        await model.deleteDocuments(Array(before.prefix(2)), in: nil)
        XCTAssertEqual(allIDs(model), before)
    }

    func testDeletionConfirmedForOpenVaultDeletesTheChosenDocuments() async {
        let model = demoModel()
        let before = allIDs(model)
        let ids = Array(before.prefix(2))
        await model.deleteDocuments(ids, in: model.pinVault())
        XCTAssertEqual(allIDs(model), before.subtracting(ids))
    }
}
