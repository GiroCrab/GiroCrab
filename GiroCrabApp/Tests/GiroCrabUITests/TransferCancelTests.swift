import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// Cancelling the TAN request of a batch transfer or a collection run: the run's own sheet comes
/// back and its flag is cleared, so the next single transfer does not end as a batch or a collection.
@MainActor
final class TransferCancelTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws { model = nil }

    private func batchSession() throws -> TransferSession {
        clearBankingBlock()  // the policy check cannot reach the network in a test run
        let account = try XCTUnwrap(model.batchAccounts.first)
        let payment = BatchPaymentInput(name: "Anna Becker", iban: "DE89370400440532013000", bic: nil, amountCents: 6_000, purpose: "Beitrag")
        let request = BatchTransferRequest(accountId: account.id, payments: [payment], batchBooking: true, executionDate: nil)
        return try XCTUnwrap(model.vault).beginBatchTransfer(request: request, secret: "demo", demo: true)
    }

    /// The run's sheet comes back when the bank has answered the cancel.
    private func settled() async throws {
        for _ in 0..<400 where !(model.showBatchSheet || model.showCollectionSheet || model.showStandingSheet) { try await Task.sleep(for: .milliseconds(5)) }
    }

    func testCancellingABatchBringsItsSheetBack() async throws {
        model.activeTransfer = try batchSession()
        model.activeTransferIsBatch = true
        model.transferBusy = true
        model.cancelSync()
        try await settled()
        XCTAssertFalse(model.activeTransferIsBatch)
        XCTAssertNil(model.activeTransfer)
        XCTAssertFalse(model.transferBusy)
        XCTAssertTrue(model.showBatchSheet)
        XCTAssertFalse(model.showTransferSheet, "not the single transfer form")
        XCTAssertNotNil(model.transferError)
    }

    func testCancellingACollectionRunClearsItsState() async throws {
        model.activeTransfer = try batchSession()
        model.activeTransferIsDebit = true
        model.debitRun = DebitRun(accountID: 1, items: [], due: "2026-12-01", remaining: [], total: 1,
                                  batchBooking: true, b2bConfirmed: false, pin: "1234")
        model.transferBusy = true
        model.cancelSync()
        try await settled()
        XCTAssertFalse(model.activeTransferIsDebit)
        XCTAssertNil(model.debitRun)
        XCTAssertTrue(model.showCollectionSheet)
        XCTAssertFalse(model.showTransferSheet)
        XCTAssertNotNil(model.mandateError)
    }

    /// The demo bank answers a recipient name with „fast“ with a close match.
    private func standingOrderAtTheNameCheck(changing: Bool = false) async throws {
        clearBankingBlock()
        model.newStandingOrder()
        if changing {
            let order = try XCTUnwrap(try model.vault?.listStandingOrders(accountIds: []).first)
            model.standingDraft.action = .change
            model.standingDraft.orderRowID = order.id
            model.standingDraft.accountID = order.accountId
        }
        model.standingDraft.name = "Fast Muster"
        model.standingDraft.iban = "DE89 3704 0044 0532 0130 00"
        model.standingDraft.amountText = "85,00"
        let request = try XCTUnwrap(model.standingDraft.request(demo: true))
        let session = try XCTUnwrap(model.vault).beginStandingOrder(request: request, secret: "demo", demo: true)
        model.showStandingSheet = false
        model.activeTransferIsStanding = true
        model.activeTransfer = session
        model.handleTransfer(try await session.start(), connection: try XCTUnwrap(model.connections.first))
        // the demo's login approval is polled first
        for _ in 0..<2000 where model.payeeCheck == nil { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertNotNil(model.payeeCheck)
    }

    private func expectTheStandingOrderForm(name: String) {
        XCTAssertFalse(model.activeTransferIsStanding, "the next transfer must not end as a standing order")
        XCTAssertTrue(model.showStandingSheet)
        XCTAssertFalse(model.showTransferSheet, "not the single transfer form")
        XCTAssertEqual(model.standingDraft.name, name)
        XCTAssertEqual(model.standingDraft.amountText, "85,00")
        XCTAssertNotNil(model.transferError)
    }

    func testCancellingTheNameCheckOfAStandingOrderBringsItsSheetBack() async throws {
        try await standingOrderAtTheNameCheck()
        model.cancelPayee()
        try await settled()
        expectTheStandingOrderForm(name: "Fast Muster")
        XCTAssertEqual(model.transferError, String(localized: "Vorgang abgebrochen – es wurde nichts gesendet."))
    }

    /// The bank keeps the order as it is: the text must not read as if the order had ended.
    func testCancellingTheNameCheckOfAChangeSpeaksOfTheRequest() async throws {
        try await standingOrderAtTheNameCheck(changing: true)
        model.cancelPayee()
        try await settled()
        expectTheStandingOrderForm(name: "Fast Muster")
        XCTAssertEqual(model.standingDraft.action, .change)
        XCTAssertEqual(model.transferError, String(localized: "Vorgang abgebrochen – es wurde nichts gesendet."))
    }

    func testTheBanksNameGoesIntoTheStandingOrder() async throws {
        try await standingOrderAtTheNameCheck()
        model.cancelPayee(useBankName: true)
        try await settled()
        expectTheStandingOrderForm(name: "Erika Mustermann")
        XCTAssertEqual(model.transferDraft.name, "")
    }
}
