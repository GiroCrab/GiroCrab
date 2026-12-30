import XCTest
import GiroCrabCore
#if os(macOS)
import AppKit
import SwiftUI
#endif
@testable import GiroCrabUI

@MainActor
private final class FakePollSession: SyncSessionDriving {
    var replies: [Result<SyncStep, CoreError>] = []
    var fetching = false
    var entersFetchOnPoll = false
    var cancelled = false
    var polls = 0
    /// Set while `cancel()` waits: the core was just storing the finished fetch.
    var storesOnCancel: SyncSummary?
    /// What happens in the app while `cancel()` waits.
    var whileCancelling: (() -> Void)?
    private var kept: SyncSummary?

    func poll() async throws -> SyncStep {
        polls += 1
        if entersFetchOnPoll { fetching = true }
        guard !replies.isEmpty else { XCTFail("Unexpected poll"); throw CoreError.SessionClosed }
        return try replies.removeFirst().get()
    }
    func isFetching() -> Bool { fetching }
    func submitCode(code: String) async throws -> SyncStep { XCTFail("Unexpected TAN"); throw CoreError.SessionClosed }
    func skip() async throws -> SyncStep { XCTFail("Unexpected skip"); throw CoreError.SessionClosed }
    func cancel() async { cancelled = true; whileCancelling?(); kept = storesOnCancel }
    func stored() -> SyncSummary? { kept }
}

@MainActor
final class SyncPollRetryTests: XCTestCase {
    private let network = CoreError.Network(message: "offline")
    private let challenge = Challenge(kind: .decoupledPush, title: "Bitte in der Banking-App freigeben",
                                      message: "Bitte die Freigabe in der Demo-App bestätigen.",
                                      methodName: "App (Demo)", redirectUrl: nil, image: nil,
                                      expiresInSeconds: 300, pollIntervalSeconds: 1)

    private func start(_ session: FakePollSession, with initial: Challenge? = nil) throws -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let connection = try XCTUnwrap(model.connections.first)
        model.syncingConnectionID = connection.id
        model.syncVaultRevision = model.vaultRevision // started in this vault
        model.activeSession = session
        model.handle(.needsChallenge(challenge: initial ?? challenge), connection: connection)
        return model
    }

    private func newestLogEntry(_ model: AppModel) throws -> SyncLogEntry {
        let id = try XCTUnwrap(model.connections.first).id
        let filter = SyncLogFilter(connectionId: id, onlyErrors: false, search: nil, limit: 1)
        return try XCTUnwrap(XCTUnwrap(model.vault).listSyncLog(filter: filter).first)
    }

    /// #4114: closing the window while the finished fetch is being stored is no cancelled fetch.
    func testClosingTheWindowWhileTheFetchIsStoredIsLoggedAsFinished() async throws {
        for warnings in [[], ["Visa fehlt"]] {
            let session = FakePollSession()
            session.storesOnCancel = SyncSummary(accountsUpdated: 1, transactionsImported: 3, transactionsCategorized: 0,
                                                 transactionsSkippedArchived: 0, newAccounts: [], revokedAccounts: [],
                                                 postboxDocuments: nil, warnings: warnings, hints: [])
            let model = try start(session)
            let version = model.syncLogVersion
            model.cancelSync()
            XCTAssertNil(model.activeChallenge)
            for _ in 0..<1000 where model.syncLogVersion == version { await Task.yield() }
            let entry = try newestLogEntry(model)
            XCTAssertEqual(entry.outcome, warnings.isEmpty ? .ok : .partial)
            XCTAssertEqual(entry.imported, 3)
        }
    }

    /// The window of "Alle Konten abrufen" says the same as the log.
    func testSkippingALoginWhileItsFetchIsStoredShowsItAsFetched() async throws {
        let session = FakePollSession()
        session.storesOnCancel = SyncSummary(accountsUpdated: 1, transactionsImported: 3, transactionsCategorized: 0,
                                             transactionsSkippedArchived: 0, newAccounts: [], revokedAccounts: [],
                                             postboxDocuments: nil, warnings: [], hints: [])
        let model = try start(session)
        let connection = try XCTUnwrap(model.connections.first)
        model.syncRun = SyncRun(logins: [(connection.id, connection.displayName)])
        model.syncRun?.start(connection.id)
        let version = model.syncLogVersion
        model.skipCurrentSync()
        XCTAssertEqual(model.syncRun?.status(of: connection.id), .skipped(reason: AppModel.skippedByUser))
        for _ in 0..<1000 where model.syncLogVersion == version { await Task.yield() }
        XCTAssertEqual(model.syncRun?.status(of: connection.id), .done(imported: 3, detail: nil))
        XCTAssertEqual(try newestLogEntry(model).outcome, .ok)
    }

    /// The row carries the same notes as after a normal end, so the window stays open for them.
    func testALoginFetchedAfterAllSaysThatItsHistoryIsIncomplete() async throws {
        let session = FakePollSession()
        var summary = SyncSummary(accountsUpdated: 1, transactionsImported: 3, transactionsCategorized: 0,
                                  transactionsSkippedArchived: 0, newAccounts: [], revokedAccounts: [],
                                  postboxDocuments: nil, warnings: [], hints: [])
        summary.historyIncomplete = true
        session.storesOnCancel = summary
        let model = try start(session)
        let connection = try XCTUnwrap(model.connections.first)
        model.syncRun = SyncRun(logins: [(connection.id, connection.displayName)])
        model.syncRun?.start(connection.id)
        let version = model.syncLogVersion
        model.skipCurrentSync()
        for _ in 0..<1000 where model.syncLogVersion == version { await Task.yield() }
        guard case .done(_, let detail?) = model.syncRun?.status(of: connection.id) else { return XCTFail("no note") }
        XCTAssertTrue(AppModel.historyNote(summary).hasSuffix(detail), detail)
        XCTAssertEqual(model.syncRun?.closesItself, false)
    }

    /// Fetched again while the login given up still closes: the older result does not replace the newer one.
    func testAFetchGivenUpKeepsTheHistoryStateOfANewerOne() async throws {
        for fetchedAgain in [true, false] {
            let session = FakePollSession()
            var older = SyncSummary(accountsUpdated: 1, transactionsImported: 3, transactionsCategorized: 0,
                                    transactionsSkippedArchived: 0, newAccounts: [], revokedAccounts: [],
                                    postboxDocuments: nil, warnings: [], hints: [])
            let newer = older
            older.historyIncomplete = true
            session.storesOnCancel = older
            let model = try start(session)
            let connection = try XCTUnwrap(model.connections.first)
            session.whileCancelling = { [unowned model] in
                guard fetchedAgain else { return }
                model.syncingConnectionID = connection.id
                model.handle(.finished(summary: newer), connection: connection)
            }
            let version = model.syncLogVersion
            model.cancelSync()
            for _ in 0..<1000 where model.syncLogVersion < version + (fetchedAgain ? 2 : 1) { await Task.yield() }
            XCTAssertEqual(model.historyIncomplete[connection.id] == nil, fetchedAgain)
        }
    }

    /// An automatic fetch blocked by the bank meanwhile keeps its back-off (#1997); without one the stored fetch ends it.
    func testAFetchGivenUpKeepsTheBackOffOfANewerOne() async throws {
        for blockedMeanwhile in [true, false] {
            let session = FakePollSession()
            session.storesOnCancel = SyncSummary(accountsUpdated: 1, transactionsImported: 3, transactionsCategorized: 0,
                                                 transactionsSkippedArchived: 0, newAccounts: [], revokedAccounts: [],
                                                 postboxDocuments: nil, warnings: [], hints: [])
            let model = try start(session)
            let id = try XCTUnwrap(model.connections.first).id
            let now = Date()
            defer { AutoSync.clearScaBlock(connectionID: id, defaults: AppDefaults.store) }
            AutoSync.recordScaBlock(connectionID: id, defaults: AppDefaults.store, now: now.addingTimeInterval(-3600))
            session.whileCancelling = {
                if blockedMeanwhile { AutoSync.recordScaBlock(connectionID: id, defaults: AppDefaults.store, now: now) }
            }
            let version = model.syncLogVersion
            model.cancelSync()
            for _ in 0..<1000 where model.syncLogVersion == version { await Task.yield() }
            XCTAssertNotEqual(model.syncLogVersion, version)
            XCTAssertEqual(AutoSync.scaBackOffActive(connectionID: id, defaults: AppDefaults.store, now: now), blockedMeanwhile)
        }
    }

    /// Another vault opened before the cancel, or right after it while the bank dialog still closes:
    /// it gets no entry of the old login, whether its fetch was stored or not.
    func testAFetchGivenUpIsNotLoggedInAnotherVault() async throws {
        for (swapsFirst, stored) in [(true, true), (true, false), (false, true), (false, false)] {
            let session = FakePollSession()
            if stored {
                session.storesOnCancel = SyncSummary(accountsUpdated: 1, transactionsImported: 3, transactionsCategorized: 0,
                                                     transactionsSkippedArchived: 0, newAccounts: [], revokedAccounts: [],
                                                     postboxDocuments: nil, warnings: [], hints: [])
            }
            let model = try start(session)
            let id = try XCTUnwrap(model.connections.first).id
            let old = try XCTUnwrap(model.vault)
            if !swapsFirst { model.cancelSync() }
            model.demoActive = false
            model.showDemo()
            let vault = try XCTUnwrap(model.vault)
            XCTAssertFalse(vault === old)
            let filter = SyncLogFilter(connectionId: id, onlyErrors: false, search: nil, limit: 1000)
            let before = try vault.listSyncLog(filter: filter).count
            if swapsFirst { model.cancelSync() }
            for _ in 0..<1000 { await Task.yield() }
            XCTAssertTrue(session.cancelled)
            XCTAssertEqual(try vault.listSyncLog(filter: filter).count, before, "swapsFirst \(swapsFirst), stored \(stored)")
        }
    }

    /// The vault object can survive a restore, but its log and connection IDs belong to the new revision.
    func testAStoredFetchGivenUpDoesNotReportIntoARestoredVault() async throws {
        let session = FakePollSession()
        session.storesOnCancel = SyncSummary(accountsUpdated: 1, transactionsImported: 3, transactionsCategorized: 0,
                                             transactionsSkippedArchived: 0, newAccounts: [], revokedAccounts: [],
                                             postboxDocuments: nil, warnings: [], hints: [])
        let model = try start(session)
        let vault = try XCTUnwrap(model.vault)
        let id = try XCTUnwrap(model.connections.first).id
        let filter = SyncLogFilter(connectionId: id, onlyErrors: false, search: nil, limit: 1000)
        let before = try vault.listSyncLog(filter: filter).count
        let revision = model.vaultRevision
        session.whileCancelling = { [unowned model] in model.useVault(vault, demo: true) }
        model.cancelSync()
        XCTAssertEqual(model.closingSyncDialogs, 1)
        for _ in 0..<1000 where model.closingSyncDialogs != 0 { await Task.yield() }
        XCTAssertTrue(session.cancelled)
        XCTAssertEqual(model.closingSyncDialogs, 0)
        XCTAssertTrue(model.vault === vault)
        XCTAssertNotEqual(model.vaultRevision, revision)
        XCTAssertEqual(try vault.listSyncLog(filter: filter).count, before)
        XCTAssertNil(model.historyReports[id])
    }

    /// "Überspringen" in "Alle Konten abrufen" is no cancelled fetch in the log either.
    func testSkippingALoginBeforeTheEndIsLoggedAsSkipped() async throws {
        let session = FakePollSession()
        let model = try start(session)
        let connection = try XCTUnwrap(model.connections.first)
        model.syncRun = SyncRun(logins: [(connection.id, connection.displayName)])
        model.syncRun?.start(connection.id)
        let version = model.syncLogVersion
        model.skipCurrentSync()
        for _ in 0..<1000 where model.syncLogVersion == version { await Task.yield() }
        XCTAssertNotEqual(model.syncLogVersion, version)
        XCTAssertEqual(try newestLogEntry(model).outcome, .skipped)
    }

    func testCancellingBeforeTheEndIsLoggedAsCancelled() async throws {
        let session = FakePollSession()
        let model = try start(session)
        let version = model.syncLogVersion
        model.cancelSync()
        for _ in 0..<1000 where model.syncLogVersion == version { await Task.yield() }
        XCTAssertTrue(session.cancelled)
        XCTAssertEqual(try newestLogEntry(model).outcome, .cancelled)
        XCTAssertEqual(model.syncLogVersion, version + 1, "one entry")
    }

    func testNetworkThenStillWaitingThenFinished() async throws {
        let session = FakePollSession()
        let summary = SyncSummary(accountsUpdated: 1, transactionsImported: 0, transactionsCategorized: 0,
                                  transactionsSkippedArchived: 0, newAccounts: [], revokedAccounts: [],
                                  postboxDocuments: nil, warnings: [], hints: [])
        session.replies = [.failure(network), .success(.stillWaiting(challenge: challenge)), .success(.finished(summary: summary))]
        let model = try start(session)
        let deadline = try XCTUnwrap(model.activeChallenge?.pollDeadline)
        model.activeChallenge?.retryLimit = ContinuousClock.now // a bank TTL takes precedence
        try snapshot(model, "pending")
        await model.pollTask?.value
        XCTAssertEqual(model.activeChallenge?.retrying, true)
        XCTAssertNil(model.errorMessage)
        try snapshot(model, "retrying")
        await model.pollTask?.value
        XCTAssertEqual(model.activeChallenge?.retrying, false)
        XCTAssertEqual(model.activeChallenge?.pollDeadline, deadline)
        await model.pollTask?.value
        XCTAssertEqual(session.polls, 3)
        XCTAssertNil(model.errorMessage)
        XCTAssertNil(model.activeSession)
        XCTAssertNil(model.activeChallenge)
    }

    /// The web login for the documents asks during the fetch (#3718): leaving it out keeps the
    /// bookings, so the button must name what is left out.
    func testDocumentApprovalDuringTheFetchCanBeLeftOutByName() throws {
        let session = FakePollSession()
        session.fetching = true
        var approval = challenge
        approval.title = "Postbox: In der comdirect photoTAN-App freigeben"
        approval.message = "Öffnen Sie die photoTAN-App und geben Sie die Session-TAN frei.\n\nUmsätze und Salden sind schon abgerufen. Wenn Sie diese Freigabe auslassen, fehlen nur die Dokumente. Abbrechen verwirft den ganzen Abruf."
        let model = try start(session, with: approval)
        defer { model.cancelSync() }
        XCTAssertEqual(model.activeChallenge?.canSkipOrder, true)
        XCTAssertNil(model.activeChallenge?.pollDeadline, "the core ends the wait and keeps the bookings")
        try snapshot(model, "documents-approval")
        let connection = try XCTUnwrap(model.connections.first)
        model.handle(.stillWaiting(challenge: Challenge(
            kind: .progress, title: "Postbox wird geladen", message: "Freigabe erhalten. 20 von 45 Dokumenten geladen.",
            methodName: "", redirectUrl: nil, image: nil, expiresInSeconds: nil, pollIntervalSeconds: 1)), connection: connection)
        try snapshot(model, "documents-progress")
        XCTAssertEqual(TwoFactorSheet.skipLabel(.decoupledPush), "Freigabe auslassen")
        XCTAssertEqual(TwoFactorSheet.skipLabel(.progress), "Dokumente auslassen")
        XCTAssertEqual(TwoFactorSheet.skipLabel(.code), "TAN auslassen")
    }

    func testRetryRespectsBankSlowDownButStopsAtDeadline() throws {
        let model = try start(FakePollSession())
        defer { model.cancelSync() }
        var active = try XCTUnwrap(model.activeChallenge)
        let now = ContinuousClock.now
        active.pollDeadline = now + .seconds(60)
        active.challenge.pollIntervalSeconds = 31
        active.retrying = true
        XCTAssertEqual(active.nextPoll(at: now), now + .seconds(31))
        XCTAssertEqual(active.nextPoll(at: now + .seconds(30)), now + .seconds(60))
    }

    func testNewApprovalAndFetchDoNotInheritTheLoginDeadline() throws {
        let session = FakePollSession()
        let model = try start(session)
        defer { model.cancelSync() }
        let connection = try XCTUnwrap(model.activeChallenge?.connection)
        let deadline = try XCTUnwrap(model.activeChallenge?.pollDeadline)
        var next = challenge
        next.methodName = "Zweite Freigabe"
        next.expiresInSeconds = 600
        model.handle(.stillWaiting(challenge: next), connection: connection)
        XCTAssertGreaterThan(try XCTUnwrap(model.activeChallenge?.pollDeadline), deadline)
        session.fetching = true
        model.handle(.stillWaiting(challenge: next), connection: connection)
        XCTAssertNil(model.activeChallenge?.pollDeadline)
    }

    func testExpiryStopsTheRetryBeforeAnotherPoll() async throws {
        let session = FakePollSession()
        session.replies = [.failure(network)]
        let model = try start(session)
        await model.pollTask?.value
        model.activeChallenge?.pollDeadline = ContinuousClock.now
        await model.pollTask?.value
        XCTAssertEqual(session.polls, 1)
        XCTAssertTrue(session.cancelled)
        XCTAssertNil(model.activeSession)
        XCTAssertEqual(model.errorMessage, String(localized: "Die Freigabe ist abgelaufen. Bitte den Abruf neu starten."))
    }

    func testMissingBankExpiryOnlyLimitsRetries() async throws {
        var push = challenge
        push.expiresInSeconds = nil
        for pending in [true, false] {
            let session = FakePollSession()
            if pending { session.replies.append(.success(.stillWaiting(challenge: push))) }
            session.replies.append(.failure(network))
            let before = ContinuousClock.now
            let model = try start(session, with: push)
            let limit = try XCTUnwrap(model.activeChallenge?.retryLimit)
            XCTAssertGreaterThanOrEqual(limit, before + .seconds(600))
            XCTAssertLessThanOrEqual(limit, ContinuousClock.now + .seconds(600))
            // Either the network fails after a long healthy wait, or the scheduled retry expires.
            if pending { model.activeChallenge?.retryLimit = ContinuousClock.now }
            await model.pollTask?.value
            XCTAssertEqual(model.activeChallenge?.retrying, !pending)
            if !pending { model.activeChallenge?.retryLimit = ContinuousClock.now }
            await model.pollTask?.value
            XCTAssertEqual(session.polls, pending ? 2 : 1)
            XCTAssertTrue(session.cancelled)
            XCTAssertNil(model.activeSession)
            XCTAssertEqual(model.errorMessage, describe(CoreError.Network(message: String(localized: "Zeitüberschreitung"))))
        }
    }

    func testOtherErrorsAndNetworkDuringFetchOrProgressAreTerminal() async throws {
        let cases: [(CoreError, Bool, ChallengeKind)] = [
            (.SessionClosed, false, .decoupledPush), (network, true, .decoupledPush), (network, false, .progress)
        ]
        for (error, fetching, kind) in cases {
            let session = FakePollSession()
            session.replies = [.failure(error)]
            var initial = challenge
            initial.kind = kind
            let model = try start(session, with: initial)
            session.entersFetchOnPoll = fetching
            await model.pollTask?.value
            XCTAssertEqual(session.cancelled, kind == .progress)
            XCTAssertEqual(model.errorMessage, describe(error))
            XCTAssertNil(model.activeChallenge)
            XCTAssertNil(model.activeSession)
        }
    }

    func testCancelDiscardsTheScheduledRetry() async throws {
        let session = FakePollSession()
        session.replies = [.failure(network)]
        let model = try start(session)
        await model.pollTask?.value
        model.cancelSync()
        await model.pollTask?.value
        XCTAssertEqual(session.polls, 1)
        XCTAssertNil(model.activeChallenge)
        XCTAssertNil(model.errorMessage)
    }

    private func snapshot(_ model: AppModel, _ name: String) throws {
        #if os(macOS)
        guard let directory = ProcessInfo.processInfo.environment["GIROCRAB_SYNC_SHOTS"] else { return }
        let host = NSHostingView(rootView: TwoFactorSheet().environment(model).frame(width: 420).background(Color.white))
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: host.fittingSize),
                              styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.appearance = NSAppearance(named: .aqua)
        window.contentView = host
        defer { window.close() }
        host.layoutSubtreeIfNeeded()
        let bitmap = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: bitmap)
        let url = URL(fileURLWithPath: directory).appendingPathComponent(name + ".png")
        try XCTUnwrap(bitmap.representation(using: .png, properties: [:])).write(to: url)
        #endif
    }
}
