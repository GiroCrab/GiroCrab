import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// The bank dialog of a scheduled fetch; its end comes from the test.
@MainActor
private final class ScheduledSession: SyncSessionDriving {
    var cancelled = false
    /// The bank has not answered yet: like the core's, every `cancel()` waits for it.
    var bankIsSlow = false
    func poll() async throws -> SyncStep { throw CoreError.SessionClosed }
    func isFetching() -> Bool { false }
    func submitCode(code: String) async throws -> SyncStep { throw CoreError.SessionClosed }
    func skip() async throws -> SyncStep { throw CoreError.SessionClosed }
    func cancel() async {
        cancelled = true
        while bankIsSlow { try? await Task.sleep(for: .milliseconds(5)) }
    }
}

/// The window of "Alle abrufen" stays open after the run when a login failed or was skipped.
/// It only shows a result then, so scheduled fetches go on behind it (#1997).
@MainActor
final class FinishedSyncWindowTests: XCTestCase {
    private var model: AppModel!
    private var folder: URL!
    private var scheduled: BankConnection!
    private var failed: BankConnection!
    private var skipped: BankConnection!
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    /// How a scheduled fetch can end.
    private enum End: CaseIterable { case fetched, error, approvalDemanded }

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
        let ids = try [ConnectorKind.hanseaticBank, .fordMoney, .opelDirektbank].map {
            try vault.addBankConnection(connector: $0, displayName: "", loginName: "demo")
        }
        for id in ids { AppDefaults.store.removeObject(forKey: AutoSync.attemptKey(id)) }
        model.useVault(vault, demo: true)
        // Allow a manual tick without starting the periodic task or marking this as a personal vault.
        model.demoActive = false
        for id in ids { XCTAssertTrue(model.setConnectionPin(id, "12345")) }
        // only the first login has an interval
        for (id, hours) in zip(ids, [1, 0, 0]) { XCTAssertTrue(model.setSyncSchedule(id, hours)) }
        let logins = try ids.map { id in try XCTUnwrap(model.connections.first { $0.id == id }) }
        (scheduled, failed, skipped) = (logins[0], logins[1], logins[2])
    }

    override func tearDown() async throws {
        model.cancelAllSync()
        model.releaseVaultState()
        for c in [scheduled, failed, skipped] { AppDefaults.store.removeObject(forKey: AutoSync.attemptKey(c!.id)) }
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

    /// The window after a run: one login fetched, one failed, one skipped.
    private func finishedRun() -> SyncRun {
        var run = SyncRun(logins: [scheduled, failed, skipped].map { ($0.id, $0.displayName) })
        run.finish(scheduled.id, imported: 3, detail: nil)
        run.fail(failed.id, message: "Zeitüberschreitung")
        run.skip(skipped.id, reason: AppModel.skippedByUser)
        return run
    }

    /// The scheduled fetch is at the bank.
    private func startScheduledFetch() -> ScheduledSession {
        let session = ScheduledSession()
        model.quietSyncConnectionID = scheduled.id
        model.syncingConnectionID = scheduled.id
        model.activeSession = session
        return session
    }

    func testReplacingVaultRetiresOldFetchAndWaitsForItsBankDialog() async throws {
        let session = startScheduledFetch()
        session.bankIsSlow = true
        defer { session.bankIsSlow = false }
        let replacement = try Vault.open(path: folder.appendingPathComponent("replacement.girocrab").path,
                                         key: Data(repeating: 0x55, count: 32))
        model.useVault(replacement, demo: true)
        XCTAssertNil(model.activeSession)
        XCTAssertNil(model.syncingConnectionID)
        XCTAssertEqual(model.fetchesEnding, 1)
        XCTAssertTrue(model.fetchUsesBankDialog)
        try await waitUntil("Retired bank dialog is cancelling") { session.cancelled }
        XCTAssertEqual(model.fetchesEnding, 1)
        session.bankIsSlow = false
        try await waitUntil("Retired bank dialog closed") { self.model.fetchesEnding == 0 }
        XCTAssertNil(model.syncingConnectionID)
        XCTAssertFalse(model.fetchUsesBankDialog)
    }

    func testUnlockFromDemoRetiresFetchBeforeItsTaskStarts() async throws {
        let hadRealData = AppDefaults.store.object(forKey: "girocrab.hasRealData")
        defer { AppDefaults.store.set(hadRealData, forKey: "girocrab.hasRealData") }
        let replacement = try Vault.open(path: folder.appendingPathComponent("replacement.girocrab").path,
                                         key: Data(repeating: 0x55, count: 32))
        model.demoActive = true
        model.startSync(scheduled, secret: "demo")
        XCTAssertEqual(model.syncingConnectionID, scheduled.id)
        model.vaultState = .unlocking
        await model.useOwnVaultAfterUnlock(replacement, hop: Task {})
        model.stopAutoSync()
        XCTAssertNil(model.syncingConnectionID)
        XCTAssertNil(model.activeSession)
        XCTAssertFalse(model.fetchUsesBankDialog)
        XCTAssertEqual(model.vaultState, .open)
    }

    func testRestoringSameVaultKeepsAnAlreadyClosingDialogCounted() async throws {
        let session = startScheduledFetch()
        session.bankIsSlow = true
        defer { session.bankIsSlow = false }
        let same = try XCTUnwrap(model.vault)
        model.cancelSync()
        try await waitUntil("Original bank dialog is cancelling") { session.cancelled }
        XCTAssertEqual(model.fetchesEnding, 1)
        model.useVault(same, demo: true)
        XCTAssertEqual(model.fetchesEnding, 1, "Do not cancel the old session a second time")
        XCTAssertTrue(model.fetchUsesBankDialog)
        session.bankIsSlow = false
        try await waitUntil("Original bank dialog closed") { self.model.fetchesEnding == 0 }
        XCTAssertFalse(model.fetchUsesBankDialog)
    }

    func testLockKeepsOldBankDialogCountedUntilClosed() async throws {
        let session = startScheduledFetch()
        session.bankIsSlow = true
        defer { session.bankIsSlow = false }
        model.releaseVaultState()
        XCTAssertNil(model.activeSession)
        XCTAssertEqual(model.fetchesEnding, 1)
        XCTAssertTrue(model.fetchUsesBankDialog)
        try await waitUntil("Locked bank dialog is cancelling") { session.cancelled }
        session.bankIsSlow = false
        try await waitUntil("Locked bank dialog closed") { self.model.fetchesEnding == 0 }
    }


    private func end(_ end: End) {
        switch end {
        case .fetched:
            model.handle(.finished(summary: SyncSummary(accountsUpdated: 1, transactionsImported: 2,
                                                        transactionsCategorized: 0, transactionsSkippedArchived: 0,
                                                        newAccounts: [], revokedAccounts: [], postboxDocuments: nil,
                                                        warnings: [], hints: [])), connection: scheduled)
        case .error:
            model.finishSync(error: CoreError.Network(message: "offline"))
        case .approvalDemanded:
            model.handle(.needsChallenge(challenge: Challenge(kind: .decoupledPush, title: "Freigabe", message: "",
                                                              methodName: "App", redirectUrl: nil, image: nil,
                                                              expiresInSeconds: nil, pollIntervalSeconds: 2)),
                         connection: scheduled)
        }
    }

    func testAFinishedWindowLetsScheduledFetchesRunAndKeepsItsResult() async throws {
        let result = finishedRun()
        XCTAssertFalse(result.closesItself, "waits for \"Fertig\"")
        model.syncRun = result

        model.autoSyncTick(now: now)
        XCTAssertEqual(model.quietSyncConnectionID, scheduled.id)
        XCTAssertEqual(model.syncingConnectionID, scheduled.id)
        // to the end of the simulated bank dialog
        try await waitUntil("scheduled fetch over") { model.syncingConnectionID == nil }
        XCTAssertNil(model.quietSyncConnectionID)
        XCTAssertEqual(model.syncRun, result)

        for how in End.allCases {
            _ = startScheduledFetch()
            end(how)
            try await waitUntil("scheduled fetch over (\(how))") { model.syncingConnectionID == nil }
            XCTAssertEqual(model.syncRun, result, "\(how)")
            XCTAssertNil(model.errorMessage, "\(how)")
        }
    }

    /// Logins fetched in a browser window; none of them is opened here.
    private func addPortalLogins() throws -> [BankConnection] {
        let vault = try XCTUnwrap(model.vault)
        let ids = try [ConnectorKind.americanExpress, .amazonVisa, .schwaebischHall].map {
            try vault.addBankConnection(connector: $0, displayName: "", loginName: "test-user")
        }
        model.reloadAll()
        return try ids.map { id in try XCTUnwrap(model.connections.first { $0.id == id }) }
    }

    /// The reported case (#1997): portal logins whose browser window was closed without a fetch
    /// are skipped, and the window stays open with "Alle Bankzugänge sind durch."
    func testAWindowKeptOpenByClosedBrowserLoginsLetsScheduledFetchesRun() async throws {
        let portals = try addPortalLogins()
        model.syncRun = SyncRun(logins: portals.map { ($0.id, $0.displayName) })
        model.syncQueue = Array(portals.dropFirst())
        model.requestSync(portals[0])
        for portal in portals {
            try await waitUntil("browser window") { model.webLoginConnection?.id == portal.id }
            model.autoSyncTick(now: now)
            XCTAssertNil(model.quietSyncConnectionID, "the run goes on")
            model.webLoginConnection = nil  // closed without a fetch
        }
        try await waitUntil("run over") { model.syncRun?.isFinished == true }
        let result = model.syncRun
        for portal in portals { XCTAssertEqual(result?.status(of: portal.id), .skipped(reason: AppModel.browserClosed)) }
        XCTAssertEqual(result?.closesItself, false)

        model.autoSyncTick(now: now)
        XCTAssertEqual(model.quietSyncConnectionID, scheduled.id)
        try await waitUntil("scheduled fetch over") { model.syncingConnectionID == nil }
        XCTAssertEqual(model.syncRun, result)
    }

    func testNoScheduledFetchWhileTheRunGoesOn() {
        var waiting = finishedRun()
        waiting.retry(failed.id)
        var running = waiting
        running.start(failed.id)
        for run in [waiting, running] {
            model.syncRun = run
            model.autoSyncTick(now: now)
            XCTAssertNil(model.quietSyncConnectionID)
        }

        // waiting for a TAN or an approval
        model.handle(.needsChallenge(challenge: Challenge(kind: .decoupledPush, title: "Freigabe", message: "",
                                                          methodName: "App", redirectUrl: nil, image: nil,
                                                          expiresInSeconds: nil, pollIntervalSeconds: 60)),
                     connection: failed)
        XCTAssertNotNil(model.activeChallenge)
        model.autoSyncTick(now: now)
        XCTAssertNil(model.quietSyncConnectionID)
    }

    /// One login at a time: a retry waits for the scheduled fetch, however that ends.
    func testARetryDuringAScheduledFetchRunsAfterIt() async throws {
        for how in End.allCases {
            model.syncRun = finishedRun()
            let session = startScheduledFetch()
            model.retryInSyncRun(failed.id)
            XCTAssertEqual(model.syncRun?.status(of: failed.id), .waiting, "\(how)")
            XCTAssertTrue(model.activeSession === session, "the scheduled fetch goes on (\(how))")

            end(how)
            try await waitUntil("retry (\(how))") { model.syncingConnectionID == failed.id }
            XCTAssertEqual(session.cancelled, how == .approvalDemanded, "its bank dialog is closed first (\(how))")
            XCTAssertNil(model.quietSyncConnectionID, "the retry is the user's (\(how))")
            XCTAssertEqual(model.syncRun?.status(of: failed.id), .running, "\(how)")
            XCTAssertEqual(model.syncRun?.status(of: skipped.id), .skipped(reason: AppModel.skippedByUser), "\(how)")

            // its bank dialog starts a moment later: end that one, not only the state before it
            try await waitUntil("bank dialog of the retry (\(how))") {
                model.activeSession != nil && model.activeSession !== session
            }
            model.cancelAllSync()
            try await waitUntil("cancelled (\(how))") { model.syncingConnectionID == nil }
        }
    }

    /// What a failed row offers besides (another FinTS registration) closes the window and
    /// fetches the login: also not next to a running scheduled fetch.
    func testAnExtraActionDuringAScheduledFetchRunsAfterIt() throws {
        model.syncRun = finishedRun()
        let login = try XCTUnwrap(failed)
        model.syncRunActions[login.id] = [("Andere Registrierung", { [model] in model?.requestSync(login) })]
        let session = startScheduledFetch()

        model.runSyncRunAction(login.id, 0)
        XCTAssertNil(model.syncRun)
        XCTAssertTrue(model.activeSession === session)
        XCTAssertEqual(model.syncingConnectionID, scheduled.id)

        end(.fetched)
        XCTAssertEqual(model.syncingConnectionID, login.id)
        XCTAssertNil(model.quietSyncConnectionID)
    }

    /// A login without a stored PIN: its prompt waits too, instead of opening next to the scheduled fetch.
    func testAnExtraActionAsksForThePinOnlyAfterTheScheduledFetch() async throws {
        XCTAssertTrue(model.setConnectionPin(failed.id, nil))
        model.syncRun = finishedRun()
        let login = try XCTUnwrap(failed)
        model.syncRunActions[login.id] = [("Andere Registrierung", { [model] in model?.requestSync(login) })]
        _ = startScheduledFetch()

        model.runSyncRunAction(login.id, 0)
        XCTAssertNil(model.pendingLogin)
        XCTAssertEqual(model.syncQueue.map(\.id), [login.id])

        end(.error)
        XCTAssertEqual(model.pendingLogin?.connection.id, login.id)
        model.cancelPendingLogin()
    }

    /// Several logins asked for without the window: all follow the scheduled fetch, one browser window after the
    /// other. None is left waiting, which would block all further scheduled fetches.
    func testLoginsAskedForOutsideARunFollowTheScheduledFetch() async throws {
        let portals = try addPortalLogins()
        _ = startScheduledFetch()
        for portal in portals { model.requestFullSync(portal) }
        XCTAssertNil(model.webLoginConnection)

        end(.error)
        for portal in portals {
            XCTAssertEqual(model.webLoginConnection?.id, portal.id)
            model.loginPromptDismissed()  // the sheet of another prompt: this window is still open
            XCTAssertEqual(model.webLoginConnection?.id, portal.id)
            model.webLoginConnection = nil
            model.loginPromptDismissed()
        }
        XCTAssertNil(model.webLoginConnection)
        XCTAssertTrue(model.syncQueue.isEmpty)
        model.autoSyncTick(now: now)
        XCTAssertEqual(model.quietSyncConnectionID, scheduled.id)
        try await waitUntil("scheduled fetch over") { model.syncingConnectionID == nil }
    }

    /// A login asked for next to the window waits for the scheduled fetch. A retry takes it into the run, whose window
    /// shows it: its browser window goes on with the run then.
    func testARetryTakesALoginAskedForOutsideTheRunAlong() async throws {
        let portal = try addPortalLogins()[0]
        model.syncRun = finishedRun()
        let session = startScheduledFetch()
        model.requestFullSync(portal)
        XCTAssertEqual(model.syncQueue.map(\.id), [portal.id])
        model.retryInSyncRun(failed.id)
        model.requestFullSync(portal)
        model.retryInSyncRun(skipped.id)
        XCTAssertEqual(model.syncRun?.status(of: portal.id), .waiting)
        XCTAssertEqual(model.syncQueue.map(\.id), [portal.id, failed.id, skipped.id])
        // a login of the run whose turn it was goes back to the front, and only once
        model.requestSync(model.syncQueue.removeFirst())
        model.requestSync(portal)
        // one already fetched (its request waited for the policy check since before the retry) stays out
        model.startSync(scheduled, secret: "")
        XCTAssertEqual(model.syncQueue.map(\.id), [portal.id, failed.id, skipped.id])

        end(.error)
        XCTAssertEqual(model.webLoginConnection?.id, portal.id)
        model.webLoginConnection = nil  // closed without a fetch
        try await waitUntil("retry") { model.activeSession != nil && model.activeSession !== session }
        XCTAssertEqual(model.syncRun?.status(of: portal.id), .skipped(reason: AppModel.browserClosed))
        XCTAssertEqual(model.syncRun?.status(of: failed.id), .running)
    }

    /// The scheduled fetch gave up because of an approval, and its dialog still closes: a click on the same login is
    /// not taken for a double click.
    func testAClickOnTheLoginThatGaveUpFetchesItAfterwards() async throws {
        let session = startScheduledFetch()
        session.bankIsSlow = true
        end(.approvalDemanded)
        model.requestFullSync(scheduled)
        XCTAssertEqual(model.syncQueue.map(\.id), [scheduled.id])
        session.bankIsSlow = false
        try await waitUntil("the fetch of the click") { model.activeSession != nil && model.activeSession !== session }
        XCTAssertEqual(model.syncingConnectionID, scheduled.id)
        XCTAssertNil(model.quietSyncConnectionID)
    }

    /// The bank wants an approval, so the scheduled fetch gives up; until its dialog is closed nothing
    /// else starts: neither a retry nor an extra action, nor a fetch with the PIN typed before
    /// (the error alert of a single fetch offers that one).
    func testNothingStartsWhileTheDialogOfAScheduledFetchCloses() async throws {
        let login = try XCTUnwrap(failed)
        let clicks: [(String, @MainActor (AppModel) -> Void)] = [
            ("retry", { $0.retryInSyncRun(login.id) }),
            ("extra action", { $0.runSyncRunAction(login.id, 0) }),
            ("extra action with the PIN", { $0.runSyncRunAction(login.id, 1) }),
        ]
        for (what, click) in clicks {
            model.syncRun = finishedRun()
            model.syncRunActions[login.id] = [("ohne PIN", { [model] in model?.requestSync(login) }),
                                              ("mit PIN", { [model] in model?.startSync(login, secret: "12345") })]
            let session = startScheduledFetch()
            session.bankIsSlow = true
            end(.approvalDemanded)
            try await waitUntil("closing (\(what))") { session.cancelled }

            click(model)
            XCTAssertEqual(model.syncingConnectionID, scheduled.id, what)
            XCTAssertEqual(model.syncQueue.map(\.id), [login.id], what)

            session.bankIsSlow = false
            try await waitUntil("bank dialog of the click (\(what))") {
                model.activeSession != nil && model.activeSession !== session
            }
            XCTAssertEqual(model.syncingConnectionID, login.id, what)
            XCTAssertNil(model.quietSyncConnectionID, what)
            model.cancelAllSync()
            try await waitUntil("cancelled (\(what))") { model.syncingConnectionID == nil }
        }
    }

    /// "Alle abbrechen" while a retry waits ends the scheduled fetch too, unless that had given up
    /// before. Either way it waits for the bank dialog that closes, also when clicked again after
    /// another retry. So does what is clicked next, which is not taken for a scheduled fetch.
    func testCancelAllWaitsForTheClosingDialogOfAScheduledFetch() async throws {
        let login = try XCTUnwrap(failed)
        for gaveUp in [true, false] {
            for extraAction in [true, false] {
                let what = "gave up: \(gaveUp), extra action: \(extraAction)"
                model.syncRun = finishedRun()
                let session = startScheduledFetch()
                session.bankIsSlow = true
                model.retryInSyncRun(login.id)
                if gaveUp { end(.approvalDemanded) }
                for _ in 1...2 {
                    model.cancelAllSync()
                    XCTAssertEqual(model.syncRun?.status(of: login.id), .skipped(reason: AppModel.syncRunCancelled), what)
                    XCTAssertTrue(model.syncQueue.isEmpty, what)
                    XCTAssertNil(model.quietSyncConnectionID, what)
                    XCTAssertEqual(model.syncingConnectionID, scheduled.id, "the dialog is still open (\(what))")
                    model.retryInSyncRun(login.id)
                }
                if extraAction {
                    model.cancelAllSync()
                    model.syncRunActions[login.id] = [("Andere Registrierung", { [model] in model?.requestSync(login) })]
                    model.runSyncRunAction(login.id, 0)
                }
                XCTAssertEqual(model.syncingConnectionID, scheduled.id, what)
                XCTAssertEqual(model.syncQueue.map(\.id), [login.id], what)
                try await waitUntil("closing (\(what))") { session.cancelled }

                session.bankIsSlow = false
                try await waitUntil("bank dialog of the click (\(what))") {
                    model.activeSession != nil && model.activeSession !== session
                }
                XCTAssertEqual(model.syncingConnectionID, login.id, what)
                XCTAssertTrue(model.syncQueue.isEmpty, what)
                model.cancelAllSync()
                try await waitUntil("cancelled (\(what))") { model.syncingConnectionID == nil }
            }
        }
    }

    /// The same for a login the user skipped in the run.
    func testCancelAllWaitsForTheClosingDialogOfASkippedLogin() async throws {
        var run = finishedRun()
        run.retry(failed.id)
        run.retry(skipped.id)
        run.start(failed.id)
        model.syncRun = run
        let session = ScheduledSession()
        session.bankIsSlow = true
        model.activeSession = session
        model.syncingConnectionID = failed.id
        model.syncQueue = [skipped]

        model.skipCurrentSync()
        model.cancelAllSync()
        XCTAssertEqual(model.syncingConnectionID, failed.id, "the dialog is still open")
        model.retryInSyncRun(skipped.id)
        XCTAssertEqual(model.syncingConnectionID, failed.id)

        session.bankIsSlow = false
        try await waitUntil("retry") { model.activeSession != nil && model.activeSession !== session }
        XCTAssertEqual(model.syncingConnectionID, skipped.id)
    }
}
