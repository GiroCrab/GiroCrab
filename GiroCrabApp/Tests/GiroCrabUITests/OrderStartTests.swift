import CryptoKit
import Observation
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

    // MARK: the other three kinds

    /// The batch draft is a class: the order is built from its values at the click (rows, account, one
    /// booking each or one for the sum, today or a date), not from what an undone row removal, a CSV
    /// dropped late or a new draft made of them during the wait.
    func testABatchCarriesTheValuesOfTheClick() async throws {
        let accounts = model.batchAccounts
        let account = try XCTUnwrap(accounts.first).id
        model.batchDraft.accountID = account
        model.batchDraft.rows = [batchRow("60,00", 1), batchRow("40,00", 2)]
        model.batchDraft.singleBookings = true
        model.batchDraft.scheduled = false
        model.startBatch()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        XCTAssertTrue(model.transferBusy)
        model.startBatch()
        // the draft of the click changes in place …
        model.batchDraft.rows[0].amountText = "999,99"
        model.batchDraft.rows.append(batchRow("555,55", 3))
        // … and another draft takes its place: one booking for the sum, at a date, no (or another) account
        let other = BatchDraft()
        other.accountID = accounts.dropFirst().first?.id
        other.rows = [batchRow("777,77", 4)]
        other.singleBookings = false
        other.scheduled = true
        model.batchDraft = other
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1)
        XCTAssertTrue(model.activeTransferIsBatch)
        let orders = try await executedOrders()
        XCTAssertEqual(orders.map(\.amountCents).sorted(), [-6_000, -4_000], "a booking per payment, booked today")
        XCTAssertEqual(Set(orders.map(\.accountId)), [account])
    }

    func testAStandingOrderStartsOnceWithTheValuesOfTheClick() async throws {
        var draft = StandingDraft()
        draft.accountID = try XCTUnwrap(model.standingOrderAccounts.first).id
        draft.name = "Erika Beispiel"; draft.iban = "DE89370400440532013000"; draft.amountText = "45,00"; draft.purpose = purpose
        draft.execDay = Calendar.current.component(.day, from: draft.firstDate)
        XCTAssertTrue(draft.isValid)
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

    /// "Neue Überweisung …" (⌘N) during the wait empties the form: the click on the old one is over.
    func testANewFormEndsAWaitingClick() async throws {
        model.showTransferSheet = true
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        model.openTransfer()
        XCTAssertEqual(model.transferDraft.amountText, "", "a new form")
        XCTAssertFalse(model.transferBusy)
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty)
        XCTAssertFalse(model.transferBusy)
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

    /// Another vault is shown during the wait (demo ↔ own, a lock and an unlock): the click does
    /// not count there, although its account ids may exist in both.
    func testAStartNeverRunsInAVaultSwitchedToMeanwhile() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("order-start-\(UUID().uuidString).girocrab")
        addTeardownBlock { for suffix in ["", "-wal", "-shm"] { try? FileManager.default.removeItem(atPath: url.path + suffix) } }
        let other = try Vault.open(path: url.path, key: Data(repeating: 7, count: 32))
        _ = try other.seedDemoData()
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        model.useVault(other, demo: true)
        XCTAssertNil(model.waitingOrderStart, "over at the switch, not when the download returns")
        XCTAssertFalse(model.transferBusy)
        XCTAssertTrue(model.canSendTransfer(from: model.transferDraft.accountID), "the account id exists there too")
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
        model.startOrder { [kept] in _ = kept; ran = true }  // what a start hands over: the values of the click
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
        model.startOrder { [kept] in _ = kept; ran = true }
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

    // MARK: a late answer of an earlier order

    /// The answer of an earlier, cancelled order arrives while a new click waits (the tasks behind
    /// `session.start()` do not check that their session is still the running one: its own fix). It
    /// clears busy and the form, so a second click gets through to `startOrder`. Whatever it does to the
    /// sheet: one order goes out, with the values of the click that waits.
    func testALateAnswerOfAnEarlierOrderLeavesOneOrderOfTheWaitingClick() async throws {
        fetcher.release()
        await model.bankingPolicy.refresh()  // the policy is applied: the core lets orders through
        let account = try XCTUnwrap(model.transferAccounts.first)
        let connection = try XCTUnwrap(model.connections.first { $0.id == account.connectionId })
        // an order outside the model's view, up to its `.finished` step: the late answer
        let request = SepaTransferRequest(
            accountId: account.id, recipientName: "Erika Beispiel", recipientIban: "DE89370400440532013000",
            recipientBic: nil, amountCents: 100, purpose: "alt", instant: false, executionDate: nil)
        let earlier = try XCTUnwrap(model.vault).beginTransfer(request: request, secret: "demo", demo: true)
        var late: TransferStep? = try await earlier.start()
        for _ in 0..<8 { if case .finished = late { break }; late = try? await earlier.poll() }
        guard case .finished = late else { return XCTFail("no finished step: \(String(describing: late))") }

        let second = try heldAgain()
        model.showTransferSheet = true
        model.startTransfer()
        try await waitUntil("the policy download") { second.calls == 1 }
        model.handleTransfer(try XCTUnwrap(late), connection: connection)
        XCTAssertFalse(model.transferBusy, "control: the late answer got through to the sheet")
        XCTAssertEqual(model.transferDraft.amountText, "", "control: and emptied the form")
        model.startTransfer()  // the button is live again: a second click, on the empty form
        second.release()
        try await releaseDownload()
        XCTAssertEqual(sessions.count, 1)
        XCTAssertEqual(model.activeTransferComparison, TanComparison(iban: "DE89370400440532013000", amountCents: 1_234))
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
