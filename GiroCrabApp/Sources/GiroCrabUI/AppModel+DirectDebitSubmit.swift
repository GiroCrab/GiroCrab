import Foundation
import SwiftUI
import GiroCrabCore

// MARK: - Lastschriften einreichen (#143)

extension AppModel {

    /// Collections can be handed to the bank when the creditor account is a FinTS account.
    var canSubmitDebits: Bool {
        guard let acc = effectiveMandateAccount else { return false }
        return [.volksbankKasselGoettingen, .direkt1822, .finTsGeneric].contains(acc.connector)
            && canSendTransfer(from: acc.id) && activeTransfer == nil && !orderEnding
    }

    /// Whether the bank connection of the creditor account has a stored PIN.
    var debitPinStored: Bool {
        guard let acc = effectiveMandateAccount, let id = acc.connectionId else { return false }
        return isDemo || (connectionStatus(id)?.hasPin ?? false)
    }

    /// Starts submitting every built file, one after the other (own TAN each).
    func submitCollection(dueDate: Date, b2bConfirmed: Bool, pin: String) {
        guard let acc = effectiveMandateAccount?.id, !collectionFiles.isEmpty else { return }
        let run = DebitRun(accountID: acc, items: collectionItems, due: DateText.iso(dueDate),
                           remaining: collectionFiles, total: collectionFiles.count,
                           batchBooking: true, b2bConfirmed: b2bConfirmed, pin: pin)
        startOrder(errorIn: \.mandateError) { [self] in
            mandateError = nil
            if let gate = bankingGate(forAccount: acc) { return failDebitRun(message: gate.message) }
            debitRun = run
            startNextDebitGroup()
        }
    }

    private func startNextDebitGroup() {
        guard let vault, let run = debitRun, let file = run.remaining.first else { return }
        guard let account = allAccounts.first(where: { $0.id == run.accountID }),
              let connection = connections.first(where: { $0.id == account.connectionId }) else {
            // removed while the previous file was running
            return failDebitRun(message: String(localized: "Der Bankzugang dieses Kontos ist nicht mehr vorhanden."))
        }
        if run.due < DateText.iso(Date()) {  // midnight passed in the form or since the previous file
            return failDebitRun(message: String(localized: "Die Fälligkeit ist vorbei. Bitte die Dateien neu erzeugen."))
        }
        if !isDemo && !debitPinStored && run.pin.isEmpty {
            return failDebitRun(message: String(localized: "Bitte die Banking-PIN eingeben."))
        }
        do {
            let ids = Set(file.mandateIds)
            // last look before sending: another device may have collected since the form was filled in
            refreshCollectionLines(from: try vault.listMandates(accountId: run.accountID), of: run.accountID)
            if let change = whatChanged(since: run.remaining) { return failDebitRun(message: change) }
            let request = DirectDebitRequest(
                accountId: run.accountID, items: run.items.filter { ids.contains($0.mandateId) },
                collectionDate: run.due, sequence: file.sequence,
                b2bConfirmed: run.b2bConfirmed, batchBooking: run.batchBooking)
            let session = try vault.beginDirectDebit(request: request, secret: isDemo ? "demo" : run.pin, demo: isDemo)
            mandateError = nil
            transferBusy = true
            showCollectionSheet = false
            activeTransferIsDebit = true
            activeTransfer = session
            sendOrder(session, connection: connection)
        } catch {
            dropOfferedFiles()
            failDebitRun(error)
        }
    }

    /// The bank has these debits, or may have them: files built anew must not contain them unasked.
    func untick(_ files: [DebitFile]) {
        let ids = Set(files.flatMap(\.mandateIds))
        for i in collectionLines.indices where ids.contains(collectionLines[i].mandate.id) {
            collectionLines[i].included = false
        }
    }

    /// One group was accepted: next group, or done.
    func finishDebitGroup(connection: BankConnection) {
        pollTask?.cancel()
        activeChallenge = nil
        activeTransfer = nil
        transferBusy = false
        activeTransferIsDebit = false
        plannedVersion += 1
        mandatesVersion += 1
        guard var run = debitRun else { return }
        untick([run.remaining.removeFirst()])
        collectionFiles = run.remaining  // what the form offers when it comes back after a cancel or an error
        if run.remaining.isEmpty {
            debitRun = nil
            droppedFilesMayBeHandedIn = false
            toast = String(localized: "Lastschriften eingereicht und unter „Geplant“ vorgemerkt")
            reloadAll()
        } else {
            debitRun = run
            startNextDebitGroup()
        }
    }

    func failDebitRun(_ error: Error) {
        // Refused by the core (a mandate changed meanwhile): the files must not be saved or marked either.
        if case CoreError.BankingBlocked = error { dropOfferedFiles() }
        failDebitRun(message: describe(error))
    }

    private func failDebitRun(message: String) {
        activeTransferIsDebit = false
        debitRun?.pin = ""
        debitRun = nil
        mandateError = message
        reopenCollection()  // the lines and files are still there
    }

    /// The unclear file goes and its mandates are not ticked any more. The files after it were never sent and hold
    /// other mandates (the core takes each only once per run): they stay, and go out after another click.
    func debitOutcomeUnknown(reason: String) {
        pollTask?.cancel()
        activeChallenge = nil
        activeTransfer = nil
        transferBusy = false
        activeTransferIsDebit = false
        let sent = debitRun?.remaining ?? collectionFiles
        untick(Array(sent.prefix(1)))
        debitRun = nil
        collectionFiles = Array(sent.dropFirst())
        mandateError = UnconfirmedTransferCancel.debitUnclear + " " + reason
        reopenCollection()  // it can drop the others: the day passed, or a mandate changed
        if let unclear = sent.first, !collectionFiles.isEmpty {
            mandateError? += " " + String(localized: "Das betrifft „\(unclear.fileName)“. Die Dateien danach hat GiroCrab nicht gesendet.")
        }
    }
}
