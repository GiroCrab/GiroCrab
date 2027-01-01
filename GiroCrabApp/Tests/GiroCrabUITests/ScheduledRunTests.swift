import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// One tick of the schedule fetches every due login, one after the other (#1997).
@MainActor
final class ScheduledRunTests: XCTestCase {
    private var model: AppModel!
    private var folder: URL!
    private var ids: [Int64] = []
    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private var defaults: UserDefaults { AppDefaults.store }

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: [], environment: [:]))
        model.bankingPolicy = BankingPolicy(publicKeys: [], store: MemoryBankingPolicyStore(),
                                            fetcher: nil, bundled: nil, distribution: .developerID,
                                            bundleVersion: "1")
        folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
        let vault = try Vault.open(path: folder.appendingPathComponent("test.girocrab").path,
                                   key: Data(repeating: 0x54, count: 32))
        // the demo login routes each to the simulated connector, also outside the demo vault
        ids = try [ConnectorKind.hanseaticBank, .fordMoney, .opelDirektbank].map {
            try vault.addBankConnection(connector: $0, displayName: "", loginName: "demo")
        }
        clearDefaults()
        model.useVault(vault, demo: true)
        // allow a tick without starting the periodic task or marking this as a personal vault
        model.demoActive = false
        for id in ids {
            XCTAssertTrue(model.setConnectionPin(id, "12345"))
            XCTAssertTrue(model.setSyncSchedule(id, 1))
        }
    }

    override func tearDown() async throws {
        model.cancelAllSync()
        model.releaseVaultState()
        clearDefaults()
        try? FileManager.default.removeItem(at: folder)
        model = nil
    }

    private func clearDefaults() {
        for id in ids {
            defaults.removeObject(forKey: AutoSync.attemptKey(id))
            defaults.removeObject(forKey: AutoSync.scaBackOffKey(id))
        }
    }

    private func login(_ i: Int) throws -> BankConnection {
        try XCTUnwrap(model.connections.first { $0.id == ids[i] })
    }

    private func fail() { model.finishSync(error: CoreError.Network(message: "offline")) }

    private func finish(_ i: Int) throws {
        model.handle(.finished(summary: SyncSummary(accountsUpdated: 1, transactionsImported: 0,
                                                    transactionsCategorized: 0, transactionsSkippedArchived: 0,
                                                    newAccounts: [], revokedAccounts: [], postboxDocuments: nil,
                                                    warnings: [], hints: [])), connection: try login(i))
    }

    private func waitUntil(_ what: String, line: UInt = #line, _ condition: () -> Bool) async throws {
        let end = Date().addingTimeInterval(10)
        while !condition() {
            if Date() > end { XCTFail("Timed out waiting for \(what)", line: line); return }
            try await Task.sleep(for: .milliseconds(10))
        }
    }

    /// The whole way with the simulated banks: one tick, three fetches, no prompt.
    func testOneTickFetchesEveryDueLogin() async throws {
        let vault = try XCTUnwrap(model.vault)
        let filter = SyncLogFilter(connectionId: nil, onlyErrors: false, search: nil, limit: 0)
        model.autoSyncTick(now: now)
        XCTAssertEqual(model.syncingConnectionID, ids[0], "one at a time, the first one first")
        try await waitUntil("three fetches") {
            XCTAssertNil(model.activeChallenge)
            XCTAssertNil(model.promptedLogin)
            return (try? vault.listSyncLog(filter: filter).count) == 3 && model.syncingConnectionID == nil
        }
        let log = try vault.listSyncLog(filter: filter)
        XCTAssertEqual(Set(log.compactMap(\.connectionId)), Set(ids))
        XCTAssertTrue(log.allSatisfy { $0.source == .automatic })
        XCTAssertNil(model.quietSyncConnectionID)
    }

    /// Only due logins: not one whose interval has not passed, nor one that waits a day for an approval.
    func testARunLeavesOutLoginsThatAreNotDue() throws {
        defaults.set(now.timeIntervalSince1970 - 1800, forKey: AutoSync.attemptKey(ids[1]))
        AutoSync.recordScaBlock(connectionID: ids[2], defaults: defaults, now: now.addingTimeInterval(-2 * 3600))
        model.autoSyncTick(now: now)
        XCTAssertEqual(model.quietSyncConnectionID, ids[0])
        try finish(0)
        XCTAssertNil(model.quietSyncConnectionID)
        XCTAssertNil(model.syncingConnectionID)
    }

    /// A login that fails does not hold up the others, and the menu bar still tells of it afterwards.
    func testAFailedLoginDoesNotStopTheRunAndStaysReported() throws {
        model.autoSyncTick(now: now)
        fail()
        XCTAssertEqual(model.quietSyncConnectionID, ids[1])
        try finish(1)
        XCTAssertEqual(model.quietSyncConnectionID, ids[2])
        try finish(2)
        XCTAssertNil(model.quietSyncConnectionID)
        XCTAssertTrue(model.autoSyncStatus.failed)
        XCTAssertNil(model.errorMessage)

        // the next run starts without it
        model.autoSyncTick(now: now.addingTimeInterval(2 * 3600))
        XCTAssertFalse(model.autoSyncStatus.failed)
    }

    /// A bank that wants an approval gets no TAN window; the next login follows once its dialog is closed.
    func testADemandedApprovalOpensNothingAndTheRunGoesOn() async throws {
        model.autoSyncTick(now: now)
        model.handle(.needsChallenge(challenge: Challenge(kind: .decoupledPush, title: "Freigabe", message: "",
                                                          methodName: "App", redirectUrl: nil, image: nil,
                                                          expiresInSeconds: nil, pollIntervalSeconds: 2)),
                     connection: try login(0))
        XCTAssertNil(model.activeChallenge)
        XCTAssertEqual(model.syncingConnectionID, ids[0], "its bank dialog still closes")
        try await waitUntil("the next login") { defaults.object(forKey: AutoSync.attemptKey(ids[1])) != nil }
        XCTAssertNil(model.activeChallenge)
    }

    /// No further fetch once the Mac's screen is locked or the schedule is stopped (vault locked).
    func testALockEndsTheRun() {
        model.autoSyncTick(now: now)
        model.screenLockChanged(locked: true)
        fail()
        XCTAssertNil(model.quietSyncConnectionID)
        XCTAssertNil(defaults.object(forKey: AutoSync.attemptKey(ids[1])), "not used up")

        model.screenLockChanged(locked: false)
        model.autoSyncTick(now: now)
        XCTAssertEqual(model.quietSyncConnectionID, ids[1])
        model.stopAutoSync()
        fail()
        XCTAssertNil(model.quietSyncConnectionID)
    }

    /// What the user asks for or cancels comes before the rest of the run.
    func testTheUsersRequestComesNextAndACancelEndsTheRun() async throws {
        model.autoSyncTick(now: now)
        model.requestSync(try login(2))
        XCTAssertEqual(model.quietSyncConnectionID, ids[0], "it waits")
        fail()
        try await waitUntil("the user's fetch") { model.syncingConnectionID == ids[2] }
        XCTAssertNil(model.quietSyncConnectionID)

        model.cancelSync()
        try await waitUntil("cancelled") { model.syncingConnectionID == nil }
        model.autoSyncTick(now: now)
        XCTAssertEqual(model.quietSyncConnectionID, ids[1])
        model.cancelSync()
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertNil(model.quietSyncConnectionID)
        XCTAssertNil(defaults.object(forKey: AutoSync.attemptKey(ids[2])))
    }
}
