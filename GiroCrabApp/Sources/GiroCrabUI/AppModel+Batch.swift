import Foundation
import SwiftUI
import GiroCrabCore

// MARK: - Sammelüberweisung (#240)

extension AppModel {
    /// FinTS accounts a batch transfer can be sent from (HKCCM; not bunq).
    var batchAccounts: [Account] {
        transferAccounts.filter { $0.connector != .bunq && bankingGate(forAccount: $0.id) == nil }
    }

    var canBatchTransfer: Bool { canTransfer && !batchAccounts.isEmpty }

    func openBatchTransfer() {
        guard canBatchTransfer else { return }
        let offered = batchAccounts
        if batchDraft.accountID == nil || !offered.contains(where: { $0.id == batchDraft.accountID }) {
            var selected: Int64?
            if case .account(let id) = sidebarSelection, offered.contains(where: { $0.id == id }) { selected = id }
            batchDraft.accountID = selected ?? offered.first?.id
        }
        transferError = nil
        showBatchSheet = true
    }

    /// Segmented control of the batch sheet: back to the single transfer form.
    func switchToSingleTransfer() {
        transferKindSwitching = true
        showBatchSheet = false
        transferError = nil
        Task { @MainActor in // keeps the draft (Umbuchung chosen in the batch sheet)
            presentTransfer()
            transferKindSwitching = false
            resumePaymentLink()
        }
    }

    /// Any own account other than a sender can receive an Umbuchung.
    var hasOwnTransferTargets: Bool {
        allAccounts.filter { !$0.iban.isEmpty && !$0.isArchived }.count > 1
    }

    /// The kind switch of both transfer sheets.
    func switchTransferKind(to kind: TransferKind, fromBatch: Bool) {
        if kind == .batch {
            if !fromBatch { switchToBatchTransfer() }
            return
        }
        if transferDraft.ownTransfer && kind == .single {
            // back from Umbuchung: the own account is not this recipient
            transferDraft.name = ""
            transferDraft.iban = ""
            transferDraft.bic = ""
        }
        transferDraft.ownTransfer = kind == .own
        if fromBatch { switchToSingleTransfer() }
    }

    /// Segmented control of the single form: on to the batch sheet.
    func switchToBatchTransfer() {
        transferKindSwitching = true
        showTransferSheet = false
        Task { @MainActor in
            openBatchTransfer()
            transferKindSwitching = false
            resumePaymentLink()
        }
    }

    func cancelBatchSheet() {
        showBatchSheet = false
        batchDraft.pin = ""
        transferError = nil
    }

    /// Replaces empty rows with the file's rows, else appends. Not while an approve click waits (the rows
    /// rest, `BatchDraft.frozen`): a file that is read only then is not taken and nothing is said, like a
    /// payment the transfer form does not take (`fillTransferDraft`).
    func importBatchCSV(_ url: URL) {
        guard !batchDraft.frozen else { return }
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        // A payment list is a few hundred KB at most; refuse anything else before reading it.
        if let size = try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize, size > Self.batchCsvMaxBytes {
            transferError = String(localized: "Die Datei ist zu groß (höchstens 2 MB).")
            return
        }
        guard let data = try? Data(contentsOf: url), data.count <= Self.batchCsvMaxBytes else {
            transferError = String(localized: "Die Datei konnte nicht gelesen werden.")
            return
        }
        let text = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .windowsCP1252) ?? ""
        let result = parseBatchCsv(text: text)
        if let problem = result.problems.first {
            transferError = problem
            return
        }
        transferError = nil
        let imported = result.rows.map(BatchRow.init(csv:))
        let blank = { (r: BatchRow) in r.name.isEmpty && r.iban.isEmpty && r.amountText.isEmpty && r.purpose.isEmpty }
        batchDraft.rows.removeAll(where: blank)
        batchDraft.rows.append(contentsOf: imported)
        let faulty = imported.filter { !$0.isValid }.count
        var note = faulty == 0
            ? String(localized: "\(imported.count) Zahlungen aus „\(url.lastPathComponent)“ übernommen")
            : String(localized: "\(imported.count) Zahlungen aus „\(url.lastPathComponent)“ übernommen, \(faulty) fehlerhaft")
        let doubles = Self.duplicatePaymentCount(batchDraft.rows)
        if doubles > 0 {
            note += " · " + String(localized: "\(doubles) mögliche Doppelte (gleicher Empfänger, Betrag und Zweck)")
        }
        batchDraft.importNote = note
    }

    /// Largest CSV file the import reads.
    static let batchCsvMaxBytes = 2_000_000

    /// Rows that repeat an earlier row's IBAN, amount and purpose (a file imported twice,
    /// or the same member listed twice).
    static func duplicatePaymentCount(_ rows: [BatchRow]) -> Int {
        var seen = Set<String>()
        var doubles = 0
        for r in rows where !r.iban.isEmpty && !r.amountText.isEmpty {
            let key = [r.iban.filter { !$0.isWhitespace }.uppercased(), r.amountText.trimmingCharacters(in: .whitespaces),
                       r.purpose.trimmingCharacters(in: .whitespaces)].joined(separator: "|")
            if !seen.insert(key).inserted { doubles += 1 }
        }
        return doubles
    }

    func startBatch() {
        // A copy: the draft itself is a class. The order carries the rows of the click, and the review
        // step shows the draft: its rows are frozen while the click waits (`BatchDraft.frozen`).
        let draft = batchDraft.snapshot
        startOrder { [self] in
            if let gate = bankingGate(forAccount: draft.accountID) {
                transferError = gate.message
                return
            }
            startBatchChecked(draft)
        }
    }

    private func startBatchChecked(_ draft: BatchDraft.Snapshot) {
        guard let vault, let accID = draft.accountID, canSendTransfer(from: accID),
              let account = allAccounts.first(where: { $0.id == accID }),
              let connection = connections.first(where: { $0.id == account.connectionId }) else { return }
        let stored = connectionStatus(connection.id)?.hasPin ?? false
        if !isDemo && !stored && draft.pin.isEmpty {
            transferError = String(localized: "Bitte die Banking-PIN eingeben.")
            return
        }
        do {
            let payments = try draft.rows.map { r -> BatchPaymentInput in
                let bic = r.bic.trimmingCharacters(in: .whitespaces)
                return BatchPaymentInput(
                    name: r.name, iban: r.iban, bic: bic.isEmpty ? nil : bic,
                    amountCents: try parseAmountToCents(text: r.amountText), purpose: r.purpose)
            }
            let request = BatchTransferRequest(
                accountId: accID, payments: payments, batchBooking: !draft.singleBookings,
                executionDate: draft.executionDateISO)
            let session = try vault.beginBatchTransfer(request: request, secret: isDemo ? "demo" : draft.pin, demo: isDemo)
            transferError = nil
            transferBusy = true
            showBatchSheet = false
            activeTransferIsBatch = true
            activeBatchRows = Set(draft.rows.map(\.id))
            activeTransfer = session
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
}
