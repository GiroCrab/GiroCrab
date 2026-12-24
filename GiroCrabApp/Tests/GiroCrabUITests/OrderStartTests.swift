import CryptoKit
import Observation
import XCTest
import GiroCrabCore
@testable import GiroCrabUI

/// "Jetzt mit TAN freigeben" while the banking policy is still being downloaded: one click is one
/// order, built from what the form showed at the click. The demo bank counts an order per session
/// that starts (`DemoConnector.orders_sent`) and "executes" it on the second poll.
@MainActor
final class OrderStartTests: XCTestCase {
    private var model: AppModel!
    private let key = Curve25519.Signing.PrivateKey()
    private var fetcher: HeldFetcher!
    /// Every session that was the running order at some point.
    private var sessions: [TransferSession] = []
    private let purpose = "Probe \(UUID().uuidString.prefix(8))"

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
        let json = Data(#"{"schema":1,"sequence":1,"rules":[]}"#.utf8)
        fetcher = HeldFetcher(.success((json, try key.signature(for: json))))
        model.bankingPolicy = BankingPolicy(
            publicKeys: [key.publicKey.rawRepresentation.base64EncodedString()],
            store: MemoryStore(), fetcher: fetcher, bundled: nil,
            distribution: .developerID, bundleVersion: "0.7.1")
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
        return try XCTUnwrap(model.vault).listTransactions(filter: filter).transactions.filter { $0.purpose == purpose }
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
        try await releaseDownload()
        let orders = try await executedOrders()
        XCTAssertEqual(orders.map(\.amountCents), [-1_234])
    }

    func testAnOrderOfAnotherKindDoesNotStartDuringTheCheckEither() async throws {
        var row = BatchRow()
        row.name = "Anna Becker"; row.iban = "DE89370400440532013000"; row.amountText = "60,00"; row.purpose = "Beitrag"
        model.batchDraft.accountID = try XCTUnwrap(model.batchAccounts.first).id
        model.batchDraft.rows = [row]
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

    func testAVaultThatClosesDuringTheCheckStartsNothing() async throws {
        model.startTransfer()
        try await waitUntil("the policy download") { fetcher.calls == 1 }
        model.releaseVaultState()  // what `lock()` does
        try await releaseDownload()
        XCTAssertFalse(model.transferBusy)
        XCTAssertTrue(sessions.isEmpty)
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
        XCTAssertTrue(model.canSendTransfer(from: model.transferDraft.accountID), "the account id exists there too")
        try await releaseDownload()
        XCTAssertTrue(sessions.isEmpty)
        XCTAssertFalse(model.transferBusy)
    }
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
