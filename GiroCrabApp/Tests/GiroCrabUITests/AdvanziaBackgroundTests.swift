import CryptoKit
import XCTest
import GiroCrabCore
#if os(macOS)
import AppKit
import SwiftUI
#endif
@testable import GiroCrabUI

@MainActor
private final class FictionalAdvanziaSession: AdvanziaSessionDriving {
    let profile: AdvanziaProfile
    var portal: PortalBrowser?
    var accountID: String? = "00000000-0000-4000-8000-000000000001"
    var ready = false
    var error: String?
    var authentication = AdvanziaAuthentication.sms
    var submitted = 0
    var credentialsSubmitted = 0
    var collected = 0
    var stopped = false
    var rejectCollection = false
    var rejectSubmission = false
    var rejectCode = false
    /// Runs once, inside the next tick: the user acts while the page is being read.
    var duringTick: (() async -> Void)?
    var duringCollect: (() -> Void)?
    init(profile: AdvanziaProfile) { self.profile = profile }
    func tick(loginName: String) async { let action = duringTick; duringTick = nil; await action?() }
    func submitSMS(_ code: String) async throws {
        submitted += 1
        if rejectCode { throw AdvanziaBrowserError(code: "OTP") }
    }
    func submitCredentials(loginName: String, password: String) async throws {
        if rejectSubmission { throw AdvanziaBrowserError(code: "AUTH") }
        credentialsSubmitted += 1
    }
    func stop() { stopped = true }
    func collect() async throws -> AdvanziaCapture {
        collected += 1
        duringCollect?()
        if rejectCollection { throw AdvanziaBrowserError(code: "AUTH") }
        return AdvanziaCapture(bodies: [#"{"transactions":[{"amount":-12.34,"currency":"EUR","transactionDate":"2026-11-17T00:00:00","status":"APPROVED","reference":"fictional-ref","uniqueReference":"fictional-ref","merchantName":"FICTIONAL SHOP"}]}"#], balance: #"{"balance":-12.34,"creditLimit":3500,"openToBuy":3012.76}"#)
    }
}

@MainActor
private final class FictionalSavingsSession: AdvanziaSessionDriving {
    let profile: AdvanziaProfile
    var portal: PortalBrowser? { nil }
    var accountID: String? = "LU620012345678901234"
    var ready = false
    var error: String?
    var authentication = AdvanziaAuthentication.sms
    var collected = 0
    var stopped = false
    init(profile: AdvanziaProfile) { self.profile = profile }
    func tick(loginName: String) async {}
    func submitSMS(_ code: String) async throws {}
    func submitCredentials(loginName: String, password: String) async throws {}
    func stop() { stopped = true }
    func collect() async throws -> AdvanziaCapture {
        collected += 1
        let details = #"{"advanziaIban":"LU620012345678901234","coreBankingAccountNumber":"0012345678901234","currencyIso3":"EUR","currentBalance":100.50,"beneficiary":"FICTIONAL OWNER"}"#
        let transactions = #"{"transactions":[{"amount":-12.34,"currency":"EUR","referenceNumber":"FICTIONAL-REF","text":"FICTIONAL TEXT","transactionCode":"1001","transactionDate":"2026-11-12T10:00:00","transactionDateTime":"2026-11-12T10:00:00","type":"debit","uniqueReference":"fictional-reference"}]}"#
        return AdvanziaCapture(details: details, transactions: transactions)
    }
}

@MainActor
final class AdvanziaBackgroundTests: XCTestCase {
    private var model: AppModel!
    private var flow: AdvanziaWorkflow?
    private var fake: FictionalAdvanziaSession!
    private var pin: VaultPin!
    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        await model.merchantStatsTask?.value
        clearBankingBlock() // Only fictional local imports; no bank transport exists in this test.
        pin = try XCTUnwrap(model.pinVault())
        let id = try await pin.run { try $0.addBankConnection(connector: .advanzia, displayName: "Fiktive Karte", loginName: "demo") }
        let connections = try await pin.run { try $0.listBankConnections() }
        let connection = try XCTUnwrap(connections.first { $0.id == id })
        let profile = try await pin.run { try $0.advanziaProfile(connectionId: id) }
        fake = FictionalAdvanziaSession(profile: profile)
        let driver = fake!
        let job = AdvanziaWorkflow(connection: connection, model: model, pin: pin,
            keychain: FakeAdvanziaKeychain().client, makeSession: { _, _, _ in driver })
        model.advanziaWorkflow = job; flow = job
    }
    override func tearDown() async throws {
        flow?.cancel(); flow = nil; model = nil; fake = nil; pin = nil; clearBankingBlock()
    }
    /// A booking added by hand after the reload behind an import or the settings had read: its balance stays.
    func testReloadKeepsTheBalanceOfABookingAddedMeanwhile() async throws {
        let (model, pin) = (model!, pin!)
        let cash = try XCTUnwrap(model.offlineAccounts.first { $0.currency == "EUR" }).id
        let reloads: [(String, @MainActor () async -> Void)] = [
            ("import", { await model.advanziaDidImport(pin: pin) }),
            ("settings", { await model.advanziaSettingsDidSave(pin: pin) })
        ]
        for (name, reload) in reloads {
            model.reloadAccounts()
            let balance = try XCTUnwrap(model.account(for: cash)?.balanceCents)
            let task = Task { await reload() }
            for _ in 0..<2 { // the checkpoint, then the read
                await Task.yield()
                usleep(300_000) // off the main thread to the end; nothing is published while it is held
            }
            try model.saveManualBooking(accountId: cash, bookingId: nil, setup: ManualBookingSetup(
                bookingDate: DateText.iso(Date()), amountCents: -12_34, counterparty: "Kiosk", purpose: "", categoryId: nil, note: ""))
            await task.value
            XCTAssertEqual(model.account(for: cash)?.balanceCents, balance - 12_34, name)
        }
    }

    /// The reload after an import ends the refresh of an edit, so it has to bring that edit's counters itself.
    func testReloadAfterAnImportShowsAnEditMadeMeanwhile() async throws {
        let (model, pin) = (model!, pin!)
        let booking = try XCTUnwrap(model.bookings.first { !$0.isPending && $0.splitCount == 0 })
        let task = Task { await model.advanziaDidImport(pin: pin) }
        for _ in 0..<2 { // as above
            await Task.yield()
            usleep(300_000)
        }
        let before = model.groups
        model.setChecked(!booking.checked, for: booking)
        await task.value
        XCTAssertNil(model.categoryRefreshTask, "the next import would take it for an edit under way")
        let now = try await pin.run { try $0.listAccountGroups() }
        XCTAssertNotEqual(now, before, "the edit moves a counter")
        XCTAssertEqual(model.groups, now)
    }

    private func started() async throws -> AdvanziaWorkflow {
        let job = try XCTUnwrap(flow)
        job.start()
        for _ in 0..<200 {
            if job.session != nil { return job }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTFail("Fictional workflow did not prepare")
        return job
    }
    func testNativeSMSSubmissionContinuesToAutomaticImportExactlyOnce() async throws {
        let job = try await started()
        await job.advance()
        XCTAssertEqual(job.phase, .sms); XCTAssertTrue(job.showPrompt); XCTAssertFalse(job.showBrowser)
        job.target = 0
        job.submitCode("123456"); job.submitCode("123456")
        for _ in 0..<100 where job.submittingCode { await Task.yield() }
        XCTAssertEqual(fake.submitted, 1)
        XCTAssertEqual(job.phase, .authorizing)
        fake.ready = true
        await job.advance(); await job.advance()
        XCTAssertEqual(fake.collected, 1); XCTAssertTrue(fake.stopped)
        XCTAssertNil(job.error, job.error ?? ""); XCTAssertEqual(job.phase, .finished); XCTAssertNil(model.advanziaWorkflow)
        let id = job.connection.id
        let account = try await pin.run { try $0.listAccounts().first { $0.connectionId == id } }
        XCTAssertEqual(account?.balanceCents, -1234)
        XCTAssertNotNil(model.toast)
    }
    func testAppHintCanCloseWithoutCancellingTheSession() async throws {
        fake.authentication = .app
        let job = try await started()
        await job.advance()
        XCTAssertEqual(job.phase, .app); XCTAssertTrue(job.showPrompt)
        job.showPrompt = false
        await job.advance()
        XCTAssertFalse(job.showPrompt); XCTAssertFalse(fake.stopped)
        XCTAssertTrue(job.active); XCTAssertEqual(fake.collected, 0)
    }
    func testExistingSessionImportsWithoutAnyPrompt() async throws {
        // No orphan accounts: the new-account choice is unambiguous.
        model.accountsByID = [:]
        fake.ready = true
        let job = try await started()
        for _ in 0..<200 {
            if job.phase == .finished { break }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertNil(job.error, job.error ?? ""); XCTAssertEqual(job.phase, .finished); XCTAssertFalse(job.showPrompt)
        XCTAssertEqual(fake.collected, 1)
        let account = try XCTUnwrap(model.allAccounts.first { $0.connectionId == job.connection.id })
        XCTAssertEqual(account.balanceCents, -1_234)
        XCTAssertEqual(account.creditLimitCents, 350_000)
        XCTAssertEqual(account.availableCreditCents, 301_276)
    }
    func testSelectedCardRefreshRequiresTheSavedCardIdentity() async throws {
        let original = try XCTUnwrap(flow)
        let id = original.connection.id
        let namespace = fake.profile.profileId
        let bankAccountID = try XCTUnwrap(fake.accountID)
        _ = try await pin.run { try $0.importAdvanziaCapture(connectionId: id,
            bankAccountId: bankAccountID, profileId: namespace,
            jsonBodies: [#"{"transactions":[]}"#], balanceJsonNumber: "0", targetAccountId: nil) }
        let accounts = try await pin.run { try $0.listAccounts() }
        let card = try XCTUnwrap(accounts.first { $0.connectionId == id })
        let profile = try await pin.run { try $0.advanziaProfile(connectionId: id) }
        original.cancel()
        await model.advanziaDidImport(pin: pin)
        #if os(macOS)
        model.sidebarSelection = .account(card.id)
        model.bankingPolicy = BankingPolicy(publicKeys: [], store: MemoryBankingPolicyStore(),
                                            fetcher: nil, bundled: nil, distribution: .developerID,
                                            bundleVersion: "1")
        await model.selectedAccountEligibilityTask?.value
        XCTAssertEqual(model.selectedAccountForSync?.id, card.id)
        #endif
        let driver = FictionalAdvanziaSession(profile: profile)
        driver.accountID = "00000000-0000-4000-8000-000000000002"
        driver.ready = true
        let job = AdvanziaWorkflow(connection: original.connection, model: model, pin: pin,
            refreshAccountID: card.id, keychain: FakeAdvanziaKeychain().client, makeSession: { _, _, _ in driver })
        model.advanziaWorkflow = job; flow = job
        _ = try await started()
        await job.advance()
        XCTAssertEqual(job.phase, .failed)
        XCTAssertEqual(driver.collected, 0)
        let saved = try await pin.run { try $0.listAccounts().first { $0.id == card.id } }
        XCTAssertEqual(saved?.balanceCents, 0)

        driver.accountID = bankAccountID
        job.resumeInBrowser()
        await job.advance()
        XCTAssertEqual(job.phase, .finished)
        XCTAssertEqual(driver.collected, 1)
        let updated = try await pin.run { try $0.listAccounts().first { $0.id == card.id } }
        XCTAssertEqual(updated?.balanceCents, -1_234)
    }

    func testMissingAccountChoicePreventsAutomaticImport() async throws {
        let job = try await started()
        job.target = -1; fake.ready = true
        await job.advance()
        XCTAssertTrue(job.needsAccountChoice); XCTAssertTrue(job.showPrompt)
        XCTAssertEqual(fake.collected, 0)
    }
    func testFailureDoesNotLoopAndFallbackKeepsTheSameSession() async throws {
        let job = try await started()
        job.target = 0; fake.ready = true; fake.rejectCollection = true
        await job.advance(); await job.advance()
        XCTAssertEqual(job.phase, .failed); XCTAssertEqual(fake.collected, 1)
        XCTAssertNotNil(job.error)
        job.resumeInBrowser()
        XCTAssertTrue(job.showBrowser); XCTAssertFalse(fake.stopped)
        XCTAssertTrue(job.session === fake)
    }
    func testCancellationStopsCodeSubmissionAndFurtherCollection() async throws {
        let job = try await started()
        job.cancel(); job.submitCode("123456"); fake.ready = true
        await job.advance()
        XCTAssertTrue(fake.stopped); XCTAssertEqual(fake.submitted, 0); XCTAssertEqual(fake.collected, 0)
        XCTAssertNil(model.advanziaWorkflow)
    }
    func testCancelAllSyncStopsTheBackgroundJob() async throws {
        let job = try await started()
        model.cancelAllSync()
        XCTAssertFalse(job.active); XCTAssertTrue(fake.stopped)
        XCTAssertNil(model.advanziaWorkflow)
    }
    func testLegacyProfileOffersItsBoundAccountAndWaitsForExplicitChoice() async throws {
        let original = try XCTUnwrap(flow)
        let id = original.connection.id
        let namespace = fake.profile.profileId
        _ = try await pin.run { try $0.importAdvanziaCapture(connectionId: id,
            bankAccountId: "00000000-0000-4000-8000-000000000001", profileId: namespace,
            jsonBodies: [#"{"transactions":[]}"#], balanceJsonNumber: "0", targetAccountId: nil) }
        let accounts = try await pin.run { try $0.listAccounts() }
        let account = try XCTUnwrap(accounts.first { $0.connectionId == id })
        model.accountsByID[account.id] = account
        original.cancel()
        let profile = AdvanziaProfile(profileId: namespace, bankAccountId: nil, hasAccount: false,
            authMethod: "sms", portal: "card", legacyAccountId: account.id)
        let driver = FictionalAdvanziaSession(profile: profile)
        driver.ready = true
        fake = driver
        let job = AdvanziaWorkflow(connection: original.connection, model: model, pin: pin,
            keychain: FakeAdvanziaKeychain().client, makeSession: { _, _, _ in driver })
        model.advanziaWorkflow = job; flow = job
        _ = try await started()
        await job.advance()
        XCTAssertEqual(job.candidates.map(\.id), [account.id])
        XCTAssertTrue(job.needsAccountChoice); XCTAssertTrue(job.showPrompt)
        XCTAssertEqual(job.target, -1); XCTAssertEqual(driver.collected, 0)
    }
    /// "Erneut versuchen" during an order starts nothing, so the failed attempt must stay to be tried again.
    func testARetryDuringAnOrderKeepsTheWorkflow() async throws {
        let job = try await started()
        model.orderEnding = true
        job.restart()
        XCTAssertTrue(model.advanziaWorkflow === job)
        XCTAssertNotNil(job.session)
        model.orderEnding = false
        job.restart()
        XCTAssertFalse(model.advanziaWorkflow === job, "control")
    }
    // MARK: never beside an order

    private let notSent = String(localized: "Der Auftrag wurde nicht gesendet, weil der Advanzia-Abruf noch nicht fertig ist. Unterbrechen Sie ihn, und geben Sie den Auftrag dann noch einmal frei. Der Abruf beginnt danach von vorn, mit einer neuen Anmeldung bei Advanzia.")
    /// No key: no download, an order starts at once. Held: it waits until `fetcher` is released.
    private func usePolicy(_ fetcher: HeldFetcher? = nil, key: Curve25519.Signing.PrivateKey? = nil) {
        model.bankingPolicy = BankingPolicy(publicKeys: key.map { [$0.publicKey.rawRepresentation.base64EncodedString()] } ?? [],
                                            store: MemoryStore(), fetcher: fetcher, bundled: nil,
                                            distribution: .developerID, bundleVersion: "0.7.1")
    }
    /// Clicks in a form without a real order: true if it went out.
    private func orderGoesOut(errorIn error: ReferenceWritableKeyPath<AppModel, String?> = \.transferError) -> Bool {
        var sent = false
        model.startOrder(errorIn: error) { sent = true }
        return sent
    }
    private func checkEveryFormRefuses(_ what: String, line: UInt = #line) {
        let forms: [(ReferenceWritableKeyPath<AppModel, Bool>, () -> Void)] = [
            (\.showTransferSheet, { self.model.startTransfer() }), (\.showBatchSheet, { self.model.startBatch() }),
            (\.showStandingSheet, { self.model.startStandingOrder() }), (\.showCollectionSheet, { XCTAssertFalse(self.orderGoesOut(errorIn: \.mandateError)) }),
        ]
        model.transferDraft.name = "Erika Beispiel"
        for (form, click) in forms {
            model[keyPath: form] = true
            click()
            XCTAssertEqual(model.orderRefusal, notSent, "\(what), \(form)", line: line)
            XCTAssertTrue(model[keyPath: form] && model.transferDraft.name == "Erika Beispiel" && !model.transferBusy
                          && !model.orderUsesBankDialog, "\(what), \(form)", line: line)
            model[keyPath: form] = false
            XCTAssertNil(model.orderRefusal, "\(what), \(form)", line: line)
        }
    }

    func testNoOrderGoesOutDuringAnAdvanziaFetch() async throws {
        usePolicy()
        let job = try XCTUnwrap(flow)
        var refused: Set<AdvanziaWorkflow.Phase> = []
        func check() { checkEveryFormRefuses("\(job.phase)"); refused.insert(job.phase) }
        check()  // the add-bank sheet is still open
        fake.authentication = .credentials
        _ = try await started()
        check()
        for _ in 0..<9 { await job.advance() }
        check()
        fake.authentication = .app
        await job.advance()
        check()
        fake.authentication = .sms
        await job.advance()
        check()
        XCTAssertTrue(job.showPrompt, "the refused orders leave the code prompt open")
        job.showPrompt = false
        check()
        job.submitCode("123456")
        for _ in 0..<100 where job.submittingCode { await Task.yield() }
        check()
        job.target = 0; fake.ready = true
        fake.duringCollect = { check() }
        // the result is said while the statements are still being finished
        withObservationTracking { _ = model.toast } onChange: { MainActor.assumeIsolated { check() } }
        await job.advance()
        XCTAssertEqual(refused, Set(AdvanziaWorkflow.Phase.allCases).subtracting([.failed, .finished]))
        XCTAssertEqual(job.phase, .finished)
        XCTAssertTrue(orderGoesOut())
        XCTAssertNil(model.transferError)
    }
    /// It waits for a password without a time limit: the form must not only ask to wait, and there is a way out.
    func testARejectedLoginKeepsOrdersOutUntilItIsCancelled() async throws {
        usePolicy()
        fake.authentication = .rejected
        let job = try await started()
        await job.advance()
        job.showPrompt = false
        fake.authentication = .credentials
        for _ in 0..<130 { await job.advance() }
        XCTAssertEqual(job.phase, .credentials)
        checkEveryFormRefuses("rejected login")
        job.showPrompt = true
        XCTAssertTrue(job.canSubmitPassword, "it can be shown and continued")
        job.cancel()
        XCTAssertTrue(orderGoesOut())
    }
    /// „Abruf unterbrechen“: the order can go out at once, the fetch begins anew after the form.
    func testAStoppedAdvanziaFetchBeginsAnew() async throws {
        usePolicy()
        var login = try XCTUnwrap(flow).connection
        login.loginName = "fiktiv"  // „demo“ never gets a workflow
        let driver = fake!
        flow = AdvanziaWorkflow(connection: login, model: model, pin: pin,
            keychain: FakeAdvanziaKeychain().client, makeSession: { _, _, _ in driver })
        model.advanziaWorkflow = flow
        let job = try await started()
        model.showTransferSheet = true
        XCTAssertFalse(orderGoesOut())
        XCTAssertTrue(model.canPauseFetch)
        model.pauseFetch()
        XCTAssertTrue(fake.stopped && !job.active && model.advanziaWorkflow == nil && model.orderRefusal == nil)
        XCTAssertTrue(orderGoesOut())
        try await Task.sleep(for: .milliseconds(900))
        XCTAssertNil(model.advanziaWorkflow, "behind the form")
        model.showAddBank = true  // created, but no login at the real bank
        model.demoActive = false
        model.connections.append(login)
        model.showTransferSheet = false
        for _ in 0..<1000 where model.advanziaWorkflow == nil { try await Task.sleep(for: .milliseconds(5)) }
        XCTAssertEqual(model.advanziaWorkflow?.connection.id, job.connection.id)
    }
    func testAnOrderGoesOutAfterACancelledAdvanziaFetch() async throws {
        usePolicy()
        let job = try await started()
        XCTAssertFalse(orderGoesOut())
        job.cancel()
        XCTAssertTrue(orderGoesOut())
    }
    func testAnAdvanziaFetchThatRunsAfterThePolicyWaitRefusesTheOrder() async throws {
        let job = try await started()
        model.advanziaWorkflow = nil
        let key = Curve25519.Signing.PrivateKey()
        let open = Data(#"{"schema":1,"sequence":1,"rules":[]}"#.utf8)
        let held = HeldFetcher(.success((open, try key.signature(for: open))))
        usePolicy(held, key: key)
        var sent = false
        model.startOrder(errorIn: \.transferError) { sent = true }
        XCTAssertNotNil(model.waitingOrderStart)
        model.advanziaWorkflow = job  // whatever let it through
        job.showPrompt = true
        held.release()
        for _ in 0..<1000 where model.waitingOrderStart != nil { try await Task.sleep(for: .milliseconds(5)) }
        XCTAssertFalse(sent)
        XCTAssertEqual(model.orderRefusal, notSent)
        XCTAssertFalse(model.transferBusy)
        XCTAssertTrue(job.showPrompt, "its code can still be entered")
    }
    /// It stays until the user closes it, so it must not keep orders out; and it stays failed while one runs.
    func testAFailedFetchLeavesOrdersAloneAndIsNotResumedDuringOne() async throws {
        usePolicy()
        let job = try await started()
        job.target = 0; fake.error = "Fiktiver Fehler"
        await job.advance()
        XCTAssertEqual(job.phase, .failed); XCTAssertTrue(job.showPrompt)
        XCTAssertTrue(orderGoesOut())
        XCTAssertFalse(job.showPrompt, "it would come up before the TAN prompt")
        XCTAssertTrue(model.advanziaWorkflow === job)

        model.orderEnding = true
        fake.error = nil; fake.ready = true
        job.resumeInBrowser()
        await job.advance()
        XCTAssertEqual(job.phase, .failed); XCTAssertFalse(job.showBrowser); XCTAssertEqual(fake.collected, 0)
        job.restart()
        XCTAssertTrue(model.advanziaWorkflow === job)
        XCTAssertEqual(job.refusal, AppModel.skippedByOrder)
        XCTAssertEqual(job.error, "Fiktiver Fehler", "the reason survives a refused retry")
        model.orderEnding = false
        XCTAssertNil(job.refusal, "not true any more")
        job.resumeInBrowser()
        XCTAssertEqual(job.error, "Fiktiver Fehler", "it may say what to do on the bank page")
        XCTAssertFalse(orderGoesOut(), "it runs again")
        await job.advance()
        XCTAssertEqual(job.phase, .finished); XCTAssertEqual(fake.collected, 1)
        XCTAssertTrue(orderGoesOut())
    }
    /// The add-bank sheet closes during an order: dropped with a notice, so it neither runs nor keeps orders out.
    func testAWaitingFetchIsDroppedWhenItWouldStartDuringAnOrder() async throws {
        usePolicy()
        let job = try XCTUnwrap(flow)
        model.orderEnding = true
        job.start()
        XCTAssertNil(model.advanziaWorkflow); XCTAssertFalse(job.active)
        XCTAssertEqual(model.toast, AppModel.skippedByOrder)
        model.orderEnding = false
        XCTAssertTrue(orderGoesOut())
    }
    /// The answer of a tick is older than the code sent meanwhile: it must not bring a failed fetch back to life.
    func testAnOutdatedTickDoesNotReviveAFailedFetch() async throws {
        usePolicy()
        let job = try await started()
        await job.advance()
        XCTAssertEqual(job.phase, .sms)
        fake.duringTick = { [fake] in  // the code is still on its way
            job.submitCode("123456")
            fake?.error = "Fiktiver Fehler"
        }
        await job.advance()
        XCTAssertEqual(job.phase, .sms, "the next tick says it, once the code is out")
        for _ in 0..<100 where job.submittingCode { await Task.yield() }
        XCTAssertEqual(job.phase, .authorizing)
        fake.error = nil; fake.authentication = .loading
        await job.advance()
        for _ in 0..<15 { fake.authentication = .sms; await job.advance() }
        XCTAssertEqual(job.phase, .sms, "asked again")
        fake.rejectCode = true
        fake.duringTick = {  // the code fails before the tick is over
            job.submitCode("123456")
            for _ in 0..<100 where job.submittingCode { await Task.yield() }
        }
        await job.advance()
        XCTAssertEqual(fake.submitted, 2, "control")
        XCTAssertEqual(job.phase, .failed)
        XCTAssertTrue(orderGoesOut())
    }
    func testMissingPasswordUsesNativePromptInsteadOfOpeningTheBankPage() async throws {
        fake.authentication = .credentials
        let job = try await started()
        for _ in 0..<9 { await job.advance() }
        XCTAssertEqual(job.phase, .credentials); XCTAssertTrue(job.showPrompt); XCTAssertFalse(job.showBrowser)
        job.submitPassword("fictional-one-time-password"); job.submitPassword("duplicate")
        for _ in 0..<100 where job.submittingCode { await Task.yield() }
        XCTAssertEqual(fake.credentialsSubmitted, 1)
        XCTAssertEqual(job.phase, .signingIn); XCTAssertFalse(job.showBrowser)
    }
    func testSlowPageDoesNotUseUpTheTimeOfTheSavedPassword() async throws {
        fake.authentication = .loading
        let job = try await started()
        for _ in 0..<10 { await job.advance() }
        fake.authentication = .credentials
        await job.advance()
        XCTAssertEqual(job.phase, .signingIn); XCTAssertFalse(job.showPrompt)
        for _ in 0..<8 { await job.advance() }
        XCTAssertEqual(job.phase, .credentials); XCTAssertTrue(job.showPrompt)
    }
    /// The field must not vanish for seconds while the user types.
    func testOneUnreadableTickDoesNotTakeThePasswordFieldAway() async throws {
        fake.authentication = .credentials
        let job = try await started()
        for _ in 0..<9 { await job.advance() }
        XCTAssertEqual(job.phase, .credentials)
        fake.authentication = .unknown
        await job.advance()
        XCTAssertEqual(job.phase, .credentials); XCTAssertTrue(job.showPrompt); XCTAssertFalse(job.canSubmitPassword)
        fake.authentication = .credentials
        await job.advance()
        XCTAssertEqual(job.phase, .credentials); XCTAssertTrue(job.showPrompt)
    }
    func testPasswordPromptStaysUsableAfterAVerySlowPage() async throws {
        fake.authentication = .loading
        let job = try await started()
        for _ in 0..<112 { await job.advance() }
        fake.authentication = .credentials
        for _ in 0..<60 { await job.advance() }
        XCTAssertEqual(job.phase, .credentials, "The time the page took to load must not end the password prompt")
        XCTAssertTrue(job.showPrompt); XCTAssertNil(job.error)
    }
    func testPageSwitchingBetweenLoadingAndFormStillTimesOut() async throws {
        fake.authentication = .loading
        let job = try await started()
        for tick in 0..<130 {
            fake.authentication = tick.isMultiple(of: 2) ? .credentials : .loading
            await job.advance()
        }
        XCTAssertEqual(job.phase, .failed, "Only the first form renews the waiting time")
    }
    func testRejectedLoginKeepsItsReasonUntilThePageMovesOn() async throws {
        fake.authentication = .rejected
        let job = try await started()
        for _ in 0..<130 { await job.advance() }
        XCTAssertEqual(job.phase, .credentials, "Waiting for the user is not a timeout of the bank")
        XCTAssertTrue(job.showPrompt); XCTAssertNotNil(job.error)
        fake.authentication = .sms
        await job.advance()
        XCTAssertEqual(job.phase, .sms); XCTAssertNil(job.error)
    }
    /// A page that could not be read for a moment is no progress.
    func testRejectionStaysWhileThePageCannotBeRead() async throws {
        fake.authentication = .rejected
        let job = try await started()
        await job.advance()
        let reason = try XCTUnwrap(job.error)
        fake.authentication = .unknown
        await job.advance()
        XCTAssertEqual(job.error, reason); XCTAssertEqual(job.phase, .credentials, "The password field stays")
        job.submitPassword("fictional-one-time-password")
        XCTAssertFalse(job.submittingCode, "The session would refuse it, and the reason would be lost")
        XCTAssertEqual(job.error, reason)
        fake.authentication = .rejected
        await job.advance()
        job.submitPassword("fictional-one-time-password")
        XCTAssertTrue(job.submittingCode)
        for _ in 0..<200 where job.submittingCode { try await Task.sleep(for: .milliseconds(5)) }
        XCTAssertEqual(fake.credentialsSubmitted, 1)
        fake.authentication = .sms
        await job.advance()
        XCTAssertEqual(job.phase, .sms); XCTAssertNil(job.error)
    }
    /// The bank takes its notice away and leaves the form: the reason stays until a new password is sent.
    func testRejectionStaysWhileTheFormWaitsForANewPassword() async throws {
        fake.authentication = .rejected
        let job = try await started()
        await job.advance()
        let reason = try XCTUnwrap(job.error)
        fake.authentication = .credentials
        for _ in 0..<130 { await job.advance() }
        XCTAssertEqual(job.error, reason); XCTAssertEqual(job.phase, .credentials); XCTAssertTrue(job.canSubmitPassword)
        job.submitPassword("fictional-one-time-password")
        XCTAssertNil(job.error)
    }
    /// Rejected, then unreadable for too long: once the form is back after "Bankseite öffnen", so is the password field.
    func testPasswordFieldReturnsWhenARejectedLoginIsResumed() async throws {
        fake.authentication = .rejected
        let job = try await started()
        await job.advance()
        let reason = try XCTUnwrap(job.error)
        fake.authentication = .unknown
        for _ in 0..<21 { await job.advance() }
        XCTAssertEqual(job.phase, .failed); XCTAssertNotEqual(job.error, reason)
        job.resumeInBrowser()
        fake.authentication = .credentials
        await job.advance()
        XCTAssertEqual(job.phase, .credentials); XCTAssertEqual(job.error, reason); XCTAssertTrue(job.canSubmitPassword)
    }
    /// The page was read just before the new password was sent: its old notice does not come back.
    func testOldRejectionDoesNotReturnWhenThePasswordIsSentWhileThePageIsRead() async throws {
        fake.authentication = .rejected
        let job = try await started()
        await job.advance()
        fake.duringTick = { job.submitPassword("fictional-one-time-password") }
        await job.advance()
        XCTAssertNil(job.error)
        for _ in 0..<200 where job.submittingCode { try await Task.sleep(for: .milliseconds(5)) }
        XCTAssertEqual(fake.credentialsSubmitted, 1)
        fake.authentication = .credentials
        await job.advance()
        XCTAssertEqual(job.phase, .signingIn); XCTAssertNil(job.error)
    }
    /// The message offers another try, so the password field must be there.
    func testPasswordFieldStaysWhenSendingFailsAfterARejection() async throws {
        fake.authentication = .rejected
        let job = try await started()
        await job.advance()
        fake.rejectSubmission = true
        job.submitPassword("fictional-one-time-password")
        for _ in 0..<200 where job.submittingCode { try await Task.sleep(for: .milliseconds(5)) }
        let message = try XCTUnwrap(job.error)
        fake.authentication = .credentials
        await job.advance()
        XCTAssertEqual(job.phase, .credentials); XCTAssertEqual(job.error, message)
    }
    func testRetryGivesTheFormItsTimeAgainAfterAVerySlowPage() async throws {
        fake.authentication = .credentials
        let job = try await started()
        await job.advance()
        fake.authentication = .loading
        for _ in 0..<130 { await job.advance() }
        XCTAssertEqual(job.phase, .failed)
        job.resumeInBrowser()
        for _ in 0..<115 { await job.advance() }
        fake.authentication = .credentials
        for _ in 0..<10 { await job.advance() }
        XCTAssertEqual(job.phase, .credentials, "The retry tolerates the same slow page as the first attempt")
    }
    #if os(macOS)
    /// The sheet and the hidden background share one web view: each must have it while it is the one shown.
    func testOpenedBankPageIsInTheSheetAndReturnsToTheBackground() async throws {
        _ = NSApplication.shared
        let browser = PortalBrowser(url: URL(string: "about:blank")!, domains: PortalDomains([]),
            captureTraffic: false, websiteDataStore: .nonPersistent())
        defer { browser.teardown() }
        fake.portal = browser; fake.authentication = .credentials
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1000, height: 700),
            styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: Color.clear.frame(width: 1000, height: 700)
            .modifier(AdvanziaBackgroundModifier()).environment(model!))
        window.makeKeyAndOrderFront(nil)
        defer { window.close() }
        let job = try await started()
        job.target = 0; job.showPrompt = true
        func settles(_ condition: () -> Bool) async throws -> Bool {
            for _ in 0..<250 where !condition() { try await Task.sleep(for: .milliseconds(20)) }
            try await Task.sleep(for: .milliseconds(200)) // a late update of the old host must not undo it
            return condition()
        }
        let prompted = try await settles { window.attachedSheet != nil && browser.webView.window === window }
        XCTAssertTrue(prompted)
        for round in 1...2 {
            job.resumeInBrowser()
            let shown = try await settles { browser.webView.window != nil && browser.webView.window === window.attachedSheet }
            XCTAssertTrue(shown, "Bank page missing in the sheet, round \(round)")
            job.showBrowser = false
            let hidden = try await settles { browser.webView.window === window }
            XCTAssertTrue(hidden, "Bank page lost its background host, round \(round)")
        }
    }
    #endif
    func testUnknownPageShowsNativeErrorAndNeverOpensTheBrowserAutomatically() async throws {
        fake.authentication = .unknown
        let job = try await started()
        for _ in 0..<21 { await job.advance() }
        XCTAssertEqual(job.phase, .failed); XCTAssertTrue(job.showPrompt); XCTAssertFalse(job.showBrowser)
        XCTAssertNotNil(job.error)
        job.resumeInBrowser()
        XCTAssertTrue(job.showBrowser)
    }
    func testUnsavedFirstPasswordIsPassedDirectlyToTheSameBackgroundWorkflow() async throws {
        let original = try XCTUnwrap(flow); original.cancel()
        var received: String?
        let driver = fake!
        let brokenKeychain = FakeAdvanziaKeychain(); brokenKeychain.forcedError = errSecAuthFailed
        let job = AdvanziaWorkflow(connection: original.connection, model: model, pin: pin,
            password: "fictional-initial-password", keychain: brokenKeychain.client,
            makeSession: { _, _, password in received = password; return driver })
        model.advanziaWorkflow = job; flow = job
        _ = try await started()
        XCTAssertEqual(received, "fictional-initial-password")
        XCTAssertNil(job.error); XCTAssertFalse(job.showBrowser)
    }
    func testVaultChangeCancelsTheHiddenBrowser() async throws {
        let job = try await started()
        model.releaseVaultState()
        XCTAssertFalse(job.active); XCTAssertTrue(fake.stopped)
        XCTAssertNil(model.advanziaWorkflow)
    }
    func testTagesgeldPortalImportsASavingsAccountWithoutACardChoice() async throws {
        let original = try XCTUnwrap(flow); original.cancel()
        let id = original.connection.id
        _ = try await pin.run { try $0.setAdvanziaPortal(connectionId: id, portal: "tagesgeld") }
        let profile = try await pin.run { try $0.advanziaProfile(connectionId: id) }
        XCTAssertEqual(profile.portal, "tagesgeld")
        let driver = FictionalSavingsSession(profile: profile)
        driver.ready = true
        let job = AdvanziaWorkflow(connection: original.connection, model: model, pin: pin,
            keychain: FakeAdvanziaKeychain().client, makeSession: { _, _, _ in driver })
        model.advanziaWorkflow = job; flow = job
        _ = try await started()
        // The demo's offline savings account is offered as a candidate; pick a new account.
        XCTAssertEqual(job.candidates.map(\.name), ["Notgroschen"])
        job.target = 0
        await job.advance()
        for _ in 0..<200 {
            if job.phase == .finished { break }
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertNil(job.error, job.error ?? "")
        XCTAssertEqual(job.phase, .finished)
        XCTAssertEqual(driver.collected, 1)
        XCTAssertEqual(job.candidates.map(\.name), ["Notgroschen"])
        let account = try await pin.run { try $0.listAccounts().first { $0.connectionId == id } }
        XCTAssertEqual(account?.kind, .savings)
        XCTAssertEqual(account?.currency, "EUR")
        XCTAssertEqual(account?.balanceCents, 10050)
    }
    func testDelayedHoldSuggestionRequiresConfirmationBeforeCopying() async throws {
        let job = try XCTUnwrap(flow)
        let id = job.connection.id
        let accountID = try XCTUnwrap(fake.accountID)
        let profileID = fake.profile.profileId
        job.cancel()

        let pending = #"{"transactions":[{"status":"PENDING","uniqueReference":"demo-hold","amount":-12.34,"currency":"EUR","transactionDate":"2026-11-17","merchantName":"Fiktiver Laden","text":"Fiktiver Auftrag"}]}"#
        let booked = #"{"transactions":[{"status":"APPROVED","reference":"demo-booked","amount":-12.34,"currency":"EUR","transactionDate":"2026-11-17","merchantName":"Fiktiver Laden","text":"FIKTIVER AUFTRAG"}]}"#
        let syntheticAccount = try await pin.run { v in
            _ = try v.importAdvanziaCapture(connectionId: id, bankAccountId: accountID,
                profileId: profileID, jsonBodies: [pending], balanceJsonNumber: "0", targetAccountId: nil)
            return try v.listAccounts().first { $0.connectionId == id }?.id
        }

        var scope = model.listFilter
        scope.accountIds = [try XCTUnwrap(syntheticAccount)]
        scope.dateFrom = nil
        scope.dateTo = nil
        let filter = scope
        let hold = try await pin.run { try $0.listTransactions(filter: filter).transactions.first }
        let holdID = try XCTUnwrap(hold?.id)
        let posting = try await pin.run { v in
            try v.updateTransactionNote(transactionId: holdID, note: "Fiktive Notiz")
            for body in [#"{"transactions":[]}"#, booked] {
                _ = try v.importAdvanziaCapture(connectionId: id, bankAccountId: accountID,
                    profileId: profileID, jsonBodies: [body], balanceJsonNumber: "-12.34", targetAccountId: nil)
            }
            return try v.listTransactions(filter: filter).transactions.first
        }
        let postingID = try XCTUnwrap(posting?.id)
        XCTAssertEqual(posting?.note, "")
        let candidate = try await pin.run { try $0.advanziaDelayedHoldMatch(postingId: postingID) }
        XCTAssertEqual(candidate, holdID)

        #if os(macOS)
        if let folder = ProcessInfo.processInfo.environment["GIROCRAB_ADVANZIA_REVIEW_SCREENSHOTS"] {
            try await captureDelayedHoldReview(postingID: postingID, folder: folder)
        }
        #endif

        let stale = await model.confirmAdvanziaDelayedHold(postingID: postingID, holdID: holdID, revision: model.vaultRevision - 1)
        XCTAssertFalse(stale)
        let rejected = await model.confirmAdvanziaDelayedHold(postingID: postingID, holdID: postingID, revision: model.vaultRevision)
        XCTAssertFalse(rejected)
        let retained = try await pin.run { try $0.advanziaDelayedHoldMatch(postingId: postingID) }
        XCTAssertEqual(retained, holdID)
        let revision = model.advanziaHoldRevision
        let confirmed = await model.confirmAdvanziaDelayedHold(postingID: postingID, holdID: holdID, revision: model.vaultRevision)
        XCTAssertTrue(confirmed)
        XCTAssertGreaterThan(model.advanziaHoldRevision, revision)
        let result = try await pin.run { v in
            (try v.listTransactions(filter: filter).transactions.first?.note,
             try v.advanziaDelayedHoldMatch(postingId: postingID))
        }
        XCTAssertEqual(result.0, "Fiktive Notiz")
        XCTAssertNil(result.1)
    }

    #if os(macOS)
    private func captureDelayedHoldReview(postingID: Int64, folder: String) async throws {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 150),
                              styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.alphaValue = 0
        defer { window.orderOut(nil); window.contentView = nil }
        let directory = URL(fileURLWithPath: folder, isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        for (name, showsAction) in [("vorher", false), ("nachher", true)] {
            let host = NSHostingView(rootView: VStack(alignment: .leading, spacing: 12) {
                Text("Fiktiver Laden").font(.headline)
                Text("Kartenumsatz · −12,34 €")
                if showsAction { AdvanziaDelayedHoldAction(bookingID: postingID) }
            }
            .padding(18)
            .frame(width: 400, height: 150, alignment: .topLeading)
            .background(Color(nsColor: .windowBackgroundColor))
            .environment(model))
            window.contentView = host
            window.orderFront(nil)
            try await Task.sleep(for: .milliseconds(300))
            host.layoutSubtreeIfNeeded()
            let image = try XCTUnwrap(host.bitmapImageRepForCachingDisplay(in: host.bounds))
            host.cacheDisplay(in: host.bounds, to: image)
            let data = try XCTUnwrap(image.representation(using: .png, properties: [:])) // picture: written to a file
            try data.write(to: directory.appendingPathComponent("advanzia-vormerkung-\(name).png"))
        }
    }
    #endif

}
