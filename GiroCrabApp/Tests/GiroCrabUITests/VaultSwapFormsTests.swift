import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Ids of accounts, standing orders and mandates repeat across vaults: an order form of the demo must not
/// order anything from the own vault. Two made-up vaults and the simulated bank.
@MainActor
final class VaultSwapFormsTests: XCTestCase {
    private var model: AppModel!
    private var own: Vault!
    private let iban = "DE89370400440532013000"

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        clearBankingBlock()
        // no key: no download, a start runs at once
        model.bankingPolicy = BankingPolicy(publicKeys: [], store: MemoryStore(), fetcher: nil, bundled: nil,
                                            distribution: .developerID, bundleVersion: "0.7.1")
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("GiroCrab-Swap-\(UUID().uuidString)")
        addTeardownBlock { for s in ["", "-wal", "-shm", ".lock"] { try? FileManager.default.removeItem(atPath: url.path + s) } }
        own = try AppModel.openSeededDemoVault(at: url, key: Data(repeating: 9, count: 32))
    }

    override func tearDown() async throws { model = nil; own = nil; clearBankingBlock() }

    private func wait(_ seconds: Double, until done: () -> Bool) async {
        for _ in 0..<Int(seconds * 50) where !done() { try? await Task.sleep(for: .milliseconds(20)) }
    }

    /// Leaves the demo with the form open and approves it. Whatever goes out goes to the simulated bank.
    private func swapAndApprove(_ approve: () -> Void) async throws {
        XCTAssertTrue(model.orderFormShown, "control")
        await wait(1) { false }  // the bank's limits are loaded: a change would end the click
        model.useVault(own, demo: false)
        model.stopAutoSync()
        XCTAssertFalse(model.orderFormShown)
        XCTAssertTrue(model.transferDraft.iban.isEmpty && model.standingDraft.orderRowID == nil)
        XCTAssertFalse(model.batchDraft.rows.contains { $0.iban == iban })
        model.demoActive = true  // simulated bank
        let before = try own.listStandingOrders(accountIds: [])
        approve()
        await wait(1.5) { model.activeTransfer != nil }
        XCTAssertNil(model.activeTransfer, "an order of the demo's form is on its way")
        await wait(25) { model.activeTransfer == nil }
        XCTAssertEqual(try own.listStandingOrders(accountIds: []), before)
    }

    /// Locking and unlocking opens the same file: the collection's files may be at the bank already.
    func testAnUnlockOfTheSameVaultKeepsTheCollectionForm() async throws {
        await model.reloadMandates()
        model.openCollection()
        model.buildCollection(dueDate: Date())
        await wait(5) { !model.collectionFiles.isEmpty }
        let files = model.collectionFiles
        XCTAssertFalse(files.isEmpty, "control")
        let again = Vault(unsafeFromHandle: try XCTUnwrap(model.vault).uniffiCloneHandle())
        model.releaseVaultState()
        model.useVault(again, demo: true)
        XCTAssertTrue(model.showCollectionSheet)
        XCTAssertEqual(model.collectionFiles, files)
    }

    func testATransferFormDoesNotReachTheOtherVault() async throws {
        model.openTransfer()
        model.transferDraft.name = "Erika Beispiel"; model.transferDraft.iban = iban; model.transferDraft.amountText = "12,34"
        try await swapAndApprove { model.startTransfer() }
    }

    func testABatchFormDoesNotReachTheOtherVault() async throws {
        model.batchDraft.accountID = try XCTUnwrap(model.batchAccounts.first).id
        var row = BatchRow()
        row.name = "Anna Becker"; row.iban = iban; row.amountText = "12,34"; row.purpose = "Beitrag"
        model.batchDraft.rows = [row]
        model.showBatchSheet = true
        try await swapAndApprove { model.startBatch() }
    }

    func testDeletingAStandingOrderDoesNotReachTheOtherVault() async throws { try await editStandingOrder(.delete) }
    func testChangingAStandingOrderDoesNotReachTheOtherVault() async throws { try await editStandingOrder(.change) }

    private func editStandingOrder(_ action: StandingOrderAction) async throws {
        var order = try XCTUnwrap(try XCTUnwrap(model.vault).listStandingOrders(accountIds: []).first { $0.canDelete && $0.canChange })
        order.recipientName = "Nur in der Demo"; order.recipientIban = iban  // same number, somebody else
        model.openStandingDemo(StandingDraft(order: order, action: action))
        try await swapAndApprove { model.startStandingOrder() }
    }
}
