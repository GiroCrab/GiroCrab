import XCTest
@testable import GiroCrabUI

@MainActor
final class VaultBackupFlowTests: XCTestCase {
    func testStartsWithoutOpenSheetOrDialog() {
        let flow = VaultBackupFlow()
        XCTAssertNil(flow.step)
        XCTAssertNil(flow.document)
        XCTAssertFalse(flow.exporting)
        XCTAssertFalse(flow.importing)
    }

    func testStepIdsDistinguishBackupAndRestoreFiles() {
        let a = URL(fileURLWithPath: "/tmp/a.girocrab-backup")
        let b = URL(fileURLWithPath: "/tmp/b.girocrab-backup")
        XCTAssertNotEqual(VaultBackupStep.backup.id, VaultBackupStep.restore(a).id)
        XCTAssertNotEqual(VaultBackupStep.restore(a).id, VaultBackupStep.restore(b).id)
    }
}
