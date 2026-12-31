import CryptoKit
import Observation
import SwiftUI
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// "Jetzt mit TAN freigeben" while the banking policy is still being downloaded: one click is one
/// order, built from what the form showed at the click, and nothing starts once the click was
/// cancelled, its sheet closed, a new form opened or the vault assigned. The demo bank counts an order
/// per session that starts (`DemoConnector.orders_sent`) and "executes" it on the second poll.
@MainActor
final class OrderStartTests: XCTestCase {
    private var model: AppModel!
    private let key = Curve25519.Signing.PrivateKey()
    private var fetcher: HeldFetcher!
    /// Every session that was the running order at some point.
    private var sessions: [TransferSession] = []
    private let purpose = "Probe \(UUID().uuidString.prefix(8))"
    /// A policy that blocks nothing.
    private let openPolicy = Data(#"{"schema":1,"sequence":1,"rules":[]}"#.utf8)

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        fetcher = HeldFetcher(.success((openPolicy, try key.signature(for: openPolicy))))
        model.bankingPolicy = policy(fetcher)
        model.transferDraft = TransferDraft(
            accountID: try XCTUnwrap(model.transferAccounts.first).id,
            name: "Erika Beispiel", iban: "DE89370400440532013000", amountText: "12,34", purpose: purpose)
        watchSessions()
    }

    override func tearDown() async throws {
        fetcher.release()
        model.cancelSync()
        model = nil
        clearBankingBlock()
    }

    private func policy(_ fetcher: HeldFetcher) -> BankingPolicy {
        BankingPolicy(
            publicKeys: [key.publicKey.rawRepresentation.base64EncodedString()],
            store: MemoryStore(), fetcher: fetcher, bundled: nil,
            distribution: .developerID, bundleVersion: "0.7.1")
    }

    /// A second download for the model, held too: the first one's return is then not this one's.
    private func heldAgain() throws -> HeldFetcher {
        let second = HeldFetcher(.success((openPolicy, try key.signature(for: openPolicy))))
        addTeardownBlock { await second.release() }
        model.bankingPolicy = policy(second)
        return second
    }

    /// Notes the session an assignment replaces; `sessions` adds the current one.
    private func watchSessions() {
        withObservationTracking { _ = model.activeTransfer } onChange: { [weak self] in
            MainActor.assumeIsolated {
                guard let self, let model = self.model else { return }
                self.note(model.activeTransfer)
                self.watchSessions()
            }
        }
    }

    private func note(_ session: TransferSession?) {
        if let session, !sessions.contains(where: { $0 === session }) { sessions.append(session) }
    }

    private func waitUntil(_ what: String, file: StaticString = #filePath, line: UInt = #line,
                           _ condition: () -> Bool) async throws {
        let end = Date().addingTimeInterval(5)
        while !condition() {
            if Date() > end { XCTFail("Timed out waiting for \(what)", file: file, line: line); return }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    /// Lets the download end and every start that waited for it run.
    private func releaseDownload() async throws {
        fetcher.release()
        try await waitUntil("the end of the policy check") { !model.bankingPolicyChecking }
        for _ in 0..<20 { await Task.yield() }
        try await Task.sleep(for: .milliseconds(50))
        note(model.activeTransfer)
    }

    /// Approves every order the demo bank got and returns the bookings they left.
    private func executedOrders() async throws -> [Booking] {
        for session in sessions {
            // the demo login and the order each take two polls
            for _ in 0..<8 {
                guard let step = try? await session.poll() else { break }
                if case .finished = step { break }
            }
        }
        var filter = model.currentFilter
        filter.limit = 0
        filter.offset = 0
        return try XCTUnwrap(model.vault).listTransactions(filter: filter).transactions.filter { $0.purpose.hasPrefix(purpose) }
    }

    private func batchRow(_ amount: String, _ number: Int) -> BatchRow {
        var row = BatchRow()
        row.name = "Anna Becker"; row.iban = "DE89370400440532013000"; row.amountText = amount
        row.purpose = "\(purpose) Zeile \(number)"
        return row
    }

    private func undoManager() -> UndoManager {
        let undo = UndoManager()
        undo.groupsByEvent = false
        return undo
    }

    private func remove(_ row: BatchRow, _ undo: UndoManager) {
        undo.beginUndoGrouping()
        model.batchDraft.remove([row.id], undo: undo)
        undo.endUndoGrouping()
    }

    /// The batch sheet with three payments (60, 40 and 20 €) and one booking for each.
    private func prepareBatch() throws {
        model.batchDraft.accountID = try XCTUnwrap(model.batchAccounts.first).id
        model.batchDraft.rows = [batchRow("60,00", 1), batchRow("40,00", 2), batchRow("20,00", 3)]
        model.batchDraft.singleBookings = true
    }

    /// A payment list with one row, as dropped on the batch sheet.
    private func csvFile(_ row: BatchRow) throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("order-start-\(UUID().uuidString).csv")
        try "Name;IBAN;Betrag;Verwendungszweck\n\(row.name);\(row.iban);\(row.amountText);\(row.purpose)\n"
            .write(to: url, atomically: true, encoding: .utf8)
        addTeardownBlock { try? FileManager.default.removeItem(at: url) }
        return url
    }

    private func standingDraft() throws -> StandingDraft {
        var draft = StandingDraft()
        draft.accountID = try XCTUnwrap(model.standingOrderAccounts.first).id
        draft.name = "Erika Beispiel"; draft.iban = "DE89370400440532013000"; draft.amountText = "45,00"; draft.purpose = purpose
        draft.execDay = Calendar.current.component(.day, from: draft.firstDate)
        XCTAssertTrue(draft.isValid)
        return draft
    }

    private var unlimited: StandingOrderLimits {
        StandingOrderLimits(minDaysAhead: 0, maxDaysAhead: 0, months: [], weeks: [], daysOfMonth: [], weekdays: [])
    }

    /// The collection sheet with its files built, ready for "Bei der Bank einreichen".
    private func prepareCollection() async throws -> Date {
        _ = await model.reloadMandates()
        model.openCollection()
        let due = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: 5, to: Date()))
        model.buildCollection(dueDate: due)
        try await waitUntil("the debit files") { !model.collectionFiles.isEmpty }
        XCTAssertTrue(model.canSubmitDebits)
        return due
    }

    func testASecondClickDuringThePolicyCheckStartsNoSecondOrder() async throws {
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        XCTAssertTrue(model.transferBusy, "busy from the click on: the buttons are disabled")
        model.startTransfer()  // second click, or Return
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1, "orders handed to the bank")
        let orders = try await executedOrders()
        XCTAssertEqual(orders.count, 1, "bookings of executed orders")
    }

    func testTheOrderCarriesTheAmountOfTheClick() async throws {
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        model.transferDraft.amountText = "999,99"  // edited (or filled by a late import) during the wait
        model.startTransfer()  // and a click on the edited form: the first click is the one that waits
        try await releaseDownload()
        let orders = try await executedOrders()
        XCTAssertEqual(orders.map(\.amountCents), [-1_234])
    }

    func testAnOrderOfAnotherKindDoesNotStartDuringTheCheckEither() async throws {
        model.batchDraft.accountID = try XCTUnwrap(model.batchAccounts.first).id
        model.batchDraft.rows = [batchRow("60,00", 1)]
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        model.startBatch()
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1)
        XCTAssertFalse(model.activeTransferIsBatch, "the transfer of the first click runs")
    }

    func testAStartTheCheckRefusesIsNotBusyAnyMore() async throws {
        fetcher.result = .failure(URLError(.timedOut))  // never checked on this device: banking stays closed
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        XCTAssertTrue(model.transferBusy)
        try await releaseDownload()
        XCTAssertFalse(model.transferBusy)
        XCTAssertNotNil(model.transferError)
        XCTAssertTrue(sessions.isEmpty)
    }

    /// A published block, not a failed download: refused, with the reason, and not busy; the other kinds too.
    func testAPublishedBlockRefusesEveryStart() async throws {
        let json = Data(#"{"schema":1,"sequence":2,"rules":[{"distribution":["developer-id"],"minimumVersion":"0.7.2"}]}"#.utf8)
        fetcher.result = .success((json, try key.signature(for: json)))
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        XCTAssertTrue(model.transferBusy)
        try await releaseDownload()
        XCTAssertFalse(model.transferBusy)
        XCTAssertNotNil(model.transferError)
        model.transferError = nil
        model.batchDraft.accountID = model.transferDraft.accountID
        model.batchDraft.rows = [batchRow("60,00", 1)]
        model.startBatch()
        try await releaseDownload()
        XCTAssertFalse(model.transferBusy)
        XCTAssertNotNil(model.transferError)
        XCTAssertTrue(sessions.isEmpty)
    }

    /// The same for a collection, whose due date passed in the open form: its files are not left there to be saved.
    func testAPublishedBlockDoesNotKeepFilesForAPassedDueDate() async throws {
        let json = Data(#"{"schema":1,"sequence":2,"rules":[{"distribution":["developer-id"],"minimumVersion":"0.7.2"}]}"#.utf8)
        fetcher.result = .success((json, try key.signature(for: json)))
        let due = try await prepareCollection()
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await releaseDownload()
        XCTAssertNotNil(model.mandateError)
        XCTAssertFalse(model.collectionFiles.isEmpty, "control: the day has not passed")

        model.collectionDue = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: -1, to: Date()))
        model.submitCollection(dueDate: model.collectionDue, b2bConfirmed: true, pin: "")
        try await waitUntil("the form without the files") { model.collectionFiles.isEmpty }
        XCTAssertNotNil(model.mandateError)
        XCTAssertNil(model.debitRun)
        XCTAssertEqual(DateText.iso(model.collectionDue), DateText.iso(Date()))
        XCTAssertTrue(sessions.isEmpty)
    }

    /// The form's own checks refuse the click (here: no amount): an error, and the button works again.
    func testAStartTheFormRefusesIsNotBusyAnyMore() async throws {
        model.transferDraft.amountText = ""
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        try await releaseDownload()
        XCTAssertFalse(model.transferBusy)
        XCTAssertNotNil(model.transferError)
        XCTAssertTrue(sessions.isEmpty)
    }

    func testClicksDuringARunningOrderStartNothing() async throws {
        fetcher.release()
        model.startTransfer()
        try await waitUntil("the order") { model.activeTransfer != nil }
        model.startTransfer(); model.startBatch(); model.startStandingOrder()
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1)
        XCTAssertTrue(model.transferBusy, "the running order stays busy")
        // a policy download beside the running order (a sync start asks for one): not a waiting click
        let second = try heldAgain()
        model.withFreshBankingPolicy {}
        try await waitUntil("the second policy download") { second.calls == 1 }
        XCTAssertTrue(model.bankingPolicyChecking, "control: a download runs")
        XCTAssertFalse(model.orderStartWaiting, "the order waits for the bank, not for the check")
    }

    /// Each of the four ends of an order, with no click waiting, leaves the model free: busy, the approve
    /// button and the PIN field would stay off.
    func testAnEndedOrderWithNoClickWaitingIsNotBusy() async throws {
        fetcher.release()
        let account = try XCTUnwrap(model.transferAccounts.first)
        let connection = try XCTUnwrap(model.connections.first { $0.id == account.connectionId })
        let draft = model.transferDraft
        func sendOrder() async throws {
            model.transferDraft = draft
            model.startTransfer()
            try await waitUntil("the bank's request for the TAN") { model.activeChallenge != nil }
            XCTAssertTrue(model.transferBusy, "control: the running order is busy")
        }

        try await sendOrder()
        let session = try XCTUnwrap(model.activeTransfer)
        var step: TransferStep?
        for _ in 0..<8 {
            step = try? await session.poll()
            if case .finished = step { break }
        }
        guard case .finished = step else { return XCTFail("no finished step: \(String(describing: step))") }
        model.handleTransfer(try XCTUnwrap(step), connection: connection)
        XCTAssertFalse(model.transferBusy, "finished")

        try await sendOrder()
        model.handleTransfer(.instantDeclined(reason: "abgelehnt"), connection: connection)
        XCTAssertFalse(model.transferBusy, "declined")

        try await sendOrder()
        model.handleTransfer(.outcomeUnknown(reason: "unklar", endToEndId: "e2e"), connection: connection)
        XCTAssertFalse(model.transferBusy, "outcome unknown")

        try await sendOrder()
        model.finishTransfer(error: URLError(.timedOut))
        XCTAssertFalse(model.transferBusy, "failed")
    }

    // MARK: the other three kinds

    /// The batch draft is a class: two clicks are one order, built from the draft's values at the click (rows,
    /// account, a booking per payment, today).
    func testABatchCarriesTheValuesOfTheClick() async throws {
        try prepareBatch()
        let account = model.batchDraft.accountID
        model.startBatch()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        XCTAssertTrue(model.transferBusy)
        model.startBatch()
        model.batchDraft.accountID = nil
        model.batchDraft.singleBookings = false
        model.batchDraft.scheduled = true
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1)
        XCTAssertTrue(model.activeTransferIsBatch)
        let orders = try await executedOrders()
        XCTAssertEqual(orders.map(\.amountCents).sorted(), [-6_000, -4_000, -2_000])
        XCTAssertEqual(Set(orders.map(\.accountId)), [account])
    }

    func testAStandingOrderStartsOnceWithTheValuesOfTheClick() async throws {
        let draft = try standingDraft()
        model.standingDraft = draft
        model.startStandingOrder()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        XCTAssertTrue(model.transferBusy)
        model.startStandingOrder()
        model.standingDraft.amountText = "999,99"
        model.standingDraft.iban = "DE02120300000000202051"
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1)
        XCTAssertTrue(model.activeTransferIsStanding)
        XCTAssertEqual(model.activeTransferComparison, TanComparison(iban: "DE89370400440532013000", amountCents: 4_500))
    }

    func testACollectionStartsOnceWithTheLinesOfTheClick() async throws {
        let due = try await prepareCollection()
        let files = model.collectionFiles.count
        let amounts = model.collectionLines.filter(\.included).compactMap(\.cents)
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        XCTAssertTrue(model.transferBusy)
        XCTAssertNil(model.debitRun, "nothing runs before the check is through")
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        model.startTransfer()
        for index in model.collectionLines.indices { model.collectionLines[index].amountText = "999,99" }
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1)
        XCTAssertTrue(model.activeTransferIsDebit)
        XCTAssertEqual(model.debitRun?.remaining.count, files)
        XCTAssertEqual(model.debitRun?.items.map(\.amountCents), amounts)
    }

    /// A collection of several files, each with its own TAN: the bank accepts the first one, the second one ends in
    /// any other way. The form comes back without what the bank has or may have, and files built anew do not contain
    /// it either. One more click must not collect the same debits twice.
    func testWhatTheBankAcceptedIsNotOfferedAgain() async throws {
        fetcher.release()
        await model.bankingPolicy.refresh()  // the policy is applied: the core lets orders through
        for end in ["cancelled", "failed", "unclear", "no connection", "not started"] {  // the last one deletes a mandate
            let due = try await prepareCollection()
            let files = model.collectionFiles
            XCTAssertEqual(files.count, 3, "control")
            let account = try XCTUnwrap(model.effectiveMandateAccount)
            let connection = try XCTUnwrap(model.connections.first { $0.id == account.connectionId })
            model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
            try await waitUntil("the first file") { model.activeTransfer != nil }
            XCTAssertFalse(model.showCollectionSheet, "control")
            if end == "not started" { try XCTUnwrap(model.vault).deleteMandate(id: files[1].mandateIds[0]) }

            let connections = model.connections
            if end == "no connection" { model.connections = [] }

            model.finishDebitGroup(connection: connection)  // the bank accepted the first file; the second one starts
            XCTAssertEqual(model.activeTransfer == nil, ["no connection", "not started"].contains(end), "control: \(model.mandateError ?? "")")
            model.connections = connections
            switch end {
            case "cancelled": model.cancelSync()
            case "failed": model.finishTransfer(error: CocoaError(.userCancelled))
            case "unclear": model.debitOutcomeUnknown(reason: "")
            default: break
            }

            try await waitUntil("the form (\(end))") { model.showCollectionSheet }
            XCTAssertNotNil(model.mandateError, end)
            let left = end == "not started" ? [] : Array(files.dropFirst(end == "unclear" ? 2 : 1))
            XCTAssertEqual(model.collectionFiles.map(\.fileName), left.map(\.fileName), end)
            XCTAssertEqual(model.droppedFilesMayBeHandedIn, left.isEmpty, "\(end): the third file, never sent")
            let ticked = Set(model.collectionLines.filter(\.included).map(\.mandate.id))
            XCTAssertEqual(ticked, Set(files.dropFirst(["unclear", "not started"].contains(end) ? 2 : 1).flatMap(\.mandateIds)), end)
            if end != "not started" {
                model.collectionFiles = []  // as a new due date does
                model.buildCollection(dueDate: due)
                try await waitUntil("the files built anew") { !model.collectionFiles.isEmpty }
                XCTAssertEqual(Set(model.collectionFiles.flatMap(\.mandateIds)), ticked, end)
            }
            model.showCollectionSheet = false
        }
    }

    /// The files after an unclear one stay (#4390), but nothing goes out before another click, and then only they do.
    func testTheFilesAfterAnUnclearOneWaitForAnotherClick() async throws {
        fetcher.release()
        await model.bankingPolicy.refresh()
        let due = try await prepareCollection()
        let files = model.collectionFiles
        XCTAssertEqual(files.count, 3, "control")
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await waitUntil("the first file") { model.activeTransfer != nil }
        model.debitOutcomeUnknown(reason: "R")
        let told = try XCTUnwrap(model.mandateError)
        XCTAssertTrue(told.contains(UnconfirmedTransferCancel.debitUnclear) && told.contains(files[0].fileName), told)
        try await Task.sleep(for: .milliseconds(200))
        XCTAssertTrue(sessions.count == 1 && model.activeTransfer == nil && model.debitRun == nil, "not by itself")

        // locked and unlocked: the unclear file does not come back
        let again = Vault(unsafeFromHandle: try XCTUnwrap(model.vault).uniffiCloneHandle())
        model.releaseVaultState()
        model.useVault(again, demo: true)
        try await waitUntil("the accounts") { model.accountsLoaded && model.canSubmitDebits }
        await model.reloadMandates()
        XCTAssertEqual(model.collectionFiles, Array(files.dropFirst()))
        let sent = { Set(self.model.debitRun?.items.map(\.mandateId) ?? []) }

        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await waitUntil("the second file (\(model.mandateError ?? ""))") { model.activeTransfer != nil }
        XCTAssertEqual(model.debitRun?.remaining, Array(files.dropFirst()))
        XCTAssertEqual(sent(), Set(files.dropFirst().flatMap(\.mandateIds)), "nothing of the unclear file")

        // refused by the core because a mandate changed: all of them go
        model.finishTransfer(error: CoreError.BankingBlocked(message: "Status"))
        XCTAssertTrue(model.collectionFiles.isEmpty && model.droppedFilesMayBeHandedIn)
    }

    /// Another device collected from a mandate (its entry arrives with the iCloud merge) while the form is open here.
    /// `seen`: the page has loaded it already. Else only the last look before sending can notice it.
    func testAMandateCollectedElsewhereLeavesTheOpenForm() async throws {
        fetcher.release()
        await model.bankingPolicy.refresh()
        for seen in [true, false] {
            let due = try await prepareCollection()
            XCTAssertGreaterThan(model.collectionFiles.count, 1, "control: not one file goes out, not even another one")
            // the first pass leaves its mandate collected, which the form then knows
            let i = try XCTUnwrap(model.collectionLines.firstIndex { $0.included && $0.mandate.openCollectionHint == nil })
            let id = model.collectionLines[i].id, before = Set(model.collectionLines.filter(\.included).map(\.id))
            model.collectionLines[i].amountText = "7,00"
            try XCTUnwrap(model.vault).markCollected(mandateIds: [id], dueDate: DateText.iso(due))
            if seen {
                await model.reloadMandates()
            } else {
                XCTAssertFalse(model.collectionFiles.isEmpty, "control")
                model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
                try await waitUntil("the answer to the click") { model.mandateError != nil || model.activeTransfer != nil }
            }
            XCTAssertNil(model.activeTransfer, "seen: \(seen)")
            XCTAssertNil(model.debitRun)
            XCTAssertTrue(model.showCollectionSheet)
            XCTAssertTrue(model.collectionFiles.isEmpty, "they contain the mandate")
            // files the form had offered can be at the bank already
            XCTAssertEqual(model.mandateError, AppModel.collectionStatusChanged)
            XCTAssertTrue(model.droppedFilesMayBeHandedIn, "seen: \(seen)")
            XCTAssertEqual(Set(model.collectionLines.filter(\.included).map(\.id)), before.subtracting([id]))
            XCTAssertEqual(model.collectionLines[i].amountText, "7,00")
            XCTAssertNotNil(model.collectionLines[i].mandate.openCollectionHint)

            // the user knows now and wants it all the same
            for j in model.collectionLines.indices { model.collectionLines[j].included = j == i }
            await model.reloadMandates()
            XCTAssertTrue(model.collectionLines[i].included, "nothing new happened")
            model.buildCollection(dueDate: due)
            try await waitUntil("the files") { !model.collectionFiles.isEmpty }
            model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
            try await waitUntil("the order (\(model.mandateError ?? ""))") { model.activeTransfer != nil }
            model.cancelSync()
            try await waitUntil("the form") { model.showCollectionSheet }
            model.showCollectionSheet = false
        }
    }

    /// Another device changed the IBAN and the page has not loaded it: the last look before sending notices it.
    func testAMandateChangedElsewhereIsNotSubmittedUnseen() async throws {
        fetcher.release()
        await model.bankingPolicy.refresh()
        let due = try await prepareCollection()
        let old = try XCTUnwrap(model.collectionLines.first(where: \.included)).mandate
        var draft = MandateDraft(old)
        draft.iban = "DE89370400440532013000"
        XCTAssertNotEqual(old.debtorIban, draft.iban, "control")
        _ = try XCTUnwrap(model.vault).saveMandate(id: old.id, input: draft.input)
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await waitUntil("the answer") { model.mandateError != nil || model.activeTransfer != nil }
        XCTAssertNil(model.activeTransfer)
        XCTAssertTrue(model.showCollectionSheet)
        XCTAssertTrue(model.collectionFiles.isEmpty, "they have the old IBAN")
        XCTAssertEqual(model.mandateError, AppModel.collectionFilesOutdated)
        XCTAssertTrue(model.droppedFilesMayBeHandedIn)
        XCTAssertEqual(model.collectionLines.first { $0.id == old.id }?.mandate.debtorIban, draft.iban, "the form shows the new one")

        // built again it goes out
        model.buildCollection(dueDate: due)
        try await waitUntil("the files") { !model.collectionFiles.isEmpty }
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await waitUntil("the order (\(model.mandateError ?? ""))") { model.activeTransfer != nil }
        model.cancelSync()
        try await waitUntil("the form") { model.showCollectionSheet }
    }

    /// What the row says stays the same, or is nothing: the tick goes all the same.
    func testACollectionTheHintDoesNotShowUnticksToo() async throws {
        fetcher.release()
        await model.bankingPolicy.refresh()
        let day = { (n: Int) in DateText.iso(Calendar.current.date(byAdding: .day, value: n, to: Date())!) }
        // the bank had one that was due yesterday
        var due = try await prepareCollection()
        var id = try XCTUnwrap(model.collectionLines.first { $0.included && $0.mandate.openCollectionHint == nil }).id
        model.mandateError = "Eine ältere Meldung."
        try XCTUnwrap(model.vault).markCollected(mandateIds: [id], dueDate: day(-1))
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await waitUntil("the answer") { model.mandateError == AppModel.collectionStatusChanged || model.activeTransfer != nil }
        XCTAssertNil(model.activeTransfer)
        let line = try XCTUnwrap(model.collectionLines.first { $0.id == id })
        XCTAssertFalse(line.included)
        XCTAssertNil(line.mandate.openCollectionHint, "control")
        model.showCollectionSheet = false

        // ticked although unclear, and then another one is certain
        due = try await prepareCollection()
        let i = try XCTUnwrap(model.collectionLines.firstIndex { $0.included && $0.mandate.openCollectionHint == nil })
        id = model.collectionLines[i].id
        for j in model.collectionLines.indices { model.collectionLines[j].included = j == i }
        model.collectionLines[i].mandate.unclearDue = day(20)
        let hint = model.collectionLines[i].mandate.openCollectionHint
        XCTAssertNotNil(hint, "control")
        var elsewhere = model.collectionLines[i].mandate
        elsewhere.lastCollected = day(5)
        XCTAssertEqual(elsewhere.openCollectionHint, hint, "control")
        model.mandateError = "Eine ältere Meldung."
        model.refreshCollectionLines(from: model.mandates.map { $0.id == elsewhere.id ? elsewhere : $0 }, of: elsewhere.accountId)
        XCTAssertFalse(model.collectionLines[i].included)
        let told = "Eine ältere Meldung. \(AppModel.collectionStatusChanged)"
        XCTAssertTrue(model.droppedFilesMayBeHandedIn)
        XCTAssertEqual(model.mandateError, told)
        model.refreshCollectionLines(from: model.mandates.map { $0.id == elsewhere.id ? elsewhere : $0 }, of: elsewhere.accountId)
        XCTAssertEqual(model.mandateError, told, "once")
    }

    /// Ticked although one is unclear, and then another device reports a second one. The row names only the latest.
    func testASecondUnclearCollectionUnticksWhicheverIsDueFirst() async throws {
        await model.reloadMandates()
        let day = { (n: Int) in DateText.iso(Calendar.current.date(byAdding: .day, value: n, to: Date())!) }
        let id = try XCTUnwrap(model.mandates.first { $0.active }).id
        let store = { [vault = try XCTUnwrap(model.vault)] (dues: [Int]) in
            try vault.setSetting(key: "mandate.unclear.\(id)", value: dues.map { "\(day($0)) 1 open" }.joined(separator: ","))
        }
        for (second, unticks) in [(8, true), (25, true), (nil, false)] as [(Int?, Bool)] {
            try store([20])
            await model.reloadMandates()
            model.openCollection()
            let i = try XCTUnwrap(model.collectionLines.firstIndex { $0.id == id })
            XCTAssertFalse(model.collectionLines[i].included, "control: known when the form opened")
            model.collectionLines[i].included = true
            try store([second, 20].compactMap { $0 })
            await model.reloadMandates()
            XCTAssertEqual(model.collectionLines[i].included, !unticks, "due in \(second ?? 0) days")
            XCTAssertEqual(model.mandateError, unticks ? AppModel.collectionStatusChanged : nil)
            // one of them is over or settled: nothing the user has to hear
            model.collectionLines[i].included = true
            try store([20])
            await model.reloadMandates()
            XCTAssertTrue(model.collectionLines[i].included)
            model.showCollectionSheet = false
        }
    }

    /// The change arrives while the files are being built.
    func testFilesBuiltFromTheOldSelectionAreNotOffered() async throws {
        _ = await model.reloadMandates()
        model.openCollection()
        let line = try XCTUnwrap(model.collectionLines.first { $0.included })
        let due = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: 5, to: Date()))
        model.buildCollection(dueDate: due)
        var elsewhere = line.mandate
        elsewhere.lastCollected = DateText.iso(due)
        model.refreshCollectionLines(from: model.mandates.map { $0.id == elsewhere.id ? elsewhere : $0 }, of: elsewhere.accountId)
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertTrue(model.collectionFiles.isEmpty)
        model.buildCollection(dueDate: due)
        try await waitUntil("control: the new selection") { !model.collectionFiles.isEmpty }
    }

    /// The same while the first file waits for its TAN: `end` ends that file. The form must not offer the others as
    /// they are.
    private func collectElsewhereDuringARun(_ end: (BankConnection) -> Void) async throws -> (files: [DebitFile], ticked: Set<Int64>) {
        fetcher.release()
        await model.bankingPolicy.refresh()
        let due = try await prepareCollection()
        let files = model.collectionFiles
        XCTAssertEqual(files.count, 3, "control")
        let account = try XCTUnwrap(model.effectiveMandateAccount)
        let connection = try XCTUnwrap(model.connections.first { $0.id == account.connectionId })
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await waitUntil("the first file") { model.activeTransfer != nil }
        try XCTUnwrap(model.vault).markCollected(mandateIds: files[1].mandateIds, dueDate: DateText.iso(due))
        await model.reloadMandates()
        XCTAssertNotNil(model.activeTransfer, "the running file goes on")
        end(connection)
        try await waitUntil("the form") { model.showCollectionSheet }
        XCTAssertNil(model.activeTransfer)
        XCTAssertTrue(model.collectionFiles.isEmpty)
        return (files, Set(model.collectionLines.filter(\.included).map(\.id)))
    }

    func testAMandateCollectedElsewhereDuringTheRunIsNotSent() async throws {
        let r = try await collectElsewhereDuringARun { model.finishDebitGroup(connection: $0) }
        XCTAssertEqual(model.mandateError, AppModel.collectionStatusChanged)
        XCTAssertEqual(r.ticked, Set(r.files[2].mandateIds))
    }

    func testAMandateCollectedElsewhereIsNotOfferedAfterACancel() async throws {
        let r = try await collectElsewhereDuringARun { _ in model.cancelSync() }
        XCTAssertEqual(r.ticked.intersection(r.files[1].mandateIds), [])
        let message = try XCTUnwrap(model.mandateError)
        XCTAssertTrue(message.hasPrefix("Einzug abgebrochen") && message.hasSuffix(AppModel.collectionStatusChanged), message)
        XCTAssertTrue(r.ticked.isSuperset(of: r.files[2].mandateIds))
    }

    /// The sheet closes for the TAN. After a cancel it is a new view over the same files: it must show, and submit with,
    /// the due date these files were built for.
    func testACancelledCollectionKeepsItsDueDate() async throws {
        fetcher.release()
        await model.bankingPolicy.refresh()  // the policy is applied: the core lets orders through
        _ = try await prepareCollection()
        let due = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: 12, to: Date()))
        model.collectionDue = due
        model.collectionFiles = []  // as the sheet does for a new date
        model.buildCollection(dueDate: model.collectionDue)
        try await waitUntil("the files for the new date") { !model.collectionFiles.isEmpty }
        model.submitCollection(dueDate: model.collectionDue, b2bConfirmed: true, pin: "")
        try await waitUntil("the order") { model.activeTransfer != nil }
        XCTAssertFalse(model.showCollectionSheet, "control")

        model.cancelSync()
        try await waitUntil("the form") { model.showCollectionSheet }
        #if os(macOS)
        let host = NSHostingView(rootView: CollectionSheet().environment(model))
        host.frame = NSRect(x: 0, y: 0, width: 820, height: 560)
        host.layoutSubtreeIfNeeded()
        func picker(_ view: NSView) -> NSDatePicker? {
            view as? NSDatePicker ?? view.subviews.lazy.compactMap(picker).first
        }
        let shown = try XCTUnwrap(picker(host)).dateValue
        XCTAssertEqual(DateText.iso(shown), DateText.iso(due))
        #endif
        XCTAssertEqual(DateText.iso(model.collectionDue), DateText.iso(due))
        XCTAssertTrue(model.collectionFiles.allSatisfy { $0.fileName.contains(DateText.iso(due)) }, "control")
        model.showCollectionSheet = false
        model.openCollection()
        XCTAssertNotEqual(DateText.iso(model.collectionDue), DateText.iso(due), "a new collection starts with the default date")
    }

    /// The day passed while the bank waited for the TAN: the picker cannot show it, so it is not submitted unseen either.
    func testACancelledCollectionDropsADueDateThatHasPassed() async throws {
        fetcher.release()
        await model.bankingPolicy.refresh()
        let due = try await prepareCollection()
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await waitUntil("the order") { model.activeTransfer != nil }
        model.collectionDue = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: -1, to: Date()))
        model.cancelSync()
        try await waitUntil("the form") { model.showCollectionSheet }
        XCTAssertEqual(DateText.iso(model.collectionDue), DateText.iso(Date()))
        XCTAssertTrue(model.collectionFiles.isEmpty)
        XCTAssertFalse(model.collectionLines.filter(\.included).isEmpty, "they can be built anew")

        // the form stays open past midnight
        model.buildCollection(dueDate: model.collectionDue)
        try await waitUntil("the files built anew") { !model.collectionFiles.isEmpty }
        model.collectionDue = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: -1, to: Date()))
        model.submitCollection(dueDate: model.collectionDue, b2bConfirmed: true, pin: "")
        try await waitUntil("the form without the files") { model.collectionFiles.isEmpty }
        XCTAssertNil(model.activeTransfer)
        XCTAssertNotNil(model.mandateError)
        XCTAssertEqual(DateText.iso(model.collectionDue), DateText.iso(Date()))
    }

    /// Midnight passes between two files: the next one is not sent for a day that is over.
    func testNoFurtherFileIsSentForADueDateThatHasPassed() async throws {
        fetcher.release()
        await model.bankingPolicy.refresh()
        let due = try await prepareCollection()
        let files = model.collectionFiles
        let account = try XCTUnwrap(model.effectiveMandateAccount)
        let connection = try XCTUnwrap(model.connections.first { $0.id == account.connectionId })
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await waitUntil("the first file") { model.activeTransfer != nil }
        let yesterday = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: -1, to: Date()))
        let run = try XCTUnwrap(model.debitRun)
        model.collectionDue = yesterday
        model.debitRun = DebitRun(accountID: run.accountID, items: run.items, due: DateText.iso(yesterday), remaining: run.remaining,
                                  total: run.total, batchBooking: run.batchBooking, b2bConfirmed: run.b2bConfirmed, pin: run.pin)

        model.finishDebitGroup(connection: connection)
        XCTAssertNil(model.activeTransfer)
        XCTAssertTrue(model.showCollectionSheet)
        XCTAssertNotNil(model.mandateError)
        XCTAssertTrue(model.collectionFiles.isEmpty)
        XCTAssertEqual(Set(model.collectionLines.filter(\.included).map(\.mandate.id)), Set(files.dropFirst().flatMap(\.mandateIds)))
    }

    /// Files whose build started before the form changed (another date, or the bank accepted one of them) come too late.
    func testALateBuildDoesNotReplaceTheNewerFiles() async throws {
        _ = try await prepareCollection()
        let left = Array(model.collectionFiles.dropFirst())
        let names = left.map(\.fileName)
        let other = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: 9, to: Date()))
        model.buildCollection(dueDate: other)
        model.collectionFiles = left  // as after an accepted file
        try await Task.sleep(for: .milliseconds(500))
        XCTAssertEqual(model.collectionFiles.map(\.fileName), names)

        model.buildCollection(dueDate: other)
        try await waitUntil("control: a build arrives within that time") { model.collectionFiles.map(\.fileName) != names }
    }

    /// The running collection still takes its files and date from the form's draft: no other one replaces it meanwhile.
    func testNoNewCollectionWhileOneIsRunning() async throws {
        fetcher.release()
        await model.bankingPolicy.refresh()
        let due = try await prepareCollection()
        let files = model.collectionFiles.map(\.fileName)
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await waitUntil("the order") { model.activeTransfer != nil }
        model.openCollection()
        XCTAssertFalse(model.showCollectionSheet)
        XCTAssertEqual(model.collectionFiles.map(\.fileName), files)

        model.cancelSync()
        try await waitUntil("the form") { model.showCollectionSheet }
        model.showCollectionSheet = false
        model.openCollection()
        XCTAssertTrue(model.showCollectionSheet, "possible again afterwards")
    }

    // MARK: what ends a waiting click

    /// Cancel and Back stay usable during the wait: they end the click, and the next one starts its own order.
    func testCancelOrBackEndsAWaitingClickAndTheNextClickStartsItsOrder() async throws {
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        XCTAssertTrue(model.orderStartWaiting, "the sheet says that the check is running")
        model.cancelOrderStart()
        XCTAssertFalse(model.orderStartWaiting)
        XCTAssertFalse(model.transferBusy, "the approve button works again")
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty, "the cancelled click sent nothing")
        XCTAssertFalse(model.transferBusy)
        model.transferDraft.amountText = "7,00"
        model.startTransfer()
        XCTAssertTrue(model.transferBusy)
        XCTAssertFalse(model.orderStartWaiting, "the policy is fresh, no download runs: the sheet has nothing to say")
        try await waitUntil("the order") { model.activeTransfer != nil }
        XCTAssertFalse(model.orderStartWaiting, "sent: nothing waits for a check")
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1)
        let orders = try await executedOrders()
        XCTAssertEqual(orders.map(\.amountCents), [-700])
    }

    /// A cancelled click's check returns while the next click still waits for its own: the old return
    /// starts nothing and takes nothing from the new click.
    func testTheReturnOfACancelledClickDoesNotStartTheNextOne() async throws {
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        model.cancelOrderStart()
        let second = try heldAgain()
        model.transferDraft.amountText = "7,00"
        model.startTransfer()
        try await waitUntil("the second policy download") { second.calls == 1 }
        fetcher.release()  // the first check ends
        for _ in 0..<20 { await Task.yield() }
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertNil(model.activeTransfer, "the new click's own check is not through")
        XCTAssertTrue(model.transferBusy, "the new click still waits")
        second.release()
        try await waitUntil("the order") { model.activeTransfer != nil }
        XCTAssertEqual(model.activeTransferComparison, TanComparison(iban: "DE89370400440532013000", amountCents: 700))
        note(model.activeTransfer)
        XCTAssertEqual(sessions.count, 1)
    }

    /// Any of the four order sheets closing ends the click made in it (swipe on iOS, "Abbrechen",
    /// "Schließen"), so nothing goes out after its sheet is gone.
    func testAnOrderSheetThatClosesEndsAWaitingClick() async throws {
        let flags: [ReferenceWritableKeyPath<AppModel, Bool>] =
            [\.showTransferSheet, \.showBatchSheet, \.showStandingSheet, \.showCollectionSheet]
        for flag in flags {
            model[keyPath: flag] = true
            model.startTransfer()
            XCTAssertTrue(model.transferBusy)
            model[keyPath: flag] = false
            XCTAssertFalse(model.transferBusy, "closed: the click is over")
        }
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty)
        XCTAssertFalse(model.transferBusy)
    }

    /// Another order sheet opening ends the click too: it was made in the sheet before.
    func testAnotherOrderSheetOpeningEndsAWaitingClick() async throws {
        let flags: [ReferenceWritableKeyPath<AppModel, Bool>] =
            [\.showTransferSheet, \.showBatchSheet, \.showStandingSheet, \.showCollectionSheet]
        for flag in flags {
            model.startTransfer()
            XCTAssertNotNil(model.waitingOrderStart)
            model[keyPath: flag] = true
            XCTAssertNil(model.waitingOrderStart, "opened: the click is over")
            XCTAssertFalse(model.transferBusy)
            model[keyPath: flag] = false
        }
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty)
    }

    /// "Neue Überweisung …" (⌘N) during the wait changes nothing: the form keeps the order, the click sends it once.
    func testNewTransferLeavesAWaitingClickAlone() async throws {
        model.showTransferSheet = true
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        model.openTransfer()
        XCTAssertEqual(model.transferDraft.amountText, "12,34")
        XCTAssertNotNil(model.waitingOrderStart)
        try await releaseDownload()
        let orders = try await executedOrders()
        XCTAssertEqual(orders.map(\.amountCents), [-1234])
        XCTAssertEqual(sessions.count, 1)
    }

    /// A new standing order form ends the click when it takes the place of the one the click was made in.
    func testANewStandingOrderFormEndsAWaitingClick() async throws {
        model.newStandingOrder()
        XCTAssertTrue(model.showStandingSheet)
        model.startStandingOrder()
        XCTAssertNotNil(model.waitingOrderStart)
        model.newStandingOrder()
        XCTAssertNil(model.waitingOrderStart)
        XCTAssertFalse(model.transferBusy)
    }

    /// A sheet's flag set to the value it has changes nothing for the click made in that sheet: an
    /// earlier order reports back late and "reopens" a sheet that is open. Closing it still ends the click.
    func testASheetFlagSetToTheValueItHasKeepsAWaitingClick() async throws {
        let flags: [ReferenceWritableKeyPath<AppModel, Bool>] =
            [\.showTransferSheet, \.showBatchSheet, \.showStandingSheet, \.showCollectionSheet]
        for flag in flags {
            model[keyPath: flag] = true
            model.startTransfer()
            model[keyPath: flag] = true
            XCTAssertNotNil(model.waitingOrderStart, "open already: the click still waits")
            XCTAssertTrue(model.transferBusy)
            model[keyPath: flag] = false
            XCTAssertNil(model.waitingOrderStart, "closed: the click is over")
            XCTAssertFalse(model.transferBusy)
        }
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty)
    }

    /// The start of an earlier order fails late, while a new click waits in the open form: its error
    /// handler (`finishTransfer`) shows the form, which is open. The click that waits is not that
    /// order's to end: its own order goes out, once.
    func testTheLateErrorOfAnEarlierOrderDoesNotEndAWaitingClick() async throws {
        model.showTransferSheet = true
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        model.finishTransfer(error: URLError(.timedOut))
        XCTAssertNotNil(model.waitingOrderStart)
        XCTAssertTrue(model.orderStartWaiting, "still busy: the buttons stay off and the sheet says why")
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1, "the order of the click that waited")
        XCTAssertEqual(model.activeTransferComparison, TanComparison(iban: "DE89370400440532013000", amountCents: 1_234))
    }

    /// The built files are what "Bei der Bank einreichen" approved: replaced (a new due date), the click is over.
    func testReplacingTheBuiltFilesEndsAWaitingCollection() async throws {
        let due = try await prepareCollection()
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        XCTAssertTrue(model.transferBusy)
        model.collectionFiles = []
        XCTAssertFalse(model.transferBusy)
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty)
        XCTAssertNil(model.debitRun)
        XCTAssertFalse(model.transferBusy)
    }

    /// The collection form goes off the screen with its page: what it approved is not sent unseen.
    func testLeavingThePageEndsAWaitingCollection() async throws {
        model.sidebarSelection = .directDebits
        try await waitUntil("the page") { model.mainColumn == .directDebits }
        let due = try await prepareCollection()
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        XCTAssertTrue(model.transferBusy)
        model.sidebarSelection = .documents
        try await waitUntil("the other page") { model.mainColumn == .documents }
        XCTAssertFalse(model.transferBusy)
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty)
        XCTAssertFalse(model.collectionFiles.isEmpty, "the prepared files stay")
    }

    /// Another vault is shown during the wait (demo ↔ own, a lock and an unlock): the click does
    /// not count there, although its account ids may exist in both.
    func testAStartNeverRunsInAVaultSwitchedToMeanwhile() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("order-start-\(UUID().uuidString).girocrab")
        addTeardownBlock { for suffix in ["", "-wal", "-shm"] { try? FileManager.default.removeItem(atPath: url.path + suffix) } }
        let other = try Vault.open(path: url.path, key: Data(repeating: 7, count: 32))
        _ = try other.seedDemoData()
        let account = model.transferDraft.accountID
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        model.useVault(other, demo: true)
        XCTAssertNil(model.waitingOrderStart, "over at the switch, not when the download returns")
        XCTAssertFalse(model.transferBusy)
        XCTAssertTrue(model.canSendTransfer(from: account), "the account id exists there too")
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty)
        XCTAssertFalse(model.transferBusy)
    }

    /// A backup restored during the wait: the same vault object with other contents (`restoreBackup` ends
    /// in `useVault`), so it is the assignment that ends the click, not another object.
    func testAVaultRestoredDuringTheCheckStartsNothing() async throws {
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        model.useVault(try XCTUnwrap(model.vault), demo: true)
        XCTAssertNil(model.waitingOrderStart, "over at the restore, not when the download returns")
        XCTAssertFalse(model.transferBusy)
        XCTAssertTrue(model.canSendTransfer(from: model.transferDraft.accountID), "the account is still there")
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty)
        XCTAssertFalse(model.transferBusy)
    }

    /// The lock drops the waiting order at once, not when the download returns: the click's copy of the
    /// form (PIN, recipient, amount) and the vault with its open database and key. And it never runs.
    func testTheLockKeepsNothingOfAWaitingClick() async throws {
        final class Kept: Sendable {}
        var kept: Kept? = Kept()
        var ran = false
        let order = WeakReference(kept), vault = WeakReference(model.vault)
        model.startOrder(errorIn: \.transferError) { [kept] in _ = kept; ran = true }  // what a start hands over: the values of the click
        kept = nil
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        XCTAssertNotNil(order.object, "control: kept while the click waits")
        model.releaseVaultState()  // what `lock()` does
        XCTAssertNil(order.object)
        try await waitUntil("the vault to be freed while the download still runs") { vault.object == nil }
        XCTAssertEqual(fetcher.calls, 1)
        XCTAssertFalse(model.transferBusy)
        try await releaseDownload()
        XCTAssertFalse(ran, "the order of the click did not start behind the lock")
        XCTAssertFalse(model.transferBusy)
    }

    /// So does a vault that is assigned (switched, restored): the click's order is gone at once.
    func testAVaultSwitchKeepsNothingOfAWaitingClick() async throws {
        final class Kept: Sendable {}
        var kept: Kept? = Kept()
        var ran = false
        let order = WeakReference(kept)
        model.startOrder(errorIn: \.transferError) { [kept] in _ = kept; ran = true }
        kept = nil
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        XCTAssertNotNil(order.object, "control: kept while the click waits")
        model.useVault(try XCTUnwrap(model.vault), demo: true)
        XCTAssertNil(order.object)
        XCTAssertFalse(model.transferBusy)
        try await releaseDownload()
        XCTAssertFalse(ran)
    }

    // MARK: the form under a waiting click

    /// "Als normale Überweisung senden" waits with the form still open: a paste, a dropped invoice or
    /// one still being read does not fill the form under the click, and the order is the click's.
    func testNothingFillsTheFormUnderAWaitingClick() async throws {
        model.showTransferSheet = true
        XCTAssertTrue(model.fillTransferDraft(ParsedPayment(amountText: "23,45")), "at rest: the sheet may say it filled")
        XCTAssertEqual(model.transferDraft.amountText, "23,45", "control: a paste fills the open form")
        model.transferInstantDeclined = "nicht möglich"
        model.sendAsRegularTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        let late = ParsedPayment(name: "Max Fremd", iban: "DE02120300000000202051", amountText: "1,00")
        XCTAssertFalse(model.fillTransferDraft(late), "not filled: the sheet must not say \"Felder ausgefüllt\"")
        XCTAssertEqual(model.transferDraft.amountText, "23,45")
        XCTAssertEqual(model.transferDraft.iban, "DE89370400440532013000")
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1)
        XCTAssertEqual(model.activeTransferComparison, TanComparison(iban: "DE89370400440532013000", amountCents: 2_345))
    }

    /// A running order keeps its form (#949): the sheet reopens with that draft after a bank error or
    /// a declined instant transfer, so an invoice read late must not have changed it.
    func testNothingFillsTheFormOfARunningOrder() async throws {
        fetcher.release()
        model.showTransferSheet = true
        model.startTransfer()
        try await waitUntil("the order") { model.activeTransfer != nil }
        let late = ParsedPayment(name: "Max Fremd", iban: "DE02120300000000202051", amountText: "1,00")
        XCTAssertFalse(model.fillTransferDraft(late))
        XCTAssertEqual(model.transferDraft.iban, "DE89370400440532013000")
    }

    // MARK: the batch draft under a waiting click and under a running order

    /// The click approved the rows shown: whatever changes them is carried out and ends the click. Nothing goes
    /// out until the user approves again, and then the rows shown at that click, once.
    func testEveryChangeOfTheBatchRowsEndsAWaitingClick() async throws {
        let late = try csvFile(batchRow("555,55", 4))
        let undo = undoManager()
        let changes: [(String, [String], () -> Void)] = [
            ("edit", ["61,00", "40,00", "20,00"], { self.model.batchDraft.rows[0].amountText = "61,00" }),
            ("new row", ["61,00", "40,00", "20,00", "5,00"], { self.model.batchDraft.rows.append(self.batchRow("5,00", 5)) }),
            ("removal", ["61,00", "40,00", "20,00"], { self.remove(self.model.batchDraft.rows[3], undo) }),
            ("undo", ["61,00", "40,00", "20,00", "5,00"], { undo.undo() }),
            ("redo", ["61,00", "40,00", "20,00"], { undo.redo() }),
            ("late CSV file", ["61,00", "40,00", "20,00", "555,55"], { self.model.importBatchCSV(late) }),
            ("another draft", ["7,00"], {
                let other = BatchDraft()
                other.accountID = self.model.batchDraft.accountID
                other.rows = [self.batchRow("7,00", 6)]
                other.singleBookings = true
                self.model.batchDraft = other
            }),
        ]
        try prepareBatch()
        for (what, amounts, change) in changes {
            model.startBatch()
            XCTAssertNotNil(model.waitingOrderStart, "control: the click waits before: \(what)")
            change()
            XCTAssertEqual(model.batchDraft.rows.map(\.amountText), amounts, "carried out: \(what)")
            XCTAssertNil(model.waitingOrderStart, "ended by: \(what)")
            XCTAssertFalse(model.transferBusy, "the approve button works again after: \(what)")
        }
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty, "nothing went out")
        model.startBatch()
        try await waitUntil("the order") { model.activeTransfer != nil }
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1)
        let orders = try await executedOrders()
        XCTAssertEqual(orders.map(\.amountCents), [-700], "the rows shown at the second click")
    }

    /// Undo and redo behave during the wait as always: each step goes once, none is lost.
    func testUndoAndRedoDuringTheWaitKeepTheirSteps() async throws {
        let undo = undoManager()
        try prepareBatch()
        let all = model.batchDraft.rows
        func shown() -> [BatchRow.ID] { model.batchDraft.rows.map(\.id) }
        remove(all[0], undo)
        remove(all[1], undo)
        undo.undo()  // brings the second one back
        model.startBatch()
        undo.undo()  // ⌘Z during the wait: the first one
        XCTAssertEqual(shown(), all.map(\.id))
        model.startBatch()
        undo.redo()  // ⇧⌘Z during the next wait
        XCTAssertEqual(shown(), [all[1].id, all[2].id])
        undo.redo()
        XCTAssertEqual(shown(), [all[2].id], "the redo step from before the click is still there")
        undo.undo()
        undo.undo()
        XCTAssertEqual(shown(), all.map(\.id))
    }

    /// An earlier batch reports back late and empties the form in which a new click waits.
    func testAResetOfTheBatchDraftEndsAWaitingClick() async throws {
        try prepareBatch()
        model.activeBatchRows = Set(model.batchDraft.rows.map(\.id))
        model.startBatch()
        XCTAssertNotNil(model.waitingOrderStart)
        model.resetBatchDraft()
        XCTAssertFalse(model.batchDraft.rows.contains(where: \.isValid), "control: the form is empty")
        XCTAssertNil(model.waitingOrderStart)
        XCTAssertFalse(model.transferBusy)
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty)
    }

    /// Only the click that approved the rows: a transfer that waits after a batch click was cancelled did not.
    func testAChangeOfTheBatchRowsKeepsAWaitingTransfer() async throws {
        try prepareBatch()
        model.startBatch()
        model.cancelOrderStart()
        model.startTransfer()
        model.batchDraft.rows[0].amountText = "61,00"
        XCTAssertNotNil(model.waitingOrderStart)
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1)
        XCTAssertFalse(model.activeTransferIsBatch)
    }

    // MARK: the bank's limits under a waiting standing order

    /// The limits arrive while the click waits and move the first execution: the sheet shows another
    /// schedule than the click approved, so the click is over.
    func testLimitsThatChangeTheScheduleEndAWaitingStandingOrder() async throws {
        var draft = try standingDraft()
        draft.firstDate = try XCTUnwrap(Calendar.current.date(byAdding: .month, value: -2, to: draft.firstDate))
        model.openStandingDemo(draft)
        model.startStandingOrder()
        XCTAssertNotNil(model.waitingOrderStart)
        try await waitUntil("the limits") { model.standingDraft.firstDate != draft.firstDate }
        XCTAssertNil(model.waitingOrderStart)
        XCTAssertFalse(model.transferBusy)
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty)
    }

    /// Limits that leave the schedule as it is change nothing on the sheet: the order goes out.
    func testLimitsThatChangeNothingKeepAWaitingStandingOrder() async throws {
        model.openStandingDemo(try standingDraft())
        model.standingLimits = unlimited  // the demo bank states none: replaced by nil when its answer is in
        model.startStandingOrder()
        try await waitUntil("the limits") { model.standingLimits == nil }
        XCTAssertNotNil(model.waitingOrderStart)
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1)
        XCTAssertTrue(model.activeTransferIsStanding)
    }

    /// The limits of a standing order sheet that is closed again are not a waiting transfer's.
    func testLimitsOfAClosedSheetKeepAWaitingTransfer() async throws {
        var draft = try standingDraft()
        draft.firstDate = try XCTUnwrap(Calendar.current.date(byAdding: .month, value: -2, to: draft.firstDate))
        model.openStandingDemo(draft)
        model.cancelStandingSheet()
        model.startTransfer()
        try await waitUntil("the limits") { model.standingDraft.firstDate != draft.firstDate }
        XCTAssertNotNil(model.waitingOrderStart)
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1)
    }

    /// The order is out and the TAN is asked for: the sheet is closed, but a CSV file dropped on it before
    /// can still be read. When the bank has the order, only its rows leave the draft; a row that came
    /// later was not sent and stays.
    func testOnlyTheSentRowsLeaveTheBatchDraft() async throws {
        fetcher.release()
        let account = try XCTUnwrap(model.batchAccounts.first)
        let connection = try XCTUnwrap(model.connections.first { $0.id == account.connectionId })
        let late = try csvFile(batchRow("555,55", 3))
        model.batchDraft.accountID = account.id
        model.batchDraft.rows = [batchRow("60,00", 1), batchRow("40,00", 2)]
        model.batchDraft.singleBookings = true
        model.startBatch()
        try await waitUntil("the order") { model.activeTransfer != nil }
        try await waitUntil("the bank's request for the TAN") { model.activeChallenge != nil }
        let session = try XCTUnwrap(model.activeTransfer)
        model.importBatchCSV(late)
        XCTAssertEqual(model.batchDraft.rows.count, 3, "control: the file is in the draft")
        var step: TransferStep?
        for _ in 0..<8 {  // the demo login and the order each take two polls
            step = try? await session.poll()
            if case .finished = step { break }
        }
        guard case .finished = step else { return XCTFail("no finished step: \(String(describing: step))") }
        model.handleTransfer(try XCTUnwrap(step), connection: connection)
        XCTAssertNil(model.activeTransfer, "control: the order is through")
        XCTAssertFalse(model.activeTransferIsBatch)
        XCTAssertEqual(model.batchDraft.rows.map(\.amountText), ["555,55"], "sent rows are gone, the late one is kept")
        XCTAssertEqual(model.batchDraft.accountID, account.id)
        let orders = try await executedOrders()
        XCTAssertEqual(orders.map(\.amountCents).sorted(), [-6_000, -4_000], "control: what the bank got")
    }

    /// A removed row brought back (⌘Z) while the TAN is asked was not sent: it stays, the sent ones go,
    /// although they stand before and after it.
    func testARowBroughtBackWhileTheTanIsAskedStays() async throws {
        fetcher.release()
        let account = try XCTUnwrap(model.batchAccounts.first)
        let connection = try XCTUnwrap(model.connections.first { $0.id == account.connectionId })
        let undo = UndoManager()
        undo.groupsByEvent = false
        model.batchDraft.accountID = account.id
        model.batchDraft.rows = [batchRow("60,00", 1), batchRow("40,00", 2), batchRow("20,00", 3)]
        model.batchDraft.singleBookings = true
        model.batchDraft.importNote = "3 Zahlungen aus „liste.csv“ übernommen"
        undo.beginUndoGrouping()
        model.batchDraft.remove([model.batchDraft.rows[1].id], undo: undo)
        undo.endUndoGrouping()
        model.startBatch()
        try await waitUntil("the bank's request for the TAN") { model.activeChallenge != nil }
        let session = try XCTUnwrap(model.activeTransfer)
        undo.undo()
        XCTAssertEqual(model.batchDraft.rows.map(\.amountText), ["60,00", "40,00", "20,00"], "control: the row is back")
        var step: TransferStep?
        for _ in 0..<8 {
            step = try? await session.poll()
            if case .finished = step { break }
        }
        guard case .finished = step else { return XCTFail("no finished step: \(String(describing: step))") }
        model.handleTransfer(try XCTUnwrap(step), connection: connection)
        XCTAssertEqual(model.batchDraft.rows.map(\.amountText), ["40,00"])
        XCTAssertNil(model.batchDraft.importNote, "the note counts rows that are gone")
        let orders = try await executedOrders()
        XCTAssertEqual(orders.map(\.amountCents).sorted(), [-6_000, -2_000], "control: what the bank got")
    }

    /// Rows that stay keep the execution date and the kind of booking they were entered for;
    /// an empty form starts with the defaults.
    func testRowsThatStayKeepDateAndKindOfBooking() throws {
        fetcher.release()
        let date = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: 10, to: Date()))
        for late in [[batchRow("555,55", 2)], []] {
            let sent = batchRow("60,00", 1)
            model.batchDraft.rows = [sent] + late
            model.batchDraft.scheduled = true
            model.batchDraft.executionDate = date
            model.batchDraft.singleBookings = true
            let chosen = try XCTUnwrap(model.batchDraft.executionDateISO)
            model.activeBatchRows = [sent.id]
            model.resetBatchDraft()
            XCTAssertEqual(model.batchDraft.executionDateISO, late.isEmpty ? nil : chosen)
            XCTAssertEqual(model.batchDraft.singleBookings, !late.isEmpty)
            XCTAssertEqual(model.batchDraft.pin, "")
        }
    }

    /// Nothing came later: the form is empty after the order, as before.
    func testASentBatchLeavesAnEmptyDraft() async throws {
        fetcher.release()
        let account = try XCTUnwrap(model.batchAccounts.first)
        let connection = try XCTUnwrap(model.connections.first { $0.id == account.connectionId })
        model.batchDraft.accountID = account.id
        model.batchDraft.rows = [batchRow("60,00", 1), batchRow("40,00", 2)]
        model.batchDraft.importNote = "2 Zahlungen"
        model.startBatch()
        try await waitUntil("the bank's request for the TAN") { model.activeChallenge != nil }
        let session = try XCTUnwrap(model.activeTransfer)
        var step: TransferStep?
        for _ in 0..<8 {
            step = try? await session.poll()
            if case .finished = step { break }
        }
        guard case .finished = step else { return XCTFail("no finished step: \(String(describing: step))") }
        model.handleTransfer(try XCTUnwrap(step), connection: connection)
        XCTAssertEqual(model.batchDraft.rows.count, 1)
        XCTAssertFalse(model.batchDraft.rows[0].isValid, "the empty starting row")
        XCTAssertNil(model.batchDraft.importNote)
        XCTAssertEqual(model.batchDraft.accountID, account.id)
    }

    // MARK: a late answer of an earlier order

    /// Order A is cancelled while its start is with the bank, the same payment is approved again, and that click
    /// waits. A's late "finished" or "unknown" (handed in: the demo bank answers no start with them) ends it: A is
    /// told, nothing more goes out. Control: without a late answer the click sends its one order.
    private func checkALateAnswerEndsTheWaitingClick(
        file: StaticString = #filePath, line: UInt = #line, fill: () throws -> Void, start: () -> Void
    ) async throws {
        fetcher.release()
        await model.bankingPolicy.refresh()  // the policy is applied: the core lets orders through
        let account = try XCTUnwrap(model.transferAccounts.first)
        let connection = try XCTUnwrap(model.connections.first { $0.id == account.connectionId })
        let request = SepaTransferRequest(
            accountId: account.id, recipientName: "Erika Beispiel", recipientIban: "DE89370400440532013000",
            recipientBic: nil, amountCents: 100, purpose: "alt", instant: false, executionDate: nil)
        let earlier = try XCTUnwrap(model.vault).beginTransfer(request: request, secret: "demo", demo: true)
        var finished = try await earlier.start()
        for _ in 0..<8 { if case .finished = finished { break }; finished = try await earlier.poll() }
        guard case .finished = finished else { return XCTFail("no finished step: \(finished)") }

        let answers: [(String, TransferStep?)] = [
            ("finished", finished), ("unknown", .outcomeUnknown(reason: "zu spät", endToEndId: "alt")), ("control", nil)]
        for (name, late) in answers {
            try fill()
            start()
            try await waitUntil("order A") { model.activeTransfer != nil }
            let orderA = try XCTUnwrap(model.activeTransfer)
            model.cancelSync()
            try await Task.sleep(for: .milliseconds(150))
            _ = await orderA.cancel()  // answers after A's start: the model has heard all of A by then
            try await Task.sleep(for: .milliseconds(100))
            sessions = []
            model.toast = nil
            model.transferUnknown = nil

            let download = try heldAgain()
            start()
            try await waitUntil("the policy download") { download.calls == 1 }
            XCTAssertTrue(model.orderStartWaiting, "control: the click waits (\(name))", file: file, line: line)
            if let late {
                model.handleTransfer(late, connection: connection)
                XCTAssertTrue(name == "finished" ? model.toast != nil : model.transferUnknown?.endToEndId == "alt",
                              "the user is told about A (\(name))", file: file, line: line)
                XCTAssertNil(model.waitingOrderStart, "the click is over (\(name))", file: file, line: line)
                XCTAssertFalse(model.transferBusy, "the approve button works again (\(name))", file: file, line: line)
            }
            download.release()
            try await releaseDownload()
            XCTAssertEqual(sessions.count, late == nil ? 1 : 0, "orders sent by the click (\(name))", file: file, line: line)
        }
    }

    func testALateFinishedOrUnknownAnswerEndsAWaitingTransfer() async throws {
        let draft = model.transferDraft
        try await checkALateAnswerEndsTheWaitingClick(fill: { model.transferDraft = draft }, start: { model.startTransfer() })
    }

    func testALateFinishedOrUnknownAnswerEndsAWaitingBatch() async throws {
        try await checkALateAnswerEndsTheWaitingClick(fill: { try prepareBatch() }, start: { model.startBatch() })
    }

    func testALateFinishedOrUnknownAnswerEndsAWaitingStandingOrder() async throws {
        let draft = try standingDraft()
        try await checkALateAnswerEndsTheWaitingClick(fill: { model.standingDraft = draft }, start: { model.startStandingOrder() })
    }

    /// The name check of an earlier order arrives while a new click waits. Returns that click's download.
    private func lateNameCheckOverAWaitingClick() async throws -> HeldFetcher {
        fetcher.release()
        await model.bankingPolicy.refresh()
        let account = try XCTUnwrap(model.transferAccounts.first)
        let connection = try XCTUnwrap(model.connections.first { $0.id == account.connectionId })
        model.transferDraft.name = "Erika fast"  // the demo bank knows the holder under another name
        let request = SepaTransferRequest(
            accountId: account.id, recipientName: "Erika fast", recipientIban: "DE89370400440532013000",
            recipientBic: nil, amountCents: 100, purpose: "alt", instant: false, executionDate: nil)
        let earlier = try XCTUnwrap(model.vault).beginTransfer(request: request, secret: "demo", demo: true)
        var late: TransferStep? = try await earlier.start()
        for _ in 0..<8 { if case .needsPayeeConfirmation = late { break }; late = try? await earlier.poll() }
        guard case .needsPayeeConfirmation = late else { XCTFail("no name check: \(String(describing: late))"); throw CancellationError() }

        let second = try heldAgain()
        model.showTransferSheet = true
        model.startTransfer()
        try await waitUntil("the policy download") { second.calls == 1 }
        model.handleTransfer(try XCTUnwrap(late), connection: connection)
        return second
    }

    /// The user takes the bank's name: the form changes and says to approve again, so the click made with
    /// the old name is over.
    func testTakingTheBankNameEndsAWaitingClick() async throws {
        let second = try await lateNameCheckOverAWaitingClick()
        model.cancelPayee(useBankName: true)
        XCTAssertNotEqual(model.transferDraft.name, "Erika fast", "control: the form has the bank's name")
        XCTAssertNil(model.waitingOrderStart, "the click approved the form as it was")
        XCTAssertFalse(model.transferBusy, "the approve button works again")
        second.release()
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty, "nothing goes out with the old name")
    }

    /// "Abbrechen" on that name check says that nothing was sent: the waiting click must not go out after it.
    func testCancellingALateNameCheckEndsAWaitingClick() async throws {
        let second = try await lateNameCheckOverAWaitingClick()
        model.cancelPayee()
        XCTAssertNotNil(model.transferError, "control: the form says that nothing was sent")
        XCTAssertNil(model.waitingOrderStart, "\"Abbrechen\" ends the click too")
        XCTAssertFalse(model.transferBusy)
        second.release()
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty, "nothing goes out after \"abgebrochen\"")
    }

    /// A late decline says that nothing was sent: the click that waits goes on.
    func testALateDeclineKeepsAWaitingClickBusy() async throws {
        let account = try XCTUnwrap(model.transferAccounts.first)
        let connection = try XCTUnwrap(model.connections.first { $0.id == account.connectionId })
        model.showTransferSheet = true
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        model.handleTransfer(.instantDeclined(reason: "zu spät"), connection: connection)
        XCTAssertTrue(model.orderStartWaiting, "still busy after a late decline")
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1, "the order of the click that waited")
    }
}

@MainActor
private final class WeakReference<Object: AnyObject> {
    weak var object: Object?
    init(_ object: Object?) { self.object = object }
}

/// A policy download that waits until the test lets it go.
@MainActor
final class HeldFetcher: BankingPolicyFetcher {
    var result: Result<(Data, Data), Error>
    private(set) var calls = 0
    private var waiting: [CheckedContinuation<Void, Never>] = []
    private var released = false

    init(_ result: Result<(Data, Data), Error>) { self.result = result }

    func fetch() async throws -> (json: Data, signature: Data) {
        calls += 1
        if !released { await withCheckedContinuation { waiting.append($0) } }
        let (json, signature) = try result.get()
        return (json, signature)
    }

    func release() {
        released = true
        waiting.forEach { $0.resume() }
        waiting = []
    }
}
