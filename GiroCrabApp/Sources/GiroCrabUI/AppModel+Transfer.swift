import Foundation
import SwiftUI
import GiroCrabCore

// MARK: - SEPA-Überweisung

extension AppModel {
    /// Checking accounts that are connected via FinTS (HKCCS-capable banks).
    var transferAccounts: [Account] { sendableAccounts(of: .checking) }

    /// What the TAN sheet asks the user to compare (#949): only for the TAN of a single transfer, of a
    /// standing order that was sent (#1475) or of a scheduled transfer (#3507), never for its login SCA or
    /// a sync's challenge, and always the values sent to the bank.
    var tanComparison: TanComparison? {
        Self.visibleTanComparison(
            snapshot: activeTransferComparison,
            orderApproval: activeChallenge?.orderApproval == true,
            isBatch: activeTransferIsBatch,
            isDebit: activeTransferIsDebit
        )
    }

    static func visibleTanComparison(
        snapshot: TanComparison?, orderApproval: Bool, isBatch: Bool, isDebit: Bool
    ) -> TanComparison? {
        guard orderApproval, !isBatch, !isDebit else { return nil }
        return snapshot
    }

    /// Savings accounts (Tagesgeld) the bank lets us book from, but only as an
    /// internal transfer (Umbuchung) to an own account (GitHub #582). Kept apart
    /// from `transferAccounts` so standing orders, batches and direct debits
    /// do not offer them.
    var savingsTransferSources: [Account] { sendableAccounts(of: .savings) }

    /// Accounts of `kind` with an IBAN that a connected, write-capable bank can send from.
    ///
    /// A fixed-term deposit (`.timeDeposit`, #1002) is never offered: its money is tied up,
    /// so no transfer goes out of it.
    private func sendableAccounts(of kind: AccountKind) -> [Account] {
        let readOnly = Set(connections.filter { usesRah10($0) }.map(\.id))
        return allAccounts.filter {
            $0.kind == kind && !$0.iban.isEmpty && !$0.isArchived
                && !($0.connectionId.map { readOnly.contains($0) } ?? false)
                && [.volksbankKasselGoettingen, .direkt1822, .finTsGeneric, .bunq].contains($0.connector)
        }
    }

    /// Own accounts a savings account may transfer to: checking accounts only,
    /// the bank's own reference account first (same connection).
    func internalTransferTargets(from source: Account) -> [Account] {
        allAccounts.filter {
            $0.kind == .checking && !$0.iban.isEmpty && !$0.isArchived && $0.id != source.id
        }.sorted { a, b in
            let aSame = a.connectionId != nil && a.connectionId == source.connectionId
            let bSame = b.connectionId != nil && b.connectionId == source.connectionId
            return aSame && !bSame
        }
    }

    /// Own accounts an Umbuchung may go to, shared by the transfer and the standing order form
    /// (#547, #1475): any account with an IBAN that is not archived and not the sender; a savings
    /// account books to its own checking accounts only (#582).
    func ownTransferTargets(from source: Account?) -> [Account] {
        if let source, source.kind == .savings { return internalTransferTargets(from: source) }
        return allAccounts.filter { !$0.iban.isEmpty && !$0.isArchived && $0.id != source?.id }
    }

    /// A savings account may only send to one of its own checking targets (#582, #1893); the core
    /// enforces the same rule in `begin_transfer`. Other sources may send to any IBAN.
    func mayTransfer(from source: Account?, toIBAN iban: String) -> Bool {
        guard let source, source.kind == .savings else { return true }
        return Self.ownAccount(withIBAN: iban, in: internalTransferTargets(from: source)) != nil
    }

    /// The recipient name an Umbuchung to `account` carries: the owner, else the account name.
    static func ownRecipientName(_ account: Account) -> String {
        account.owner.isEmpty ? account.name : account.owner
    }

    /// The own account behind `iban` (spaces and case ignored), among `targets`.
    static func ownAccount(withIBAN iban: String, in targets: [Account]) -> Account? {
        let key = iban.filter { !$0.isWhitespace }.uppercased()
        guard !key.isEmpty else { return nil }
        return targets.first { $0.iban.filter { !$0.isWhitespace }.uppercased() == key }
    }

    /// Checking accounts GiroCrab cannot send from (e.g. C24 via Enable Banking,
    /// which is read-only): the transfer form ends with a GiroCode to scan in
    /// the bank's app instead of a TAN.
    var giroCodeAccounts: [Account] {
        let sending = Set(transferAccounts.map(\.id))
        // Archived accounts are out of the form entirely (like transferAccounts);
        // otherwise an archived FinTS account would fall through to here.
        return allAccounts.filter {
            $0.kind == .checking && !$0.iban.isEmpty && !$0.isArchived && !sending.contains($0.id)
        }
    }

    /// Accounts offered in the transfer form: sending ones first.
    var transferFormAccounts: [Account] { transferAccounts + savingsTransferSources + giroCodeAccounts }

    func canSendTransfer(from accountID: Int64?) -> Bool {
        (transferAccounts + savingsTransferSources).contains { $0.id == accountID } && bankingGate(forAccount: accountID) == nil
    }

    /// Also a collection form hidden behind another page, unlike `showsOrderSheet`.
    var orderFormOpen: Bool { showTransferSheet || showBatchSheet || showStandingSheet || showScheduledSheet || showCollectionSheet }

    var canTransfer: Bool {
        vault != nil && !transferFormAccounts.isEmpty && syncingConnectionID == nil && activeTransfer == nil && !orderEnding
    }

    /// The form of an order is up, in any step. The collection form belongs to the page „Lastschriften“ (the others
    /// to the window): on another page it waits, unseen, for the way back.
    var showsOrderSheet: Bool {
        showTransferSheet || showBatchSheet || showStandingSheet || showScheduledSheet || (showCollectionSheet && mainColumn == .directDebits)
    }

    /// A new form may open: never over another one, it would empty the order on its review step. Nor while the form
    /// changes its kind: neither sheet is up for a moment then.
    var canOpenNewTransfer: Bool { canTransfer && !showsOrderSheet && !transferKindSwitching }

    /// "Neue Überweisung": an empty form, only the account is kept (#881). The
    /// sheet's own reopenings (bank error, declined instant, name check) keep
    /// the draft; they set `showTransferSheet` directly.
    func openTransfer() {
        guard canOpenNewTransfer else { return }
        transferDraft = TransferDraft(accountID: transferDraft.accountID)
        presentTransfer()
    }

    /// Pre-selects the sidebar account if it is offered in the form, else the first one.
    func presentTransfer() {
        guard canTransfer else { return }
        cancelOrderStart()
        let offered = transferFormAccounts
        var selected: Int64?
        if case .account(let id) = sidebarSelection, offered.contains(where: { $0.id == id }) { selected = id }
        if transferDraft.accountID == nil || !offered.contains(where: { $0.id == transferDraft.accountID }) {
            transferDraft.accountID = selected ?? offered.first?.id
        } else if let selected {
            transferDraft.accountID = selected
        }
        transferError = nil
        transferInstantDeclined = nil
        showTransferSheet = true
    }

    /// After an instant transfer was declined (nothing sent): send the same
    /// draft as a regular SEPA transfer. A new order with its own approval,
    /// only ever started by the user.
    func sendAsRegularTransfer() {
        transferInstantDeclined = nil
        transferDraft.instant = false
        startTransfer()
    }

    /// Context menu: new transfer pre-filled from a booking.
    func openTransfer(from b: Booking) {
        guard canOpenNewTransfer else { return }
        transferDraft = TransferDraft(accountID: transferDraft.accountID)
        transferDraft.name = b.counterparty.isEmpty ? b.merchantName : b.counterparty
        transferDraft.iban = TransferSheetView.groupedIBAN(b.counterpartyIban)
        transferDraft.bic = ""
        transferDraft.amountText = Money.plain(abs(b.amountCents))
        transferDraft.purpose = String(b.purpose.prefix(140))
        presentTransfer()
    }

    // MARK: Überweisungs-Link (girocrab://transfer, docs/payment-link.md)

    /// A `girocrab://` link opened from another app or a web page. A transfer link fills a new
    /// form (never sends); while the form cannot open it waits (`pendingPaymentLink`).
    func openLink(_ url: URL) {
        guard PaymentLink.handles(url) else { return }
        switch PaymentLink.payment(from: url) {
        case .failure(let failure):
            showError(String(localized: "Link nicht übernommen"), failure.message)
        case .success(let payment):
            // A newer link replaces one still waiting: the last one opened is what the user
            // asked for, and nothing of the earlier one was shown yet.
            pendingPaymentLink = payment
            presentPendingPaymentLink()
        }
    }

    /// Opens the form for `pendingPaymentLink` once the vault is open, its accounts are loaded,
    /// no sync or bank order is running and no form is open (also not one on its result step:
    /// the link waits until it is closed, never replaces it). Later events retry (`resumePaymentLink`).
    func presentPendingPaymentLink() {
        // `vaultState`, not only `vault`: the lock-screen preview keeps the demo vault loaded.
        guard let payment = pendingPaymentLink, vault != nil, vaultState == .open, accountsLoaded,
              syncingConnectionID == nil, activeTransfer == nil, !orderEnding, transferCancelNotice == nil, !transferKindSwitching,
              !showsOrderSheet else { return }
        pendingPaymentLink = nil
        // The link names a recipient, and a savings account books only to own accounts:
        // without a checking account to send from, the link's recipient would be lost.
        guard canTransfer, let checking = (transferAccounts + giroCodeAccounts).first else {
            showError(String(localized: "Link nicht übernommen"),
                      String(localized: "Es gibt kein Girokonto mit IBAN, von dem aus überwiesen werden kann."))
            return
        }
        transferDraft = TransferDraft(accountID: transferDraft.accountID)
        presentTransfer()
        if allAccounts.first(where: { $0.id == transferDraft.accountID })?.kind == .savings {
            transferDraft.accountID = checking.id
        }
        fillTransferDraft(payment)
        transferDraft.fromLink = true
    }

    /// After unlocking, a sync, a bank order or a closed form: a link that came meanwhile
    /// (later, so the rest of that change is in place before the form picks its account).
    func resumePaymentLink() {
        guard pendingPaymentLink != nil else { return }
        Task { @MainActor [weak self] in self?.presentPendingPaymentLink() }
    }

    /// A template, a paste or an invoice names a recipient: that is a transfer to
    /// someone else, so it leaves Umbuchung first (#881); the form would otherwise
    /// show an own account while the order goes to this IBAN. A savings account
    /// may only book to own accounts: from there only amount and purpose are taken.
    /// False when the form was left as it is (a running order, a waiting click, a payment with
    /// nothing applicable to a savings account, or `onlyEmpty` with all fields already filled):
    /// the caller then does not say that fields were filled.
    @discardableResult
    func fillTransferDraft(_ p: ParsedPayment, onlyEmpty: Bool = false) -> Bool {
        // a running order keeps its form: the TAN card shows the sent values anyway, and a late
        // invoice import must not change what the user sees while approving (#949) or while a click waits
        guard activeTransfer == nil, waitingOrderStart == nil else { return false }
        let savings = allAccounts.first { $0.id == transferDraft.accountID }?.kind == .savings
        if savings {
            var applied = false
            if let amount = p.amountText, !onlyEmpty || transferDraft.amountText.isEmpty {
                transferDraft.amountText = amount
                applied = true
            }
            if let purpose = p.purpose, !onlyEmpty || transferDraft.purpose.isEmpty {
                transferDraft.purpose = String(purpose.prefix(140))
                applied = true
            }
            return applied
        }
        transferDraft.ownTransfer = false
        return p.apply(to: &transferDraft, onlyEmpty: onlyEmpty)
    }

    /// One per IBAN, newest first, hidden ones left out. Synchronous on purpose (every
    /// keystroke): the core keeps the list until the data changes (~11 ms to rebuild on
    /// 36,000 outgoing bookings with an IBAN, `category_perf`).
    func suggestRecipients(_ query: String) -> [KnownRecipient] {
        (try? vault?.suggestRecipients(query: query, limit: 5)) ?? []
    }

    /// Every known recipient, hidden ones included ("Empfänger verwalten", #978). Nil when the
    /// vault was locked or swapped meanwhile; a failed read throws, so it never reads as "none".
    func knownRecipients(_ query: String) async throws -> [KnownRecipient]? {
        try await vaultOffMain { try $0.listKnownRecipients(query: query) }
    }

    /// "Nicht mehr vorschlagen" or show again; the bookings stay. A failure ends up in the alert.
    func setRecipientHidden(_ iban: String, _ hidden: Bool) {
        runCore { try vault?.setRecipientHidden(iban: iban, hidden: hidden) }
    }

    /// Start of an order: the click waits here for the banking policy, busy and one at a time. `action`
    /// must hold copies of what was approved, never the model's drafts. `approving` reads what else may change
    /// under the click: a change of it ends the click. `error` is where the form of this click shows its errors.
    /// The view of an order sheet owes this, which no test sees:
    /// - Back and whatever else leaves the approving step call `cancelOrderStart()`;
    /// - approve button and PIN field are `.disabled(model.transferBusy)`, the sheet `.interactiveDismissDisabled`;
    /// - it shows `OrderStartWaitingLine` while `orderStartWaiting`, and `OrderRefusalLine`;
    /// - its flag is in `showsOrderSheet`, which the overlay and the alert in `RootView` read.
    func startOrder(errorIn error: ReferenceWritableKeyPath<AppModel, String?>, approving shown: () -> Void = {},
                    _ action: @escaping @MainActor () -> Void) {
        guard !orderUsesBankDialog, !refusesOrder() else { return }
        // An order may have gone out and nobody has read it: iOS can drop that alert, and a sheet can cover it.
        // This click is told so here instead of sending; a later one sends.
        let now = uptime()
        if let notice = transferCancelNotice {
            transferCancelNotice = nil
            noticeToldAt = now
            self[keyPath: error] = notice.formMessage
            return
        }
        // The rest of a double click, or a held Return: nobody has read the text yet. Each one waits anew.
        if now - noticeToldAt < 1 { noticeToldAt = now; return }
        let id = UUID()
        waitingOrderStart = (id, action)
        transferBusy = true
        withObservationTracking(shown) { [weak self] in
            MainActor.assumeIsolated { if self?.waitingOrderStart?.id == id { self?.cancelOrderStart() } }
        }
        withFreshBankingPolicy { [self] in
            // Cancelled meanwhile: nothing to start, and a later click is not this one's to end.
            guard let click = waitingOrderStart, click.id == id else { return }
            waitingOrderStart = nil
            transferBusy = false  // `action` sets it again when the order goes out
            if refusesOrder() { return }  // a fetch may have started during the wait
            advanziaWorkflow?.showPrompt = false  // a failed one: it would come up before the order's TAN prompt
            click.action()
        }
    }

    /// No order beside a fetch: the form says so (`orderRefusal`) and stays filled.
    private func refusesOrder() -> Bool {
        orderRefused = fetchUsesBankDialog
        return orderRefused
    }

    /// Why the last click in the form on screen sent nothing. Beside the form's error, and gone with the fetch.
    var orderRefusal: String? {
        guard orderRefused, fetchUsesBankDialog else { return nil }
        // it ends already, or is about to begin: nothing to offer, nothing to promise
        if !canPauseFetch {
            return String(localized: "Der Auftrag wurde nicht gesendet, weil gerade ein Abruf läuft. Bitte warten Sie einen Moment und geben Sie den Auftrag dann noch einmal frei.")
        }
        // its login begins anew, and the user has to approve it again
        return advanziaWorkflow?.usesBank == true
            ? String(localized: "Der Auftrag wurde nicht gesendet, weil der Advanzia-Abruf noch nicht fertig ist. Unterbrechen Sie ihn, und geben Sie den Auftrag dann noch einmal frei. Der Abruf beginnt danach von vorn, mit einer neuen Anmeldung bei Advanzia.")
            : String(localized: "Der Auftrag wurde nicht gesendet, weil gerade ein Abruf läuft. Warten Sie ihn ab oder unterbrechen Sie ihn, und geben Sie den Auftrag dann noch einmal frei. Ein unterbrochener Abruf startet danach von selbst neu.")
    }

    /// Ends a click still waiting in `startOrder`, dropping its order and PIN at once. Call it from whatever
    /// takes away what the click approved.
    func cancelOrderStart() {
        if orderRefused { orderRefused = false }
        guard waitingOrderStart != nil else { return }
        waitingOrderStart = nil
        transferBusy = false
    }

    var orderStartWaiting: Bool { transferBusy && activeTransfer == nil && bankingPolicyChecking }

    func startTransfer() {
        let draft = transferDraft
        startOrder(errorIn: \.transferError) { [self] in
            if let gate = bankingGate(forAccount: draft.accountID) {
                transferError = gate.message
                return
            }
            startTransferChecked(draft)
        }
    }

    private func startTransferChecked(_ draft: TransferDraft) {
        guard let vault, let accID = draft.accountID, canSendTransfer(from: accID),
              let account = allAccounts.first(where: { $0.id == accID }),
              let connection = connections.first(where: { $0.id == account.connectionId }) else { return }
        do {
            let cents = try parseAmountToCents(text: draft.amountText)
            let bic = draft.bic.trimmingCharacters(in: .whitespaces)
            // Instant and scheduled transfers are FinTS-only.
            let offersInstant = account.connector?.offersInstantChoice ?? false
            let request = SepaTransferRequest(
                accountId: accID,
                recipientName: draft.name,
                recipientIban: draft.iban,
                recipientBic: bic.isEmpty ? nil : bic,
                amountCents: cents,
                purpose: draft.purpose,
                instant: draft.instant && offersInstant,
                executionDate: offersInstant ? draft.executionDateISO : nil)
            let stored = connectionStatus(connection.id)?.hasPin ?? false
            if !isDemo && !stored && draft.pin.isEmpty {
                transferError = String(localized: "Bitte die Banking-PIN eingeben.")
                return
            }
            let session = try vault.beginTransfer(request: request, secret: isDemo ? "demo" : draft.pin, demo: isDemo)
            transferError = nil
            transferInstantDeclined = nil
            transferBusy = true
            showTransferSheet = false
            activeTransfer = session
            activeTransferComparison = TanComparison(iban: request.recipientIban, amountCents: cents)
            sendOrder(session, connection: connection)
        } catch {
            transferError = describe(error)
        }
    }

    func handleTransfer(_ step: TransferStep, connection: BankConnection) {
        if case .needsPayeeConfirmation = step {} else { payeeCheck = nil }
        switch step {
        case .needsPayeeConfirmation(let check):
            pollTask?.cancel()
            activeChallenge = nil
            payeeCheck = PendingPayeeCheck(connection: connection, check: check)
        case .needsChallenge(let c):
            activeChallenge = ActiveChallenge(connection: connection, challenge: c, waiting: false, forOrder: true)
            activeChallenge?.orderApproval = activeTransfer?.awaitsOrderApproval() == true
            if c.kind == .decoupledPush || c.kind == .progress { schedulePoll(connection: connection, interval: c.pollIntervalSeconds) }
        case .stillWaiting(let c):
            if activeChallenge == nil {
                activeChallenge = ActiveChallenge(connection: connection, challenge: c, waiting: true, forOrder: true)
            } else {
                activeChallenge?.waiting = true
                activeChallenge?.busy = false
            }
            activeChallenge?.orderApproval = activeTransfer?.awaitsOrderApproval() == true
            schedulePoll(connection: connection, interval: c.pollIntervalSeconds)
        case .finished(let outcome):
            cancelOrderStart()  // a late answer of an earlier order: a waiting click may be the same payment
            // Executed but not stored: still finish as sent (no resend), then warn.
            let isDebit = activeTransferIsDebit
            defer { if let error = outcome.recordError { reportUnrecordedOrder(error, debit: isDebit) } }
            if activeTransferIsDebit {
                finishDebitGroup(connection: connection)
                return
            }
            if activeTransferIsStanding {
                finishStandingOrder()
                return
            }
            if activeTransferIsScheduled {
                finishScheduledTransfer()
                return
            }
            plannedVersion += 1 // a scheduled transfer now shows under „Geplant“
            pollTask?.cancel()
            activeChallenge = nil
            activeTransfer = nil
            transferBusy = false
            transferDraft = TransferDraft(accountID: transferDraft.accountID, instant: false)
            if activeTransferIsBatch { resetBatchDraft() }
            if outcome.instant {
                toast = String(localized: "Echtzeitüberweisung freigegeben und vorgemerkt")
            } else {
                toast = String(localized: "Überweisung freigegeben und vorgemerkt")
            }
            reloadAll()
        case .instantDeclined(let reason):
            // Nothing was sent. Keep the draft and let the user decide.
            pollTask?.cancel()
            activeChallenge = nil
            activeTransfer = nil
            transferBusy = waitingOrderStart != nil  // a late decline of an earlier order: the new click stays busy
            transferError = nil
            transferInstantDeclined = reason
            showTransferSheet = true
        case .outcomeUnknown(let reason, let endToEndId):
            cancelOrderStart()  // as above
            if activeTransferIsDebit {
                debitOutcomeUnknown(reason: reason)
                return
            }
            if activeTransferIsStanding {
                standingOrderOutcomeUnknown(reason: reason)
                return
            }
            if activeTransferIsScheduled {
                scheduledTransferOutcomeUnknown(reason: reason)
                return
            }
            // May have been executed: no retry button, clear the draft so it
            // cannot be resent with one click, and say so clearly.
            pollTask?.cancel()
            activeChallenge = nil
            activeTransfer = nil
            transferBusy = false
            transferDraft = TransferDraft(accountID: transferDraft.accountID, instant: false)
            if activeTransferIsBatch { resetBatchDraft() }
            transferUnknown = TransferUnknownNotice(reason: reason, endToEndId: endToEndId)
            reloadAll()
        }
    }

    /// Name check: send anyway (the bank then asks for the approval).
    func confirmPayee() {
        guard let transfer = activeTransfer, let pending = payeeCheck else { return }
        payeeCheck?.busy = true
        Task {
            do {
                let step = try await transfer.confirmPayee()
                guard self.activeTransfer === transfer else { return }  // cancelled meanwhile
                self.handleTransfer(step, connection: pending.connection)
            } catch {
                guard self.activeTransfer === transfer else { return }
                self.finishTransfer(error: error)
            }
        }
    }

    /// Name check: do not send. `useBankName` takes over the account
    /// holder's name reported by the bank and reopens the form.
    func cancelPayee(useBankName: Bool = false) {
        guard let pending = payeeCheck else { return }
        cancelOrderStart()  // the form changes, or says nothing was sent: a click still waiting is over
        payeeCheck = nil
        let name = useBankName ? pending.check.bankName : nil
        let message = name != nil
            ? String(localized: "Name des Kontoinhabers übernommen – bitte prüfen und erneut freigeben. Es wurde nichts gesendet.")
            : activeTransferIsStanding || activeTransferIsScheduled
            ? String(localized: "Vorgang abgebrochen – es wurde nichts gesendet.")
            : String(localized: "Überweisung abgebrochen – es wurde nichts gesendet.")
        if let activeTransfer {
            endOrder(activeTransfer, message: message, bankName: name)
        } else {
            reopenOrderForm(message: message, bankName: name)
        }
    }

    // MARK: One order at a time

    /// Hands an order to the bank. An answer to one given up meanwhile belongs to no order on screen: `endOrder`
    /// tells what became of it, except that it could not be stored, and the reference of an unclear one.
    func sendOrder(_ session: TransferSession, connection: BankConnection) {
        let debit = activeTransferIsDebit
        let standing = activeTransferIsStanding
        let scheduled = activeTransferIsScheduled
        Task {
            do {
                let step = try await session.start()
                if activeTransfer === session {
                    handleTransfer(step, connection: connection)
                } else if case .finished(let outcome) = step, let error = outcome.recordError {
                    reportUnrecordedOrder(error, debit: debit)
                } else if case .outcomeUnknown(_, let reference) = step, !debit, !standing, !scheduled {
                    unclearOrder = (ObjectIdentifier(session), reference)
                    if transferCancelNotice?.order == ObjectIdentifier(session) { transferCancelNotice?.reference = reference }
                }
            } catch {
                if activeTransfer === session { finishTransfer(error: error) }
            }
        }
    }

    /// The one way a running order is given up (cancel, name check, lock). It may still go out until the core's
    /// `cancel()` returns, which waits for the bank call that is running: until then no other order can be
    /// approved (`orderEnding`), and only then its form comes back, or is emptied. `message`, `bankName`: for the form.
    func endOrder(_ session: TransferSession, message: String = "", bankName: String? = nil) {
        endOrder(session, message: message, bankName: bankName, ranIn: vault)
    }

    func endOrder(_ session: TransferSession, message: String = "", bankName: String? = nil, ranIn: Vault?) {
        unclearOrder = nil
        orderEnding = true  // before `activeTransfer`, whose end lets a waiting payment link look again
        activeTransfer = nil
        activeChallenge = nil
        payeeCheck = nil
        transferBusy = false
        transferError = nil
        let unsentFiles = (debitRun?.remaining.count ?? 0) > 1
        let atBunq = orderIsAtBunq
        debitRun = nil
        batchDraft.pin = ""
        standingDraft.pin = ""
        scheduledDraft.pin = ""
        Task {
            let outcome = await session.cancel()
            orderEnding = false
            if case .cancelled = outcome {
                // not after a lock or in another vault: there is no form to go back to
                if vault != nil, vault === ranIn { reopenOrderForm(message: message, bankName: bankName) }
            } else {
                dropOrderForm(session, outcome, ranIn: ranIn, unsentFiles: unsentFiles, atBunq: atBunq)
            }
            activeTransferIsDebit = false
            activeTransferIsBatch = false
            activeTransferIsStanding = false
            activeTransferIsScheduled = false
            resumePaymentLink()
        }
    }

    /// bunq keeps an order that can be withdrawn and asked about again. Any other bank is not asked: the core
    /// answers the same each time. Batches, standing orders and changes of scheduled transfers never go through bunq.
    private var orderIsAtBunq: Bool {
        !activeTransferIsDebit && !activeTransferIsBatch && !activeTransferIsStanding && !activeTransferIsScheduled
            && transferDraft.accountID.flatMap { account(for: $0) }?.connector == .bunq
    }

    private func showUnconfirmedCancel(_ session: TransferSession, _ outcome: CancelOutcome, ranIn: Vault?) {
        let sameVault = vault != nil && vault === ranIn
        let reference = unclearOrder.flatMap { $0.session == ObjectIdentifier(session) ? $0.reference : nil }
        transferCancelNotice = UnconfirmedTransferCancel(session: sameVault ? session : nil,
                                                         order: sameVault ? ObjectIdentifier(session) : nil, outcome: outcome,
                                                         reference: sameVault ? reference : nil)
    }

    /// Nothing was sent: the form of the order comes back as it was approved.
    private func reopenOrderForm(message: String, bankName: String?) {
        if activeTransferIsDebit {
            mandateError = message
            reopenCollection()
            return
        }
        transferError = message
        if activeTransferIsBatch {
            showBatchSheet = true
        } else if activeTransferIsStanding {
            if let bankName { standingDraft.name = bankName }
            failStandingOrder()
        } else if activeTransferIsScheduled {
            if let bankName { scheduledDraft.name = bankName }
            failScheduledTransfer()
        } else {
            if let bankName { transferDraft.name = bankName }
            showTransferSheet = true
        }
    }

    /// The order went out, or may have: one more click must not send it again, and the user hears why its form is empty.
    private func dropOrderForm(_ session: TransferSession, _ outcome: CancelOutcome, ranIn: Vault?, unsentFiles: Bool,
                               atBunq: Bool) {
        if activeTransferIsDebit {
            collectionFiles = []
            mandatesVersion += 1
        } else if activeTransferIsBatch {
            resetBatchDraft()
        } else if activeTransferIsStanding {
            standingDraft = StandingDraft()
        } else if activeTransferIsScheduled {
            scheduledDraft = ScheduledDraft()
        } else {
            transferDraft = TransferDraft(accountID: transferDraft.accountID, instant: false)
        }
        reloadAll()
        showUnconfirmedCancel(session, outcome, ranIn: ranIn)
        if !atBunq {
            transferCancelNotice?.session = nil  // asked again, the core knows no more
            // without its order the notice has left the vault that holds the booking
            if !activeTransferIsDebit, !activeTransferIsStanding, !activeTransferIsScheduled, transferCancelNotice?.order != nil,
               case .cancellationUnknown = outcome {
                transferCancelNotice?.booked = true
            }
        }
        if activeTransferIsDebit {
            transferCancelNotice?.debit = true
            transferCancelNotice?.unsentFiles = unsentFiles
            if case .cancellationFailed = outcome {} else { mandateError = UnconfirmedTransferCancel.debitUnclear }
        }
    }

    /// "Status erneut prüfen": cancel again; the core re-queries before it resends anything.
    func recheckTransferCancel() {
        guard let notice = transferCancelNotice, let session = notice.session, !notice.busy else { return }
        let ranIn = vault
        transferCancelNotice?.busy = true
        orderEnding = true
        Task {
            let outcome = await session.cancel()
            orderEnding = false
            if case .cancelled = outcome {
                transferCancelNotice = nil
                toast = String(localized: "Überweisung bei bunq storniert (bestätigt).")
            } else {
                showUnconfirmedCancel(session, outcome, ranIn: ranIn)
            }
            resumePaymentLink()
        }
    }

    private func reportUnrecordedOrder(_ error: String, debit: Bool) {
        let message = debit
            ? String(localized: "Die Bank hat die Lastschriften ausgeführt, GiroCrab konnte sie aber nicht speichern. Die Mandate sind nicht als eingezogen markiert: Prüfen Sie sie vor dem nächsten Einzug, sonst wird doppelt eingezogen.")
            : String(localized: "Die Bank hat den Auftrag ausgeführt, GiroCrab konnte ihn aber nicht speichern. Er erscheint mit dem nächsten Abruf. Senden Sie ihn nicht erneut.")
        showError(String(localized: "Ausgeführt, aber nicht gespeichert"), "\(message)\n\n\(error)")
    }

    func finishTransfer(error: Error) {
        pollTask?.cancel()
        payeeCheck = nil
        activeChallenge = nil
        activeTransfer = nil
        transferBusy = waitingOrderStart != nil
        transferDraft.pin = ""
        transferError = describe(error)
        if activeTransferIsDebit {
            failDebitRun(error)
        } else if activeTransferIsStanding {
            failStandingOrder()
        } else if activeTransferIsScheduled {
            failScheduledTransfer()
        } else if activeTransferIsBatch {
            batchDraft.pin = ""
            activeTransferIsBatch = false
            showBatchSheet = true  // nothing is lost: the rows are still there
        } else {
            showTransferSheet = true
        }
    }

    /// After a batch was sent: empty form, same account. Rows the order did not carry (a late file, ⌘Z) stay.
    func resetBatchDraft() {
        let sent = batchDraft
        let unsent = sent.rows.filter { !activeBatchRows.contains($0.id) }
        batchDraft = BatchDraft()
        batchDraft.accountID = sent.accountID
        if !unsent.isEmpty {  // without the import note: it counted rows that are gone
            batchDraft.rows = unsent
            // they were entered for this date and kind of booking
            batchDraft.scheduled = sent.scheduled
            batchDraft.executionDate = sent.executionDate
            batchDraft.singleBookings = sent.singleBookings
        }
        activeTransferIsBatch = false
    }
}
