import CryptoKit
import SwiftUI
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// A fetch and an order share one bank dialog, so only one of them runs: the TAN of one must never reach the
/// other, and the end of one must not take the other's prompt away. All sessions are scripted, no bank is asked.
@MainActor
final class FetchOrOrderTests: XCTestCase {
    private struct Refused: LocalizedError { var errorDescription: String? { "Netzfehler" } }
    private enum OrderEnd: CaseIterable { case finished, failed, cancelled, unclear }
    private enum FetchEnd: CaseIterable { case finished, failed, cancelled }

    private var model: AppModel!
    private var fetcher: HeldFetcher?
    private var fetchesBefore = 0
    private let iban = "DE89370400440532013000"
    private let notSent = String(localized: "Der Auftrag wurde nicht gesendet, weil gerade ein Abruf läuft. Warten Sie ihn ab oder unterbrechen Sie ihn, und geben Sie den Auftrag dann noch einmal frei. Ein unterbrochener Abruf startet danach von selbst neu.")
    private let stopping = String(localized: "Der Auftrag wurde nicht gesendet, weil gerade ein Abruf läuft. Bitte warten Sie einen Moment und geben Sie den Auftrag dann noch einmal frei.")
    private var orders: [OrderSession] { BankVault.orders }
    private var fetches: [FetchSession] { BankVault.fetches }

    override func setUp() async throws {
        BankVault.orders = []; BankVault.fetches = []; BankVault.strictEntered = false
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        clearBankingBlock()
        // no key: no download, a start runs at once
        model.bankingPolicy = BankingPolicy(publicKeys: [], store: MemoryStore(), fetcher: nil, bundled: nil,
                                            distribution: .developerID, bundleVersion: "0.7.1")
        model.useVault(BankVault(unsafeFromHandle: try XCTUnwrap(model.vault).uniffiCloneHandle()), demo: true)
        try await waitUntil("the accounts") { model.accountsLoaded && !model.transferAccounts.isEmpty }
    }

    override func tearDown() async throws {
        fetcher?.release()
        for s in orders { s.answer.open(.failure(Refused())); s.cancelled.open(.cancelled) }
        for s in fetches { s.answer.open(.failure(Refused())) }
        try await settle()
        model.cancelAllSync()
        try await settle()
        BankVault.orders = []; BankVault.fetches = []
        model = nil
        clearBankingBlock()
    }

    private func waitUntil(_ what: String, _ condition: () -> Bool) async throws {
        for _ in 0..<1000 where !condition() { try await Task.sleep(for: .milliseconds(5)) }
        if !condition() { XCTFail("Timed out waiting for \(what)"); throw CancellationError() }
    }
    private func settle() async throws { try await Task.sleep(for: .milliseconds(60)) }

    /// From now on a start waits for a download that the test ends.
    private func holdPolicy(failing: Bool = false) throws {
        let key = Curve25519.Signing.PrivateKey()
        let open = Data(#"{"schema":1,"sequence":1,"rules":[]}"#.utf8)
        let held = HeldFetcher(failing ? .failure(Refused()) : .success((open, try key.signature(for: open))))
        fetcher = held
        model.bankingPolicy = BankingPolicy(publicKeys: [key.publicKey.rawRepresentation.base64EncodedString()],
                                            store: MemoryStore(), fetcher: held, bundled: nil,
                                            distribution: .developerID, bundleVersion: "0.7.1")
    }
    private func releasePolicy() async throws {
        fetcher?.release()
        try await waitUntil("the end of the policy check") { !model.bankingPolicyChecking }
        try await settle()
    }

    private func challenge(_ kind: ChallengeKind) -> Challenge {
        Challenge(kind: kind, title: "Freigabe", message: "", methodName: "App", redirectUrl: nil, image: nil,
                  expiresInSeconds: 300, pollIntervalSeconds: 1)
    }
    private var summary: SyncSummary {
        SyncSummary(accountsUpdated: 1, transactionsImported: 0, transactionsCategorized: 0,
                    transactionsSkippedArchived: 0, newAccounts: [], revokedAccounts: [],
                    postboxDocuments: nil, warnings: [], hints: [])
    }
    private var login: BankConnection {
        get throws { try XCTUnwrap(model.syncAllConnections().first) }
    }

    private func fillTransfer() {
        model.openTransfer()
        model.transferDraft = TransferDraft(accountID: model.transferAccounts.first?.id, name: "Erika Beispiel",
                                            iban: iban, amountText: "12,34", purpose: "Probe")
        model.showTransferSheet = true
    }
    private func runOrder() async throws -> OrderSession {
        let before = orders.count
        fillTransfer()
        model.startTransfer()
        try await waitUntil("the order") { orders.count == before + 1 }
        return orders[before]
    }
    private func runFetch() async throws -> FetchSession {
        let before = fetches.count
        model.requestSync(try login)
        try await waitUntil("the fetch") { fetches.count == before + 1 }
        return fetches[before]
    }
    private func end(_ order: OrderSession, _ how: OrderEnd) async throws {
        switch how {
        case .finished: order.answer.open(.success(.finished(outcome: TransferOutcome(instant: false, endToEndId: "GC1", recordError: nil))))
        case .failed: order.answer.open(.failure(Refused()))
        case .unclear: order.answer.open(.success(.outcomeUnknown(reason: "keine Antwort", endToEndId: "GC1")))
        case .cancelled:
            model.cancelSync()
            order.cancelled.open(.cancelled)
        }
        try await waitUntil("the end of the order (\(how))") { model.activeTransfer == nil && !model.orderEnding }
    }
    private func end(_ fetch: FetchSession, _ how: FetchEnd) async throws {
        switch how {
        case .finished: fetch.answer.open(.success(.finished(summary: summary)))
        case .failed: fetch.answer.open(.failure(Refused()))
        case .cancelled: model.cancelSync()
        }
        try await waitUntil("the end of the fetch (\(how))") { model.syncingConnectionID == nil }
        model.errorMessage = nil
    }

    /// Every way to start a fetch does nothing but say why.
    private func checkNoFetchStarts(_ what: String, line: UInt = #line) async throws {
        let before = fetches.count
        let c = try login
        let account = try XCTUnwrap(model.allAccounts.first { $0.connectionId == c.id && !$0.isArchived })
        let ways: [(String, () -> Void)] = [
            ("all", { self.model.requestSyncAll() }),
            ("login", { self.model.requestSync(c) }),
            ("account", { self.model.requestSyncAccount(account) }),
            ("statements", { self.model.fetchStatements(for: account) }),
            ("Postbox", { self.model.fetchComdirectPostbox(c) }),
            ("PIN sheet", { self.model.pendingLogin = PendingLogin(connection: c); self.model.startSync(c, secret: "1") }),
            ("browser", { self.model.webLoginConnection = c }),
            ("browser session", { self.model.applyBrowserSession(c, cookies: "a=b") }),
            ("Advanzia", {
                self.model.showAddBank = true  // a workflow that did get through is not started then
                self.model.demoActive = false
                self.model.startAdvanzia(c, by: .user)
                self.model.demoActive = true
                self.model.showAddBank = false
            }),
        ]
        for (way, start) in ways {
            model.toast = nil
            start()
            try await settle()
            XCTAssertEqual(model.toast, AppModel.skippedByOrder, "\(what), \(way)", line: line)
            XCTAssertTrue(model.syncingConnectionID == nil && model.syncRun == nil && model.webLoginConnection == nil
                          && model.pendingLogin == nil && model.advanziaWorkflow == nil && model.syncQueue.isEmpty
                          && model.statementsAccountID == nil && model.syncAccountID == nil && model.postboxConnectionID == nil,
                          "\(what), \(way)", line: line)
            model.webLoginConnection = nil; model.advanziaWorkflow = nil
        }
        XCTAssertEqual(fetches.count, before, what, line: line)
    }

    // MARK: a fetch during an order

    func testNoFetchStartsWhileAnOrderRunsOrEnds() async throws {
        let order = try await runOrder()
        try await checkNoFetchStarts("running")
        order.answer.open(.success(.needsChallenge(challenge: challenge(.code))))
        try await waitUntil("the TAN prompt") { model.activeChallenge != nil }
        try await checkNoFetchStarts("TAN")
        model.submitCode("111111")
        try await settle()
        XCTAssertEqual(order.codes, ["111111"], "control: the order's own TAN")
        model.cancelSync()
        XCTAssertTrue(model.orderEnding)
        try await checkNoFetchStarts("ending")
        order.cancelled.open(.cancelled)
        try await waitUntil("the end") { !model.orderEnding }
        _ = try await runFetch()
    }

    func testAFetchWorksAfterEveryEndOfAnOrder() async throws {
        for how in OrderEnd.allCases {
            try await end(try await runOrder(), how)
            try await end(try await runFetch(), .finished)
            model.transferUnknown = nil
        }
    }

    func testAFetchDuringThePolicyWaitOfAnOrderIsRefusedAndTheOrderStarts() async throws {
        fillTransfer()
        try holdPolicy()
        model.startTransfer()
        XCTAssertNotNil(model.waitingOrderStart)
        try await checkNoFetchStarts("waiting")
        try await releasePolicy()
        XCTAssertTrue(orders.count == 1 && fetches.isEmpty && model.activeTransfer === orders[0])
    }

    /// The timer's fetch says nothing and is not used up: the next tick after the order starts it.
    func testAScheduledFetchWaitsForTheOrder() async throws {
        let c = try login
        let now = Date(timeIntervalSince1970: 1_900_000_000)
        let key = AutoSync.attemptKey(c.id), old = AppDefaults.store.object(forKey: key)
        defer { AppDefaults.store.set(old, forKey: key) }
        AppDefaults.store.removeObject(forKey: key)
        for other in model.connections { _ = model.setSyncSchedule(other.id, AutoSync.never) }
        XCTAssertTrue(model.setConnectionPin(c.id, "12345") && model.setSyncSchedule(c.id, 1))
        for ending in [false, true] {
            let order = try await runOrder()
            if ending { model.cancelSync() }
            model.toast = nil
            model.demoActive = false  // the schedule is off in the demo; the sessions are scripted all the same
            model.autoSyncTick(now: now)
            try await settle()
            XCTAssertTrue(fetches.isEmpty && model.quietSyncConnectionID == nil && model.toast == nil, "ending: \(ending)")
            XCTAssertNil(AppDefaults.store.object(forKey: key), "not counted as an attempt")
            model.demoActive = true
            try await end(order, ending ? .cancelled : .finished)
        }
        model.demoActive = false
        let forms: [ReferenceWritableKeyPath<AppModel, Bool>] = [\.showTransferSheet, \.showBatchSheet, \.showStandingSheet, \.showCollectionSheet]
        model.showTransferSheet = false
        model.sidebarSelection = .directDebits
        for form in forms {
            model[keyPath: form] = true
            model.autoSyncTick(now: now)
            try await settle()
            XCTAssertTrue(fetches.isEmpty && AppDefaults.store.object(forKey: key) == nil, "behind \(form)")
            model[keyPath: form] = false
        }
        model.autoSyncTick(now: now)
        try await waitUntil("the scheduled fetch") { fetches.count == 1 }
        XCTAssertEqual(model.quietSyncConnectionID, c.id)
        model.demoActive = true
        fillTransfer()
        model.startTransfer()
        XCTAssertTrue(orders.count == 2 && model.orderRefusal == notSent)
    }

    // MARK: an order during a fetch

    func testAnOrderDuringAFetchStaysInItsFormAndWorksAfterEveryEnd() async throws {
        for how in FetchEnd.allCases {
            let before = orders.count
            let fetch = try await runFetch()
            fillTransfer()
            model.startTransfer()
            try await settle()
            XCTAssertEqual(orders.count, before, "nothing is sent (\(how))")
            XCTAssertEqual(model.orderRefusal, notSent)
            XCTAssertTrue(model.showTransferSheet && model.transferDraft.iban == iban && !model.transferBusy, "\(how)")
            model.showCollectionSheet = true  // left behind by a page that is gone
            XCTAssertNil(model.orderRefusal, "nobody clicked in this form")
            model.startTransfer()
            XCTAssertEqual(model.orderRefusal, notSent)
            model.showTransferSheet = false
            model.startOrder(errorIn: \.mandateError) { XCTFail("a collection starts") }
            XCTAssertEqual(model.orderRefusal, notSent)
            model.showCollectionSheet = false
            model.showTransferSheet = true
            model.startTransfer()
            XCTAssertNotNil(model.orderRefusal)
            try await end(fetch, how)
            XCTAssertNil(model.orderRefusal, "gone with the fetch")
            model.startTransfer()
            try await waitUntil("the order after the fetch (\(how))") { orders.count == before + 1 }
            XCTAssertNil(model.transferError)
            try await end(orders[before], .finished)
        }
    }

    func testAnOrderDuringThePolicyWaitOfAFetchIsRefusedAndTheFetchStarts() async throws {
        for all in [false, true] {
            try holdPolicy()
            let before = fetches.count
            if all { model.requestSyncAll() } else { model.requestSync(try login) }
            fillTransfer()
            model.startTransfer()
            XCTAssertTrue(model.waitingOrderStart == nil && !model.transferBusy && model.orderRefusal == notSent)
            model.showTransferSheet = false
            try await releasePolicy()
            XCTAssertTrue(orders.isEmpty && fetches.count == before + 1, "all: \(all)")
            if !all { try await end(fetches[before], .finished) }
        }
    }

    /// File 1 of a collection went out, file 2 was cancelled: the click during a fetch says nothing about file 1 and
    /// leaves the warning about it in the form, however often it is made.
    func testAClickDuringAFetchKeepsTheWarningInTheForm() async throws {
        _ = await model.reloadMandates()
        model.openCollection()
        let due = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: 5, to: Date()))
        model.buildCollection(dueDate: due)
        try await waitUntil("the files") { !model.collectionFiles.isEmpty }
        XCTAssertGreaterThan(model.collectionFiles.count, 1, "control: a second file follows")
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await waitUntil("file 1") { orders.count == 1 }
        orders[0].answer.open(.success(.finished(outcome: TransferOutcome(instant: false, endToEndId: "GC1", recordError: nil))))
        try await waitUntil("file 2") { orders.count == 2 }
        try await end(orders[1], .cancelled)
        let warning = try XCTUnwrap(model.mandateError)
        XCTAssertFalse(warning.isEmpty)
        let fetch = try await runFetch()
        for _ in 0..<2 {
            model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
            XCTAssertTrue(model.mandateError == warning && model.orderRefusal == notSent)
        }
        try await end(fetch, .finished)
        XCTAssertEqual(orders.count, 2)
        model.showCollectionSheet = false
    }

    /// An earlier transfer may have gone out and nobody has read it: the click during a fetch does not use that notice up.
    func testAClickDuringAFetchLeavesTheUnreadNotice() async throws {
        let order = try await runOrder()
        model.cancelSync()
        order.cancelled.open(.cancellationUnknown(reason: "Ausgang unklar"))
        try await waitUntil("the notice") { model.transferCancelNotice != nil }
        let notice = try XCTUnwrap(model.transferCancelNotice?.formMessage)
        let fetch = try await runFetch()
        fillTransfer()
        model.transferError = "Hinweis"
        model.startTransfer()
        XCTAssertTrue(model.transferError == "Hinweis" && model.orderRefusal == notSent)
        XCTAssertNotNil(model.transferCancelNotice)
        try await end(fetch, .finished)
        model.startTransfer()
        XCTAssertTrue(orders.count == 1 && model.transferError == notice && model.transferCancelNotice == nil)
    }

    /// Whatever sets the fetch going during the wait: the order asks again when it really starts.
    func testAnOrderAsksAgainAfterItsPolicyWait() async throws {
        fillTransfer()
        try holdPolicy()
        model.startTransfer()
        model.syncingConnectionID = try login.id
        try await releasePolicy()
        XCTAssertTrue(orders.isEmpty && model.orderRefusal != nil && !model.transferBusy && model.waitingOrderStart == nil)
        model.syncingConnectionID = nil
        model.startTransfer()
        try await waitUntil("the order") { orders.count == 1 }
    }

    /// The same for the fetch.
    func testAFetchAsksAgainAfterItsPolicyWait() async throws {
        try holdPolicy()
        model.requestSyncAll()
        model.orderEnding = true
        try await releasePolicy()
        XCTAssertTrue(fetches.isEmpty && model.syncRun == nil && model.toast == AppModel.skippedByOrder)
        model.orderEnding = false
        XCTAssertFalse(model.fetchUsesBankDialog)
    }

    /// The demo's own sessions (not scripted) exclude each other too, and both still work.
    func testTheDemoFetchAndTheDemoOrderExcludeEachOther() async throws {
        model.useVault(Vault(unsafeFromHandle: try XCTUnwrap(model.vault).uniffiCloneHandle()), demo: true)
        try await waitUntil("the accounts") { model.accountsLoaded && !model.transferAccounts.isEmpty }
        model.requestSync(try login)
        XCTAssertNotNil(model.syncingConnectionID)
        fillTransfer()
        model.startTransfer()
        XCTAssertTrue(model.activeTransfer == nil && model.orderRefusal != nil)
        model.cancelSync()
        model.startTransfer()
        XCTAssertTrue(model.activeTransfer != nil && model.orderRefusal == nil)
        model.requestSync(try login)
        XCTAssertNil(model.syncingConnectionID)
        model.cancelSync()
        try await waitUntil("the end of the order") { !model.orderEnding }
        model.requestSync(try login)
        XCTAssertNotNil(model.syncingConnectionID)
    }

    // MARK: "Alle abrufen"

    func testARunKeepsOrdersOutUntilItsEnd() async throws {
        model.requestSyncAll()
        let total = try XCTUnwrap(model.syncRun).total
        XCTAssertGreaterThan(total, 1)
        fillTransfer()
        for i in 0..<total {
            try await waitUntil("login \(i)") { fetches.count == i + 1 }
            model.startTransfer()
            XCTAssertTrue(orders.isEmpty && model.orderRefusal != nil)
            fetches[i].answer.open(.success(.finished(summary: summary)))
        }
        try await waitUntil("the end of the run") { !model.syncRunActive }
        XCTAssertEqual(model.syncRun?.doneCount, total)
        model.startTransfer()
        try await waitUntil("the order") { orders.count == 1 }
    }

    /// Nothing is at the bank while the run waits for a PIN; it still has the dialog.
    func testARunThatWaitsForAPINKeepsOrdersOut() async throws {
        model.demoActive = false  // the demo asks for no PIN; nothing gets past the prompt
        model.requestSyncAll()
        model.demoActive = true
        XCTAssertTrue(model.pendingLogin != nil && model.syncRunActive && model.syncingConnectionID == nil && model.fetchesStarting.isEmpty)
        fillTransfer()
        model.startTransfer()
        try await settle()
        XCTAssertTrue(orders.isEmpty && model.orderRefusal == notSent)
        model.cancelAllSync()
        model.startTransfer()
        try await waitUntil("the order after the run") { orders.count == 1 }
    }

    /// Its window could not show over the form, and the form could not be approved during the run.
    func testARunDoesNotStartBehindAnOrderForm() async throws {
        let forms: [ReferenceWritableKeyPath<AppModel, Bool>] = [\.showTransferSheet, \.showBatchSheet, \.showStandingSheet]
        for form in forms {
            for duringTheWait in [false, true] {
                model.toast = nil
                if duringTheWait { try holdPolicy() } else { model[keyPath: form] = true }
                model.requestSyncAll()
                if duringTheWait {
                    XCTAssertNil(model.toast)
                    model[keyPath: form] = true
                    try await releasePolicy()
                }
                try await settle()
                XCTAssertTrue(fetches.isEmpty && model.syncRun == nil && !model.fetchUsesBankDialog, "\(form) \(duringTheWait)")
                XCTAssertEqual(model.toast, String(localized: "Kein Abruf, solange ein Auftragsformular offen ist. Bitte danach erneut abrufen."))
                model[keyPath: form] = false
            }
        }
        model.showCollectionSheet = true
        model.sidebarSelection = .directDebits
        model.requestSyncAll()
        XCTAssertTrue(model.syncRun == nil && !model.fetchUsesBankDialog, "the form of a collection")
        model.sidebarSelection = .allAccounts  // it waits on its page
        model.requestSyncAll()
        try await waitUntil("the run") { fetches.count == 1 }
        model.showCollectionSheet = false
    }

    /// "Status erneut prüfen" of an earlier order during a run: the rest is named as left out and can be retried.
    func testARunThatMeetsAnOrderEndsWithAReason() async throws {
        model.requestSyncAll()
        let total = try XCTUnwrap(model.syncRun).total
        try await waitUntil("the first login") { fetches.count == 1 }
        model.orderEnding = true
        fetches[0].answer.open(.success(.finished(summary: summary)))
        try await waitUntil("the end of the run") { !model.syncRunActive }
        XCTAssertTrue(fetches.count == 1 && model.syncRun?.doneCount == 1 && model.syncRun?.skippedCount == total - 1)
        model.orderEnding = false
        let left = try XCTUnwrap(model.syncRun?.entries.first { $0.status == .skipped(reason: AppModel.skippedByOrder) })
        XCTAssertTrue(AppModel.retryableSkip(AppModel.skippedByOrder))
        model.retryInSyncRun(left.connectionID)
        try await waitUntil("the retry") { fetches.count == 2 }
    }

    // MARK: „Abruf unterbrechen“

    /// Longer than the repeat takes once it may start.
    private func noRepeat(_ what: String, fetches count: Int, line: UInt = #line) async throws {
        try await Task.sleep(for: .milliseconds(900))
        XCTAssertEqual(fetches.count, count, what, line: line)
    }
    /// The form refuses its order and the button is pressed; `closed`: until the bank dialog has ended.
    private func refuseAndPause(closed: Bool = true, line: UInt = #line) async throws {
        fillTransfer()
        model.startTransfer()
        XCTAssertTrue(model.orderRefusal != nil && model.canPauseFetch, line: line)
        model.pauseFetch()
        if closed { try await waitUntil("the end of the bank dialog") { !model.fetchUsesBankDialog } }
    }
    private func closeForm() {
        model.showTransferSheet = false
        model.toast = nil
    }

    func testAnOrderWaitsForTheEndOfTheStoppedFetchWhichIsRepeatedOnce() async throws {
        let fetch = try await runFetch()
        let closing = Gate<Void>()
        fetch.closing = closing
        try await refuseAndPause(closed: false)
        try await settle()
        XCTAssertEqual(fetch.cancels, 1)
        XCTAssertTrue(model.fetchUsesBankDialog && !model.canPauseFetch, "its bank dialog still closes")
        XCTAssertEqual(model.orderRefusal, stopping, "offers and promises nothing")
        model.pauseFetch()
        model.startTransfer()
        XCTAssertTrue(orders.isEmpty && model.orderRefusal == stopping)
        closing.open(())
        try await waitUntil("the end of the message") { model.orderRefusal == nil }
        model.pauseFetch()
        try await settle()
        XCTAssertTrue(fetch.cancels == 1 && orders.isEmpty, "the button sends nothing")
        XCTAssertTrue(model.showTransferSheet && model.transferDraft.iban == iban)
        try await noRepeat("behind the form", fetches: 1)
        model.startTransfer()
        try await waitUntil("the order") { orders.count == 1 }
        try await noRepeat("beside the order", fetches: 1)
        try await end(orders[0], .finished)
        try await noRepeat("before the notice was shown", fetches: 1)
        model.toast = nil
        try await waitUntil("the repeat") { fetches.count == 2 }
        XCTAssertEqual(fetches[1].login, fetch.login)
        try await end(fetches[1], .finished)
        model.toast = nil
        try await noRepeat("again", fetches: 2)
    }

    /// Whatever became of the order has to be read first.
    func testTheRepeatWaitsForTheOutcomeOfTheOrder() async throws {
        let read: [(OrderEnd, () -> Void)] = [
            (.failed, { self.model.showTransferSheet = false }), (.cancelled, { self.model.showTransferSheet = false }),
            (.unclear, { self.model.transferUnknown = nil }),
        ]
        for (how, close) in read {
            let before = fetches.count, sent = orders.count
            _ = try await runFetch()
            try await refuseAndPause()
            model.startTransfer()
            try await waitUntil("the order") { orders.count == sent + 1 }
            try await end(orders[sent], how)
            model.toast = nil
            try await noRepeat("\(how) is unread", fetches: before + 1)
            close()
            try await waitUntil("the repeat (\(how))") { fetches.count == before + 2 }
            try await end(fetches[before + 1], .finished)
            model.toast = nil
        }
        // a cancel the bank did not confirm, and an alert
        for alert in [false, true] {
            let before = fetches.count
            _ = try await runFetch()
            try await refuseAndPause()
            if alert { model.showError("Titel", "Text") } else {
                model.transferCancelNotice = UnconfirmedTransferCancel(session: nil, outcome: .cancellationUnknown(reason: ""), reference: nil)
            }
            closeForm()
            try await noRepeat("alert: \(alert)", fetches: before + 1)
            model.errorMessage = nil; model.transferCancelNotice = nil
            try await waitUntil("the repeat") { fetches.count == before + 2 }
            try await end(fetches[before + 1], .finished)
            model.toast = nil
        }
    }

    /// The click waits for the banking policy when the repeat asks, and the user goes back.
    func testTheRepeatNoticesThatAWaitingClickEndsWithoutAnOrder() async throws {
        _ = try await runFetch()
        try await refuseAndPause()
        try holdPolicy()
        model.startTransfer()
        XCTAssertNotNil(model.waitingOrderStart, "control")
        try await noRepeat("the click waits", fetches: 1)
        model.cancelOrderStart()
        closeForm()
        try await releasePolicy()
        try await waitUntil("the repeat") { fetches.count == 2 }
        XCTAssertTrue(orders.isEmpty)
    }

    /// Told only in the form, which waits on its page: a fetch covers nothing there and takes nothing away.
    func testTheRepeatLeavesAnUnclearCollectionInItsForm() async throws {
        _ = await model.reloadMandates()
        model.sidebarSelection = .directDebits
        model.openCollection()
        let due = try XCTUnwrap(Calendar.current.date(byAdding: .day, value: 5, to: Date()))
        model.buildCollection(dueDate: due)
        try await waitUntil("the files") { !model.collectionFiles.isEmpty }
        _ = try await runFetch()
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        XCTAssertEqual(model.orderRefusal, notSent)
        model.pauseFetch()
        try await waitUntil("the end of the bank dialog") { !model.fetchUsesBankDialog }
        model.submitCollection(dueDate: due, b2bConfirmed: true, pin: "")
        try await waitUntil("the order") { orders.count == 1 }
        model.sidebarSelection = .allAccounts
        try await end(orders[0], .unclear)
        let warning = try XCTUnwrap(model.mandateError), files = model.collectionFiles.count
        model.toast = nil
        try await waitUntil("the repeat") { fetches.count == 2 }
        try await end(fetches[1], .finished)
        try await settle()
        model.sidebarSelection = .directDebits
        XCTAssertTrue(model.showsOrderSheet && model.mandateError == warning && model.collectionFiles.count == files)
        model.showCollectionSheet = false
    }

    #if os(macOS)
    /// „Bank hinzufügen“, a rule, a split …: a PIN or TAN prompt would wait unseen behind it.
    func testTheRepeatWaitsForAnyOtherSheet() async throws {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled],
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: SheetHost(model: model).frame(width: 400, height: 300))
        window.makeKeyAndOrderFront(nil)
        defer { window.close() }
        let sheets: [ReferenceWritableKeyPath<AppModel, Bool>] = [\.showAddBank, \.showRecurringSheet]
        for sheet in sheets {
            let before = fetches.count
            _ = try await runFetch()
            try await refuseAndPause()
            model[keyPath: sheet] = true
            try await waitUntil("the sheet") { window.attachedSheet != nil }
            closeForm()
            try await noRepeat("behind \(sheet)", fetches: before + 1)
            model[keyPath: sheet] = false
            try await waitUntil("the repeat") { fetches.count == before + 2 }
            XCTAssertNil(window.attachedSheet)
            try await end(fetches[before + 1], .finished)
            model.toast = nil
        }
    }
    private struct SheetHost: View {
        @Bindable var model: AppModel
        var body: some View {
            Color.clear
                .capturableSheet(isPresented: $model.showAddBank) { Color.clear.frame(width: 100, height: 100) }
                .capturableSheet(isPresented: $model.showRecurringSheet) { Color.clear.frame(width: 100, height: 100) }
        }
    }
    #endif

    func testTheRepeatKeepsToTheAccount() async throws {
        let account = try XCTUnwrap(model.allAccounts.first { $0.connectionId == (try? login.id) && !$0.isArchived })
        model.requestSyncAccount(account)
        try await waitUntil("the fetch") { fetches.count == 1 }
        try await refuseAndPause()
        closeForm()
        try await waitUntil("the repeat") { fetches.count == 2 }
        XCTAssertEqual(fetches.map(\.account), [account.id, account.id])
    }

    /// Only the rest of a run; its window is away meanwhile, or it would take the order's TAN prompt.
    func testTheRestOfARunIsRepeated() async throws {
        for storedAfterAll in [false, true] {
            let before = fetches.count
            model.requestSyncAll()
            let logins = try XCTUnwrap(model.syncRun).entries.map(\.connectionID)
            XCTAssertGreaterThan(logins.count, 2, "control")
            try await waitUntil("the first login") { fetches.count == before + 1 }
            fetches[before].answer.open(.success(.finished(summary: summary)))
            try await waitUntil("the second login") { fetches.count == before + 2 }
            if storedAfterAll { fetches[before + 1].kept = summary }
            try await refuseAndPause()
            XCTAssertTrue(model.syncRun == nil && model.syncQueue.isEmpty)
            try await noRepeat("behind the form", fetches: before + 2)
            closeForm()
            let rest = Array(logins.dropFirst(storedAfterAll ? 2 : 1))
            for i in rest.indices {
                try await waitUntil("login \(i) of the rest") { fetches.count == before + 3 + i }
                fetches[before + 2 + i].answer.open(.success(.finished(summary: summary)))
            }
            try await waitUntil("the end of the run") { model.syncRun?.isFinished == true }
            XCTAssertEqual(fetches[(before + 2)...].map(\.login), rest)
            XCTAssertEqual(model.syncRun?.doneCount, logins.count)
            model.closeSyncRun()
        }
    }

    /// The stopped run is the one of the press, also if somebody closes its window or retries in it while the bank
    /// dialog still closes.
    func testAStoppedRunSurvivesTheEndOfItsWindow() async throws {
        try await checkStoppedRun { _ in self.model.closeSyncRun() }
    }
    func testAStoppedRunIgnoresARetryInItsWindow() async throws {
        try await checkStoppedRun { self.model.retryInSyncRun($0) }
    }
    private func checkStoppedRun(_ press: (Int64) -> Void) async throws {
        model.requestSyncAll()
        let logins = try XCTUnwrap(model.syncRun).entries.map(\.connectionID)
        try await waitUntil("the first login") { fetches.count == 1 && model.activeSession != nil }
        let closing = Gate<Void>()
        fetches[0].closing = closing
        try await refuseAndPause(closed: false)
        try await settle()
        press(logins[0])
        closing.open(())
        try await waitUntil("the end of the bank dialog") { !model.fetchUsesBankDialog }
        try await noRepeat("behind the form", fetches: 1)
        closeForm()
        try await checkRepeats(logins, after: 1)
        XCTAssertEqual(model.syncRun?.doneCount, logins.count)
        model.closeSyncRun()
    }

    /// The last login of a run is just being stored: nothing is left to fetch. The window comes back with the result,
    /// and a login asked for outside the run waits until it is closed.
    func testARunThatIsCompleteAfterAllComesBackWithItsResult() async throws {
        let c = model.syncAllConnections()
        model.syncRun = SyncRun(logins: [(c[0].id, c[0].displayName)], vaultRevision: model.vaultRevision)
        model.requestSync(c[0])
        try await waitUntil("the login") { fetches.count == 1 && model.activeSession != nil }
        fetches[0].kept = summary
        try holdPolicy()
        model.fetchesStarting.append((UUID(), RequestedFetch(login: c[1].id, targets: SyncTargets(), vaultRevision: model.vaultRevision)))
        try await refuseAndPause()
        XCTAssertNil(model.syncRun)
        try await releasePolicy()
        closeForm()
        try await waitUntil("the window") { model.syncRun?.doneCount == 1 }
        try await noRepeat("the window is open", fetches: 1)
        model.closeSyncRun()
        try await checkRepeats([c[1].id], after: 1)
    }

    /// A login of a run that is stored after all: its account selection would come up over the order's form.
    func testTheAccountSelectionOfAStoppedRunWaitsForItsWindow() async throws {
        BankVault.unchosen = try login.id
        defer { BankVault.unchosen = nil }
        model.requestSyncAll()
        try await waitUntil("the run") { fetches.count == 1 && model.activeSession != nil }
        fetches[0].kept = summary
        try await refuseAndPause()
        try await settle()
        XCTAssertNil(model.accountSelectionConnection, "the form is open")
        closeForm()
        try await waitUntil("the rest of the run") { fetches.count == 2 && model.activeSession != nil }
        model.cancelAllSync()
        try await waitUntil("its end") { !model.fetchUsesBankDialog }
        model.closeSyncRun()
        try await waitUntil("the account selection") { model.accountSelectionConnection != nil }
        model.accountSelectionConnection = nil
    }

    /// A single fetch goes on while a login of a finished run is retried in its window. Both are repeated, also if the
    /// run had fetched the single one before.
    func testAFetchBesideARetriedRunIsRepeatedToo() async throws { try await checkFetchBesideARetriedRun(inRun: false) }
    func testAFetchOfALoginTheRunHadFetchedIsRepeatedToo() async throws { try await checkFetchBesideARetriedRun(inRun: true) }
    private func checkFetchBesideARetriedRun(inRun: Bool) async throws {
        let c = model.syncAllConnections()
        var run = SyncRun(logins: c.prefix(inRun ? 2 : 1).map { ($0.id, $0.displayName) }, vaultRevision: model.vaultRevision)
        run.fail(c[0].id, message: "x")
        run.finish(c[1].id, imported: 0, detail: nil)
        model.syncRun = run
        model.requestSync(c[1], targets: SyncTargets())
        try await waitUntil("the single one") { fetches.count == 1 && model.activeSession != nil }
        model.retryInSyncRun(c[0].id)
        XCTAssertTrue(model.syncRunActive && model.syncingConnectionID == c[1].id, "control")
        try await refuseAndPause()
        closeForm()
        try await waitUntil("the run") { fetches.count == 2 && model.activeSession === fetches[1] }
        XCTAssertEqual(fetches[1].login, c[0].id)
        try await end(fetches[1], .finished)
        try await waitUntil("the end of the run") { model.syncRun?.isFinished == true }
        model.closeSyncRun()
        try await checkRepeats([c[1].id], after: 2)
    }

    /// The statements of an account run alone while its login is retried in the window: the run brings the login only.
    func testStatementsBesideARetryOfTheirLoginAreRepeatedToo() async throws {
        let c = try login
        let account = try XCTUnwrap(model.allAccounts.first { $0.connectionId == c.id && !$0.isArchived })
        var run = SyncRun(logins: [(c.id, c.displayName)], vaultRevision: model.vaultRevision)
        run.fail(c.id, message: "x")
        model.syncRun = run
        model.fetchStatements(for: account)
        try await waitUntil("the statements") { fetches.count == 1 && model.activeSession != nil }
        model.retryInSyncRun(c.id)
        XCTAssertTrue(model.syncRun?.isOpen(c.id) == true && model.statementsAccountID == account.id, "control")
        try await refuseAndPause()
        XCTAssertEqual(model.stoppedFetch?.starts.map(\.targets.statementsAccountID), [account.id])
        closeForm()
        try await waitUntil("the run") { fetches.count == 2 && model.activeSession === fetches[1] }
        try await end(fetches[1], .finished)
        try await waitUntil("the end of the run") { model.syncRun?.isFinished == true }
        model.closeSyncRun()
        try await checkRepeats([nil], after: 2)  // the statements: of no whole login
    }

    /// A login of the run is asked for once more, waits for the policy and is skipped: it stays skipped.
    func testALoginSkippedInTheRunDoesNotComeBack() async throws {
        model.requestSyncAll()
        try await waitUntil("the first login") { fetches.count == 1 && model.activeSession != nil }
        let c = try XCTUnwrap(model.connections.first { $0.id == fetches[0].login })
        try holdPolicy()
        model.requestFullSync(c)
        XCTAssertTrue(model.fetchesStarting.contains { $0.fetch.login == c.id }, "control")
        model.skipCurrentSync()
        try await waitUntil("the skip") { model.syncingConnectionID == nil && model.syncRun?.isOpen(c.id) == false }
        try await refuseAndPause()
        XCTAssertEqual(model.stoppedFetch?.starts.count, 0)
        XCTAssertNotNil(model.stoppedFetch?.run)
        try await releasePolicy()
        model.cancelAllSync()
        closeForm()
    }

    /// A login the user adds to the repeated run drops what else was stopped, like every fetch by hand. One the run has
    /// fetched already is not added, so its own stopped fetch still comes.
    func testAFetchByHandIntoTheRepeatedRunDropsTheRest() async throws { try await checkFetchByHandIntoTheRun(taken: true) }
    func testAFetchByHandTheRunDoesNotTakeDropsNothing() async throws { try await checkFetchByHandIntoTheRun(taken: false) }
    private func checkFetchByHandIntoTheRun(taken: Bool) async throws {
        let c = model.syncAllConnections()
        XCTAssertGreaterThan(c.count, 2, "control")
        var run = SyncRun(logins: c.prefix(2).map { ($0.id, $0.displayName) }, vaultRevision: model.vaultRevision)
        run.fail(c[0].id, message: "x")
        run.finish(c[1].id, imported: 0, detail: nil)
        model.syncRun = run
        model.requestSync(c[1], targets: SyncTargets())
        try await waitUntil("the single one") { fetches.count == 1 && model.activeSession != nil }
        model.retryInSyncRun(c[0].id)
        try await refuseAndPause()
        closeForm()
        try await waitUntil("the run") { fetches.count == 2 && model.activeSession === fetches[1] }
        XCTAssertEqual(model.stoppedFetch?.starts.map(\.login), [c[1].id], "control")
        let clicked = c[taken ? 2 : 1].id
        model.requestSync(taken ? c[2] : c[1], targets: SyncTargets())
        XCTAssertEqual(model.syncRun?.isOpen(clicked), taken)
        XCTAssertEqual(model.stoppedFetch == nil, taken)
        fetches[1].answer.open(.success(.finished(summary: summary)))
        if taken {
            try await waitUntil("the added one") { fetches.count == 3 && model.activeSession === fetches[2] }
            XCTAssertEqual(fetches[2].login, clicked)
            try await end(fetches[2], .finished)
        }
        try await waitUntil("the end of the run") { model.syncRun?.isFinished == true }
        model.closeSyncRun()
        model.toast = nil
        if taken { try await noRepeat("by hand", fetches: 3) } else { try await checkRepeats([clicked], after: 2) }
    }

    /// "Alle abrufen" waits for the policy while another vault is opened: that one's logins were not asked for.
    func testARunWaitingForThePolicyDoesNotBeginInAnotherVault() async throws {
        for swaps in [true, false] {
            try holdPolicy()
            model.requestSyncAll()
            XCTAssertEqual(model.fetchesStarting.count, 1, "control")
            if swaps {
                try swapVault()
                try await waitUntil("the accounts") { model.accountsLoaded && !model.transferAccounts.isEmpty }
            }
            try await releasePolicy()
            if swaps {
                try await noRepeat("another vault", fetches: 0)
                XCTAssertTrue(model.syncRun == nil && model.fetchesStarting.isEmpty)
            } else {
                try await waitUntil("control: the same vault") { fetches.count == 1 && model.syncRunActive }
            }
        }
        model.cancelAllSync()
        try await settle()
    }

    /// Two of Advanzia's flows at once: the second would end the first. The others share the queue.
    func testFetchesWithAStartOfTheirOwnComeBackAlone() {
        var stopped = StoppedFetch(vaultRevision: 1)
        for login in 1...5 as ClosedRange<Int64> {
            var fetch = RequestedFetch(login: login, targets: SyncTargets(), vaultRevision: 1)
            if login != 3 && login != 4 { fetch.start = {} }
            stopped.add(fetch)
        }
        var rounds: [[Int64?]] = []
        while !stopped.starts.isEmpty { rounds.append(stopped.takeNext().map(\.login)) }
        let expected: [[Int64?]] = [[1], [2], [3, 4], [5]]
        XCTAssertEqual(rounds, expected)
    }

    func testAFetchThatWasStoredAfterAllIsNotRepeated() async throws {
        try await runFetch().kept = summary
        try await refuseAndPause()
        closeForm()
        try await noRepeat("stored", fetches: 1)
        XCTAssertNil(model.stoppedFetch)
    }

    /// Nothing is at the bank yet: the run waits for a PIN, or a fetch for the banking policy.
    func testAFetchThatHasNotBegunIsStoppedAndRepeated() async throws {
        model.demoActive = false
        model.requestSyncAll()
        model.demoActive = true
        XCTAssertNotNil(model.pendingLogin, "control")
        try await refuseAndPause()
        XCTAssertTrue(model.pendingLogin == nil && model.syncRun == nil)
        closeForm()
        try await waitUntil("the run") { fetches.count == 1 && model.syncRunActive }
        model.cancelAllSync()
        try await waitUntil("its end") { !model.fetchUsesBankDialog }
        model.closeSyncRun()
        for all in [false, true] {
            let before = fetches.count
            try holdPolicy()
            if all { model.requestSyncAll() } else { model.requestSync(try login) }
            try await refuseAndPause()
            try await releasePolicy()
            try await noRepeat("all: \(all)", fetches: before)
            closeForm()
            try await waitUntil("the fetch (all: \(all))") { fetches.count == before + 1 }
            XCTAssertEqual(model.syncRunActive, all)
            if !all { try await end(fetches[before], .finished) }
        }
    }

    /// "Kontoauszüge abrufen", stopped while it waits for the banking policy: a fetch without targets of its own gets the
    /// whole login, unless a prompt is open that was asked for the statements.
    func testStatementsStoppedBeforeTheyBeganLeaveNothingToTheNextFetch() async throws {
        let c = try login
        let account = try XCTUnwrap(model.allAccounts.first { $0.connectionId == c.id && !$0.isArchived })
        try holdPolicy()
        model.fetchStatements(for: account)
        XCTAssertEqual(model.statementsAccountID, account.id, "control")
        try await refuseAndPause()
        try await releasePolicy()
        XCTAssertNil(model.statementsAccountID)
        model.requestSync(c, by: .app)
        try await waitUntil("the whole login") { fetches.count == 1 }
        XCTAssertEqual(fetches[0].login, c.id)
        try await end(fetches[0], .finished)
        closeForm()
        try await waitUntil("the statements") { fetches.count == 2 }
        XCTAssertTrue(fetches[1].login == nil && model.statementsAccountID == account.id)
        try await end(fetches[1], .finished)
        model.toast = nil

        model.statementsAccountID = account.id
        model.pendingLogin = PendingLogin(connection: c)
        try holdPolicy()
        model.requestFullSync(model.syncAllConnections()[1])
        try await refuseAndPause()
        try await releasePolicy()
        XCTAssertEqual(model.statementsAccountID, account.id, "the open prompt needs it")
    }

    #if os(macOS)
    /// "Ausgewähltes Konto abrufen" is stopped while it waits for the banking policy, and another account is selected.
    func testTheStoppedSelectedAccountIsFetchedAlsoAfterAnotherSelection() async throws {
        var asked: Account?
        for a in model.allAccounts where asked == nil && a.connectionId != nil {
            model.sidebarSelection = .account(a.id)
            await model.selectedAccountEligibilityTask?.value
            asked = model.selectedAccountForSync
        }
        let account = try XCTUnwrap(asked)
        XCTAssertTrue(model.setConnectionPin(try XCTUnwrap(account.connectionId), "12345"))
        for closesEarly in [false, true] {
            let before = fetches.count
            model.sidebarSelection = .account(account.id)
            await model.selectedAccountEligibilityTask?.value
            try holdPolicy()
            model.requestSelectedAccountSync()
            try await refuseAndPause()
            model.sidebarSelection = .allAccounts
            if closesEarly {  // the repeat asks while the policy is still being downloaded
                closeForm()
                try await waitUntil("the repeat asks") { model.stoppedFetch == nil && !model.fetchesStarting.isEmpty }
            }
            try await releasePolicy()
            if !closesEarly {
                try await noRepeat("the form is open", fetches: before)
                closeForm()
            }
            try await waitUntil("the fetch (early: \(closesEarly))") { fetches.count == before + 1 }
            XCTAssertEqual(fetches[before].account, account.id, "early: \(closesEarly)")
            try await end(fetches[before], .finished)
            model.toast = nil
        }
    }
    #endif

    /// The fetch of the old vault is stored after all. Its login has the same number here, where it was asked for since.
    func testAStoredFetchOfAnotherVaultLeavesTheOneAskedForHere() async throws {
        let old = try await runFetch()
        try await waitUntil("its session") { model.activeSession === old }
        old.kept = summary
        try swapVault()
        try await waitUntil("the accounts") { model.accountsLoaded && !model.transferAccounts.isEmpty }
        try holdPolicy()
        model.requestSync(try login)
        try await refuseAndPause()
        try await releasePolicy()
        closeForm()
        try await waitUntil("the fetch of this vault") { fetches.count == 2 }
        XCTAssertEqual(fetches[1].login, old.login)
    }

    /// Asked for or begun in another vault, stopped in this one: the same id names another login here.
    func testAFetchOfAnotherVaultIsNotRepeatedHere() async throws {
        let c = try login
        let asks: [(String, Bool, () -> Void)] = [
            ("login", false, { self.model.requestSync(c) }), ("all", false, { self.model.requestSyncAll() }),
            ("begun", true, { self.model.requestSync(c) }),
        ]
        for (what, begun, ask) in asks {
            let before = fetches.count
            if !begun { try holdPolicy() }
            ask()
            if begun { try await waitUntil("the fetch") { fetches.count == before + 1 && model.activeSession != nil } }
            try swapVault()
            try await waitUntil("the accounts") { model.accountsLoaded && !model.transferAccounts.isEmpty }
            XCTAssertTrue(model.connections.contains { $0.id == c.id }, "control: the id exists here too")
            try await refuseAndPause()
            if !begun { try await releasePolicy() }
            XCTAssertNil(model.stoppedFetch, what)
            closeForm()
            try await noRepeat(what, fetches: before + (begun ? 1 : 0))
        }
    }

    /// "Alle abrufen" outlives a swap of the vault. Stopped afterwards, at the login it was fetching or at the next one,
    /// it does not go on with the logins that have the same numbers here, nor does its window stay for the order's TAN.
    func testARunOfAnotherVaultIsNotRepeatedHere() async throws {
        for atTheNext in [false, true] {
            let before = fetches.count + (atTheNext ? 1 : 0)
            let first = fetches.count
            model.requestSyncAll()
            try await waitUntil("the first login") { fetches.count == first + 1 && model.activeSession === fetches[first] }
            try swapVault()
            try await waitUntil("the accounts") { model.accountsLoaded && !model.transferAccounts.isEmpty }
            XCTAssertTrue(model.syncRunActive, "control: the run goes on")
            if atTheNext {
                fetches[first].answer.open(.success(.finished(summary: summary)))
                try await waitUntil("the next login") { fetches.count == before + 1 && model.activeSession === fetches[before] }
            }
            try await refuseAndPause()
            XCTAssertTrue(model.stoppedFetch == nil && model.syncRun == nil, "at the next: \(atTheNext)")
            closeForm()
            try await noRepeat("at the next: \(atTheNext)", fetches: before + 1)
        }
    }

    /// One account is still being built when its whole login is asked for: each is what it was asked for when stopped.
    func testAWholeLoginAskedForAfterAnAccountOutlivesIt() async throws {
        let c = try login
        let account = try XCTUnwrap(model.allAccounts.first { $0.connectionId == c.id && !$0.isArchived })
        for stored in [true, false] {
            let before = fetches.count
            model.requestSyncAccount(account)
            model.requestFullSync(c)
            try await waitUntil("the account") { fetches.count == before + 1 && model.activeSession != nil }
            XCTAssertTrue(fetches[before].account == account.id && model.syncQueue.map(\.id) == [c.id], "control")
            if stored { fetches[before].kept = summary }
            try await refuseAndPause()
            closeForm()
            if !stored {
                try await waitUntil("the account again") { fetches.count == before + 2 }
                XCTAssertEqual(fetches[before + 1].account, account.id)
                fetches[before + 1].answer.open(.success(.finished(summary: summary)))  // the next one follows at once
            }
            let last = before + (stored ? 1 : 2)
            try await waitUntil("the whole login (stored: \(stored))") { fetches.count == last + 1 }
            XCTAssertEqual(fetches[last].login, c.id)
            try await end(fetches[last], .finished)
            model.toast = nil
            try await noRepeat("again", fetches: last + 1)
        }
    }

    func testTheRepeatIsDropped() async throws {
        let other = try XCTUnwrap(model.syncAllConnections().last), waiting = model.syncAllConnections()[1]
        let ways: [(String, () throws -> Void)] = [
            ("vault", { try self.swapVault() }),
            ("lock", {
                let vault = try XCTUnwrap(self.model.vault)
                self.model.releaseVaultState()
                self.model.useVault(vault, demo: true)
            }),
            ("deleted", { let id = try self.login.id; self.model.connections.removeAll { $0.id == id } }),
            ("cancel", { self.model.cancelAllSync() }),
            ("another fetch", { self.model.requestSync(other) }),
        ]
        for (what, drop) in ways {
            for closing in [false, true] {  // while the bank dialog still closes, or after it
                let before = fetches.count
                let all = model.connections
                let fetch = try await runFetch()
                let gate = Gate<Void>()
                if closing { fetch.closing = gate }
                if what != "deleted" { model.requestSync(waiting, targets: SyncTargets()) }
                try await refuseAndPause(closed: !closing)
                try await settle()
                try drop()
                // not "lock": it forgets the running fetch at once (`endBankDialogsForLock`), also without a pause
                XCTAssertTrue(model.fetchUsesBankDialog || !closing || what == "lock", "\(what): the bank dialog still closes")
                gate.open(())
                try await waitUntil("the end (\(what))") { model.syncingConnectionID != fetch.login || fetches.count > before + 1 }
                closeForm()
                let more = what == "another fetch" ? 1 : 0
                try await waitUntil(what) { fetches.count == before + 1 + more }
                if more == 1 { try await end(try XCTUnwrap(fetches.last), .finished) }
                model.toast = nil
                try await noRepeat("\(what), closing: \(closing)", fetches: before + 1 + more)
                XCTAssertNil(model.stoppedFetch)
                model.connections = all
                try await waitUntil("the accounts") { model.accountsLoaded && !model.transferAccounts.isEmpty }
            }
        }
    }

    // MARK: „Abruf unterbrechen“ with others waiting in the queue

    /// The next fetches in this order, each ended before the next one may come, and none after them.
    private func checkRepeats(_ logins: [Int64?], after before: Int, _ what: String = "", line: UInt = #line) async throws {
        for i in logins.indices {
            try await waitUntil("repeat \(i) \(what)") { fetches.count == before + 1 + i }
            try await settle()
            XCTAssertEqual(fetches.count, before + 1 + i, "one at a time \(what)", line: line)
            XCTAssertEqual(fetches[before + i].login, logins[i], "repeat \(i) \(what)", line: line)
            XCTAssertNil(model.toast, "the app says nothing of its own \(what)", line: line)
            fetches[before + i].answer.open(.success(.finished(summary: summary)))
            try await waitUntil("the end of repeat \(i) \(what)") { model.activeSession !== fetches[before + i] }
            model.toast = nil
        }
        try await noRepeat("again \(what)", fetches: before + logins.count, line: line)
        XCTAssertTrue(model.stoppedFetch == nil && model.syncQueue.isEmpty && !model.fetchUsesBankDialog, what, line: line)
    }

    /// Nobody in the queue starts while the bank dialog closes, behind the form, beside the order or before its outcome
    /// was read. Then all come back in their order, each for what it was asked for.
    func testThoseThatWaitArePausedTooAndComeBackInTheirOrder() async throws {
        let c = model.syncAllConnections()
        XCTAssertGreaterThan(c.count, 2, "control")
        let account = try XCTUnwrap(model.allAccounts.first { $0.connectionId == c[1].id && !$0.isArchived })
        for stored in [false, true] {
            let before = fetches.count, sent = orders.count
            let fetch = try await runFetch()
            model.requestFullSync(c[1])
            model.requestSync(c[1], targets: SyncTargets(statementsAccountID: account.id))
            model.requestFullSync(c[2])
            XCTAssertEqual(model.syncQueue.map(\.id), [c[1].id, c[1].id, c[2].id], "control")
            let closing = Gate<Void>()
            fetch.closing = closing
            if stored { fetch.kept = summary }
            try await refuseAndPause(closed: false)
            XCTAssertTrue(model.syncQueue.isEmpty)
            try await settle()
            model.startTransfer()
            XCTAssertTrue(orders.count == sent && fetches.count == before + 1, "the bank dialog still closes")
            closing.open(())
            try await waitUntil("the end of the bank dialog") { !model.fetchUsesBankDialog }
            try await noRepeat("behind the form", fetches: before + 1)
            model.startTransfer()
            try await waitUntil("the order") { orders.count == sent + 1 }
            try await noRepeat("beside the order", fetches: before + 1)
            try await end(orders[sent], .finished)
            try await noRepeat("before the notice was read", fetches: before + 1)
            model.toast = nil
            // the scripted statements name no login
            try await checkRepeats((stored ? [] : [c[0].id]) + [c[1].id, nil, c[2].id], after: before + 1, "stored: \(stored)")
        }
    }

    /// The fetch waits for its TAN: its prompt goes, the next TAN is the order's, and the bank is asked anew afterwards.
    func testPausingDuringATanQuestion() async throws {
        let c = model.syncAllConnections()
        let fetch = try await runFetch()
        model.requestFullSync(c[1])
        fetch.answer.open(.success(.needsChallenge(challenge: challenge(.code))))
        try await waitUntil("the TAN prompt") { model.activeChallenge != nil }
        try await refuseAndPause()
        XCTAssertTrue(model.activeChallenge == nil && fetch.cancels == 1)
        model.startTransfer()
        try await waitUntil("the order") { orders.count == 1 }
        orders[0].answer.open(.success(.needsChallenge(challenge: challenge(.code))))
        try await waitUntil("the order's TAN prompt") { model.activeChallenge != nil }
        model.submitCode("111111")
        try await settle()
        XCTAssertTrue(orders[0].codes == ["111111"] && fetch.codes.isEmpty)
        try await end(orders[0], .cancelled)
        closeForm()
        try await checkRepeats([c[0].id, c[1].id], after: 1)
    }

    /// The run waits for a PIN. A login it did not have joined it at its end and comes back with it.
    func testPausingDuringThePinPromptOfARunKeepsALoginAskedForMeanwhile() async throws {
        let extra = try XCTUnwrap(model.syncAllConnections().last)
        XCTAssertTrue(model.setSyncAllIncludes(extra.id, false))
        defer { _ = model.setSyncAllIncludes(extra.id, true) }
        model.demoActive = false
        model.requestSyncAll()
        model.demoActive = true
        let logins = try XCTUnwrap(model.syncRun).entries.map(\.connectionID)
        XCTAssertTrue(model.pendingLogin != nil && !logins.contains(extra.id), "control")
        model.requestFullSync(extra)
        try await refuseAndPause()
        XCTAssertTrue(model.pendingLogin == nil && model.syncRun == nil && model.syncQueue.isEmpty)
        closeForm()
        try await checkRepeats(logins + [extra.id], after: 0)
        XCTAssertEqual(model.syncRun?.doneCount, logins.count + 1, "in one window")
        model.closeSyncRun()
    }

    /// A single login asks for its PIN, which keeps no order back; another one waits for the banking policy. The prompt
    /// stays, and the other one comes after it.
    func testPausingLeavesThePinPromptOfASingleLogin() async throws {
        let c = model.syncAllConnections()
        model.pendingLogin = PendingLogin(connection: c[0])
        try holdPolicy()
        model.requestFullSync(c[1])
        try await refuseAndPause()
        try await releasePolicy()
        closeForm()
        try await noRepeat("the prompt is open", fetches: 0)
        XCTAssertEqual(model.pendingLogin?.connection.id, c[0].id)
        model.cancelPendingLogin()
        try await checkRepeats([c[1].id], after: 0)
    }

    /// "Abbrechen" ends one fetch and the next one comes; "Alle abbrechen" ends them all. Pressed while a stopped one
    /// still closes, even twice, it lets nothing start beside that.
    func testCancellingIsNotPausing() async throws {
        let c = model.syncAllConnections()
        _ = try await runFetch()
        model.requestFullSync(c[1])
        model.cancelSync()
        XCTAssertNil(model.stoppedFetch)
        model.toast = nil
        try await checkRepeats([c[1].id], after: 1, "after a cancel")

        let before = fetches.count
        let fetch = try await runFetch()
        let closing = Gate<Void>()
        fetch.closing = closing
        model.requestFullSync(c[1])
        try await refuseAndPause(closed: false)
        for _ in 0..<2 {
            model.cancelAllSync()
            try await settle()
            XCTAssertTrue(model.stoppedFetch == nil && model.fetchUsesBankDialog, "its bank dialog still closes")
            model.startTransfer()
            XCTAssertTrue(orders.isEmpty)
        }
        closing.open(())
        try await waitUntil("the end of the bank dialog") { !model.fetchUsesBankDialog }
        closeForm()
        try await noRepeat("after „Alle abbrechen“", fetches: before + 1)
    }

    func testADeletedLoginIsLeftOutOfTheRepeat() async throws {
        let c = model.syncAllConnections(), all = model.connections
        _ = try await runFetch()
        for login in [c[1], c[2]] { model.requestFullSync(login) }
        try await refuseAndPause()
        model.connections.removeAll { $0.id == c[1].id }
        closeForm()
        try await checkRepeats([c[0].id, c[2].id], after: 1)
        model.connections = all
    }

    /// Stopped again while the first one of the repeat waits for the banking policy and the others in the queue.
    func testASecondPauseKeepsTheOrder() async throws {
        let c = model.syncAllConnections()
        _ = try await runFetch()
        for login in [c[1], c[2]] { model.requestFullSync(login) }
        try await refuseAndPause()
        try holdPolicy()
        closeForm()
        try await waitUntil("the repeat asks") { !model.fetchesStarting.isEmpty }
        XCTAssertEqual(model.syncQueue.map(\.id), [c[1].id, c[2].id], "control")
        try await refuseAndPause()
        try await releasePolicy()
        try await noRepeat("behind the form", fetches: 1)
        closeForm()
        try await checkRepeats([c[0].id, c[1].id, c[2].id], after: 1)
    }

    /// "Alle abrufen" and then a login it leaves out, both stopped before they began: the run comes first and does not
    /// give way to that login.
    func testARunThatHasNotBegunComesBackBeforeALoginAskedForAfterIt() async throws {
        let extra = try XCTUnwrap(model.syncAllConnections().last)
        XCTAssertTrue(model.setSyncAllIncludes(extra.id, false))
        defer { _ = model.setSyncAllIncludes(extra.id, true) }
        let logins = model.syncAllConnections().map(\.id)
        try holdPolicy()
        model.requestSyncAll()
        model.requestFullSync(extra)
        try await refuseAndPause()
        try await releasePolicy()
        closeForm()
        for i in logins.indices {
            try await waitUntil("login \(i) of the run") { fetches.count == i + 1 }
            XCTAssertTrue(model.syncRunActive && fetches[i].login == logins[i])
            fetches[i].answer.open(.success(.finished(summary: summary)))
        }
        try await waitUntil("the end of the run") { model.syncRun?.isFinished == true }
        model.closeSyncRun()
        try await checkRepeats([extra.id], after: logins.count)
    }

    /// The rest of a run comes back as a run, not beside a bank dialog that a cancel left closing.
    func testTheRestOfARunWaitsForABankDialogThatCloses() async throws {
        model.requestSyncAll()
        let logins = try XCTUnwrap(model.syncRun).entries.map(\.connectionID)
        try await waitUntil("the first login") { fetches.count == 1 && model.activeSession != nil }
        try await refuseAndPause()
        model.fetchesEnding = 1
        closeForm()
        try await noRepeat("it still closes", fetches: 1)
        model.fetchesEnding = 0
        try await waitUntil("the run") { fetches.count == 2 }
        XCTAssertTrue(model.syncRunActive)
        try await checkRepeats(logins, after: 1)
        model.closeSyncRun()
    }

    /// "Abbrechen", "Alle abrufen" and then „Abruf unterbrechen“: the order waits for the cancelled one too, also if
    /// the run has not begun or its repeat is dropped.
    func testAnOrderWaitsForAnEarlierCancelledFetchToo() async throws {
        let ways: [(String, Bool, () -> Void)] = [
            ("run", true, {}), ("not begun", false, {}), ("cancelled", true, { self.model.cancelAllSync() }),
            ("another fetch", true, { self.model.requestFullSync(self.model.syncAllConnections()[1]) }),
        ]
        for (what, begun, then) in ways {
            let before = fetches.count, sent = orders.count
            let first = try await runFetch()
            let closing = Gate<Void>()
            first.closing = closing
            model.cancelSync()
            model.toast = nil
            if !begun { try holdPolicy() }
            model.requestSyncAll()
            if begun { try await waitUntil("the run") { fetches.count == before + 2 && model.activeSession != nil } }
            try await refuseAndPause(closed: false)
            try await settle()
            then()
            if !begun { try await releasePolicy() }
            try await settle()
            XCTAssertTrue(model.syncingConnectionID == nil && model.fetchesEnding == 1, "control: only the first one closes (\(what))")
            model.startTransfer()
            try await settle()
            XCTAssertEqual(orders.count, sent, what)
            XCTAssertTrue(model.orderRefusal == stopping && !model.canPauseFetch, what)
            closing.open(())
            if what == "another fetch" {
                try await waitUntil("that one") { fetches.count == before + 3 && model.activeSession != nil }
                try await end(fetches[before + 2], .finished)
            }
            try await waitUntil("the end of the bank dialogs (\(what))") { !model.fetchUsesBankDialog }
            model.startTransfer()
            try await waitUntil("the order (\(what))") { orders.count == sent + 1 }
            try await end(orders[sent], .finished)
            closeForm()
            if what == "run" || what == "not begun" {
                try await waitUntil("the repeat") { model.syncRunActive && model.activeSession != nil }
                model.cancelAllSync()
                try await waitUntil("its end") { !model.fetchUsesBankDialog }
                model.closeSyncRun()
            } else {
                try await noRepeat(what, fetches: before + (what == "cancelled" ? 2 : 3))
            }
            XCTAssertNil(model.stoppedFetch, what)
        }
    }

    /// A login outside a run that still waits for the banking policy when the run is stopped.
    func testALoginOutsideAStoppedRunIsNotLost() async throws {
        let c = model.syncAllConnections()
        try holdPolicy()
        model.requestFullSync(c[2])
        model.syncRun = SyncRun(logins: [c[0], c[1]].map { ($0.id, $0.displayName) }, vaultRevision: model.vaultRevision)
        try await refuseAndPause()
        try await releasePolicy()
        closeForm()
        for i in 0..<2 {
            try await waitUntil("login \(i) of the run") { fetches.count == i + 1 }
            XCTAssertEqual(fetches[i].login, c[i].id)
            fetches[i].answer.open(.success(.finished(summary: summary)))
        }
        try await waitUntil("the end of the run") { model.syncRun?.isFinished == true }
        model.closeSyncRun()
        try await checkRepeats([c[2].id], after: 2)
    }

    /// The app fetches the account of a new standing order, and a login just added: not what the user asked for.
    func testAFetchOfTheAppKeepsTheStoppedOne() async throws {
        let c = try login, other = try XCTUnwrap(model.syncAllConnections().last)
        let account = try XCTUnwrap(model.allAccounts.first { $0.connectionId == c.id && !$0.isArchived })
        XCTAssertTrue(c.id != other.id && model.setConnectionPin(c.id, "12345"))
        let second = model.syncAllConnections()[1].id
        for (standingOrder, all) in [(true, false), (true, true), (false, false)] {
            var before = fetches.count
            if all { model.requestSyncAll() } else { model.requestSync(other) }
            try await waitUntil("the fetch") { fetches.count == before + 1 }
            if all {  // that login is done, else its repeat brings the account
                XCTAssertEqual(fetches[before].login, c.id, "control")
                fetches[before].answer.open(.success(.finished(summary: summary)))
                before += 1
                try await waitUntil("the next login") { fetches.count == before + 1 && model.activeSession === fetches[before] }
            }
            try await refuseAndPause()
            closeForm()
            if standingOrder {
                model.demoActive = false  // the demo has no bank to ask
                acceptStandingOrder(for: account)
                model.demoActive = true
            } else {
                model.finishAddingPsd2Connection(c.id)
            }
            try await waitUntil("the app's own fetch") { fetches.count == before + 2 }
            XCTAssertTrue(standingOrder ? fetches[before + 1].account == account.id : fetches[before + 1].login == c.id)
            try await end(fetches[before + 1], .finished)
            model.toast = nil
            try await waitUntil("the repeat (standing order: \(standingOrder), all: \(all))") { fetches.count == before + 3 }
            XCTAssertEqual(fetches[before + 2].login, all ? second : other.id)
            XCTAssertEqual(model.syncRunActive, all)
            if all { model.cancelAllSync() } else { try await end(fetches[before + 2], .finished) }
            try await waitUntil("the end") { !model.fetchUsesBankDialog }
            model.closeSyncRun()
            model.toast = nil
        }
    }

    /// The app fetches a login just added, and that is stopped for a second order: the rest of the run and this login
    /// both come back, one after the other, and a cancel ends both.
    func testARunAndAFetchOfTheAppStoppedAfterItAreBothRepeated() async throws {
        let c = try login
        for cancelled in [false, true] {
            let before = fetches.count
            model.requestSyncAll()
            let logins = try XCTUnwrap(model.syncRun).entries.map(\.connectionID)
            try await waitUntil("the first login") { fetches.count == before + 1 }
            fetches[before].answer.open(.success(.finished(summary: summary)))
            try await waitUntil("the second login") { fetches.count == before + 2 }
            try await refuseAndPause()
            closeForm()
            model.finishAddingPsd2Connection(c.id)  // not in the rest of the run
            try await waitUntil("the app's own fetch") { fetches.count == before + 3 && model.activeSession != nil }
            try await refuseAndPause()
            closeForm()
            let rest = Array(logins.dropFirst())
            try await waitUntil("the run") { fetches.count == before + 4 && model.syncRunActive }
            if cancelled {
                model.cancelAllSync()
                try await waitUntil("the end of the run") { !model.fetchUsesBankDialog }
                model.closeSyncRun()
                model.toast = nil
                try await noRepeat("after a cancel", fetches: before + 4)
                XCTAssertNil(model.stoppedFetch)
                continue
            }
            for i in rest.indices {
                try await waitUntil("login \(i) of the rest") { fetches.count == before + 4 + i }
                fetches[before + 3 + i].answer.open(.success(.finished(summary: summary)))
            }
            try await waitUntil("the end of the run") { model.syncRun?.isFinished == true }
            XCTAssertEqual(fetches[(before + 3)...].map(\.login), rest)
            model.closeSyncRun()
            model.toast = nil
            try await waitUntil("the login just added") { fetches.count == before + 4 + rest.count }
            XCTAssertEqual(fetches.last?.login, c.id)
            try await end(try XCTUnwrap(fetches.last), .finished)
            model.toast = nil
            try await noRepeat("again", fetches: before + 4 + rest.count)
        }
    }

    /// The app fetches the account of a new standing order, and that is stopped for a second order, maybe while it is just
    /// being stored: the account of the same login the user asked for comes back all the same, once.
    func testAStoppedAccountOutlivesAFetchOfAnotherOneOfItsLogin() async throws {
        let live = model.connections.filter(model.supportsAccountSync).map { c in
            model.allAccounts.filter { $0.connectionId == c.id && !$0.isArchived }
        }
        let two = try XCTUnwrap(live.first { $0.count > 1 })
        let (asked, other) = (two[0], two[1])
        XCTAssertTrue(model.setConnectionPin(try XCTUnwrap(asked.connectionId), "12345"))
        for stored in [true, false] {
            let before = fetches.count
            model.requestSyncAccount(asked)
            try await waitUntil("the fetch") { fetches.count == before + 1 && model.activeSession != nil }
            try await refuseAndPause()
            closeForm()
            model.demoActive = false  // the demo has no bank to ask
            acceptStandingOrder(for: other)
            model.demoActive = true
            try await waitUntil("the app's own fetch") { fetches.count == before + 2 && model.activeSession != nil }
            if stored { fetches[before + 1].kept = summary }
            try await refuseAndPause()
            closeForm()
            let repeats: [Account] = stored ? [asked] : [asked, other]
            for i in repeats.indices {
                try await waitUntil("repeat \(i) (stored: \(stored))") { fetches.count == before + 3 + i }
                XCTAssertEqual(fetches[before + 2 + i].account, repeats[i].id, "stored: \(stored)")
                fetches[before + 2 + i].answer.open(.success(.finished(summary: summary)))  // the next one follows at once
            }
            try await waitUntil("the end") { model.syncingConnectionID == nil && model.syncQueue.isEmpty }
            model.toast = nil
            try await noRepeat("again", fetches: before + (stored ? 3 : 4))
            XCTAssertNil(model.stoppedFetch)
        }
    }

    /// "Kontoauszüge abrufen", stopped while it is just being stored: the whole login that waited behind it still comes.
    func testStoredStatementsLeaveTheWaitingFetchOfTheirLogin() async throws {
        let c = try login
        let account = try XCTUnwrap(model.allAccounts.first { $0.connectionId == c.id && !$0.isArchived })
        model.fetchStatements(for: account)
        model.requestSync(c, targets: SyncTargets())
        try await waitUntil("the statements") { fetches.count == 1 && model.activeSession != nil }
        XCTAssertEqual(model.syncQueue.map(\.id), [c.id], "control")
        XCTAssertNil(fetches[0].login, "control: the statements")
        fetches[0].kept = summary
        try await refuseAndPause()
        XCTAssertEqual(model.stoppedFetch?.bringsWhole(c.id), true)
        closeForm()
        try await waitUntil("the repeat") { fetches.count == 2 }
        XCTAssertEqual(fetches[1].login, c.id)
        try await end(fetches[1], .finished)
        model.toast = nil
        try await noRepeat("again", fetches: 2)
    }

    /// The repeat brings the account of the new standing order with the rest of its login.
    func testANewStandingOrderDoesNotFetchTheSameLoginTwice() async throws {
        let c = try login
        let account = try XCTUnwrap(model.allAccounts.first { $0.connectionId == c.id && !$0.isArchived })
        XCTAssertTrue(model.setConnectionPin(c.id, "12345"))
        _ = try await runFetch()
        try await refuseAndPause()
        closeForm()
        model.demoActive = false
        acceptStandingOrder(for: account)
        model.demoActive = true
        try await noRepeat("the notice is unread", fetches: 1)
        model.toast = nil
        try await waitUntil("the repeat") { fetches.count == 2 }
        XCTAssertTrue(fetches[1].login == c.id && fetches[1].account == nil)
        try await end(fetches[1], .finished)
        model.toast = nil
        try await noRepeat("again", fetches: 2)
    }

    private func acceptStandingOrder(for account: Account) {
        model.standingDraft = StandingDraft()
        model.standingDraft.accountID = account.id
        model.standingDraft.action = .create
        model.finishStandingOrder()
    }

    /// It stays silent, and no other one starts before the form is gone.
    func testAScheduledFetchIsRepeatedByTheSchedule() async throws {
        let c = try login
        let key = AutoSync.attemptKey(c.id), old = AppDefaults.store.object(forKey: key)
        defer { AppDefaults.store.set(old, forKey: key) }
        AppDefaults.store.removeObject(forKey: key)
        for other in model.connections { _ = model.setSyncSchedule(other.id, AutoSync.never) }
        XCTAssertTrue(model.setConnectionPin(c.id, "12345") && model.setSyncSchedule(c.id, 1))
        for i in model.connections.indices { model.connections[i].lastSyncUnix = 0 }
        model.demoActive = false
        model.autoSyncTick()
        try await waitUntil("the scheduled fetch") { fetches.count == 1 }
        XCTAssertEqual(model.quietSyncConnectionID, c.id)
        fillTransfer()
        model.demoActive = true
        try await refuseAndPause()
        model.demoActive = false
        XCTAssertNil(AppDefaults.store.object(forKey: key), "due again")
        model.autoSyncTick()
        try await noRepeat("behind the form", fetches: 1)
        closeForm()
        try await waitUntil("the repeat") { fetches.count == 2 }
        XCTAssertTrue(fetches[1].quiet && model.quietSyncConnectionID == c.id)
        model.demoActive = true
    }

    /// A scheduled fetch starts beside a cancelled one that still closes. Stopped while it is just being stored, it
    /// leaves nothing to repeat, but the order waits for the cancelled one all the same.
    func testAnOrderWaitsForACancelledFetchBesideAStoredScheduledOne() async throws {
        let first = try await runFetch()
        let closing = Gate<Void>()
        first.closing = closing
        model.cancelSync()
        model.toast = nil
        let c = model.syncAllConnections()[1]
        model.quietSyncConnectionID = c.id
        model.startSync(c, secret: "demo")
        try await waitUntil("the scheduled fetch") { fetches.count == 2 && model.activeSession != nil }
        fetches[1].kept = summary
        try await refuseAndPause(closed: false)
        try await waitUntil("its end") { model.syncingConnectionID == nil }
        model.startTransfer()
        try await settle()
        XCTAssertTrue(orders.isEmpty && model.orderRefusal == stopping && model.fetchesEnding == 1)
        closing.open(())
        try await waitUntil("the end of the cancelled one") { !model.fetchUsesBankDialog }
        model.startTransfer()
        try await waitUntil("the order") { orders.count == 1 }
        try await end(orders[0], .finished)
        closeForm()
        try await noRepeat("stored", fetches: 2)
        XCTAssertNil(model.stoppedFetch)
    }

    func testPausingNeverEndsAnOrder() async throws {
        let order = try await runOrder()
        model.activeSession = FetchSession()
        model.syncingConnectionID = try login.id
        model.pauseFetch()
        try await settle()
        XCTAssertTrue(order.cancels == 0 && model.activeTransfer === order && model.stoppedFetch == nil)
        model.syncingConnectionID = nil; model.activeSession = nil
    }

    #if os(macOS)
    func testTheMenuBarStartsNoFetchBehindAForm() throws {
        let old = MenuBarActions.model
        defer { MenuBarActions.model = old }
        MenuBarActions.model = model
        let title = String(localized: "Aktualisieren")
        func enabled() -> Bool? { MenuBarActions.buildMenu().items.first { $0.title == title }?.isEnabled }
        XCTAssertEqual(enabled(), true)
        model.showStandingSheet = true
        XCTAssertEqual(enabled(), false)
        model.showStandingSheet = false
    }
    #endif

    // MARK: a fetch that is over leaves nothing behind

    /// Cancelled in the turn it was asked for: it must not come up later and take the order's prompt.
    func testAFetchCancelledBeforeItBeganNeverBegins() async throws {
        model.requestSync(try login)
        model.cancelSync()
        let order = try await runOrder()
        try await settle()
        XCTAssertTrue(fetches.isEmpty && model.activeSession == nil && model.activeTransfer === order)
    }

    /// "Status erneut prüfen" during a scheduled fetch, and its login is asked for by hand: the user is told, and the
    /// fetch stays a silent one.
    func testAScheduledFetchStaysSilentWhenItsLoginIsAskedFor() async throws {
        let c = try login
        model.quietSyncConnectionID = c.id
        model.startSync(c, secret: "")
        try await waitUntil("the scheduled fetch") { fetches.count == 1 }
        model.orderEnding = true
        model.requestSync(c)
        XCTAssertTrue(model.quietSyncConnectionID == c.id && model.toast == AppModel.skippedByOrder)
        model.orderEnding = false
        fetches[0].answer.open(.failure(Refused()))
        try await waitUntil("its end") { model.syncingConnectionID == nil }
        XCTAssertNil(model.errorMessage)
    }

    /// The vault is swapped while a single-account fetch starts, or while it runs and then fails.
    func testAVaultSwapDoesNotLeaveAFetchRunning() async throws {
        for running in [false, true] {
            let c = try login
            let before = fetches.count
            let hold = DispatchSemaphore(value: 0)
            BankVault.strictHold = running ? nil : hold
            defer { hold.signal(); BankVault.strictHold = nil }
            try startStrictFetch(of: c)
            if running { try await waitUntil("the session") { model.activeSession != nil } }
            else { try await waitUntil("the start") { BankVault.strictEntered } }
            XCTAssertEqual(model.activeSession != nil, running, "control")
            model.useVault(BankVault(unsafeFromHandle: try XCTUnwrap(model.vault).uniffiCloneHandle()), demo: true)
            try await waitUntil("the accounts") { model.accountsLoaded && !model.transferAccounts.isEmpty }
            if running { fetches[before].answer.open(.failure(Refused())) } else { hold.signal() }
            try await waitUntil("nothing runs (\(running))") { model.syncingConnectionID == nil && model.activeSession == nil }
            try await end(try await runOrder(), .finished)
        }
    }

    /// A login asked for in the new vault while the dropped fetch still counted as running is next, whole.
    func testALoginAskedForAfterAVaultSwapIsFetched() async throws {
        let c = try login
        try startStrictFetch(of: c)
        try swapVault()
        model.requestSync(c, targets: SyncTargets())
        XCTAssertEqual(model.syncQueue.map(\.id), [c.id])
        try await waitUntil("the login asked for") {
            model.syncQueue.isEmpty && model.syncingConnectionID == c.id && fetches.last?.cancels == 0
        }
        XCTAssertNil(model.syncAccountID)
    }

    /// The late start of a cancelled fetch must not end the one that runs now.
    func testALateStartAfterAVaultSwapLeavesTheNewFetchAlone() async throws {
        let c = try login
        let hold = DispatchSemaphore(value: 0)
        BankVault.strictHold = hold
        defer { hold.signal(); BankVault.strictHold = nil }
        try startStrictFetch(of: c)
        try await waitUntil("the start") { BankVault.strictEntered }
        model.cancelSync()
        try swapVault()
        model.syncingConnectionID = c.id  // the new one
        hold.signal()
        try await waitUntil("the end of the old start") { fetches.last?.cancels == 1 }
        try await settle()
        XCTAssertEqual(model.syncingConnectionID, c.id)
    }

    private func startStrictFetch(of c: BankConnection) throws {
        model.syncAccountID = try XCTUnwrap(model.allAccounts.first { $0.connectionId == c.id && !$0.isArchived }).id
        model.strictAccountSyncConnectionID = c.id
        model.startSync(c, secret: "demo")
    }

    private func swapVault() throws {
        model.useVault(BankVault(unsafeFromHandle: try XCTUnwrap(model.vault).uniffiCloneHandle()), demo: true)
    }

    // MARK: clicks that wait for the banking policy together

    private typealias Click = (name: String, click: @MainActor () -> Void)

    /// The clicks one after the other, then the end of the download. Nothing starts before it.
    private func whilePolicyIsHeld(_ clicks: [Click], then: () throws -> Void = {}) async throws {
        try holdPolicy()
        fetchesBefore = fetches.count
        for c in clicks {
            c.click()
            try await settle()
        }
        XCTAssertTrue(model.bankingPolicyChecking && fetches.count == fetchesBefore, "control: all wait")
        try then()
        try await releasePolicy()
    }

    /// Ends each fetch since `whilePolicyIsHeld` once it began: these logins (nil: the scripted statements, which name
    /// none), one at a time and no other. `inRun`: in one window.
    private func checkFetches(_ logins: [Int64?], inRun: Bool, _ what: String, line: UInt = #line) async throws {
        let before = fetchesBefore
        for (i, login) in logins.enumerated() {
            try await waitUntil("fetch \(i) (\(what))") { fetches.count == before + 1 + i }
            try await settle()
            XCTAssertEqual(fetches.count, before + 1 + i, "one at a time (\(what))", line: line)
            XCTAssertEqual(fetches[before + i].login, login, "fetch \(i) (\(what))", line: line)
            XCTAssertEqual(model.syncRunActive, inRun, "fetch \(i) (\(what))", line: line)
            fetches[before + i].answer.open(.success(.finished(summary: summary)))
            try await waitUntil("the end of fetch \(i) (\(what))") { model.activeSession !== fetches[before + i] }
        }
        try await settle()
        XCTAssertEqual(fetches.count, before + logins.count, "no other (\(what))", line: line)
        XCTAssertTrue(!model.fetchUsesBankDialog && model.syncQueue.isEmpty, what, line: line)
        if inRun { XCTAssertEqual(model.syncRun?.doneCount, logins.count, what, line: line) }
        model.closeSyncRun()
        model.toast = nil
    }

    private func click(_ c: BankConnection) -> Click { ("login \(c.id)", { [self] in model.requestFullSync(c) }) }
    private var clickAll: Click { ("all", { [self] in model.requestSyncAll() }) }
    private func clickStatements(of c: BankConnection) throws -> Click {
        let account = try XCTUnwrap(model.allAccounts.first { $0.connectionId == c.id && !$0.isArchived })
        return ("statements \(c.id)", { [self] in
            model.requestSync(c, targets: SyncTargets(statementsAccountID: account.id))
        })
    }

    /// The run takes along a login that was asked for alone, before or after it: one window, each login once.
    func testAllAccountsAndSingleLoginsClickedTogetherAreOneRun() async throws {
        let c = model.syncAllConnections()
        XCTAssertGreaterThan(c.count, 2, "control")
        let (a, b) = (click(c[0]), click(c[2]))
        for clicks in [[clickAll, a], [clickAll, b], [a, clickAll], [b, clickAll], [clickAll, clickAll],
                       [clickAll, a, b], [b, clickAll, a], [b, a, clickAll]] {
            let what = clicks.map(\.name).joined(separator: ", ")
            try await whilePolicyIsHeld(clicks)
            try await checkFetches(c.map(\.id), inRun: true, what)
        }
    }

    func testSingleLoginsClickedTogetherAreFetchedInTheirOrder() async throws {
        let c = model.syncAllConnections()
        for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
            try await whilePolicyIsHeld(order.map { click(c[$0]) })
            try await checkFetches(order.map { c[$0].id }, inRun: false, "\(order)")
        }
    }

    /// What the run does not bring comes before it, as clicked. The run cannot begin over it, so its logins wait like
    /// single ones: none is lost and none is fetched twice.
    func testAllAccountsAfterAClickTheRunDoesNotBring() async throws {
        let extra = try XCTUnwrap(model.syncAllConnections().last)
        XCTAssertTrue(model.setSyncAllIncludes(extra.id, false))
        defer { _ = model.setSyncAllIncludes(extra.id, true) }
        let c = model.syncAllConnections()
        let ids = c.map(\.id)
        let statements = try clickStatements(of: c[0])
        try await whilePolicyIsHeld([statements, clickAll])
        try await checkFetches([nil] + ids, inRun: false, "statements, all")
        try await whilePolicyIsHeld([click(extra), clickAll])
        try await checkFetches([extra.id] + ids, inRun: false, "left out, all")
        try await whilePolicyIsHeld([click(extra), clickAll, clickAll, click(c[1])])
        try await checkFetches([extra.id] + ids, inRun: false, "left out, all, all, login")
        // control: the run first takes the other login in at its end
        try await whilePolicyIsHeld([clickAll, click(extra)])
        try await checkFetches(ids + [extra.id], inRun: true, "all, left out")
    }

    /// Statements stand between the login and the run: the run cannot begin, and the first click stays the first.
    func testALoginBeforeStatementsAndAllAccountsIsFetchedFirst() async throws {
        let c = model.syncAllConnections()
        let others = c.map(\.id).filter { $0 != c[1].id }
        try await whilePolicyIsHeld([click(c[1]), clickStatements(of: c[0]), clickAll])
        try await checkFetches([c[1].id, nil] + others, inRun: false, "login, statements, all")
        // the statements already run when it is the login's turn: the run cannot begin, so the login keeps its place
        try await whilePolicyIsHeld([clickStatements(of: c[0]), click(c[1]), clickAll])
        try await checkFetches([nil, c[1].id] + others, inRun: false, "statements, login, all")
    }

    /// An order form opened during the check refuses the run, not the login clicked before it. Its fetch keeps the order back.
    func testALoginOutlivesARunRefusedByAnOrderForm() async throws {
        let c = model.syncAllConnections()
        try await whilePolicyIsHeld([click(c[1]), clickAll], then: { model.showTransferSheet = true })
        XCTAssertTrue(model.syncRun == nil && model.toastIsNotice, "the run is refused, and says so")
        try await waitUntil("the login") { fetches.count == fetchesBefore + 1 }
        fillTransfer()
        model.startTransfer()
        try await settle()
        XCTAssertTrue(orders.isEmpty && model.orderRefused)
        try await checkFetches([c[1].id], inRun: false, "login, all, form")
        XCTAssertTrue(orders.isEmpty, "not sent later")
    }

    /// Interrupted during the check, a login and the run that brings it come back with each login once.
    func testALoginAndARunStoppedBeforeTheyBeganFetchEachLoginOnce() async throws {
        let c = model.syncAllConnections()
        try holdPolicy()
        model.requestFullSync(c[1])
        model.requestSyncAll()
        try await refuseAndPause()
        try await releasePolicy()
        closeForm()
        try await checkFetches(c.map(\.id), inRun: true, "login, all, interrupted")
    }

    /// "Konten abrufen" of a group and "Alle abrufen": the run that began takes the logins it misses in at its end.
    func testAGroupAndAllAccountsClickedTogetherAreOneRun() async throws {
        let ids = model.syncAllConnections().map(\.id)
        let accounts = try ids.suffix(2).map { id in
            try XCTUnwrap(model.allAccounts.first { $0.connectionId == id && !$0.isArchived })
        }
        let uuid = model.createUserGroup(name: "Abruftest", moving: accounts[0].id)
        model.moveAccount(accounts[1].id, to: uuid)
        let group = try XCTUnwrap(model.userGroups.first { $0.uuid == uuid })
        let inGroup = model.groupSyncConnections(group).map(\.id)
        XCTAssertTrue(inGroup.count == 2 && ids.count > 2, "control")
        let clickGroup: Click = ("group", { [self] in model.requestSyncGroup(group) })
        try await whilePolicyIsHeld([clickGroup, clickAll])
        try await checkFetches(inGroup + ids.filter { !inGroup.contains($0) }, inRun: true, "group, all")
        try await whilePolicyIsHeld([clickAll, clickGroup])
        try await checkFetches(ids, inRun: true, "all, group")
    }

    /// The PIN prompt of the first click stays; all others come after it.
    func testAllAccountsAfterALoginThatAsksForItsPin() async throws {
        let c = model.syncAllConnections()
        let prompt = PendingLogin(connection: c[1])
        try await whilePolicyIsHeld([clickAll], then: { model.pendingLogin = prompt })
        XCTAssertTrue(model.pendingLogin?.id == prompt.id && model.syncRun == nil && fetches.isEmpty)
        XCTAssertEqual(model.syncQueue.map(\.id), c.map(\.id).filter { $0 != c[1].id })
        model.cancelPendingLogin()
        try await waitUntil("the next login") { fetches.count == 1 }
        try await checkFetches(c.map(\.id).filter { $0 != c[1].id }, inRun: false, "after the prompt")
    }

    /// Ids repeat across vaults: no click that waits begins in another one, or after a lock.
    func testClicksThatWaitTogetherEndWithTheirVault() async throws {
        let c = model.syncAllConnections()
        let statements = try clickStatements(of: c[0])
        for clicks in [[click(c[1]), clickAll], [clickAll, click(c[1])], [statements, clickAll, click(c[1])]] {
            let what = clicks.map(\.name).joined(separator: ", ")
            try await whilePolicyIsHeld(clicks, then: { try swapVault() })
            try await noRepeat(what, fetches: 0)
            XCTAssertTrue(model.syncRun == nil && model.syncQueue.isEmpty && !model.fetchUsesBankDialog, what)
            try await waitUntil("the accounts") { model.accountsLoaded && !model.transferAccounts.isEmpty }
        }
        // one asked for in the new vault is the only one that begins
        try await whilePolicyIsHeld([clickAll, click(c[1])], then: { try swapVault(); model.requestFullSync(c[2]) })
        try await checkFetches([c[2].id], inRun: false, "asked for after the swap")

        let before = fetches.count
        try await whilePolicyIsHeld([statements, clickAll, click(c[1])], then: { model.releaseVaultState() })
        try await noRepeat("locked", fetches: before)
        XCTAssertTrue(model.syncRun == nil && model.syncQueue.isEmpty && !model.fetchUsesBankDialog)
    }

    /// An order is never sent beside a fetch, wherever its click stands among those that wait.
    func testAnOrderAmongClicksThatWaitNeverRunsBesideAFetch() async throws {
        let c = model.syncAllConnections()
        fillTransfer()
        let order: Click = ("order", { [self] in model.startTransfer() })
        try await whilePolicyIsHeld([click(c[1]), order, click(c[0])])
        XCTAssertTrue(orders.isEmpty && model.waitingOrderStart == nil && !model.transferBusy)
        XCTAssertEqual(model.orderRefusal, notSent)
        try await checkFetches([c[1].id, c[0].id], inRun: false, "login, order, login")

        let before = fetches.count
        try await whilePolicyIsHeld([order, click(c[1]), clickAll])
        XCTAssertTrue(orders.count == 1 && fetches.count == before && model.activeTransfer === orders[0])
        XCTAssertTrue(model.syncRun == nil && model.syncQueue.isEmpty)
        XCTAssertEqual(model.toast, AppModel.skippedByOrder)
        try await end(orders[0], .finished)
        try await noRepeat("refused is refused", fetches: before)
    }

    /// Outside the demo, which has neither Advanzia's flow nor a schedule: three logins with a stored PIN, the first two
    /// of them all of "Alle abrufen", and one at Advanzia with a card. Its flow is made, but contacts nobody (`showAddBank`).
    private func setUpOwnVault() throws -> (logins: [BankConnection], extra: BankConnection, advanzia: BankConnection, statements: Click) {
        let vault = try XCTUnwrap(model.vault)
        for c in model.connections { model.setSyncSchedule(c.id, AutoSync.never) }
        let ids = try [ConnectorKind.hanseaticBank, .fordMoney, .opelDirektbank].map {
            try vault.addBankConnection(connector: $0, displayName: "", loginName: "demo")
        }
        let id = try vault.addBankConnection(connector: .advanzia, displayName: "", loginName: "test-user")
        model.reloadAll()
        model.demoActive = false
        model.showAddBank = true
        for id in ids {
            XCTAssertTrue(model.setConnectionPin(id, "12345") && model.setSyncSchedule(id, id == ids[2] ? AutoSync.never : 24))
        }
        XCTAssertEqual(model.syncAllConnections().map(\.id), Array(ids.prefix(2)), "control")
        let logins = try (ids + [id]).map { id in try XCTUnwrap(model.connections.first { $0.id == id }) }
        var card = try XCTUnwrap(model.allAccounts.first)
        (card.connector, card.connectionId) = (.advanzia, id)
        return (Array(logins.prefix(2)), logins[2], logins[3],
                ("Advanzia statements", { [self, card] in model.fetchStatements(for: card) }))
    }

    private var clickOrder: Click {
        ("order", { [self] in
            fillTransfer()
            model.transferDraft.pin = "12345"
            model.startTransfer()
        })
    }

    /// What the flow was started for; ends it.
    private func endAdvanzia(_ what: String, line: UInt = #line) throws -> SyncTargets {
        let flow = try XCTUnwrap(model.advanziaWorkflow, what, line: line)
        XCTAssertTrue(flow.usesBank, what, line: line)
        let targets = flow.pause(in: model).targets
        XCTAssertNil(model.advanziaWorkflow, what, line: line)
        return targets
    }

    /// Advanzia has a window and a login of its own: its statements and a fetch clicked before or after them run side by
    /// side, and neither takes over what the other was asked for.
    func testAdvanziaStatementsAndAFetchClickedTogetherBothBegin() async throws {
        let (c, _, _, statements) = try setUpOwnVault()
        let one = [c[0].id], all = c.map(\.id)
        let card = SyncTargets(statementsAccountID: model.allAccounts.first?.id)
        for (clicks, logins) in [([click(c[0]), statements], one), ([statements, click(c[0])], one),
                                 ([clickAll, statements], all), ([statements, clickAll], all),
                                 ([click(c[0]), statements, clickAll], all)] {
            let what = clicks.map(\.name).joined(separator: ", ")
            try await whilePolicyIsHeld(clicks)
            XCTAssertEqual(model.syncingConnectionID, logins[0], what)
            XCTAssertTrue(model.statementsAccountID == nil && model.syncAccountID == nil, "the fetch is of the whole login (\(what))")
            XCTAssertEqual(try endAdvanzia(what), card, what)
            try await checkFetches(logins, inRun: logins.count > 1, what)
        }
    }

    /// The whole login brings its statements too. It begins wherever it stands among the clicks, and no run takes it in
    /// only to leave it out.
    func testAnAdvanziaLoginAmongClicksThatWaitIsFetchedWhole() async throws {
        let (c, _, advanzia, statements) = try setUpOwnVault()
        let login = click(advanzia), one = [c[0].id], all = c.map(\.id)
        for (clicks, logins) in [([statements, login], []), ([login, statements], []), ([click(c[0]), statements, login], one),
                                 ([clickAll, login], all), ([login, clickAll], all), ([clickAll, statements, login], all),
                                 ([statements, clickAll, login], all), ([click(c[0]), login, statements], one)] as [([Click], [Int64])] {
            let what = clicks.map { $0.name == login.name ? "Advanzia" : $0.name }.joined(separator: ", ")
            try await whilePolicyIsHeld(clicks)
            if clicks[0].name != click(c[0]).name {
                XCTAssertEqual(try endAdvanzia(what), SyncTargets(), what)
                try await checkFetches(logins, inRun: logins.count > 1, what)
            } else {  // behind a single fetch it waits, as it does without the check
                try await settle()
                XCTAssertTrue(model.advanziaWorkflow == nil && model.syncQueue.map(\.id) == [advanzia.id], what)
                XCTAssertTrue(model.toastIsNotice && model.toast != nil, "a notice promises it (\(what))")
                fetches[fetchesBefore].answer.open(.success(.finished(summary: summary)))
                try await waitUntil("its turn (\(what))") { model.advanziaWorkflow != nil }
                XCTAssertEqual(try endAdvanzia(what), SyncTargets(), what)
                try await settle()
                XCTAssertTrue(model.advanziaWorkflow == nil && !model.fetchUsesBankDialog, "one login at Advanzia (\(what))")
                XCTAssertTrue(model.syncQueue.isEmpty && fetches.count == fetchesBefore + 1, what)
                model.toast = nil
            }
        }
    }

    /// The TAN goes to the login that asked. The end of its fetch leaves Advanzia's flow alone, which still keeps an
    /// order back.
    func testAdvanziaStatementsBesideAFetchThatAsksForATan() async throws {
        let (c, _, _, statements) = try setUpOwnVault()
        try await whilePolicyIsHeld([click(c[0]), statements])
        fetches[0].answer.open(.success(.needsChallenge(challenge: challenge(.code))))
        try await waitUntil("the TAN prompt") { model.activeChallenge != nil }
        let flow = try XCTUnwrap(model.advanziaWorkflow)
        XCTAssertEqual(model.activeChallenge?.connection.id, c[0].id)
        model.submitCode("111111")
        try await settle()
        XCTAssertEqual(fetches[0].codes, ["111111"])
        model.cancelSync()
        try await waitUntil("the end of the fetch") { model.syncingConnectionID == nil && model.fetchesEnding == 0 }
        XCTAssertTrue(model.advanziaWorkflow === flow && flow.usesBank)
        clickOrder.click()
        XCTAssertTrue(orders.isEmpty && model.waitingOrderStart == nil && model.orderRefusal != nil)
        flow.cancel()
        XCTAssertFalse(model.fetchUsesBankDialog)
    }

    /// An order never goes out beside Advanzia's flow: with a fetch clicked before it, it is refused; else it goes out
    /// alone, and the statements say why they do not begin.
    func testAnOrderAndAdvanziaStatementsClickedTogetherExcludeEachOther() async throws {
        let (c, _, advanzia, statements) = try setUpOwnVault()
        try await whilePolicyIsHeld([click(c[0]), clickOrder, statements])
        XCTAssertTrue(orders.isEmpty && !model.transferBusy && model.orderRefusal != nil)
        XCTAssertEqual(model.advanziaWorkflow?.usesBank, true)
        model.showTransferSheet = false
        model.cancelAllSync()
        try await waitUntil("the end") { !model.fetchUsesBankDialog && model.fetchesEnding == 0 }
        for clicks in [[clickOrder, statements], [statements, clickOrder], [statements, clickOrder, click(advanzia)],
                       [statements, clickOrder, clickAll]] {
            let what = clicks.map(\.name).joined(separator: ", ")
            let sent = orders.count
            try await whilePolicyIsHeld(clicks)
            XCTAssertTrue(orders.count == sent + 1 && model.activeTransfer === orders[sent] && model.advanziaWorkflow == nil, what)
            XCTAssertTrue(fetches.count == fetchesBefore && model.toast == AppModel.skippedByOrder, what)
            try await end(orders[sent], .finished)
            closeForm()
            try await settle()
            XCTAssertTrue(orders.count == sent + 1 && model.advanziaWorkflow == nil, what)
        }
        try await noRepeat("refused is refused", fetches: fetchesBefore)
        XCTAssertNil(model.advanziaWorkflow)
    }

    /// No flow begins in another vault or after a lock, also not the one that no longer waits for the fetch before it.
    func testAdvanziaStatementsThatWaitEndWithTheirVault() async throws {
        let (c, _, advanzia, statements) = try setUpOwnVault()
        for clicks in [[click(c[0]), statements], [clickAll, click(advanzia)]] {
            try await whilePolicyIsHeld(clicks, then: { try swapVault(); model.demoActive = false })
            XCTAssertEqual(fetches.count, fetchesBefore, "swapped")
            XCTAssertTrue(model.advanziaWorkflow == nil && !model.fetchUsesBankDialog)
            try await waitUntil("the accounts") { model.accountsLoaded && !model.transferAccounts.isEmpty }
        }
        try await whilePolicyIsHeld([click(c[0]), statements, clickAll, click(advanzia)], then: { model.releaseVaultState() })
        try await noRepeat("locked", fetches: fetchesBefore)
        XCTAssertTrue(model.advanziaWorkflow == nil && !model.fetchUsesBankDialog)
    }

    // MARK: clicks during a scheduled run

    private enum RunMoment: CaseIterable { case firstCheck, firstFetch, between }

    /// A scheduled run that has the first two logins to fetch, and the clicks: while it waits for its first policy
    /// check, while it fetches the first login, or while it waits for the check before the second one.
    private func duringAScheduledRun(_ moment: RunMoment, due: [BankConnection], _ clicks: [Click]) async throws {
        forgetAttempts(of: due)
        let before = fetches.count
        try holdPolicy()
        model.autoSyncTick(now: Date(timeIntervalSince1970: 1_900_000_000))
        XCTAssertEqual(model.requestsAwaitingPolicy, 1, "control: the run waits")
        if moment != .firstCheck {
            try await settle()
            try await releasePolicy()
            try await waitUntil("the first scheduled fetch") { fetches.count == before + 1 }
            XCTAssertTrue(fetches[before].quiet && fetches[before].login == due[0].id, "control")
            if moment == .between { try holdPolicy() }
        }
        if moment == .between {
            fetches[before].answer.open(.success(.finished(summary: summary)))
            try await waitUntil("the check before the second") { model.syncingConnectionID == nil && model.requestsAwaitingPolicy == 1 }
        }
        for c in clicks {
            c.click()
            try await settle()
        }
        fetchesBefore = before + (moment == .firstCheck ? 0 : 1)
        XCTAssertEqual(fetches.count, fetchesBefore, "control: nothing began yet")
        if moment == .firstFetch { fetches[before].answer.open(.success(.finished(summary: summary))) } else { try await releasePolicy() }
    }

    private func forgetAttempts(of logins: [BankConnection]) {
        for c in logins { AppDefaults.store.removeObject(forKey: AutoSync.attemptKey(c.id)) }
    }

    /// Clicks come next, in their order and once, not behind the rest of the scheduled run. That comes with the next tick.
    func testClicksDuringAScheduledRunComeBeforeItsRest() async throws {
        let (c, extra, _, statements) = try setUpOwnVault()
        defer { forgetAttempts(of: c) }
        let all = c.map(\.id), x = click(extra)
        for moment in RunMoment.allCases {
            try await duringAScheduledRun(moment, due: c, [])
            try await checkFetches(moment == .firstCheck ? all : [all[1]], inRun: false, "control: no click, \(moment)")
            var cases: [([Click], [Int64], inRun: Bool)] = [
                ([x], [extra.id], false), ([click(c[1]), x, click(c[0])], [all[1], extra.id, all[0]], false),
            ]
            if moment != .firstFetch {  // while a fetch runs, "Alle abrufen" and the statements are off
                cases += [([clickAll, x], all + [extra.id], true), ([x, clickAll], [extra.id] + all, false),
                          ([x, statements], [extra.id], false)]
            }
            for (clicks, logins, inRun) in cases {
                let what = "\(moment): " + clicks.map(\.name).joined(separator: ", ")
                try await duringAScheduledRun(moment, due: c, clicks)
                if clicks.contains(where: { $0.name == statements.name }) {
                    try await waitUntil("the statements (\(what))") { model.advanziaWorkflow != nil }
                    _ = try endAdvanzia(what)
                }
                try await checkFetches(logins, inRun: inRun, what)
                XCTAssertFalse(fetches[fetchesBefore...].contains { $0.quiet }, what)
            }
        }
        // the rest of the run is still due
        try await duringAScheduledRun(.between, due: c, [x])
        try await checkFetches([extra.id], inRun: false, "a click")
        let before = fetches.count
        model.autoSyncTick(now: Date(timeIntervalSince1970: 1_900_000_900))
        try await waitUntil("the rest of the run") { fetches.count == before + 1 }
        XCTAssertTrue(fetches[before].quiet && fetches[before].login == all[1])
    }

    /// The order goes out when no fetch runs, and alone: neither the scheduled run nor a later click begins beside it.
    /// During a fetch, or behind a click on one, it is refused and not sent later.
    func testAnOrderDuringAScheduledRunIsNeverSentBesideAFetch() async throws {
        let (c, extra, _, statements) = try setUpOwnVault()
        defer { forgetAttempts(of: c) }
        let x = click(extra)
        for moment in RunMoment.allCases {
            for (clicks, sends) in [([clickOrder], true), ([clickOrder, x], true), ([clickOrder, clickAll], true),
                                    ([clickOrder, statements], true), ([x, clickOrder], false)] {
                let what = "\(moment): " + clicks.map(\.name).joined(separator: ", "), sent = orders.count
                try await duringAScheduledRun(moment, due: c, clicks)
                if sends, moment != .firstFetch {
                    try await waitUntil("the order (\(what))") { orders.count == sent + 1 }
                    try await settle()
                    XCTAssertTrue(model.activeTransfer === orders[sent] && !model.fetchUsesBankDialog, what)
                    XCTAssertEqual(fetches.count, fetchesBefore, what)
                    try await end(orders[sent], .finished)
                } else {
                    XCTAssertTrue(orders.count == sent && model.orderRefused && model.waitingOrderStart == nil, what)
                    let waits = clicks.contains { $0.name == x.name }
                    try await checkFetches(waits ? [extra.id] : [], inRun: false, what)
                }
                try await settle()
                XCTAssertEqual(orders.count, sent + (sends && moment != .firstFetch ? 1 : 0), "once (\(what))")
                XCTAssertTrue(fetches[fetchesBefore...].allSatisfy { !$0.quiet } && model.advanziaWorkflow == nil, what)
                closeForm()
            }
        }
    }

    /// Every entry point to a bank shares this: in the order of the clicks, each once and none before the check is
    /// over. What an action asks for itself comes after those that wait.
    func testWhatWaitsForThePolicyRunsInTheOrderOfTheClicks() async throws {
        for failing in [false, true] {
            try holdPolicy(failing: failing)
            var ran: [Int] = [], checking = 0
            for i in 0..<6 {
                model.withFreshBankingPolicy { [self] in
                    ran.append(i)
                    // after a failed check, what 1 asks for checks again
                    if i < 2, model.bankingPolicyChecking { checking += 1 }
                    if i == 1 { model.withFreshBankingPolicy { ran.append(10) } }
                }
            }
            try await settle()
            XCTAssertTrue(ran.isEmpty && model.requestsAwaitingPolicy == 6, "control: all wait")
            fetcher?.release()
            try await waitUntil("all of them") { ran.count == 7 }
            try await settle()
            XCTAssertEqual(ran, [0, 1, 2, 3, 4, 5, 10], "failing: \(failing)")
            XCTAssertTrue(checking == 0 && model.requestsAwaitingPolicy == 0, "failing: \(failing)")
        }
    }

    // MARK: each prompt has its owner, even if both ran

    /// The prompt is gone without a button: the approval can still come in the bank's app, so the asking goes on.
    func testAnOrderIsPolledWithoutItsPrompt() async throws {
        let order = try await runOrder()
        order.answer.open(.success(.needsChallenge(challenge: challenge(.decoupledPush))))
        try await waitUntil("the approval") { model.activeChallenge != nil }
        model.activeChallenge = nil
        try await waitUntil("the bank's answer") { model.activeTransfer == nil }
        XCTAssertEqual(order.polls, 1)
    }

    func testTheEndOfAFetchLeavesTheOrdersPromptAndItsPolling() async throws {
        for fails in [false, true] {
            let order = try await runOrder()
            order.answer.open(.success(.needsChallenge(challenge: challenge(.decoupledPush))))
            try await waitUntil("the approval") { model.activeChallenge != nil }
            let c = try login
            model.syncingConnectionID = c.id
            if fails { model.finishSync(error: Refused()) } else { model.handle(.finished(summary: summary), connection: c) }
            XCTAssertNotNil(model.activeChallenge, "fails: \(fails)")
            try await waitUntil("the bank's answer") { model.activeTransfer == nil }
            XCTAssertEqual(order.polls, 1)
            model.errorMessage = nil
        }
    }

    func testACodeAndACancelGoToTheSessionThatAsked() async throws {
        let order = try await runOrder()
        let fetch = FetchSession()
        model.activeSession = fetch
        model.syncingConnectionID = try login.id
        model.handle(.needsChallenge(challenge: challenge(.code)), connection: try login)
        model.submitCode("222222")
        try await settle()
        XCTAssertTrue(fetch.codes == ["222222"] && order.codes.isEmpty)
        model.skipCurrentSync()
        try await settle()
        XCTAssertTrue(fetch.cancels == 1 && order.cancels == 0 && model.activeTransfer === order)
    }
}

extension AppModel {
    /// As the user asks for it.
    func requestSync(_ connection: BankConnection, selectedAccountID: Int64? = nil, targets: SyncTargets? = nil) {
        requestSync(connection, by: .user, selectedAccountID: selectedAccountID, targets: targets)
    }
    func requestSyncAccount(_ account: Account) { requestSyncAccount(account, by: .user) }
}

/// A value a scripted session waits for.
@MainActor
private final class Gate<Value: Sendable> {
    private var value: Value?
    private var waiting: [CheckedContinuation<Value, Never>] = []
    nonisolated init() {}
    func open(_ value: Value) {
        if self.value == nil { self.value = value }
        waiting.forEach { $0.resume(returning: value) }
        waiting = []
    }
    func passed() async -> Value {
        if let value { return value }
        return await withCheckedContinuation { waiting.append($0) }
    }
}

private final class OrderSession: TransferSession, @unchecked Sendable {
    let answer = Gate<Result<TransferStep, Error>>()
    let cancelled = Gate<CancelOutcome>()
    let second = Gate<TransferStep>()
    @MainActor var codes: [String] = []
    @MainActor var polls = 0
    @MainActor var cancels = 0
    init() { super.init(noHandle: NoHandle()) }
    required init(unsafeFromHandle handle: UInt64) { fatalError("scripted") }
    @MainActor private func note(code: String) { codes.append(code) }
    @MainActor private func notePoll() { polls += 1 }
    @MainActor private func noteCancel() { cancels += 1; second.open(.outcomeUnknown(reason: "", endToEndId: "")) }
    override func awaitsOrderApproval() -> Bool { true }
    override func start() async throws -> TransferStep { try await answer.passed().get() }
    override func submitCode(code: String) async throws -> TransferStep { await note(code: code); return await second.passed() }
    override func poll() async throws -> TransferStep {
        await notePoll()
        return .finished(outcome: TransferOutcome(instant: false, endToEndId: "GC1", recordError: nil))
    }
    override func cancel() async -> CancelOutcome { await noteCancel(); return await cancelled.passed() }
}

private final class FetchSession: SyncSession, @unchecked Sendable {
    let answer = Gate<Result<SyncStep, Error>>()
    @MainActor var codes: [String] = []
    @MainActor var cancels = 0
    let login: Int64?
    let account: Int64?
    let quiet: Bool
    /// `cancel()` waits for it, if set: the bank dialog still closes.
    @MainActor var closing: Gate<Void>?
    /// What was stored although the fetch was cancelled.
    nonisolated(unsafe) var kept: SyncSummary?
    init(login: Int64? = nil, account: Int64? = nil, quiet: Bool = false) {
        self.login = login; self.account = account; self.quiet = quiet
        super.init(noHandle: NoHandle())
    }
    required init(unsafeFromHandle handle: UInt64) { fatalError("scripted") }
    @MainActor private func note(code: String) { codes.append(code) }
    @MainActor private func noteCancel() async { cancels += 1; await closing?.passed(); answer.open(.failure(CoreError.SessionClosed)) }
    override func isFetching() -> Bool { false }
    override func start() async throws -> SyncStep { try await answer.passed().get() }
    override func submitCode(code: String) async throws -> SyncStep { await note(code: code); return try await answer.passed().get() }
    override func cancel() async { await noteCancel() }
    override func stored() -> SyncSummary? { kept }
}

/// The demo vault, with scripted sessions for orders and fetches.
private final class BankVault: Vault, @unchecked Sendable {
    @MainActor static var orders: [OrderSession] = []
    @MainActor static var fetches: [FetchSession] = []
    /// `beginStrictAccountSync` waits for it, if set, after saying that it was called.
    @MainActor static var strictHold: DispatchSemaphore?
    @MainActor static var strictEntered = false
    /// The login whose accounts still have to be chosen.
    nonisolated(unsafe) static var unchosen: Int64?
    override func pendingAccountSelectionConnections() throws -> [Int64] { Self.unchosen.map { [$0] } ?? [] }
    private func fetch(_ login: Int64? = nil, account: Int64? = nil, quiet: Bool = false) -> SyncSession {
        MainActor.assumeIsolated { let s = FetchSession(login: login, account: account, quiet: quiet); Self.fetches.append(s); return s }
    }
    override func beginTransfer(request: SepaTransferRequest, secret: String, demo: Bool) throws -> TransferSession {
        MainActor.assumeIsolated { let s = OrderSession(); Self.orders.append(s); return s }
    }
    override func beginDirectDebit(request: DirectDebitRequest, secret: String, demo: Bool) throws -> TransferSession {
        MainActor.assumeIsolated { let s = OrderSession(); Self.orders.append(s); return s }
    }
    /// Called off the main thread; takes long enough for a vault swap.
    override func beginStrictAccountSync(accountId: Int64, connectionId: Int64, secret: String, demo: Bool) throws -> SyncSession {
        let hold = DispatchQueue.main.sync { Self.strictEntered = true; return Self.strictHold }
        if let hold { hold.wait() } else { Thread.sleep(forTimeInterval: 0.2) }
        return DispatchQueue.main.sync { fetch(account: accountId) }
    }
    override func beginSync(connectionId: Int64, secret: String, demo: Bool) throws -> SyncSession { fetch(connectionId) }
    override func beginQuietSync(connectionId: Int64, secret: String, demo: Bool) throws -> SyncSession { fetch(connectionId, quiet: true) }
    override func beginAccountSync(accountId: Int64, secret: String, demo: Bool) throws -> SyncSession { fetch(account: accountId) }
    override func fetchAccountStatements(accountId: Int64, secret: String, demo: Bool) throws -> SyncSession { fetch() }
    override func fetchComdirectPostbox(connectionId: Int64, secret: String, demo: Bool) throws -> SyncSession { fetch() }
}
