import Foundation
import SwiftUI
import GiroCrabCore

// MARK: - Terminüberweisungen ändern und löschen

extension AppModel {
    var canEditScheduledTransfers: Bool {
        canTransfer && activeTransfer == nil
    }

    /// The bank's order behind a „Geplant“ row (ids look like `transfer-<row>`), if it has an order number.
    func scheduledTransfer(for payment: PlannedPayment) -> ScheduledTransferInfo? {
        guard payment.kind == .scheduledTransfer else { return nil }
        let parts = payment.id.split(separator: "-")
        guard parts.count == 2, parts[0] == "transfer", let row = Int64(parts[1]) else { return nil }
        return scheduledTransfers.first { $0.id == row }
    }

    func editScheduledTransfer(_ order: ScheduledTransferInfo) {
        guard canEditScheduledTransfers, order.canChange else { return }
        openScheduledSheet(ScheduledDraft(order: order, action: .change))
    }

    func deleteScheduledTransfer(_ order: ScheduledTransferInfo) {
        guard canEditScheduledTransfers, order.canDelete else { return }
        openScheduledSheet(ScheduledDraft(order: order, action: .delete))
    }

    private func openScheduledSheet(_ draft: ScheduledDraft) {
        cancelOrderStart()
        scheduledDraft = draft
        transferError = nil
        showBookingSheet = false
        showScheduledSheet = true
    }

    func cancelScheduledSheet() {
        showScheduledSheet = false
        scheduledDraft.pin = ""
        transferError = nil
    }

    func startScheduledTransfer() {
        let draft = scheduledDraft
        startOrder(errorIn: \.transferError) { [self] in
            if let gate = bankingGate(forAccount: draft.accountID) {
                transferError = gate.message
                return
            }
            startScheduledTransferChecked(draft)
        }
    }

    /// A deletion sends the stored order's data, not the request's. Approve only the snapshot
    /// shown; if the order changed meanwhile, show the new data and let the user approve again.
    private static func sameScheduledOrder(_ draft: ScheduledDraft, _ order: ScheduledTransferInfo) -> Bool {
        func compact(_ iban: String) -> String {
            iban.filter { !$0.isWhitespace }.uppercased()
        }
        return draft.orderRowID == order.id
            && draft.accountID == order.accountId
            && draft.name == order.recipientName
            && compact(draft.iban) == compact(order.recipientIban)
            && draft.cents == order.amountCents
            && draft.purpose == order.purpose
            && DateText.iso(draft.date) == order.executionDate
    }

    /// Not exposed in the UI yet: core only notes scheduled changes/deletions once #4314 lands.
    private func startScheduledTransferChecked(_ draft: ScheduledDraft) {
        guard let vault, let accID = draft.accountID, canSendTransfer(from: accID),
              let account = allAccounts.first(where: { $0.id == accID }),
              let connection = connections.first(where: { $0.id == account.connectionId }) else {
            transferError = String(localized: "Die Terminüberweisung ist nicht mehr vollständig. Bitte die Konten neu abrufen.")
            return
        }
        var deletedOrder: ScheduledTransferInfo?
        if draft.action == .delete {
            guard let current = (try? vault.listScheduledTransfers(accountIds: [accID]))?
                .first(where: { $0.id == draft.orderRowID }), current.canDelete else {
                transferError = String(localized: "Die Terminüberweisung ist nicht mehr vollständig. Bitte die Konten neu abrufen.")
                return
            }
            guard Self.sameScheduledOrder(draft, current) else {
                scheduledDraft = ScheduledDraft(order: current, action: .delete)
                transferError = String(localized: "Die Terminüberweisung hat sich inzwischen geändert. Bitte die Daten prüfen und erneut löschen.")
                return
            }
            deletedOrder = current
        }
        guard let request = draft.request() else {
            transferError = String(localized: "Die Terminüberweisung ist nicht mehr vollständig. Bitte die Konten neu abrufen.")
            return
        }
        let stored = connectionStatus(connection.id)?.hasPin ?? false
        if !isDemo && !stored && draft.pin.isEmpty {
            transferError = String(localized: "Bitte die Banking-PIN eingeben.")
            return
        }
        do {
            let session = try vault.beginScheduledTransfer(request: request, secret: isDemo ? "demo" : draft.pin, demo: isDemo)
            transferError = nil
            transferBusy = true
            showScheduledSheet = false
            activeTransferIsScheduled = true
            activeTransfer = session
            if let deletedOrder {
                activeTransferComparison = TanComparison(iban: deletedOrder.recipientIban, amountCents: deletedOrder.amountCents)
            } else {
                activeTransferComparison = TanComparison(iban: request.recipientIban, amountCents: request.amountCents)
            }
            sendOrder(session, connection: connection)
        } catch {
            transferError = describe(error)
        }
    }

    /// The bank accepted the change or deletion: the list shows it until the next fetch.
    func finishScheduledTransfer() {
        pollTask?.cancel()
        activeChallenge = nil
        activeTransfer = nil
        transferBusy = false
        activeTransferIsScheduled = false
        let action = scheduledDraft.action
        scheduledDraft = ScheduledDraft()
        plannedVersion += 1
        toast = action == .delete
            ? String(localized: "Terminüberweisung gelöscht")
            : String(localized: "Terminüberweisung geändert")
        reloadAll()
    }

    /// The bank may have executed it: no retry, say so.
    func scheduledTransferOutcomeUnknown(reason: String) {
        pollTask?.cancel()
        activeChallenge = nil
        activeTransfer = nil
        transferBusy = false
        activeTransferIsScheduled = false
        scheduledDraft = ScheduledDraft()
        plannedVersion += 1
        scheduledUnknown = reason
        reloadAll()
    }

    /// Cancelled, or an error before the bank accepted anything: back to the sheet, nothing is lost.
    func failScheduledTransfer() {
        activeTransferIsScheduled = false
        scheduledDraft.pin = ""
        showScheduledSheet = true
    }
}
