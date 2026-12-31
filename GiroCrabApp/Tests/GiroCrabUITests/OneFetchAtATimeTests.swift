import SwiftUI
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// A bank dialog that takes everything down and answers nothing.
@MainActor
private final class RecordingSession: SyncSessionDriving {
    var codes: [String] = []
    var (polls, skips, cancels) = (0, 0, 0)
    /// The bank takes its time to end the dialog.
    var isClosing = false
    func poll() async throws -> SyncStep { polls += 1; throw CancellationError() }
    func isFetching() -> Bool { true }
    func submitCode(code: String) async throws -> SyncStep { codes.append(code); throw CancellationError() }
    func skip() async throws -> SyncStep { skips += 1; throw CancellationError() }
    func cancel() async {
        cancels += 1
        while isClosing { try? await Task.sleep(for: .milliseconds(5)) }
    }
}

/// Fetches started by hand share one TAN window, so the next one waits for the end of the running one, whatever
/// button it came from (#4388). The banks are the simulated ones of the core, in a vault of its own.
@MainActor
final class OneFetchAtATimeTests: XCTestCase {
    private var model: AppModel!
    private var folder: URL!
    /// Both ask for a code and take any.
    private var (easybank, bhw): (BankConnection?, BankConnection?)
    /// Asks for nothing.
    private var monefit: BankConnection?

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: [], environment: [:]))
        model.bankingPolicy = BankingPolicy(publicKeys: [], store: MemoryBankingPolicyStore(), fetcher: nil,
                                            bundled: nil, distribution: .developerID, bundleVersion: "1")
        folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        let vault = try Vault.open(path: folder.appendingPathComponent("test.girocrab").path,
                                   key: Data(repeating: 0x54, count: 32))
        let ids = try [ConnectorKind.easybank, .bhw, .monefit].map {
            try vault.addBankConnection(connector: $0, displayName: "", loginName: "demo")
        }
        model.useVault(vault, demo: true)
        model.demoActive = false  // as in a personal vault: a saved PIN starts the fetch without a prompt
        for id in ids { XCTAssertTrue(model.setConnectionPin(id, "12345")) }
        let logins = try ids.map { id in try XCTUnwrap(model.connections.first { $0.id == id }) }
        (easybank, bhw, monefit) = (logins[0], logins[1], logins[2])
    }

    override func tearDown() async throws {
        model.cancelAllSync()
        model.releaseVaultState()
        try? FileManager.default.removeItem(at: folder)
        model = nil
    }

    private func waitUntil(_ what: String, line: UInt = #line, _ condition: () -> Bool) async throws {
        let end = Date().addingTimeInterval(8)
        while !condition() {
            if Date() > end { XCTFail("Timed out waiting for \(what)", line: line); throw CancellationError() }
            try await Task.sleep(for: .milliseconds(5))
        }
    }
    private func settle() async throws { try await Task.sleep(for: .milliseconds(60)) }

    private func waitForQuestion(of c: BankConnection, line: UInt = #line) async throws {
        try await waitUntil("the question of login \(c.id)", line: line) { model.activeChallenge?.connection.id == c.id }
    }
    private func waitForTheEnd(line: UInt = #line) async throws {
        try await waitUntil("the end", line: line) { model.syncingConnectionID == nil && model.syncQueue.isEmpty }
    }

    /// The sync log, oldest entry first.
    private func log() throws -> [String] {
        try XCTUnwrap(model.vault).listSyncLog(filter: SyncLogFilter(connectionId: nil, onlyErrors: false, search: nil, limit: 0))
            .sorted { $0.id < $1.id }.map { "\($0.connectionId ?? 0) \($0.outcome)" }
    }
    private func fetched(_ c: BankConnection) throws -> Bool {
        try XCTUnwrap(model.vault).listBankConnections().first { $0.id == c.id }?.lastSyncUnix != nil
    }

    private func question(_ kind: ChallengeKind) -> SyncStep {
        .needsChallenge(challenge: Challenge(kind: kind, title: "Freigabe", message: "", methodName: "TAN", redirectUrl: nil,
                                             image: nil, expiresInSeconds: nil, pollIntervalSeconds: 0))
    }

    // MARK: two banks

    /// Control: one fetch at a time ends as before.
    func testASingleFetchGetsItsCodeAndItsLogEntry() async throws {
        let a = try XCTUnwrap(easybank)
        model.requestFullSync(a)
        try await waitForQuestion(of: a)
        model.submitCode("111111")
        try await waitForTheEnd()
        XCTAssertEqual(try log(), ["\(a.id) ok"])
        XCTAssertTrue(try fetched(a))
        XCTAssertNil(model.errorMessage)
    }

    /// Every way to ask for a second bank while the first one waits for its TAN: the window stays the first one's, the
    /// code goes there, and the second one starts after it.
    func testASecondFetchWaitsHoweverItWasStarted() async throws {
        let (a, b) = (try XCTUnwrap(easybank), try XCTUnwrap(monefit))
        let ways: [(String, @MainActor (AppModel) -> Void)] = [
            ("settings, sidebar, Speichern & abrufen", { $0.requestFullSync(b) }),
            ("new login", { $0.requestSync(b) }),
            ("PIN window", { $0.startSync(b, secret: "12345") }),
            ("Neu verbinden", { $0.reconnect(b) }),
            ("browser login", { $0.applyBrowserSession(b, cookies: "a=b") }),
        ]
        for (way, start) in ways {
            model.requestFullSync(a)
            try await waitForQuestion(of: a)
            let session = model.activeSession, question = model.activeChallenge?.id
            start(model)
            try await settle()
            XCTAssertTrue(model.activeSession === session, way)
            XCTAssertEqual(model.activeChallenge?.id, question, way)
            XCTAssertEqual(model.syncQueue.map(\.id), [b.id], way)
            XCTAssertEqual(model.toast?.contains(b.displayName), true, "says that it waits (\(way))")

            model.submitCode("111111")
            try await waitForTheEnd()
            XCTAssertEqual(try log().suffix(2), ["\(a.id) ok", "\(b.id) ok"], way)
        }
        XCTAssertTrue(try fetched(a) && fetched(b))
        XCTAssertNil(model.errorMessage)
    }

    /// The first bank is still being contacted and has not asked anything: its fetch is not replaced either.
    func testASecondFetchWaitsForAFirstOneWithoutAWindow() async throws {
        let (a, b) = (try XCTUnwrap(monefit), try XCTUnwrap(easybank))
        model.requestFullSync(a)
        model.requestFullSync(b)
        try await waitForQuestion(of: b)
        XCTAssertEqual(try log(), ["\(a.id) ok"])
        XCTAssertTrue(try fetched(a))
    }

    func testAllThatWaitAreFetchedInTheirOrder() async throws {
        let (a, b, c) = (try XCTUnwrap(easybank), try XCTUnwrap(monefit), try XCTUnwrap(bhw))
        for login in [a, b, c, b] { model.requestFullSync(login) }
        XCTAssertEqual(model.syncQueue.map(\.id), [b.id, c.id])
        try await waitForQuestion(of: a)
        model.submitCode("111111")
        try await waitForQuestion(of: c)
        model.submitCode("222222")
        try await waitForTheEnd()
        XCTAssertEqual(try log(), ["\(a.id) ok", "\(b.id) ok", "\(c.id) ok"])
    }

    /// Advanzia has a window of its own and does not hold up what waits behind it.
    func testAdvanziaDoesNotHoldUpTheNext() async throws {
        let (a, last) = (try XCTUnwrap(easybank), try XCTUnwrap(monefit))
        let id = try XCTUnwrap(model.vault).addBankConnection(connector: .advanzia, displayName: "", loginName: "test-user")
        model.reloadAll()
        let advanzia = try XCTUnwrap(model.connections.first { $0.id == id })
        model.showAddBank = true  // the Advanzia window is made then, but contacts nobody
        model.requestFullSync(a)
        for login in [advanzia, last] { model.requestFullSync(login) }
        XCTAssertEqual(model.syncQueue.map(\.id), [id, last.id])
        try await waitForQuestion(of: a)
        model.submitCode("111111")
        try await waitForTheEnd()
        XCTAssertEqual(try log(), ["\(a.id) ok", "\(last.id) ok"])
        XCTAssertEqual(model.advanziaWorkflow?.connection.id, id)
        model.advanziaWorkflow = nil
        model.showAddBank = false
    }

    /// "Ausgewähltes Konto abrufen" of an Advanzia card that has to wait stays a fetch of this card.
    func testAnAdvanziaCardIsKeptWhileItWaits() async throws {
        let a = try XCTUnwrap(easybank)
        let id = try XCTUnwrap(model.vault).addBankConnection(connector: .advanzia, displayName: "", loginName: "test-user")
        model.reloadAll()
        let advanzia = try XCTUnwrap(model.connections.first { $0.id == id })
        model.showAddBank = true  // the Advanzia window is made then, but contacts nobody
        model.requestFullSync(a)
        model.requestSync(advanzia, selectedAccountID: 4711)
        XCTAssertEqual(model.syncQueue.map(\.id), [id])
        try await waitForQuestion(of: a)
        model.submitCode("111111")
        try await waitForTheEnd()
        XCTAssertEqual(model.advanziaWorkflow?.connection.id, id)
        XCTAssertEqual(model.advanziaWorkflow?.refreshAccountID, 4711)
        model.advanziaWorkflow = nil
        model.showAddBank = false
    }

    /// The browser login of the first bank cannot be saved: the second one starts once the alert is closed.
    func testAFailedBrowserLoginGoesOnWithTheNext() async throws {
        let (a, b) = (try XCTUnwrap(easybank), try XCTUnwrap(monefit))
        model.webLoginConnection = a
        model.requestFullSync(b)
        model.applyBrowserSession(a, cookies: "")
        model.loginPromptDismissed()
        XCTAssertNotNil(model.errorMessage)
        XCTAssertEqual(model.syncQueue.map(\.id), [b.id])
        model.errorMessage = nil
        try await waitForTheEnd()
        XCTAssertEqual(try log(), ["\(b.id) ok"])
    }

    /// A login deleted while it waits is not asked for its PIN, and the next one comes.
    func testADeletedLoginDoesNotHoldUpTheNext() async throws {
        let (a, b, c) = (try XCTUnwrap(easybank), try XCTUnwrap(bhw), try XCTUnwrap(monefit))
        for login in [a, b, c] { model.requestFullSync(login) }
        try await waitForQuestion(of: a)
        model.removeConnection(b.id)
        model.submitCode("111111")
        try await waitForTheEnd()
        XCTAssertEqual(try log().last, "\(c.id) ok")
        XCTAssertNil(model.pendingLogin)
        XCTAssertNil(model.errorMessage)
    }

    /// "Abbrechen" in the window of the first bank ends that one, and the second one is next.
    func testACancelEndsTheFetchOnScreenAndGoesOnWithTheNext() async throws {
        let (a, b) = (try XCTUnwrap(easybank), try XCTUnwrap(bhw))
        model.requestFullSync(a)
        try await waitForQuestion(of: a)
        model.requestFullSync(b)
        try await settle()
        model.skipCurrentSync()
        try await waitForQuestion(of: b)
        XCTAssertEqual(try log(), ["\(a.id) cancelled"])
        XCTAssertFalse(try fetched(a))
    }

    /// The cancelled bank dialog is still closing: a click on the bank that waits neither starts beside it nor
    /// fetches it twice, and another bank comes after it.
    func testNothingStartsBesideACancelledFetchThatStillCloses() async throws {
        let (a, b, c) = (try XCTUnwrap(easybank), try XCTUnwrap(bhw), try XCTUnwrap(monefit))
        let session = RecordingSession()
        session.isClosing = true
        (model.syncingConnectionID, model.activeSession, model.syncVaultRevision) = (a.id, session, model.vaultRevision)
        model.handle(question(.code), connection: a)
        model.requestFullSync(b)
        try await settle()
        model.skipCurrentSync()
        try await waitUntil("the cancel") { session.cancels == 1 }
        for login in [b, c] { model.requestFullSync(login) }
        try await settle()
        XCTAssertNil(model.activeSession)
        XCTAssertEqual(model.syncQueue.map(\.id), [b.id, c.id])

        session.isClosing = false
        try await waitForQuestion(of: b)
        model.submitCode("111111")
        try await waitForTheEnd()
        XCTAssertEqual(try log(), ["\(a.id) cancelled", "\(b.id) ok", "\(c.id) ok"])
    }

    /// A lock ends the running fetch and forgets the waiting one.
    func testALockLeavesNoFetchBehind() async throws {
        let (a, b) = (try XCTUnwrap(easybank), try XCTUnwrap(bhw))
        let session = RecordingSession()
        (model.syncingConnectionID, model.activeSession) = (a.id, session)
        model.handle(question(.code), connection: a)
        model.requestFullSync(b)
        try await settle()
        model.releaseVaultState()
        try await waitUntil("the end of the bank dialog") { session.cancels == 1 }
        XCTAssertTrue(model.syncingConnectionID == nil && model.activeSession == nil && model.activeChallenge == nil
                      && model.syncQueue.isEmpty)
    }

    /// The first bank asks for a TAN, alone or as the first of a run with the second one, and the third waits.
    private func askWithAWaitingLogin(run: Bool, _ a: BankConnection, _ b: BankConnection, _ c: BankConnection) async throws
        -> RecordingSession {
        let session = RecordingSession()
        session.isClosing = true
        if run {
            model.syncRun = SyncRun(logins: [a, b].map { ($0.id, $0.displayName) })
            model.syncRun?.start(a.id)
            model.syncQueue = [b]
        }
        (model.syncingConnectionID, model.activeSession, model.syncVaultRevision) = (a.id, session, model.vaultRevision)
        model.handle(question(.code), connection: a)
        model.requestFullSync(c)
        try await settle()
        XCTAssertEqual(model.syncQueue.map(\.id), run ? [b.id, c.id] : [c.id])
        return session
    }

    /// Every way to end a fetch while another login waits: "Abbrechen" and "Überspringen" go on with it once the bank
    /// dialog is closed, "Alle abbrechen" and a lock end it too, also when that dialog is closing already.
    func testEveryEndOfAFetchWithALoginThatWaits() async throws {
        let (a, b, c) = (try XCTUnwrap(easybank), try XCTUnwrap(bhw), try XCTUnwrap(monefit))
        let vault = try XCTUnwrap(model.vault)
        for run in [false, true] {
            for closing in [false, true] {
                for end in ["one", "all", "lock"] {
                    let what = "\(run ? "run" : "single"), \(end)\(closing ? " while it closes" : "")"
                    let before = try log().count
                    let session = try await askWithAWaitingLogin(run: run, a, b, c)
                    if closing || end == "one" { model.skipCurrentSync() }
                    if closing { try await waitUntil("the cancel (\(what))") { session.cancels == 1 } }
                    if end == "all" { model.cancelAllSync() }
                    if end == "lock" { model.releaseVaultState() }
                    try await settle()
                    XCTAssertNil(model.activeSession, "nothing starts beside the closing dialog (\(what))")
                    session.isClosing = false
                    if end == "lock" {
                        try await settle()
                        XCTAssertNil(model.syncRun, what)
                        model.useVault(vault, demo: true)
                        model.demoActive = false
                    }
                    if run, end == "one" { try await answerTheRun() }
                    try await waitForTheEnd()
                    try await settle()
                    XCTAssertTrue(model.syncingConnectionID == nil && model.activeChallenge == nil && model.syncQueue.isEmpty, what)
                    let fetched = try log().dropFirst(before).filter { $0.hasSuffix(" ok") }
                    XCTAssertEqual(fetched, end == "one" ? (run ? [b, c] : [c]).map { "\($0.id) ok" } : [], what)
                    if end != "lock" { XCTAssertEqual(model.syncRun?.isFinished, run ? true : nil, what) }
                    model.syncRun = nil
                }
            }
        }
    }

    /// ⌘R over the PIN prompt of a single fetch leaves the prompt and the login that waits behind it alone; a lock ends both.
    func testAllLoginsAreNotFetchedOverAnOpenPrompt() async throws {
        let (a, c) = (try XCTUnwrap(easybank), try XCTUnwrap(monefit))
        XCTAssertTrue(model.setConnectionPin(a.id, nil))
        for lock in [false, true] {
            let before = try log().count, vault = try XCTUnwrap(model.vault)
            model.requestFullSync(a)
            model.requestFullSync(c)
            model.requestSyncAll()
            try await settle()
            XCTAssertNil(model.syncRun)
            XCTAssertEqual(model.pendingLogin?.connection.id, a.id)
            XCTAssertEqual(model.syncQueue.map(\.id), [c.id])
            if lock {
                model.releaseVaultState()
                model.loginPromptDismissed()  // its sheet goes with the lock
                model.useVault(vault, demo: true)
                model.demoActive = false
            } else {
                model.cancelPendingLogin()
            }
            try await waitForTheEnd()
            try await settle()
            XCTAssertEqual(try log().dropFirst(before).map { $0 }, lock ? [] : ["\(c.id) ok"])
        }
    }

    /// "Alle abrufen" with one login while a cancelled bank dialog still closes: the PIN typed for it counts, once.
    func testAPinTypedWhileACancelledFetchClosesIsUsedOnce() async throws {
        let (a, b, c) = (try XCTUnwrap(easybank), try XCTUnwrap(bhw), try XCTUnwrap(monefit))
        for login in [a, b] { XCTAssertTrue(model.setSyncAllIncludes(login.id, false)) }
        XCTAssertTrue(model.setConnectionPin(c.id, nil))
        let session = RecordingSession()
        session.isClosing = true
        (model.syncingConnectionID, model.activeSession, model.syncVaultRevision) = (a.id, session, model.vaultRevision)
        model.handle(question(.code), connection: a)
        model.skipCurrentSync()
        model.requestSyncAll()
        try await waitUntil("the PIN prompt") { model.pendingLogin?.connection.id == c.id }
        model.startSync(c, secret: "12345")
        try await waitUntil("its end") { model.syncingConnectionID == nil }
        session.isClosing = false
        try await waitUntil("the closed dialog") { model.fetchesEnding == 0 }
        try await waitForTheEnd()
        try await settle()
        XCTAssertEqual(try log().filter { $0.hasSuffix(" ok") }, ["\(c.id) ok"])
        XCTAssertNil(model.pendingLogin)
    }

    /// Those that wait keep their order, also when a prompt closes while a cancelled bank dialog still does.
    func testAPromptClosedWhileACancelledFetchClosesKeepsTheOrder() async throws {
        let (a, b, c) = (try XCTUnwrap(easybank), try XCTUnwrap(bhw), try XCTUnwrap(monefit))
        model.fetchesEnding = 1
        model.pendingLogin = PendingLogin(connection: a)
        for login in [b, c] { model.requestFullSync(login) }
        model.cancelPendingLogin()
        XCTAssertEqual(model.syncQueue.map(\.id), [b.id, c.id])
        XCTAssertNil(model.syncingConnectionID)
        model.fetchesEnding = 0
        model.loginPromptDismissed()
        try await waitForQuestion(of: b)
        XCTAssertEqual(model.syncQueue.map(\.id), [c.id])
    }

    // MARK: the same bank twice

    /// Clicks in the same moment, a little later and with the window open: one login at the bank.
    func testSeveralClicksOnOneBankFetchItOnce() async throws {
        let a = try XCTUnwrap(easybank)
        for _ in 0..<2 { model.requestFullSync(a) }
        try await waitUntil("the bank dialog") { model.activeSession != nil }
        let session = model.activeSession
        model.requestFullSync(a)
        try await waitForQuestion(of: a)
        model.requestFullSync(a)
        try await settle()
        XCTAssertTrue(model.activeSession === session)
        XCTAssertTrue(model.syncQueue.isEmpty)
        model.submitCode("111111")
        try await waitForTheEnd()
        XCTAssertEqual(try log(), ["\(a.id) ok"])
    }

    // MARK: the code

    /// Should two bank dialogs ever be open: a code, a poll, "TAN auslassen" and "Abbrechen" go to the one that asked.
    func testAnAnswerGoesOnlyToTheSessionThatAsked() async throws {
        let (a, b) = (try XCTUnwrap(easybank), try XCTUnwrap(bhw))
        let answers: [(String, ChallengeKind, @MainActor (AppModel) -> Void, (RecordingSession) -> Bool)] = [
            ("code", .code, { $0.submitCode("111111") }, { $0.codes == ["111111"] }),
            ("poll", .decoupledPush, { _ in }, { $0.polls > 0 }),
            ("skip", .code, { $0.skipOrder() }, { $0.skips == 1 }),
            ("cancel", .code, { $0.skipCurrentSync() }, { $0.cancels == 1 }),
        ]
        for (what, kind, answer, arrived) in answers {
            let (asking, other) = (RecordingSession(), RecordingSession())
            (model.syncingConnectionID, model.activeSession) = (a.id, asking)
            model.handle(question(kind), connection: a)
            (model.syncingConnectionID, model.activeSession) = (b.id, other)
            answer(model)
            try await waitUntil("the answer (\(what))") { arrived(asking) }
            XCTAssertTrue(other.codes.isEmpty && other.polls + other.skips + other.cancels == 0, what)
            model.cancelSync()
            try await settle()
            model.errorMessage = nil
        }
    }

    #if os(macOS)
    /// A code typed and not sent: the next question starts with an empty field, right away or after a moment without one.
    func testANewQuestionStartsWithAnEmptyField() async throws {
        let (a, b) = (try XCTUnwrap(easybank), try XCTUnwrap(bhw))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 460, height: 520), styleMask: [.titled],
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0  // nothing flashes up on the developer's screen
        window.contentView = NSHostingView(rootView: TwoFactorSheet().environment(model))
        window.makeKeyAndOrderFront(nil)
        defer { window.orderOut(nil); window.contentView = nil }
        func field(in view: NSView?) -> NSTextField? {
            guard let view else { return nil }
            if let field = view as? NSTextField, field.isEditable { return field }
            return view.subviews.lazy.compactMap { field(in: $0) }.first
        }
        for pause in [false, true] {
            model.activeSession = RecordingSession()
            model.handle(question(.code), connection: a)
            try await waitUntil("the field") { field(in: window.contentView) != nil }
            let typed = try XCTUnwrap(field(in: window.contentView))
            XCTAssertTrue(window.makeFirstResponder(typed))
            (window.firstResponder as? NSTextView)?.insertText("111111", replacementRange: NSRange(location: NSNotFound, length: 0))
            try await settle()
            // control: the same question with a new text, as after a wrong TAN, keeps what was typed
            model.activeChallenge?.error = "Bitte erneut eingeben"
            try await settle()
            XCTAssertEqual(field(in: window.contentView)?.stringValue, "111111", "pause: \(pause)")

            if pause { model.activeChallenge = nil; try await settle() }
            model.handle(question(.code), connection: b)
            try await settle()
            XCTAssertEqual(field(in: window.contentView)?.stringValue, "", "pause: \(pause)")
            model.activeChallenge = nil
            try await settle()
        }
    }
    #endif

    // MARK: "Alle Konten abrufen"

    /// Answers every question of the run until it is over.
    private func answerTheRun(line: UInt = #line) async throws {
        try await waitUntil("the end of the run", line: line) {
            if let c = model.activeChallenge, !c.busy { model.submitCode("111111") }
            return model.syncRun?.isFinished == true
        }
    }

    /// A login that still waits in the run, the running one and one the run left out are asked for while the first bank
    /// waits for its TAN. The run fetches each once and ends.
    func testARunEndsWhenALoginIsAskedForMeanwhile() async throws {
        let (a, b, c) = (try XCTUnwrap(easybank), try XCTUnwrap(bhw), try XCTUnwrap(monefit))
        XCTAssertTrue(model.setSyncAllIncludes(c.id, false))
        let logins = model.syncAllConnections()
        XCTAssertEqual(Set(logins.map(\.id)), [a.id, b.id])
        let (first, second) = (logins[0], logins[1])
        model.requestSyncAll()
        try await waitForQuestion(of: first)
        for login in [second, first, c, c] { model.requestFullSync(login) }
        try await settle()
        XCTAssertEqual(model.activeChallenge?.connection.id, first.id)
        XCTAssertEqual(model.syncRun?.status(of: c.id), .waiting, "comes last, visible in the window")

        try await answerTheRun()
        XCTAssertEqual(model.syncRun?.doneCount, 3)
        XCTAssertEqual(try log(), [first, second, c].map { "\($0.id) ok" })
        try await waitForTheEnd()
        XCTAssertNil(model.activeChallenge)
    }

    /// A bank left out by hand is asked for again while the next one waits for its TAN: it comes once more, at the end.
    func testASkippedLoginOfTheRunIsFetchedAgainOnRequest() async throws {
        XCTAssertTrue(model.setSyncAllIncludes(try XCTUnwrap(monefit).id, false))
        let logins = model.syncAllConnections()
        model.requestSyncAll()
        try await waitForQuestion(of: logins[0])
        model.skipCurrentSync()
        try await waitForQuestion(of: logins[1])
        model.requestFullSync(logins[0])
        try await settle()
        XCTAssertEqual(model.syncRun?.status(of: logins[0].id), .waiting)
        XCTAssertEqual(model.activeChallenge?.connection.id, logins[1].id)

        try await answerTheRun()
        XCTAssertEqual(model.syncRun?.doneCount, 2)
        XCTAssertEqual(try log().suffix(2), [logins[1], logins[0]].map { "\($0.id) ok" })
    }

    /// "Alle abrufen" while a cancelled bank dialog still closes: a login that waits for its end is not replaced by it.
    func testARunDoesNotReplaceAWaitingLogin() async throws {
        let (a, c) = (try XCTUnwrap(easybank), try XCTUnwrap(monefit))
        XCTAssertTrue(model.setSyncAllIncludes(c.id, false))
        let session = RecordingSession()
        session.isClosing = true
        (model.syncingConnectionID, model.activeSession, model.syncVaultRevision) = (a.id, session, model.vaultRevision)
        model.handle(question(.code), connection: a)
        model.requestFullSync(c)
        try await settle()
        model.skipCurrentSync()
        model.requestSyncAll()
        try await settle()
        XCTAssertNil(model.syncRun)
        XCTAssertEqual(model.syncQueue.map(\.id), [c.id])
        session.isClosing = false
        try await waitForTheEnd()
        XCTAssertEqual(try log(), ["\(a.id) cancelled", "\(c.id) ok"])

        model.requestSyncAll()  // control: nothing waits any more
        try await waitUntil("the run") { model.syncRun != nil }
    }

    /// The same while the run asks for a PIN: nothing is at a bank then.
    func testARunEndsWhenALoginIsAskedForDuringItsPinPrompt() async throws {
        let c = try XCTUnwrap(monefit)
        XCTAssertTrue(model.setSyncAllIncludes(c.id, false))
        let logins = model.syncAllConnections()
        XCTAssertTrue(model.setConnectionPin(logins[0].id, nil))
        model.requestSyncAll()
        try await waitUntil("the PIN prompt") { model.pendingLogin?.connection.id == logins[0].id }
        for login in [logins[1], c] { model.requestFullSync(login) }
        try await settle()
        XCTAssertEqual(model.pendingLogin?.connection.id, logins[0].id)
        XCTAssertNil(model.syncingConnectionID)
        model.startSync(logins[0], secret: "12345")
        try await answerTheRun()
        XCTAssertEqual(try log(), (logins + [c]).map { "\($0.id) ok" })
    }
}
