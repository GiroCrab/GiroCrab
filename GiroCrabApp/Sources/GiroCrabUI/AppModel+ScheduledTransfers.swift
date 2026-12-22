import Foundation
import SwiftUI
import GiroCrabCore

// MARK: - Terminüberweisungen ändern und löschen

extension AppModel {
    var canEditScheduledTransfers: Bool {
        canTransfer && activeTransfer == nil && !standingOrderAccounts.isEmpty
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
        withFreshBankingPolicy { [self] in
            if let gate = bankingGate(forAccount: scheduledDraft.accountID) {
                transferError = gate.message
                return
            }
            startScheduledTransferChecked()
        }
    }

    private func startScheduledTransferChecked() {
        guard let vault, let accID = scheduledDraft.accountID, canSendTransfer(from: accID),
              let account = allAccounts.first(where: { $0.id == accID }),
              let connection = connections.first(where: { $0.id == account.connectionId }),
              let request = scheduledDraft.request() else { return }
        let stored = connectionStatus(connection.id)?.hasPin ?? false
        if !isDemo && !stored && scheduledDraft.pin.isEmpty {
            transferError = String(localized: "Bitte die Banking-PIN eingeben.")
            return
        }
        do {
            let session = try vault.beginScheduledTransfer(request: request, secret: isDemo ? "demo" : scheduledDraft.pin, demo: isDemo)
            transferError = nil
            transferBusy = true
            showScheduledSheet = false
            activeTransferIsScheduled = true
            activeTransfer = session
            activeTransferComparison = TanComparison(iban: request.recipientIban, amountCents: request.amountCents)
            Task {
                do {
                    self.handleTransfer(try await session.start(), connection: connection)
                } catch {
                    self.finishTransfer(error: error)
                }
            }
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

    /// The user cancelled while the bank waited for the TAN: nothing was sent, back to the sheet.
    func cancelScheduledTransferRun() {
        activeTransferIsScheduled = false
        scheduledDraft.pin = ""
        transferError = String(localized: "Terminüberweisung abgebrochen – es wurde nichts gesendet, solange die TAN nicht bestätigt wurde.")
        showScheduledSheet = true
    }

    /// An error before the bank accepted anything: back to the sheet, nothing is lost.
    func failScheduledTransfer() {
        activeTransferIsScheduled = false
        scheduledDraft.pin = ""
        showScheduledSheet = true
    }
}
