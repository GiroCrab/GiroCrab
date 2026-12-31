import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// An order is cancelled while the bank has not answered its start (#3883): it may go out all the same, so no other
/// order can be approved until the core's `cancel()` returns, and then the user hears what became of it.
/// The sessions are scripted (`ScriptedVault`): the demo bank never answers a start with an outcome.
@MainActor
final class OneOrderAtATimeTests: XCTestCase {
    private enum Order: CaseIterable { case transfer, batch, standing, collection }
    private enum Late: CaseIterable { case finished, unrecorded, unknown, error }
    private struct Refused: LocalizedError { var errorDescription: String? { "von der Bank abgelehnt" } }

    private var model: AppModel!
    private var vault: ScriptedVault!
    private var due = Date()
    private var clock: TimeInterval = 1000
    private let iban = "DE89370400440532013000"
    private var sessions: [ScriptedSession] { ScriptedVault.sessions }

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        vault = ScriptedVault(unsafeFromHandle: try XCTUnwrap(model.vault).uniffiCloneHandle())
        model.uptime = { [unowned self] in clock }
        clearBankingBlock()  // the app's own policy check just failed: no network in a test run
        // no key: no download, a start runs at once
        model.bankingPolicy = BankingPolicy(publicKeys: [], store: MemoryStore(), fetcher: nil, bundled: nil,
                                            distribution: .developerID, bundleVersion: "0.7.1")
        try await reset()
    }

    override func tearDown() async throws {
        if model != nil { try? await drain() }  // also after a test that failed half-way
        ScriptedVault.sessions = []
        clearBankingBlock()
        model = nil
        vault = nil
    }

    /// The app at rest: unlocked, no order, no form, no message.
    private func reset() async throws {
        model.releaseVaultState()
        try await drain()
        model.batchDraft = BatchDraft()
        model.collectionFiles = []
        model.showCollectionSheet = false
        clearMessages()
        try await unlock()
        XCTAssertTrue(model.canTransfer && !Order.allCases.contains { sheet($0) || isFilled($0) }, "control: at rest")
    }

    /// Answers what still waits: no session outlives its test.
    private func drain() async throws {
        for session in sessions { session.answer.open(.failure(Refused())); session.cancelled.open(.cancelled) }
        try await cancelEnded()
        try await settle()
        ScriptedVault.sessions = []
    }

    private func clearMessages() {
        model.transferError = nil; model.mandateError = nil; model.errorMessage = nil; model.toast = nil
        model.transferUnknown = nil; model.standingUnknown = nil; model.transferCancelNotice = nil
    }

    /// An unlock makes a new vault object.
    private func unlock() async throws {
        model.useVault(ScriptedVault(unsafeFromHandle: vault.uniffiCloneHandle()), demo: true)
        try await waitUntil("the accounts") { model.accountsLoaded && !model.transferAccounts.isEmpty }
    }

    private func waitUntil(_ what: String, _ condition: () -> Bool) async throws {
        for _ in 0..<1000 where !condition() { try await Task.sleep(for: .milliseconds(5)) }
        if !condition() { XCTFail("Timed out waiting for \(what)"); throw CancellationError() }
    }

    private func cancelEnded() async throws { try await waitUntil("the end of the cancel") { !model.orderEnding } }

    private func settle() async throws { try await Task.sleep(for: .milliseconds(60)) }

    /// Opens the form of the kind and fills it.
    private func fill(_ order: Order) async throws {
        switch order {
        case .transfer:
            model.openTransfer()
            model.transferDraft.name = "Erika Beispiel"; model.transferDraft.iban = iban
            model.transferDraft.amountText = "12,34"; model.transferDraft.purpose = "Probe"
        case .batch:
            model.batchDraft.accountID = try XCTUnwrap(model.batchAccounts.first).id
            var row = BatchRow()
            row.name = "Anna Becker"; row.iban = iban; row.amountText = "12,34"; row.purpose = "Beitrag"
            model.batchDraft.rows = [row]
            model.showBatchSheet = true
        case .standing:
            model.newStandingOrder()
            var draft = StandingDraft()
            draft.accountID = try XCTUnwrap(model.standingOrderAccounts.first).id
            draft.name = "Erika Beispiel"; draft.iban = iban; draft.amountText = "12,34"; draft.purpose = "Probe"
            draft.execDay = Calendar.current.component(.day, from: draft.firstDate)
            model.standingDraft = draft
        case .collection:
            _ = await model.reloadMandates()
            model.openCollection()
            due = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: 5, to: Date()))
            model.buildCollection(dueDate: due)
            try await waitUntil("the debit files") { !model.collectionFiles.isEmpty }
            model.collectionFiles = [model.collectionFiles[0]]
        }
    }

    private func approve(_ order: Order) {
        switch order {
        case .transfer: model.startTransfer()
        case .batch: model.startBatch()
        case .standing: model.startStandingOrder()
        case .collection: model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        }
    }

    /// Fills and approves the order; its start is with the bank then. `bunq`: the only bank that can be asked again.
    private func run(_ order: Order, bunq: Bool = false) async throws -> ScriptedSession {
        let before = sessions.count
        try await fill(order)
        approve(order)
        try await waitUntil("the start of \(order)") { sessions.count == before + 1 }
        XCTAssertTrue(model.activeTransfer === sessions[before], "control: it is the running order")
        if bunq {
            let id = model.transferDraft.accountID
            for group in model.groups.indices {
                for at in model.groups[group].accounts.indices where model.groups[group].accounts[at].id == id {
                    model.groups[group].accounts[at].connector = .bunq
                }
            }
            XCTAssertEqual(id.flatMap { model.account(for: $0) }?.connector, .bunq, "control")
        }
        return sessions[before]
    }

    /// The bank answers the start; `cancelToo`: then the core's `cancel()` returns, as `TransferSession::cancel` does.
    private func answer(_ session: ScriptedSession, _ late: Late, cancelToo: Bool = true) async throws {
        let finished = { TransferStep.finished(outcome: TransferOutcome(instant: false, endToEndId: "GC1", recordError: $0)) }
        let (step, cancel): (Result<TransferStep, Error>, CancelOutcome) = switch late {
        case .finished: (.success(finished(nil)), .cancellationFailed(reason: "bereits ausgeführt"))
        case .unrecorded: (.success(finished("Platte voll")), .cancellationFailed(reason: "bereits ausgeführt"))
        case .unknown: (.success(.outcomeUnknown(reason: "keine Antwort", endToEndId: "GC1")), .cancellationUnknown(reason: "Ausgang unklar"))
        case .error: (.failure(Refused()), .cancelled)
        }
        session.answer.open(step)
        if cancelToo { session.cancelled.open(cancel) }
        if cancelToo { try await cancelEnded() }
        try await settle()
    }

    private func sheet(_ order: Order) -> Bool {
        switch order {
        case .transfer: model.showTransferSheet
        case .batch: model.showBatchSheet
        case .standing: model.showStandingSheet
        case .collection: model.showCollectionSheet
        }
    }

    /// The payment can be approved from its form with one more click.
    private func isFilled(_ order: Order) -> Bool {
        switch order {
        case .transfer: model.transferDraft.iban == iban
        case .batch: model.batchDraft.rows.contains { $0.iban == iban }
        case .standing: model.standingDraft.iban == iban
        case .collection: !model.collectionFiles.isEmpty
        }
    }

    private var formError: String { (model.transferError ?? "") + (model.mandateError ?? "") }

    /// Every place that can speak of an order.
    private var told: [String] {
        [model.errorMessage, model.toast, model.transferError, model.mandateError, model.standingUnknown,
         model.transferUnknown.map { _ in "unknown" }, model.transferCancelNotice?.message].compactMap { $0 }
    }

    /// By no way in can an order be approved.
    private func checkBlocked(_ what: String, file: StaticString = #filePath, line: UInt = #line) async throws {
        let before = sessions.count
        XCTAssertFalse(model.canTransfer || model.canBatchTransfer || model.canEditStandingOrders || model.canSubmitDebits, what, file: file, line: line)
        model.openTransfer()
        model.openBatchTransfer()
        model.newStandingOrder()
        model.openCollection()
        XCTAssertFalse(Order.allCases.contains { sheet($0) }, "no form opens (\(what))", file: file, line: line)
        for order in Order.allCases { approve(order) }
        try await settle()
        XCTAssertEqual(sessions.count, before, "nothing goes out (\(what))", file: file, line: line)
    }

    /// What the user finds once the cancelled order has ended. `locked`: the vault was locked meanwhile.
    private func checkOutcome(_ order: Order, _ late: Late, locked: Bool = false, _ what: String, file: StaticString = #filePath, line: UInt = #line) {
        if late == .error {
            XCTAssertNil(model.transferCancelNotice, what, file: file, line: line)
            XCTAssertEqual(formError.contains("abgebrochen"), !locked, "\(what): \(told)", file: file, line: line)
            XCTAssertEqual(sheet(order), !locked, "the form comes back (\(what))", file: file, line: line)
            if !locked { XCTAssertTrue(isFilled(order), "as it was (\(what))", file: file, line: line) }
            return
        }
        let word = late == .unknown ? "Ausgang unklar" : "bereits ausgeführt"
        XCTAssertTrue(model.transferCancelNotice?.message.contains(word) == true, "the user is told (\(what)): \(told)", file: file, line: line)
        XCTAssertEqual(model.errorMessage?.contains("Platte voll") == true, late == .unrecorded, "\(what): \(told)", file: file, line: line)
        XCTAssertFalse(formError.contains("abgebrochen"), "\(what): \(told)", file: file, line: line)
        XCTAssertFalse(isFilled(order) || sheet(order), "one more click would pay again (\(what))", file: file, line: line)
    }

    /// The three cases of #3883 for one kind of order: whatever the bank answers after the cancel, it meets no other
    /// order (none can start), it is told, and what went out cannot be approved again. Then the next order runs.
    private func checkLateAnswers(_ order: Order, file: StaticString = #filePath, line: UInt = #line) async throws {
        for late in Late.allCases {
            let what = "\(order), \(late)"
            try await reset()
            let session = try await run(order)
            model.cancelSync()
            try await checkBlocked("no answer yet, \(what)", file: file, line: line)
            try await answer(session, late, cancelToo: false)
            XCTAssertFalse(model.toast != nil || model.transferUnknown != nil || !formError.isEmpty, "\(what): \(told)", file: file, line: line)
            try await checkBlocked("cancel not answered, \(what)", file: file, line: line)
            try await answer(session, late)
            checkOutcome(order, late, what, file: file, line: line)
            XCTAssertEqual(session.cancels, 1, what, file: file, line: line)

            clearMessages()
            let next = try await run(order)
            next.answer.open(.success(.finished(outcome: TransferOutcome(instant: false, endToEndId: "GC2", recordError: nil))))
            try await waitUntil("the end of the next order (\(what))") { model.toast != nil }
        }
    }

    func testALateAnswerOfATransfer() async throws { try await checkLateAnswers(.transfer) }
    func testALateAnswerOfABatch() async throws { try await checkLateAnswers(.batch) }
    func testALateAnswerOfAStandingOrder() async throws { try await checkLateAnswers(.standing) }
    func testALateAnswerOfACollection() async throws { try await checkLateAnswers(.collection) }

    /// `cancel()` and the start are two calls: the answer to the start may reach the app last, when order B is already
    /// with the bank. B stays the running order.
    func testAnAnswerAfterTheCancelLeavesTheNextOrderAlone() async throws {
        for order in Order.allCases {
            for late in [Late.finished, .unknown, .error] {
                try await reset()
                let a = try await run(.transfer)
                model.cancelSync()
                a.cancelled.open(late == .error ? .cancelled : .cancellationFailed(reason: ""))
                try await cancelEnded()
                clearMessages()
                model.showTransferSheet = false
                let b = try await run(order)
                try await answer(a, late, cancelToo: false)
                XCTAssertTrue(model.activeTransfer === b && model.transferBusy, "\(order), \(late)")
                XCTAssertTrue(told.isEmpty && !sheet(order) && isFilled(order), "\(order), \(late): \(told)")
            }
        }
    }

    /// Locked before the bank answers, with or without a cancel first: the block outlives the lock, and after unlocking
    /// the user is told that the order went out or may have.
    func testALockBeforeTheAnswerLosesNoOutcome() async throws {
        for order in Order.allCases {
            for (late, cancelled) in [(Late.finished, true), (.unknown, true), (.error, true), (.finished, false)] {
                for answeredLocked in [true, false] {
                    let what = "\(order), \(late), cancelled: \(cancelled), answered while locked: \(answeredLocked)"
                    try await reset()
                    let session = try await run(order)
                    if cancelled { model.cancelSync() }
                    model.releaseVaultState()  // what `lock()` does
                    if answeredLocked { try await answer(session, late) }
                    try await unlock()
                    if !answeredLocked {
                        try await checkBlocked(what)
                        try await answer(session, late)
                    }
                    checkOutcome(order, late, locked: true, what)
                    XCTAssertNil(model.transferCancelNotice?.session, "it would keep the vault file open: no unlock (\(what))")
                    XCTAssertTrue(model.canTransfer, what)
                    XCTAssertEqual(session.cancels, 1, what)
                }
            }
        }
    }

    /// The alert „Stornierung nicht bestätigt“ did not appear (iOS can drop one): nothing is switched off without a
    /// reason on screen, but the first approval, of any kind, is told in its form instead of going out. Nor does the
    /// rest of a double click or a held Return: the text says that this order was not sent, so it has to be read.
    func testAnUnreadNoticeIsToldBeforeTheNextOrder() async throws {
        for order in Order.allCases {
            try await reset()
            let first = try await run(.transfer)
            model.cancelSync()
            try await answer(first, .unknown)
            XCTAssertTrue(model.transferCancelNotice != nil && model.canTransfer, "\(order)")

            try await fill(order)  // the way in works
            approve(order)
            try await settle()
            XCTAssertEqual(sessions.count, 1, "nothing goes out (\(order))")
            XCTAssertTrue(sheet(order) && isFilled(order) && !model.transferBusy, "\(order)")
            let text = { (order == .collection ? self.model.mandateError : self.model.transferError) ?? "" }
            XCTAssertTrue(text().hasPrefix("Dieser Auftrag wurde noch nicht gesendet. Lesen Sie zuerst, was mit dem vorigen, abgebrochenen Auftrag ist"), "\(order): \(told)")
            XCTAssertTrue(text().contains("Ausgang unklar") && text().contains("„Status unklar“ vorgemerkt"), "\(order): \(told)")
            XCTAssertFalse(text().contains("Status erneut") || text().contains("GC1"), "no button here, no reference (\(order)): \(told)")
            XCTAssertNil(model.transferCancelNotice, "told once (\(order))")

            for pause in [0, 0.12, 0.9, 0.9] {  // the last one more than a second after the text: still the same burst
                clock += pause
                approve(order)
                try await settle()
                XCTAssertEqual(sessions.count, 1, "nobody has read it yet (\(order), \(pause))")
                XCTAssertTrue(sheet(order) && isFilled(order) && !model.transferBusy && text().contains("Ausgang unklar"), "\(order), \(pause): \(told)")
            }
            clock += 1.1
            approve(order)
            try await waitUntil("control: a later click sends (\(order))") { sessions.count == 2 }
            XCTAssertEqual(text(), "", "it speaks of an order not sent (\(order))")
        }
    }

    /// The collection form belongs to „Lastschriften“: open there, it is not on screen on another page and must not
    /// hold the notice back, nor take its text (#4307).
    func testACollectionFormOnAnotherPageDoesNotHideTheNotice() async throws {
        model.sidebarSelection = .directDebits
        try await waitUntil("the page") { model.mainColumn == .directDebits }
        try await fill(.collection)
        model.showCollectionSheet = true
        XCTAssertTrue(model.showsOrderSheet, "control: here the form is on screen")
        model.sidebarSelection = .documents
        try await waitUntil("the other page") { model.mainColumn == .documents }
        let first = try await run(.transfer)
        model.cancelSync()
        try await answer(first, .unknown)
        XCTAssertTrue(model.transferCancelNotice != nil && model.showCollectionSheet, "control")
        XCTAssertFalse(model.showsOrderSheet, "the alert waits for no form that nobody sees")

        try await fill(.transfer)
        approve(.transfer)
        try await settle()
        XCTAssertEqual(sessions.count, 1, "nothing goes out")
        XCTAssertTrue((model.transferError ?? "").contains("Ausgang unklar"), "told in the form on screen: \(told)")
        XCTAssertNil(model.mandateError, "not in the one nobody sees")

        // back on the page, both flags set: the clicked form is the one that tells it
        clearMessages()
        model.transferCancelNotice = UnconfirmedTransferCancel(outcome: .cancellationUnknown(reason: "Ausgang unklar"))
        model.sidebarSelection = .directDebits
        try await waitUntil("the page again") { model.mainColumn == .directDebits }
        clock += 2
        approve(.transfer)
        try await settle()
        XCTAssertEqual(sessions.count, 1, "nothing goes out")
        XCTAssertTrue(model.transferError != nil && model.mandateError == nil, "\(told)")
    }

    /// An unclear single or batch transfer: the notice names the reference and the booking „Status unklar“, whichever
    /// answer comes first, also after a check. The other kinds have no such booking. Only bunq can be asked again:
    /// for any other bank the notice names neither its app nor a check.
    func testTheNoticeNamesTheReferenceOfAnUnclearTransfer() async throws {
        for (order, bunq) in [(Order.transfer, true), (.transfer, false), (.batch, false), (.standing, false)] {
            for startFirst in [true, false] {
                let what = "\(order), bunq: \(bunq), start answered first: \(startFirst)"
                try await reset()
                let session = try await run(order, bunq: bunq)
                model.cancelSync()
                if startFirst { try await answer(session, .unknown, cancelToo: false) }
                session.cancelled.open(.cancellationUnknown(reason: "Ausgang unklar"))
                try await cancelEnded()
                if !startFirst { try await answer(session, .unknown, cancelToo: false) }
                let named = order != .standing
                for checked in bunq ? [false, true] : [false] {
                    if checked { model.recheckTransferCancel(); try await cancelEnded() }
                    let text = model.transferCancelNotice?.message ?? ""
                    XCTAssertEqual(text.contains("Prüfen Sie den Status erneut"), bunq, "\(what): \(text)")
                    XCTAssertEqual(text.contains("bunq"), bunq, "\(what): \(text)")
                    XCTAssertEqual(text.contains("im Online-Banking Ihrer Bank"), !bunq, "\(what): \(text)")
                    XCTAssertEqual(model.transferCancelNotice?.session != nil, bunq, "the button to check again (\(what))")
                    XCTAssertEqual(text.contains("Referenz (EndToEnd-ID): GC1"), named, "\(what): \(text)")
                    XCTAssertEqual(text.contains("„Status unklar“ vorgemerkt"), named, "\(what): \(text)")
                }
            }
        }
        // cancelled while the bank's app waited: the start was answered long before, no reference comes
        try await reset()
        let waiting = try await run(.transfer)
        model.cancelSync()
        waiting.cancelled.open(.cancellationUnknown(reason: "Ausgang unklar"))
        try await cancelEnded()
        let text = model.transferCancelNotice?.message ?? ""
        XCTAssertTrue(text.contains("„Status unklar“ vorgemerkt") && !text.contains("Referenz"), text)
        // executed, and an unclear order before it: not that one's reference
        clearMessages()
        try await reset()
        let session = try await run(.transfer)
        model.cancelSync()
        try await answer(session, .finished)
        XCTAssertEqual(model.transferCancelNotice?.message.contains("Referenz"), false, "\(told)")
    }

    /// A collection cancelled while the bank's app waited for the approval: its notice does not speak of a transfer,
    /// offers no check that cannot tell more, and names the files that were not sent.
    func testTheNoticeOfAnUnclearCollection() async throws {
        let reason = "Der Einzug kann bei der Bank schon freigegeben sein."
        for more in [false, true] {
            try await reset()
            let session = try await run(.collection)
            if more { model.debitRun?.remaining.append(contentsOf: model.collectionFiles) }
            model.cancelSync()
            if more { try await answer(session, .unknown, cancelToo: false) }
            session.cancelled.open(.cancellationUnknown(reason: reason))
            try await cancelEnded()
            let notice = try XCTUnwrap(model.transferCancelNotice)
            for text in [notice.message, notice.formMessage] {
                XCTAssertTrue(text.contains("Ob die Bank den Einzug angenommen hat, ist unklar") && text.contains(reason), text)
                XCTAssertFalse(text.contains("Überweisung") || text.contains("bunq") || text.contains("Status erneut") || text.contains("GC1"), text)
                XCTAssertEqual(text.contains("übrigen Dateien dieses Einzugs wurden nicht gesendet"), more, text)
            }
            XCTAssertNil(notice.session, "no button to check again")
            XCTAssertTrue(model.collectionFiles.isEmpty && !model.showCollectionSheet)
        }
    }

    /// The bank had accepted the collection before the cancel: that is certain, so neither the notice nor the page
    /// calls it unclear, and no file of the run is left to submit.
    func testTheNoticeOfACollectionThatWasExecuted() async throws {
        let reason = "Die Bank hat den Einzug bereits angenommen."
        for more in [false, true] {
            try await reset()
            let session = try await run(.collection)
            if more { model.debitRun?.remaining.append(contentsOf: model.collectionFiles) }
            model.cancelSync()
            try await answer(session, .finished, cancelToo: false)
            session.cancelled.open(.cancellationFailed(reason: reason))
            try await cancelEnded()
            let notice = try XCTUnwrap(model.transferCancelNotice)
            for text in [notice.message, notice.formMessage] {
                XCTAssertTrue(text.contains("Der Einzug konnte nicht abgebrochen werden") && text.contains(reason), text)
                XCTAssertFalse(text.contains("Überweisung") || text.contains("bunq") || text.contains("unklar"), text)
                XCTAssertEqual(text.contains("übrigen Dateien dieses Einzugs wurden nicht gesendet"), more, text)
            }
            XCTAssertNil(notice.session, "no button to check again")
            XCTAssertNil(model.mandateError)
            XCTAssertTrue(model.collectionFiles.isEmpty && !model.showCollectionSheet)
            model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
            try await settle()
            XCTAssertEqual(sessions.count, 1, "nothing goes out again")
        }
    }

    /// After a lock, or in another vault (demo), the notice names no reference and no button that is gone.
    func testTheNoticeLeavesTheReferenceWithItsVault() async throws {
        enum Answered { case before, locked, afterwards }
        for (leaves, answered) in [(true, Answered.before), (true, .locked), (true, .afterwards), (false, .before)] {
            let what = "lock: \(leaves), answered: \(answered)"
            try await reset()
            let session = try await run(.transfer)
            model.cancelSync()
            if answered == .before {
                try await answer(session, .unknown)
                XCTAssertTrue(model.transferCancelNotice?.message.contains("GC1") == true, "control (\(what))")
            }
            if leaves { model.releaseVaultState() }
            if answered == .locked { try await answer(session, .unknown) }
            try await unlock()  // a new vault object, without a lock too (demo ↔ own)
            if answered == .afterwards { try await answer(session, .unknown) }
            let notice = try XCTUnwrap(model.transferCancelNotice, what)
            for text in [notice.message, notice.formMessage] {
                XCTAssertTrue(text.contains("Ausgang unklar"), "\(what): \(text)")
                XCTAssertFalse(text.contains("GC1") || text.contains("Status erneut"), "\(what): \(text)")
            }
            XCTAssertNil(notice.reference, what)
        }
    }

    /// A running order of the demo is given up when another vault comes: its form does not come back there, and an
    /// outcome that is not certain is told.
    func testAnotherVaultEndsTheRunningOrderOfTheDemo() async throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("GiroCrab-Order-\(UUID().uuidString)")
        addTeardownBlock { for s in ["", "-wal", "-shm", ".lock"] { try? FileManager.default.removeItem(atPath: url.path + s) } }
        let own = try AppModel.openSeededDemoVault(at: url, key: Data(repeating: 9, count: 32))
        for order in Order.allCases {
            for late in Late.allCases {
                let session = try await run(order)
                model.useVault(own, demo: false)
                model.stopAutoSync()
                XCTAssertNil(model.activeTransfer, "\(order) \(late)")
                try await answer(session, late)
                XCTAssertEqual(session.cancels, 1, "\(order) \(late)")
                XCTAssertFalse(Order.allCases.contains { sheet($0) || isFilled($0) }, "\(order) \(late)")
                XCTAssertEqual(model.transferCancelNotice != nil, late != .error, "\(order) \(late)")
                try await reset()
            }
        }
    }

    /// A running order of the own vault keeps its vault: neither the demo nor a restore takes its place.
    func testTheOwnVaultStaysWhileItsOrderRuns() async throws {
        model.demoActive = false
        model.stopAutoSync()
        try await fill(.transfer)
        model.transferDraft.pin = "1"
        model.startTransfer()
        try await waitUntil("the start") { sessions.count == 1 }
        let shown = model.vault
        model.showDemo()
        XCTAssertTrue(model.vault === shown && model.activeTransfer === sessions[0])
        XCTAssertNotNil(model.toast)
        model.toast = nil
        let preview = await model.restorePreview()
        XCTAssertNil(preview)
        XCTAssertEqual(model.toast?.contains("Auftrag"), true)
    }

    /// „Demo ansehen“ opens its vault on a way of its own: the own order's reference and button stay behind too.
    func testTheNoticeLeavesTheReferenceWhenTheDemoIsShown() async throws {
        let session = try await run(.transfer)
        model.cancelSync()
        try await answer(session, .unknown)
        XCTAssertTrue(model.transferCancelNotice?.message.contains("GC1") == true, "control")
        let own = try XCTUnwrap(model.vault)
        model.demoActive = false
        model.showDemo()
        XCTAssertFalse(model.vault === own, "control: another vault")
        let notice = try XCTUnwrap(model.transferCancelNotice)
        XCTAssertTrue(notice.session == nil && notice.reference == nil && notice.message.contains("Ausgang unklar"), notice.message)
    }

    /// „Status erneut prüfen“ cancels again: the order is unanswered until that returns.
    func testCheckingAgainBlocksUntilTheAnswer() async throws {
        let session = try await run(.transfer, bunq: true)
        model.cancelSync()
        try await answer(session, .unknown)
        session.cancelled.close()
        model.recheckTransferCancel()
        try await checkBlocked("checking")
        session.cancelled.open(.cancellationPending(reason: "noch offen"))
        try await cancelEnded()
        XCTAssertTrue(model.transferCancelNotice?.message.contains("noch offen") == true && model.canTransfer, "\(told)")
        session.cancelled.close()
        model.recheckTransferCancel()
        session.cancelled.open(.cancelled)
        try await cancelEnded()
        XCTAssertEqual(told, ["Überweisung bei bunq storniert (bestätigt)."])
        XCTAssertTrue(model.canTransfer)
    }

    /// Locked while the notice is open, or while its check runs: the text stays, the session goes with the vault.
    func testALockKeepsTheNoticeButNotItsSession() async throws {
        for checking in [false, true] {
            try await reset()
            let session = try await run(.transfer, bunq: true)
            model.cancelSync()
            try await answer(session, .unknown)
            XCTAssertTrue(model.transferCancelNotice?.session === session, "control")
            session.cancelled.close()
            if checking { model.recheckTransferCancel() }
            model.releaseVaultState()
            session.cancelled.open(.cancellationPending(reason: "noch offen"))
            try await cancelEnded()
            XCTAssertTrue(model.transferCancelNotice != nil && model.transferCancelNotice?.session == nil, "checking: \(checking)")
        }
    }

    /// A payment link waits for the end of the cancelled order and until its notice was read, and is not lost.
    func testAPaymentLinkWaitsForTheCancelledOrder() async throws {
        let session = try await run(.batch)
        model.cancelSync()
        model.openLink(try XCTUnwrap(URL(string: "girocrab://transfer?name=Max%20Muster&iban=DE02120300000000202051&amount=9.00")))
        try await settle()
        XCTAssertTrue(model.pendingPaymentLink != nil && !model.showTransferSheet && model.errorMessage == nil)
        try await answer(session, .finished)
        XCTAssertTrue(model.pendingPaymentLink != nil && !model.showTransferSheet && model.transferCancelNotice != nil)
        model.transferCancelNotice = nil
        try await settle()
        XCTAssertTrue(model.pendingPaymentLink == nil && model.showTransferSheet)
    }
}

/// A value a scripted session waits for.
@MainActor
private final class Gate<Value: Sendable> {
    private var value: Value?
    private var waiting: [CheckedContinuation<Value, Never>] = []

    nonisolated init() {}

    func open(_ value: Value) {
        self.value = value
        waiting.forEach { $0.resume(returning: value) }
        waiting = []
    }

    /// The next one waits again.
    func close() { value = nil }

    func passed() async -> Value {
        if let value { return value }
        return await withCheckedContinuation { waiting.append($0) }
    }
}

/// A session without a bank: its answers come when the test gives them.
private final class ScriptedSession: TransferSession, @unchecked Sendable {
    let answer = Gate<Result<TransferStep, Error>>()
    let cancelled = Gate<CancelOutcome>()
    @MainActor private(set) var cancels = 0

    init() { super.init(noHandle: NoHandle()) }
    required init(unsafeFromHandle handle: UInt64) { fatalError("scripted") }

    @MainActor private func cancelling() { cancels += 1 }

    override func awaitsOrderApproval() -> Bool { true }
    override func start() async throws -> TransferStep { try await answer.passed().get() }
    override func cancel() async -> CancelOutcome {
        await cancelling()
        return await cancelled.passed()
    }
}

/// The demo vault, with scripted sessions for its orders.
private final class ScriptedVault: Vault, @unchecked Sendable {
    /// Of every scripted vault: an order may outlive the object it was started on.
    @MainActor static var sessions: [ScriptedSession] = []

    private func next() -> TransferSession {
        MainActor.assumeIsolated {
            let session = ScriptedSession()
            Self.sessions.append(session)
            return session
        }
    }

    override func beginTransfer(request: SepaTransferRequest, secret: String, demo: Bool) throws -> TransferSession { next() }
    override func beginBatchTransfer(request: BatchTransferRequest, secret: String, demo: Bool) throws -> TransferSession { next() }
    override func beginStandingOrder(request: StandingOrderRequest, secret: String, demo: Bool) throws -> TransferSession { next() }
    override func beginDirectDebit(request: DirectDebitRequest, secret: String, demo: Bool) throws -> TransferSession { next() }
}
