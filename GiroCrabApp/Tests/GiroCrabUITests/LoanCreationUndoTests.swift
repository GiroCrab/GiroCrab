#if os(macOS)
import AppKit
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Undo of "Darlehen anlegen" deletes only a loan nobody changed since, undo of "Darlehen ändern"
/// overwrites nothing newer (#4049).
@MainActor
final class LoanCreationUndoTests: XCTestCase {
    private var model: AppModel!
    private var window: NSWindow!
    private var undo: UndoManager!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        model.period = .all
        _ = NSApplication.shared
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 160, height: 100),
                          styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.makeKeyAndOrderFront(nil)
        undo = try XCTUnwrap(model.windowUndoManager)
        undo.removeAllActions()
        undo.groupsByEvent = false
    }

    override func tearDown() async throws {
        undo?.groupsByEvent = true
        undo?.removeAllActions()
        window?.close()
        undo = nil; window = nil; model = nil
    }

    private func step<T>(_ body: () throws -> T) rethrows -> T {
        undo.beginUndoGrouping()
        defer { undo.endUndoGrouping() }
        return try body()
    }

    private func setup(_ name: String = "Autokredit neu", matchExpr: String = "") -> LoanSetup {
        LoanSetup(name: name, originalCents: 20_000_00, anchorDate: "2024-01-31",
                  anchorBalanceCents: 15_000_00, interestRatePpm: nil, matchExpr: matchExpr)
    }

    private func account(_ id: Int64) throws -> Account? {
        try XCTUnwrap(model.vault).listAccounts().first { $0.id == id }
    }

    func testUndoKeepsALoanChangedSince() throws {
        let id = try step { try model.saveLoan(setup(), accountId: nil) }
        // as a sync from the iPhone does it: past the undo stack
        try XCTUnwrap(model.vault).setAccountNote(accountId: id, note: "Vertrag 4711")
        undo.undo()
        let kept = try XCTUnwrap(try account(id), "the changed loan must stay")
        XCTAssertEqual(kept.note, "Vertrag 4711")
        XCTAssertFalse(kept.isArchived)
        XCTAssertNotNil(model.errorMessage, "says why nothing happened")
        XCTAssertFalse(undo.canRedo)
    }

    /// The bookings its expression links on creation, and changes undone before, are no change.
    func testUndoRemovesAnUntouchedLoanAndRedoCreatesItAnew() throws {
        let id = try step { try model.saveLoan(setup(matchExpr: "name:\"REWE\""), accountId: nil) }
        let vault = try XCTUnwrap(model.vault)
        XCTAssertTrue(try vault.listLoanLinks().contains { $0.loanAccountId == id && $0.byRule })
        let ids = Set(model.loanStore.linkByBooking.keys)
        let plain = try XCTUnwrap(model.bookings.first {
            !ids.contains($0.id) && $0.splitCount == 0 && $0.accountKind == .checking && $0.currency == "EUR"
        })
        step { model.assignLoan(id, to: plain) }
        XCTAssertNil(model.errorMessage)
        _ = try step { try model.saveLoan(setup("Umbenannt", matchExpr: "name:\"REWE\""), accountId: id) }
        undo.undo()
        undo.undo()
        undo.undo()
        XCTAssertNil(try account(id))
        XCTAssertNil(model.errorMessage)

        undo.redo()
        let again = try XCTUnwrap(model.accountsByID.values.first { $0.name == "Autokredit neu" })
        undo.undo()
        XCTAssertNil(try account(again.id))
        XCTAssertNil(model.errorMessage)
    }

    /// The rate goes back, the name set since stays: the change did not touch it.
    func testUndoOfAChangeLeavesOtherValuesAlone() throws {
        let id = try step { try model.saveLoan(setup(), accountId: nil) }
        var changed = setup()
        changed.interestRatePpm = 49_900
        _ = try step { try model.saveLoan(changed, accountId: id) }
        let vault = try XCTUnwrap(model.vault)
        try vault.renameAccount(accountId: id, name: "Vom iPhone")
        undo.undo()
        var now = try XCTUnwrap(vault.listManualLoans().first { $0.accountId == id }).setup
        XCTAssertEqual(now.name, "Vom iPhone")
        XCTAssertNil(now.interestRatePpm)
        XCTAssertNil(model.errorMessage)
        undo.redo()
        now = try XCTUnwrap(vault.listManualLoans().first { $0.accountId == id }).setup
        XCTAssertEqual(now.name, "Vom iPhone")
        XCTAssertEqual(now.interestRatePpm, 49_900)
    }

    func testUndoOfAChangeKeepsANewerValue() throws {
        let id = try step { try model.saveLoan(setup(), accountId: nil) }
        _ = try step { try model.saveLoan(setup("Am Mac"), accountId: id) }
        try XCTUnwrap(model.vault).renameAccount(accountId: id, name: "Vom iPhone")
        undo.undo()
        XCTAssertEqual(try account(id)?.name, "Vom iPhone")
        XCTAssertNotNil(model.errorMessage, "says why nothing happened")
        XCTAssertFalse(undo.canRedo)
    }
}
#endif
