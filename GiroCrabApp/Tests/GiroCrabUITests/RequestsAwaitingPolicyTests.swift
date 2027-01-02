import CryptoKit
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// What the user asks for waits a moment while the banking policy is downloaded. A scheduled fetch
/// due in that moment lets it go first, or "Alle Konten abrufen" would not start at all. Neither it
/// nor a second click changes what was asked for (statements, Postbox, one account).
@MainActor
final class RequestsAwaitingPolicyTests: XCTestCase {
    private var model: AppModel!
    private var folder: URL!
    private var fetcher: HeldFetcher?
    private var scheduled: BankConnection!
    private var login: BankConnection!
    private var postboxLogin: BankConnection!
    private var account: Account!
    private let key = Curve25519.Signing.PrivateKey()

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: [], environment: [:]))
        model.bankingPolicy = BankingPolicy(publicKeys: [], store: MemoryBankingPolicyStore(),
                                            fetcher: nil, bundled: nil, distribution: .developerID,
                                            bundleVersion: "1")
        folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        let vault = try Vault.open(path: folder.appendingPathComponent("test.girocrab").path,
                                   key: Data(repeating: 0x54, count: 32))
        // The demo login routes each to the simulated connector, also outside the demo vault.
        let ids = try [
            vault.addBankConnection(connector: .hanseaticBank, displayName: "", loginName: "demo"),
            vault.addBankConnection(connector: .ffb, displayName: "", loginName: "demo"),
            vault.addFintsConnection(blz: "50010517", url: "https://bank.invalid/fints", displayName: "",
                                     loginName: "demo", tanMedium: ""),
        ]
        for id in ids { AppDefaults.store.removeObject(forKey: AutoSync.attemptKey(id)) }
        model.useVault(vault, demo: true)
        // Allow a manual tick without starting the periodic task or marking this as a personal vault.
        model.demoActive = false
        for id in ids { XCTAssertTrue(model.setConnectionPin(id, "12345")) }
        // only the first login is due
        for (id, hours) in zip(ids, [1, 0, 0]) { XCTAssertTrue(model.setSyncSchedule(id, hours)) }
        model.setComdirectPostbox(ids[2], true)
        let logins = try ids.map { id in try XCTUnwrap(model.connections.first { $0.id == id }) }
        (scheduled, login, postboxLogin) = (logins[0], logins[1], logins[2])

        // a first fetch brings the accounts of `login`
        model.requestFullSync(login)
        try await waitUntil("accounts") {
            model.syncingConnectionID == nil && model.accountsByID.values.contains { $0.connectionId == login.id }
        }
        account = try XCTUnwrap(model.accountsByID.values.filter { $0.connectionId == login.id }.min { $0.id < $1.id })
    }

    override func tearDown() async throws {
        fetcher?.release()
        model.cancelAllSync()
        model.releaseVaultState()
        for c in [scheduled, login, postboxLogin] { AppDefaults.store.removeObject(forKey: AutoSync.attemptKey(c!.id)) }
        try? FileManager.default.removeItem(at: folder)
        model = nil
    }

    private func waitUntil(_ what: String, line: UInt = #line, _ condition: () -> Bool) async throws {
        let end = Date().addingTimeInterval(5)
        while !condition() {
            if Date() > end { XCTFail("Timed out waiting for \(what)", line: line); return }
            try await Task.sleep(for: .milliseconds(10))
        }
    }

    /// What a fetch that runs was asked for.
    private struct Fetch: Hashable {
        var login: Int64
        var account: Int64?
        var statements = false
        var postbox = false
    }

    private var runningFetch: Fetch? {
        model.syncingConnectionID.map {
            Fetch(login: $0, account: model.syncingAccountID, statements: model.statementsAccountID != nil,
                  postbox: model.postboxConnectionID != nil)
        }
    }

    private typealias Click = (what: String, click: @MainActor () -> Void, fetch: Fetch)

    /// Everything that asks for something other than a fetch of the whole login.
    private var clicks: [Click] {
        [("statements", { [self] in model.fetchStatements(for: account) },
          Fetch(login: login.id, account: account.id, statements: true)),
         ("Postbox", { [self] in model.fetchComdirectPostbox(postboxLogin) },
          Fetch(login: postboxLogin.id, account: nil, postbox: true)),
         ("one account", { [self] in model.requestSyncAccount(account) },
          Fetch(login: login.id, account: account.id))]
    }

    /// Runs `actions` one after the other while the policy is downloaded. Which of them goes on
    /// first afterwards is not defined, so the tests try every order.
    private func whileThePolicyIsChecked(_ actions: [@MainActor () -> Void]) async throws {
        let held = try holdThePolicy()
        for action in actions {
            action()
            try await waitUntil("policy download") { held.calls == 1 }
        }
        XCTAssertNil(model.syncingConnectionID)
        held.release()
        try await waitUntil("a fetch") { model.syncingConnectionID != nil }
    }

    /// The next request downloads the policy, which ends only with `release()`.
    private func holdThePolicy(rules: String = "[]") throws -> HeldFetcher {
        let openPolicy = Data(#"{"schema":1,"sequence":1,"rules":\#(rules)}"#.utf8)
        let held = HeldFetcher(.success((openPolicy, try key.signature(for: openPolicy))))
        fetcher = held
        model.bankingPolicy = BankingPolicy(publicKeys: [key.publicKey.rawRepresentation.base64EncodedString()],
                                            store: MemoryBankingPolicyStore(), fetcher: held, bundled: nil,
                                            distribution: .developerID, bundleVersion: "0.7.1")
        return held
    }

    /// Ends the fetch of the click; the scheduled one is still due and comes with the next tick.
    private func nextTickFetchesTheScheduledLogin(_ what: String) async throws {
        model.cancelAllSync()
        try await waitUntil("cancelled (\(what))") { model.syncingConnectionID == nil }
        model.syncRun = nil
        model.autoSyncTick()
        try await waitUntil("scheduled fetch (\(what))") { model.syncingConnectionID != nil }
        XCTAssertEqual(model.quietSyncConnectionID, scheduled.id, what)
        model.cancelAllSync()
        AppDefaults.store.removeObject(forKey: AutoSync.attemptKey(scheduled.id))
    }

    func testAClickIsFetchedBeforeTheScheduledLogin() async throws {
        let tick: @MainActor () -> Void = { [self] in model.autoSyncTick() }
        for (name, click, fetch) in clicks {
            for tickFirst in [true, false] {
                let what = "\(name), tick first: \(tickFirst)"
                try await whileThePolicyIsChecked(tickFirst ? [tick, click] : [click, tick])
                XCTAssertNil(model.quietSyncConnectionID, what)
                XCTAssertEqual(runningFetch, fetch, what)
                try await nextTickFetchesTheScheduledLogin(what)
            }
        }
    }

    #if os(macOS)
    /// The menu command for the selected account, which is off while the policy is downloaded.
    func testTheSelectedAccountIsFetchedBeforeTheScheduledLogin() async throws {
        model.sidebarSelection = .account(account.id)
        await model.selectedAccountEligibilityTask?.value
        XCTAssertEqual(model.selectedAccountForSync?.id, account.id)
        try await whileThePolicyIsChecked([{ [self] in model.requestSelectedAccountSync() },
                                           { [self] in model.autoSyncTick() }])
        XCTAssertNil(model.quietSyncConnectionID)
        XCTAssertEqual(runningFetch, Fetch(login: login.id, account: account.id))
        try await nextTickFetchesTheScheduledLogin("selected account")
    }
    #endif

    func testAllAccountsAreFetchedInsteadOfOnlyTheScheduledLogin() async throws {
        // a second login in the run, not due
        XCTAssertTrue(model.setSyncSchedule(login.id, 24))
        for tickFirst in [true, false] {
            let tick: @MainActor () -> Void = { [self] in model.autoSyncTick() }
            let click: @MainActor () -> Void = { [self] in model.requestSyncAll() }
            try await whileThePolicyIsChecked(tickFirst ? [tick, click] : [click, tick])
            let what = "tick first: \(tickFirst)"
            XCTAssertNil(model.quietSyncConnectionID, what)
            XCTAssertNotNil(model.syncRun?.status(of: scheduled.id), what)
            XCTAssertNotNil(model.syncRun?.status(of: login.id), what)
            try await nextTickFetchesTheScheduledLogin(what)
        }
    }

    /// Two clicks in that moment: one is fetched after the other, each what it asked for. The same button twice is
    /// one fetch.
    func testTwoClicksBothFetchWhatTheyAskedFor() async throws {
        let whole: [Click] = [login, scheduled].map { c in
            ("whole login \(c!.id)", { [self] in model.requestFullSync(c!) }, Fetch(login: c!.id, account: nil))
        }
        for first in clicks + whole {
            for second in clicks + whole {
                let what = "\(first.what), then \(second.what)"
                try await whileThePolicyIsChecked([first.click, second.click])
                var fetches: [Fetch?] = [runningFetch]
                let generation = model.syncGeneration
                end()
                if first.what == second.what {
                    try await Task.sleep(for: .milliseconds(50))
                    XCTAssertEqual(model.syncGeneration, generation, what)
                    XCTAssertEqual(fetches, [first.fetch], what)
                    continue
                }
                try await waitUntil("second fetch (\(what))") {
                    model.syncGeneration != generation && model.syncingConnectionID != nil
                }
                fetches.append(runningFetch)
                XCTAssertEqual(Set(fetches), [first.fetch, second.fetch], what)
                model.cancelAllSync()
                XCTAssertNil(model.syncingConnectionID, what)
            }
        }
    }

    /// Another vault was shown while a click waited, for the policy or behind another fetch: its
    /// account may be another one there. The click is gone, also back in its own vault.
    func testAWaitingClickEndsWithItsVault() async throws {
        let own = try XCTUnwrap(model.vault)
        let other = try Vault.open(path: folder.appendingPathComponent("other.girocrab").path,
                                   key: Data(repeating: 0x55, count: 32))
        for (name, click, _) in clicks {
            let fetcher = try holdThePolicy()
            click()
            try await waitUntil("policy download") { fetcher.calls == 1 }
            model.useVault(other, demo: true)
            model.useVault(own, demo: true)
            model.demoActive = false
            fetcher.release()
            try await Task.sleep(for: .milliseconds(100))
            XCTAssertNil(model.syncingConnectionID, name)
            XCTAssertNil(model.statementsAccountID, "the button is on again (\(name))")
        }

        try await whileThePolicyIsChecked([clicks[0].click, clicks[1].click])
        XCTAssertEqual(model.syncQueue.count, 1)
        XCTAssertNotNil(runningFetch)
        model.useVault(other, demo: true)
        XCTAssertTrue(model.syncQueue.isEmpty)
        XCTAssertNil(runningFetch)
        XCTAssertNil(model.statementsAccountID)
        XCTAssertNil(model.postboxConnectionID)
    }

    /// Restoring a backup discards an open PIN prompt or browser login and its account target.
    /// A fresh account request still fetches only that account.
    func testAPromptEndsWithItsReplacedVault() throws {
        XCTAssertTrue(model.setConnectionPin(login.id, nil))
        for browser in [false, true] {
            model.requestSyncAccount(account)
            XCTAssertNotNil(model.pendingLogin)
            if browser { (model.pendingLogin, model.webLoginConnection) = (nil, login) }
            model.useVault(try XCTUnwrap(model.vault), demo: true)
            model.demoActive = false
            XCTAssertNil(model.pendingLogin, "browser: \(browser)")
            XCTAssertNil(model.webLoginConnection, "browser: \(browser)")
            XCTAssertNil(model.syncAccountID, "browser: \(browser)")
            XCTAssertNil(runningFetch, "browser: \(browser)")
            model.requestSyncAccount(account)
            XCTAssertNotNil(model.pendingLogin)
            model.startSync(login, secret: "12345")  // what the fresh prompt does
            XCTAssertEqual(runningFetch, Fetch(login: login.id, account: account.id), "browser: \(browser)")
            model.cancelAllSync()
        }
    }

    /// The first of two clicks fails: the second is fetched once its alert or prompt is closed, or
    /// after the first was tried again.
    func testAClickIsFetchedAfterTheOneBeforeItFailed() async throws {
        // the buttons of the alert (`ModelErrorAlert`)
        let ok: @MainActor () -> Void = { [self] in model.errorMessage = nil }
        let retry: @MainActor () -> Void = { [self] in
            let again = model.errorRetry
            model.errorOnClose = nil
            model.errorMessage = nil
            again?()
        }
        let endings: [(what: String, error: CoreError, close: @MainActor () -> Void)] = [
            ("OK", .Network(message: "offline"), ok),
            ("retry", .Network(message: "offline"), retry),
            ("no FinTS registration", .MissingSetting(key: "fints.product_id"), ok),
            ("setup form", .MissingSetting(key: "test"), { [self] in model.cancelSetupRequest() }),
            ("browser login", .BrowserLoginRequired(message: ""), { [self] in model.cancelWebLogin() }),
        ]
        let (first, second) = (clicks[0], clicks[1])
        for (what, error, close) in endings {
            try await whileThePolicyIsChecked([first.click, second.click])
            let failed = try XCTUnwrap(runningFetch)
            let waiting = failed == first.fetch ? second.fetch : first.fetch
            model.finishSync(error: error)
            XCTAssertNil(model.syncingConnectionID, "not behind the alert or prompt (\(what))")
            close()
            if what == "retry" {
                try await waitUntil(what) { model.syncingConnectionID == failed.login }
                end()
            }
            try await waitUntil("second click (\(what))") { model.syncingConnectionID == waiting.login }
            XCTAssertEqual(runningFetch, waiting, what)
            model.cancelAllSync()
        }
    }

    /// The security lock stops one login: a click that waits for another one is still fetched, and
    /// keeps its target while it runs.
    func testALockOfOneLoginLeavesAWaitingClickForAnother() async throws {
        let vault = try XCTUnwrap(model.vault)
        let id = try vault.addFintsConnection(blz: "50010517", url: "https://bank.invalid/fints", displayName: "",
                                              loginName: "test", tanMedium: "")
        model.useVault(vault, demo: true)
        model.demoActive = false
        let locked = try XCTUnwrap(model.connections.first { $0.id == id })
        let rule = #"[{"distribution":["developer-id"],"minimumVersion":"0.7.2","connectors":["fints"]}]"#
        try holdThePolicy(rules: rule).release()
        (model.syncQueue, model.queuedSyncTargets) = ([login], [login.id: [SyncTargets(statementsAccountID: account.id)]])
        model.requestFullSync(locked)
        try await waitUntil("lock") { model.errorMessage != nil }
        XCTAssertNil(model.syncingConnectionID)
        model.errorMessage = nil
        let statements = Fetch(login: login.id, account: account.id, statements: true)
        try await waitUntil("waiting click") { model.syncingConnectionID != nil && model.activeSession != nil }
        XCTAssertEqual(runningFetch, statements)
        model.requestFullSync(locked)
        try await waitUntil("lock") { model.errorMessage != nil }
        XCTAssertTrue(runningFetch == nil || runningFetch == statements)  // it may have ended by itself
    }

    /// Another fetch began while the click waited and is at the bank already: the click waits for its
    /// end, and only then asks for the PIN.
    func testAClickWaitsForAFetchThatBeganMeanwhile() async throws {
        XCTAssertTrue(model.setConnectionPin(login.id, nil))
        let fetcher = try holdThePolicy()
        model.requestSyncAccount(account)
        try await waitUntil("policy download") { fetcher.calls == 1 }
        model.startSync(scheduled, secret: "12345")
        try await waitUntil("bank dialog") { model.activeSession != nil }
        fetcher.release()
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertNil(model.pendingLogin)
        XCTAssertEqual(model.syncQueue.map(\.id), [login.id])

        end()
        try await waitUntil("PIN prompt") { model.pendingLogin?.connection.id == login.id }
        model.startSync(login, secret: "12345")
        XCTAssertEqual(runningFetch, Fetch(login: login.id, account: account.id))
    }

    /// The answered setup form is gone before its fetch may start: that one still comes first, and those behind it
    /// keep their order.
    func testAnAnsweredSetupIsFetchedBeforeThoseThatWait() async throws {
        let request = SetupRequest(connection: login, keys: [])
        model.setupRequest = request
        for c in [postboxLogin!, scheduled!] { model.requestFullSync(c) }
        XCTAssertEqual(model.syncQueue.map(\.id), [postboxLogin.id, scheduled.id])
        let held = try holdThePolicy()
        model.completeSetup(request, values: [:])
        try await waitUntil("policy download") { held.calls == 1 }
        model.loginPromptDismissed()
        held.release()
        for c in [login!, postboxLogin!, scheduled!] {
            try await waitUntil("fetch of \(c.id)") { model.syncingConnectionID != nil }
            XCTAssertEqual(model.syncingConnectionID, c.id)
            end()
        }
    }

    /// Everything asked for while another login's PIN prompt is open comes after it, each as it was asked for and in
    /// that order, also several things of one login. The same button twice is one fetch.
    func testDifferentRequestsForOneLoginAllWait() async throws {
        model.pendingLogin = PendingLogin(connection: scheduled)
        model.fetchStatements(for: account)
        for _ in 0..<2 { model.requestFullSync(login) }
        model.fetchComdirectPostbox(postboxLogin)
        model.requestSyncAccount(account)
        model.fetchStatements(for: account)
        XCTAssertEqual(model.syncQueue.map(\.id), [login.id, login.id, postboxLogin.id, login.id])
        model.cancelPendingLogin()
        let whole = Fetch(login: login.id, account: nil), statements = Fetch(login: login.id, account: account.id, statements: true)
        for fetch in [statements, whole, clicks[1].fetch, clicks[2].fetch] {
            try await waitUntil("fetch") { model.syncingConnectionID != nil }
            XCTAssertEqual(runningFetch, fetch)
            end()
        }
        XCTAssertTrue(model.syncingConnectionID == nil && model.syncQueue.isEmpty)
    }

    /// Two things of one login while its own PIN prompt is open: the PIN is for the first one, and the second one asks
    /// again after it. "Abbrechen" ends only the first one.
    func testAnotherRequestDuringTheOwnPinPromptComesAfterIt() async throws {
        XCTAssertTrue(model.setConnectionPin(login.id, nil))
        let whole: Click = ("whole login", { [self] in model.requestFullSync(login) }, Fetch(login: login.id, account: nil))
        for (first, second) in [(clicks[0], whole), (whole, clicks[0]), (clicks[2], clicks[0])] {
            for cancel in [false, true] {
                let what = "\(first.what), \(second.what)\(cancel ? ", cancelled" : "")"
                first.click()
                let prompt = try XCTUnwrap(model.pendingLogin?.id)
                for _ in 0..<2 { second.click() }
                XCTAssertEqual(model.pendingLogin?.id, prompt, what)
                XCTAssertEqual(model.syncQueue.map(\.id), [login.id], what)
                if cancel {
                    model.cancelPendingLogin()
                } else {
                    model.startSync(login, secret: "12345")
                    XCTAssertEqual(runningFetch, first.fetch, what)
                    end()
                }
                XCTAssertNotNil(model.pendingLogin, what)
                XCTAssertNotEqual(model.pendingLogin?.id, prompt, what)
                model.startSync(login, secret: "12345")
                XCTAssertEqual(runningFetch, second.fetch, what)
                end()
                XCTAssertTrue(model.syncingConnectionID == nil && model.syncQueue.isEmpty && model.pendingLogin == nil, what)
            }
        }
    }

    /// The same prompt in a run: the run fetches the login whole, whatever is asked for meanwhile.
    func testARunFetchesTheLoginWholeAfterAClickDuringItsPinPrompt() async throws {
        XCTAssertTrue(model.setConnectionPin(login.id, nil))
        var run = SyncRun(logins: [(login.id, ""), (postboxLogin.id, "")])
        run.start(login.id)
        (model.syncRun, model.syncQueue, model.pendingLogin) = (run, [postboxLogin], PendingLogin(connection: login))
        model.fetchStatements(for: account)
        model.startSync(login, secret: "12345")
        XCTAssertEqual(runningFetch, Fetch(login: login.id, account: nil))
    }

    /// "Alle abrufen" waited for the policy while a single fetch asked for its PIN: it does not replace that prompt.
    func testARunDoesNotStartOverAPromptThatCameMeanwhile() async throws {
        let held = try holdThePolicy()
        model.requestSyncAll()
        try await waitUntil("policy download") { held.calls == 1 }
        let prompt = PendingLogin(connection: login)
        model.pendingLogin = prompt
        held.release()
        try await waitUntil("the end of the check") { model.fetchesStarting.isEmpty }
        XCTAssertNil(model.syncRun)
        XCTAssertNil(model.syncingConnectionID)
        XCTAssertEqual(model.pendingLogin?.id, prompt.id)
    }

    /// The lock keeps the browser login of a bank from opening: a login that waits is next once the alert is closed.
    func testALockedBrowserLoginGoesOnWithTheNext() async throws {
        let id = try XCTUnwrap(model.vault).addFintsConnection(blz: "50010517", url: "https://bank.invalid/fints", displayName: "",
                                                              loginName: "test", tanMedium: "")
        model.reloadAccounts()
        let locked = try XCTUnwrap(model.connections.first { $0.id == id })
        let rule = #"[{"distribution":["developer-id"],"minimumVersion":"0.7.2","connectors":["fints"]}]"#
        try holdThePolicy(rules: rule).release()
        await model.bankingPolicy.refresh()
        (model.syncQueue, model.queuedSyncTargets) = ([login], [login.id: [SyncTargets()]])
        model.webLoginConnection = locked
        XCTAssertNil(model.webLoginConnection)
        XCTAssertNotNil(model.errorMessage)
        XCTAssertNil(model.syncingConnectionID)
        model.errorMessage = nil
        try await waitUntil("fetch") { model.syncingConnectionID == login.id }
    }

    /// The alert of a failed fetch is still open, maybe behind the settings: a login that waits is clicked again and
    /// starts at once. It is fetched once, and what else waits comes after it.
    func testAWaitingLoginClickedAgainOverAnAlertIsFetchedOnce() async throws {
        model.requestFullSync(scheduled)
        model.requestFullSync(postboxLogin)
        model.queuedSyncTargets[login.id] = [SyncTargets(statementsAccountID: account.id), SyncTargets()]
        model.syncQueue += [login, login]
        model.finishSync(error: CoreError.Network(message: "test"))
        XCTAssertNotNil(model.errorMessage)
        XCTAssertNil(model.syncingConnectionID)
        model.requestFullSync(login)
        XCTAssertEqual(runningFetch, Fetch(login: login.id, account: nil))
        XCTAssertEqual(model.syncQueue.map(\.id), [postboxLogin.id, login.id])
        model.errorMessage = nil
        end()
        XCTAssertEqual(runningFetch, Fetch(login: postboxLogin.id, account: nil))
        end()
        XCTAssertEqual(runningFetch, Fetch(login: login.id, account: account.id, statements: true))
        end()
        XCTAssertTrue(model.syncingConnectionID == nil && model.syncQueue.isEmpty)
    }

    /// "Erneut versuchen" fetches the same again, at once and behind another login.
    func testARetryFetchesTheSameAgain() async throws {
        for (what, click, fetch) in clicks {
            for waits in [false, true] {
                click()
                XCTAssertEqual(runningFetch, fetch, what)
                model.finishSync(error: CoreError.Network(message: "test"))
                XCTAssertNil(model.statementsAccountID, "its button is on again (\(what))")
                let retry = try XCTUnwrap(model.errorRetry)
                model.errorMessage = nil
                if waits { model.requestFullSync(scheduled) }
                retry()
                if waits {
                    XCTAssertEqual(model.syncQueue.map(\.id), [fetch.login], what)
                    end()
                }
                XCTAssertEqual(runningFetch, fetch, "\(what), waits: \(waits)")
                end()
            }
        }
    }

    /// The same while a single fetch asks for its PIN in that window, or while a cancelled one still closes: the prompt
    /// stays, nothing starts beside the closing session, and the retried login comes next.
    func testARetryInTheWindowWaitsForAPromptAndAClosingSession() throws {
        var run = SyncRun(logins: [(scheduled.id, ""), (login.id, "")])
        for c in run.entries { run.fail(c.connectionID, message: "") }
        model.syncRun = run
        XCTAssertTrue(model.setConnectionPin(postboxLogin.id, nil))
        clicks[1].click()
        let prompt = try XCTUnwrap(model.pendingLogin?.id)
        for closing in [false, true] {
            if closing { model.fetchesEnding = 1 }
            model.toast = nil
            model.retryInSyncRun(scheduled.id)
            XCTAssertEqual(model.pendingLogin?.id, closing ? nil : prompt)
            XCTAssertNil(model.syncingConnectionID, "closing: \(closing)")
            XCTAssertEqual(model.syncRun, run, "closing: \(closing)")
            XCTAssertEqual(model.syncQueue.map(\.id), [scheduled.id], "closing: \(closing)")
            XCTAssertEqual(model.toast?.contains(scheduled.displayName), true, "closing: \(closing)")
            if closing {
                model.fetchesEnding = 0
                model.loginPromptDismissed()
            } else {
                model.startSync(postboxLogin, secret: "12345")
                XCTAssertEqual(runningFetch, clicks[1].fetch)
                end()
            }
            XCTAssertEqual(runningFetch, Fetch(login: scheduled.id, account: nil), "closing: \(closing)")
            end()
        }
    }

    /// "Erneut versuchen" in the window of a finished run for the login whose Postbox is just being fetched: that fetch
    /// fails, and the PIN asked for then is for the whole login.
    func testAFailedFetchDoesNotChangeTheOneAfterIt() throws {
        XCTAssertTrue(model.setConnectionPin(postboxLogin.id, nil))
        var run = SyncRun(logins: [(postboxLogin.id, ""), (login.id, "")])
        for c in run.entries { run.fail(c.connectionID, message: "") }
        model.syncRun = run
        clicks[1].click()
        model.startSync(postboxLogin, secret: "12345")
        XCTAssertEqual(runningFetch, clicks[1].fetch)
        model.retryInSyncRun(postboxLogin.id)
        model.finishSync(error: CoreError.Network(message: "test"))
        XCTAssertEqual(model.pendingLogin?.connection.id, postboxLogin.id)
        model.startSync(postboxLogin, secret: "12345")
        XCTAssertEqual(runningFetch, Fetch(login: postboxLogin.id, account: nil))
    }

    /// The same for "Mit GiroCrab-Registrierung erneut versuchen", with and without the PIN of the failed attempt.
    func testARetryWithTheOtherRegistrationFetchesTheSameAgain() throws {
        model.fintsBuiltinAvailable = true
        for secret in [nil, "12345"] {
            model.fintsProductIDSource = "own"
            clicks[1].click()
            model.failedSyncSecret = secret
            model.finishSync(error: CoreError.Bank(code: "9078", message: "test"))
            let retry = try XCTUnwrap(model.errorAlternatives.last)
            XCTAssertEqual(retry.title, String(localized: "Mit GiroCrab-Registrierung erneut versuchen"))
            model.errorMessage = nil
            retry.action()
            XCTAssertEqual(runningFetch, clicks[1].fetch, "PIN: \(secret != nil)")
            end()
        }
        // without an own ID the app takes GiroCrab's by itself
        model.fintsProductIDMode = "own"
        clicks[1].click()
        model.finishSync(error: CoreError.MissingSetting(key: "fints.product_id"))
        XCTAssertEqual(runningFetch, clicks[1].fetch, "by itself")
        end()
    }

    /// "Erneut versuchen" in the window of a finished run while a request for less than a login waits: the run does not
    /// take that one along as a whole login. The retried login comes after it, and a notice says so.
    func testARetryInTheWindowLeavesARequestThatWaitsAsItIs() async throws {
        for (what, click, fetch) in clicks {
            var run = SyncRun(logins: [(scheduled.id, ""), (fetch.login, "")])
            for c in run.entries { run.fail(c.connectionID, message: "") }
            model.syncRun = run
            model.toast = nil
            model.fetchesEnding = 1
            click()
            for _ in 0..<2 { model.retryInSyncRun(scheduled.id) }
            XCTAssertEqual(model.syncRun, run, what)
            XCTAssertEqual(model.syncQueue.map(\.id), [fetch.login, scheduled.id], what)
            XCTAssertEqual(model.toast?.contains(scheduled.displayName), true, what)
            model.fetchesEnding = 0
            model.loginPromptDismissed()
            for next in [fetch, Fetch(login: scheduled.id, account: nil)] {
                XCTAssertEqual(runningFetch, next, what)
                end()
            }
            XCTAssertTrue(model.syncingConnectionID == nil && model.syncQueue.isEmpty, what)
        }
    }

    #if os(macOS)
    /// "Ausgewähltes Konto abrufen" while a cancelled bank dialog still closes: afterwards that account, not the login.
    func testTheSelectedAccountIsKeptWhileItWaits() async throws {
        model.sidebarSelection = .account(account.id)
        await model.selectedAccountEligibilityTask?.value
        model.fetchesEnding = 1
        model.requestSelectedAccountSync()
        XCTAssertNil(model.syncingConnectionID)
        XCTAssertEqual(model.syncQueue.map(\.id), [login.id])
        model.fetchesEnding = 0
        model.loginPromptDismissed()
        try await waitUntil("fetch") { model.syncingConnectionID != nil }
        XCTAssertEqual(runningFetch, Fetch(login: login.id, account: account.id))
        XCTAssertEqual(model.strictAccountSyncConnectionID, login.id)
    }

    /// The same when another login asked for its PIN while the policy was checked: it waits instead of being dropped.
    func testTheSelectedAccountWaitsForAPromptThatCameMeanwhile() async throws {
        model.sidebarSelection = .account(account.id)
        await model.selectedAccountEligibilityTask?.value
        let held = try holdThePolicy()
        model.requestSelectedAccountSync()
        try await waitUntil("policy download") { held.calls == 1 }
        model.pendingLogin = PendingLogin(connection: postboxLogin)
        held.release()
        try await waitUntil("the end of the check") { model.fetchesStarting.isEmpty }
        XCTAssertEqual(model.syncQueue.map(\.id), [login.id])
        model.cancelPendingLogin()
        try await waitUntil("fetch") { model.syncingConnectionID != nil }
        XCTAssertEqual(runningFetch, Fetch(login: login.id, account: account.id))
        XCTAssertEqual(model.strictAccountSyncConnectionID, login.id)
    }
    #endif

    /// A login left out of the run is asked for again, then "Alle abbrechen": it does not start by itself afterwards,
    /// also when the policy would still have to be checked for it.
    func testCancellingTheRunEndsARequestForASkippedLogin() async throws {
        for c in [login!, postboxLogin!] { XCTAssertTrue(model.setSyncSchedule(c.id, 24)) }
        XCTAssertTrue(model.setSyncAllIncludes(scheduled.id, false))
        model.requestSyncAll()
        try await waitUntil("first bank dialog") { model.activeSession != nil }
        let first = try XCTUnwrap(model.connections.first { $0.id == model.syncingConnectionID })
        model.skipCurrentSync()
        try await waitUntil("second bank dialog") { model.activeSession != nil && model.syncingConnectionID != first.id }
        let held = try holdThePolicy()
        model.requestFullSync(first)
        try await Task.sleep(for: .milliseconds(50))
        model.cancelAllSync()
        held.release()
        try await waitUntil("the end of the run") { model.syncingConnectionID == nil }
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertNil(model.syncingConnectionID)
        XCTAssertTrue(model.syncQueue.isEmpty)
        XCTAssertEqual(model.syncRun?.skippedCount, 2)
    }

    /// "Alle Konten abrufen" began while the click waited and fetches the same login: whole, and it
    /// goes on to its end. Also when it still asks for the PIN.
    func testARunIsNotChangedByAClickThatWaited() async throws {
        for c in [login!, postboxLogin!] { XCTAssertTrue(model.setSyncSchedule(c.id, 24)) }
        XCTAssertTrue(model.setSyncAllIncludes(scheduled.id, false))
        let noPolicy = model.bankingPolicy
        for (click, pin) in [(clicks[0], "12345"), (clicks[2], "12345"), (clicks[0], nil), (clicks[2], nil)] {
            let what = "\(click.what), \(pin == nil ? "PIN prompt" : "PIN stored")"
            XCTAssertTrue(model.setConnectionPin(login.id, pin))
            let fetcher = try holdThePolicy()
            click.click()
            try await waitUntil("policy download") { fetcher.calls == 1 }
            model.bankingPolicy = noPolicy  // the run does not wait
            model.requestSyncAll()
            if pin != nil { try await waitUntil("bank dialog (\(what))") { model.activeSession != nil } }
            let prompt = model.pendingLogin?.id
            XCTAssertEqual(prompt == nil, pin != nil, what)
            fetcher.release()
            try await Task.sleep(for: .milliseconds(100))
            XCTAssertEqual(model.pendingLogin?.id, prompt, what)
            if pin == nil { model.startSync(login, secret: "12345") }
            XCTAssertEqual(runningFetch, Fetch(login: login.id, account: nil), what)
            try await waitUntil("bank dialog (\(what))") { model.activeSession != nil }

            end()
            try await waitUntil("next login (\(what))") {
                model.syncingConnectionID == postboxLogin.id && model.activeSession != nil
            }
            end()
            XCTAssertEqual(model.syncRun?.isFinished, true, what)
            model.cancelAllSync()
            model.syncRun = nil
        }
    }

    /// A backup restored while the next login waits for policy discards the old run.
    func testARunEndsWithItsReplacedVault() async throws {
        for c in [login!, postboxLogin!] { XCTAssertTrue(model.setSyncSchedule(c.id, 24)) }
        XCTAssertTrue(model.setSyncAllIncludes(scheduled.id, false))
        model.requestSyncAll()
        try await waitUntil("bank dialog") { model.activeSession != nil }
        let fetcher = try holdThePolicy()
        end()
        try await waitUntil("policy download") { fetcher.calls == 1 }
        model.useVault(try XCTUnwrap(model.vault), demo: true)
        model.demoActive = false
        XCTAssertNil(model.syncRun)
        XCTAssertTrue(model.syncQueue.isEmpty)
        XCTAssertTrue(model.fetchesStarting.isEmpty)
        fetcher.release()
        try await waitUntil("the end of the check") { model.requestsAwaitingPolicy == 0 }
        XCTAssertNil(model.syncRun)
        XCTAssertNil(runningFetch)
        XCTAssertNil(model.pendingLogin)
    }

    /// Another login is asked for while a fetch runs. It waits without a PIN prompt and does not take what the running
    /// fetch was asked for: that one still reports its statements. On iOS the click closes the settings first.
    func testAClickLeavesTheRunningFetchItsTarget() async throws {
        XCTAssertTrue(model.setConnectionPin(scheduled.id, nil))
        model.fetchStatements(for: account)
        try await waitUntil("bank dialog") { model.activeSession != nil }
        for iOS in [false, true] {
            model.showSettings = iOS
            model.requestFullSync(scheduled)
            if iOS { model.settingsDismissed() }
            XCTAssertNil(model.pendingLogin, "iOS: \(iOS)")
            XCTAssertEqual(model.syncQueue.map(\.id), [scheduled.id], "iOS: \(iOS)")
            XCTAssertEqual(runningFetch, Fetch(login: login.id, account: account.id, statements: true), "iOS: \(iOS)")
        }
    }

    /// A third click waits for both before it, asks for its PIN only then, and is gone when that is cancelled.
    func testAThirdClickAsksForItsPinAfterBothBeforeIt() async throws {
        XCTAssertTrue(model.setConnectionPin(scheduled.id, nil))
        let noPolicy = model.bankingPolicy
        try await whileThePolicyIsChecked([clicks[0].click, clicks[1].click])
        model.bankingPolicy = noPolicy  // nothing below waits
        try await waitUntil("bank dialog") { model.activeSession != nil }
        let running = runningFetch, waiting = model.syncQueue.map(\.id)
        XCTAssertEqual(waiting.count, 1)
        model.requestFullSync(scheduled)
        XCTAssertNil(model.pendingLogin)
        XCTAssertEqual(runningFetch, running)
        XCTAssertEqual(model.syncQueue.map(\.id), waiting + [scheduled.id])

        end()
        XCTAssertEqual(model.syncingConnectionID, waiting[0])
        end()
        XCTAssertEqual(model.pendingLogin?.connection.id, scheduled.id)
        model.cancelPendingLogin()
        XCTAssertTrue(model.syncingConnectionID == nil && model.syncQueue.isEmpty)
    }

    /// "Erneut versuchen" in the window of a finished run fetches the whole login, also after one of
    /// its accounts had waited behind another fetch.
    func testARetryInTheWindowFetchesTheWholeLogin() async throws {
        try await whileThePolicyIsChecked([clicks[2].click, clicks[1].click])
        end()
        try await waitUntil("second fetch") { model.syncQueue.isEmpty && model.syncingConnectionID != nil }
        end()
        XCTAssertNil(model.syncingConnectionID)
        var run = SyncRun(logins: [(login.id, ""), (postboxLogin.id, "")])
        run.fail(login.id, message: "")
        run.fail(postboxLogin.id, message: "")
        model.syncRun = run
        for c in [login!, postboxLogin!] { model.retryInSyncRun(c.id) }
        for c in [login!, postboxLogin!] {
            try await waitUntil("retry") { model.syncingConnectionID == c.id }
            XCTAssertEqual(runningFetch, Fetch(login: c.id, account: nil))
            end()
        }
    }

    /// Ends the running fetch as the bank would.
    private func end() {
        guard let connection = model.connections.first(where: { $0.id == model.syncingConnectionID }) else {
            return XCTFail("nothing runs")
        }
        model.handle(.finished(summary: SyncSummary(accountsUpdated: 1, transactionsImported: 0,
                                                    transactionsCategorized: 0, transactionsSkippedArchived: 0,
                                                    newAccounts: [], revokedAccounts: [], postboxDocuments: nil,
                                                    warnings: [], hints: [])), connection: connection)
    }
}
