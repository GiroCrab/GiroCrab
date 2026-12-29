import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// "Neue Überweisung" starts empty; only the sheet's own reopenings keep the draft (#881).
@MainActor
final class TransferDraftTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        XCTAssertTrue(model.canTransfer)
    }

    override func tearDown() async throws { model = nil }

    private func fillDraft() {
        model.transferDraft.name = "Stadtwerke München"
        model.transferDraft.iban = "DE89 3704 0044 0532 0130 00"
        model.transferDraft.amountText = "85,00"
        model.transferDraft.purpose = "Abschlag"
        model.transferDraft.pin = "12345"
        model.transferDraft.ownTransfer = true
    }

    func testNewTransferStartsEmptyAndKeepsTheAccount() {
        model.openTransfer()
        let account = model.transferDraft.accountID
        XCTAssertNotNil(account)
        fillDraft()
        model.showTransferSheet = false // Abbrechen

        model.openTransfer()
        XCTAssertTrue(model.showTransferSheet)
        XCTAssertEqual(model.transferDraft.accountID, account)
        XCTAssertEqual(model.transferDraft.name, "")
        XCTAssertEqual(model.transferDraft.iban, "")
        XCTAssertEqual(model.transferDraft.amountText, "")
        XCTAssertEqual(model.transferDraft.purpose, "")
        XCTAssertEqual(model.transferDraft.pin, "")
        XCTAssertFalse(model.transferDraft.ownTransfer)
    }

    /// ⌘N while an order is typed or reviewed must not empty it.
    func testNewTransferLeavesAnOpenFormAlone() {
        model.openTransfer()
        fillDraft()
        model.openTransfer()
        XCTAssertEqual(model.transferDraft.name, "Stadtwerke München")
        XCTAssertEqual(model.transferDraft.amountText, "85,00")
        XCTAssertTrue(model.showTransferSheet)
    }

    /// Between the single and the batch form neither sheet is up.
    func testNewTransferWaitsWhileTheFormChangesItsKind() async {
        model.openTransfer()
        fillDraft()
        model.switchToBatchTransfer()
        XCTAssertFalse(model.showsOrderSheet, "control: the moment in between")
        model.openTransfer()
        XCTAssertEqual(model.transferDraft.name, "Stadtwerke München")
        for _ in 0..<20 where !model.showBatchSheet { await Task.yield() }
        XCTAssertTrue(model.showBatchSheet)
        XCTAssertFalse(model.showTransferSheet)
    }

    /// Else the empty form would come up once the other sheet closes.
    func testNewTransferDoesNotQueueBehindAnotherOrderSheet() {
        model.openBatchTransfer()
        model.openTransfer()
        XCTAssertFalse(model.showTransferSheet)
        model.cancelBatchSheet()
        model.newStandingOrder()
        XCTAssertTrue(model.showStandingSheet)
        model.openTransfer()
        XCTAssertFalse(model.showTransferSheet)
    }

    func testNewTransferDoesNotQueueBehindTheCollectionSheet() async throws {
        model.sidebarSelection = .directDebits
        _ = await model.reloadMandates()
        model.openCollection()
        XCTAssertTrue(model.showCollectionSheet)
        model.openTransfer()
        XCTAssertFalse(model.showTransferSheet)
    }

    /// A collection cancelled at the TAN after the user went to another page: its sheet is back only on
    /// „Lastschriften“ and must not keep „Neue Überweisung“ off elsewhere.
    func testACancelledCollectionOnAnotherPageLeavesNewTransferUsable() async throws {
        model.sidebarSelection = .directDebits
        _ = await model.reloadMandates()
        model.openCollection()
        let account = try XCTUnwrap(model.batchAccounts.first)
        let payment = BatchPaymentInput(name: "A B", iban: "DE89370400440532013000", bic: nil, amountCents: 100, purpose: "x")
        clearBankingBlock() // the policy check cannot reach the network in a test run
        defer { clearBankingBlock() }
        let session = try XCTUnwrap(model.vault).beginBatchTransfer(
            request: BatchTransferRequest(accountId: account.id, payments: [payment], batchBooking: true, executionDate: nil),
            secret: "demo", demo: true)
        model.showCollectionSheet = false
        model.activeTransferIsDebit = true
        model.activeTransfer = session
        model.sidebarSelection = .documents
        XCTAssertEqual(model.mainColumn, .documents)
        model.cancelSync()
        // the form comes back once the bank has answered the cancel
        for _ in 0..<200 where model.orderEnding { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(model.showCollectionSheet, "it waits on its page")
        XCTAssertFalse(model.showsOrderSheet)
        model.openTransfer()
        XCTAssertTrue(model.showTransferSheet)

        model.showTransferSheet = false
        model.sidebarSelection = .directDebits
        XCTAssertTrue(model.showsOrderSheet, "back on its page the sheet counts again")
        model.openTransfer()
        XCTAssertFalse(model.showTransferSheet)
    }

    /// The booking's context menu follows the same rule.
    func testTransferFromBookingLeavesAnOpenFormAlone() throws {
        let booking = try XCTUnwrap(model.bookings.first { $0.amountCents < 0 && !$0.counterparty.isEmpty })
        model.openTransfer()
        fillDraft()
        model.openTransfer(from: booking)
        XCTAssertEqual(model.transferDraft.name, "Stadtwerke München")
        XCTAssertEqual(model.transferDraft.amountText, "85,00")
    }

    func testTransferFromBookingReplacesTheOldDraft() throws {
        let booking = try XCTUnwrap(model.bookings.first { $0.amountCents < 0 && !$0.counterparty.isEmpty })
        model.openTransfer()
        fillDraft()
        model.showTransferSheet = false

        model.openTransfer(from: booking)
        XCTAssertEqual(model.transferDraft.name, booking.counterparty)
        XCTAssertEqual(model.transferDraft.amountText, Money.plain(abs(booking.amountCents)))
        XCTAssertEqual(model.transferDraft.pin, "")
        XCTAssertFalse(model.transferDraft.ownTransfer)
    }

    /// Umbuchung chosen in the batch sheet's switch reaches the single form.
    func testUmbuchungFromTheBatchSheetIsKept() async throws {
        model.openBatchTransfer()
        XCTAssertTrue(model.showBatchSheet)
        model.switchTransferKind(to: .own, fromBatch: true)
        for _ in 0..<100 where !model.showTransferSheet { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(model.showTransferSheet)
        XCTAssertFalse(model.showBatchSheet)
        XCTAssertTrue(model.transferDraft.ownTransfer)
    }

    /// A template or paste in Umbuchung must not leave an own account on screen
    /// while the order goes to the pasted IBAN: it switches to a normal transfer.
    func testTemplateOrPasteLeavesUmbuchung() {
        model.openTransfer()
        model.switchTransferKind(to: .own, fromBatch: false)
        XCTAssertTrue(model.transferDraft.ownTransfer)
        model.fillTransferDraft(ParsedPayment(name: "Stadtwerke München", iban: "DE89370400440532013000",
                                              amountText: "85,00", purpose: "Abschlag"))
        XCTAssertFalse(model.transferDraft.ownTransfer)
        XCTAssertEqual(model.transferDraft.name, "Stadtwerke München")
        XCTAssertEqual(model.transferDraft.iban, "DE89 3704 0044 0532 0130 00")
        XCTAssertEqual(model.transferDraft.amountText, "85,00")
    }

    /// From a savings account only Umbuchung is allowed: a paste brings amount and purpose only.
    func testPasteFromSavingsKeepsTheOwnRecipient() throws {
        model.openTransfer()
        let savings = try XCTUnwrap(model.savingsTransferSources.first)
        model.transferDraft.accountID = savings.id
        model.transferDraft.ownTransfer = true
        model.transferDraft.name = "Erika Mustermann"
        model.transferDraft.iban = "DE89 3704 0044 0532 0130 00"
        XCTAssertTrue(model.fillTransferDraft(ParsedPayment(name: "Fremd GmbH", iban: "DE02120300000000202051",
                                                            amountText: "12,50", purpose: "Rechnung")),
                      "amount and purpose were taken: the sheet may say it filled")
        XCTAssertTrue(model.transferDraft.ownTransfer)
        XCTAssertEqual(model.transferDraft.name, "Erika Mustermann")
        XCTAssertEqual(model.transferDraft.iban, "DE89 3704 0044 0532 0130 00")
        XCTAssertEqual(model.transferDraft.amountText, "12,50")
        XCTAssertEqual(model.transferDraft.purpose, "Rechnung")
    }

    /// On a savings account name and IBAN are ignored: with no amount or purpose nothing is
    /// applied, so the sheet must not say that fields were filled.
    func testPasteFromSavingsWithoutAmountOrPurposeReportsNothingFilled() throws {
        model.openTransfer()
        let savings = try XCTUnwrap(model.savingsTransferSources.first)
        model.transferDraft.accountID = savings.id
        model.transferDraft.ownTransfer = true
        model.transferDraft.name = "Erika Mustermann"
        model.transferDraft.iban = "DE89 3704 0044 0532 0130 00"
        XCTAssertFalse(model.fillTransferDraft(ParsedPayment(name: "Fremd GmbH", iban: "DE02120300000000202051")))
        XCTAssertEqual(model.transferDraft.name, "Erika Mustermann")
        XCTAssertEqual(model.transferDraft.iban, "DE89 3704 0044 0532 0130 00")
    }

    /// `onlyEmpty` on a savings account must also report false when both fields are already filled.
    func testPasteFromSavingsOnlyEmptySkipsBothAndReportsNothingFilled() throws {
        model.openTransfer()
        let savings = try XCTUnwrap(model.savingsTransferSources.first)
        model.transferDraft.accountID = savings.id
        model.transferDraft.amountText = "12,50"
        model.transferDraft.purpose = "Rechnung"
        XCTAssertFalse(model.fillTransferDraft(
            ParsedPayment(amountText: "99,00", purpose: "Andere Rechnung"), onlyEmpty: true))
        XCTAssertEqual(model.transferDraft.amountText, "12,50")
        XCTAssertEqual(model.transferDraft.purpose, "Rechnung")
    }

    /// One of the two applicable fields is enough to report that the form was filled.
    func testPasteFromSavingsWithOnlyAmountReportsFilled() throws {
        model.openTransfer()
        let savings = try XCTUnwrap(model.savingsTransferSources.first)
        model.transferDraft.accountID = savings.id
        XCTAssertTrue(model.fillTransferDraft(ParsedPayment(name: "Fremd GmbH", amountText: "12,50")))
        XCTAssertEqual(model.transferDraft.amountText, "12,50")
    }

    /// The normal form likewise reports false when `onlyEmpty` skips every field.
    func testOnlyEmptyWithAllFieldsFilledReportsNothingFilled() {
        model.openTransfer()
        fillDraft()
        XCTAssertFalse(model.fillTransferDraft(
            ParsedPayment(name: "Fremd GmbH", iban: "DE02120300000000202051", amountText: "99,00"),
            onlyEmpty: true))
        XCTAssertEqual(model.transferDraft.name, "Stadtwerke München")
        XCTAssertEqual(model.transferDraft.amountText, "85,00")
    }

    /// Back from Umbuchung to Überweisung: the own account is not kept as recipient.
    func testLeavingUmbuchungClearsTheOwnRecipient() {
        model.openTransfer()
        model.switchTransferKind(to: .own, fromBatch: false)
        model.transferDraft.name = "Erika Mustermann"
        model.transferDraft.iban = "DE75 5121 0800 1245 1261 99"
        model.switchTransferKind(to: .single, fromBatch: false)
        XCTAssertFalse(model.transferDraft.ownTransfer)
        XCTAssertEqual(model.transferDraft.name, "")
        XCTAssertEqual(model.transferDraft.iban, "")
    }

    /// Name, IBAN and amount are personal: they go with the vault, not only the PIN.
    func testReleasingTheVaultClearsTheDraft() {
        model.openTransfer()
        fillDraft()
        model.releaseVaultState()
        XCTAssertEqual(model.transferDraft.name, "")
        XCTAssertEqual(model.transferDraft.iban, "")
        XCTAssertEqual(model.transferDraft.amountText, "")
        XCTAssertEqual(model.transferDraft.pin, "")
        XCTAssertNil(model.transferDraft.accountID)
    }
}
