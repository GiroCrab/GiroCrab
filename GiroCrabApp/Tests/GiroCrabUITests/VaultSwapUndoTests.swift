#if os(macOS)
import AppKit
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Undo steps hold ids of the vault they were made in: after a vault swap, Cmd-Z must not
/// change or delete what has the same id in the other vault.
@MainActor
final class VaultSwapUndoTests: XCTestCase {
    func testVaultSwapDropsTheUndoStepsOfThePreviousVault() throws {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 160, height: 100),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.makeKeyAndOrderFront(nil)
        defer { window.close() }
        let undo = try XCTUnwrap(model.windowUndoManager)
        undo.removeAllActions()
        undo.groupsByEvent = false
        defer { undo.groupsByEvent = true; undo.removeAllActions() }

        // "Darlehen anlegen": its undo deletes the account with this id
        undo.beginUndoGrouping()
        _ = try model.saveLoan(LoanSetup(
            name: "Autokredit", originalCents: 20_000_00, anchorDate: "2024-01-31",
            anchorBalanceCents: 15_000_00, interestRatePpm: nil, matchExpr: ""), accountId: nil)
        undo.endUndoGrouping()
        XCTAssertTrue(undo.canUndo)

        // the same vault again is no swap: the step stays
        model.useVault(try XCTUnwrap(model.vault), demo: true)
        XCTAssertTrue(undo.canUndo)

        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        defer { try? FileManager.default.removeItem(at: folder) }
        let other = try Vault.open(path: folder.appendingPathComponent("test.girocrab").path,
                                   key: Data(repeating: 0x54, count: 32))
        defer { model.releaseVaultState() }
        model.useVault(other, demo: true)
        XCTAssertFalse(undo.canUndo, "undo of the demo's loan must not run in the other vault")
    }
}
#endif
