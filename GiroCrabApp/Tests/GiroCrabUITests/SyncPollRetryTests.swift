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
    var cancelled = false
    var polls = 0

    func poll() async throws -> SyncStep {
        polls += 1
        guard !replies.isEmpty else { XCTFail("Unexpected poll"); throw CoreError.SessionClosed }
        return try replies.removeFirst().get()
    }
    func isFetching() -> Bool { fetching }
    func submitCode(code: String) async throws -> SyncStep { XCTFail("Unexpected TAN"); throw CoreError.SessionClosed }
    func skip() async throws -> SyncStep { XCTFail("Unexpected skip"); throw CoreError.SessionClosed }
    func cancel() async { cancelled = true }
}

@MainActor
final class SyncPollRetryTests: XCTestCase {
    private let network = CoreError.Network(message: "offline")
    private let challenge = Challenge(kind: .decoupledPush, title: "Bitte in der Banking-App freigeben",
                                      message: "Bitte die Freigabe in der Demo-App bestätigen.",
                                      methodName: "App (Demo)", redirectUrl: nil, image: nil,
                                      expiresInSeconds: 300, pollIntervalSeconds: 1)

    private func start(_ session: FakePollSession) throws -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let connection = try XCTUnwrap(model.connections.first)
        model.syncingConnectionID = connection.id
        model.activeSession = session
        model.handle(.needsChallenge(challenge: challenge), connection: connection)
        return model
    }

    func testNetworkThenStillWaitingThenFinished() async throws {
        let session = FakePollSession()
        let summary = SyncSummary(accountsUpdated: 1, transactionsImported: 0, transactionsCategorized: 0,
                                  transactionsSkippedArchived: 0, newAccounts: [], revokedAccounts: [],
                                  postboxDocuments: nil, warnings: [], hints: [])
        session.replies = [.failure(network), .success(.stillWaiting(challenge: challenge)), .success(.finished(summary: summary))]
        let model = try start(session)
        let deadline = try XCTUnwrap(model.activeChallenge?.pollDeadline)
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

    func testOtherErrorsAndNetworkDuringFetchAreTerminal() async throws {
        for (error, fetching) in [(CoreError.SessionClosed, false), (network, true)] {
            let session = FakePollSession()
            session.replies = [.failure(error)]
            let model = try start(session)
            session.fetching = fetching // the login poll itself may enter the fetch
            await model.pollTask?.value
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
