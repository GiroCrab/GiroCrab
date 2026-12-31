import Foundation
import SwiftUI
import GiroCrabCore

// MARK: - Lastschriften (#143)

extension AppModel {
    /// Accounts that can collect: current accounts with an IBAN.
    var debitAccounts: [Account] {
        allAccounts.filter { $0.kind == .checking && !$0.iban.isEmpty && !$0.isArchived }
    }

    /// The creditor account shown: the chosen one, else the one selected in the sidebar
    /// before, else the first.
    var effectiveMandateAccount: Account? {
        debitAccounts.first { $0.id == mandateAccountID } ?? debitAccounts.first
    }

    /// `false` when the vault read failed or the result is stale (another account or version):
    /// `creditorID` then still belongs to the previous load.
    @discardableResult
    func reloadMandates() async -> Bool {
        guard let acc = effectiveMandateAccount?.id else {
            mandates = []; creditorID = ""
            return true
        }
        let version = mandatesVersion
        mandatesLoad += 1
        let load = mandatesLoad
        guard let r = try? await vaultOffMain({ v in
            (try v.listMandates(accountId: acc), try v.creditorId(accountId: acc), try v.suggestedCreditorId(),
             try v.openMandateReturns(accountId: acc))
        }) else { return false }
        guard acc == effectiveMandateAccount?.id, version == mandatesVersion else { return false }
        guard load > mandatesShown else { return true } // a newer load is already shown
        mandatesShown = load
        mandates = r.0
        refreshCollectionLines(from: mandates, of: acc)
        creditorID = r.1
        suggestedCreditorID = r.2
        openMandateReturns = r.3
        if let s = selectedMandateID, !mandates.contains(where: { $0.id == s }) { selectedMandateID = nil }
        return true
    }

    static var collectionStatusChanged: String {
        String(localized: "Der Status eines Mandats hat sich geändert. Bitte die Auswahl prüfen.")
    }

    static var collectionFilesOutdated: String {
        String(localized: "Ein Mandat hat sich geändert, die Dateien wurden deshalb verworfen. Bitte prüfen und neu erzeugen.")
    }

    /// The user may have uploaded the dropped files by hand; the app does not know.
    static var collectionFilesHandedIn: String {
        String(localized: "Sind die verworfenen Dateien schon bei der Bank eingereicht, bitte nur neu erzeugen und als eingezogen markieren, nicht noch einmal einreichen.")
    }

    /// The form shows what became of its mandates (a hint, the next sequence type). Entries stay, and so does a tick
    /// unless the bank has or may have a collection the user was not told about when ticking (#4044). A mandate of
    /// `account` that is gone (deleted on another device; a new reference is a new mandate there) leaves the form.
    /// `mandates`: all of the account.
    func refreshCollectionLines(from mandates: [Mandate], of account: Int64) {
        let current = Dictionary(uniqueKeysWithValues: mandates.map { ($0.id, $0) })
        let gone = { (l: CollectionLine) in l.mandate.accountId == account && current[l.id] == nil }
        var unticked = collectionLines.contains { $0.included && gone($0) }
        collectionLines.removeAll(where: gone)
        for i in collectionLines.indices {
            guard let m = current[collectionLines[i].id] else { continue }
            if collectionLines[i].included, m.hasCollectionUnknown(to: collectionLines[i].mandate) {
                collectionLines[i].included = false
                unticked = true
            }
            collectionLines[i].mandate = m
        }
        // files still being built have the old selection, also when the form is closed and the tick is set again
        if unticked { collectionBuild &+= 1 }
        guard showCollectionSheet, debitRun == nil else { return }
        dropOutdatedFiles()
        if unticked { tell(Self.collectionStatusChanged) }
    }

    /// Next to what the form already says, e.g. that the order was cancelled.
    private func tell(_ change: String) {
        if mandateError?.contains(change) == true { return }
        mandateError = [mandateError, change].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " ")
    }

    /// Why the files must not be used any more, else nil: a mandate in them is no longer ticked, or not as it was when
    /// they were built (another device can have changed its IBAN since).
    func whatChanged(since files: [DebitFile]) -> String? {
        let ticked = Dictionary(uniqueKeysWithValues: collectionLines.filter(\.included).map { ($0.id, $0) })
        let ids = files.flatMap(\.mandateIds)
        guard ids.allSatisfy({ ticked[$0] != nil }) else { return Self.collectionStatusChanged }
        let same = ids.allSatisfy { id in
            guard let line = ticked[id], let built = collectionFileMandates[id] else { return false }
            return line.mandate.givesSameDebit(as: built, purpose: line.purpose)
        }
        return same ? nil : Self.collectionFilesOutdated
    }

    private func dropOutdatedFiles() {
        guard let change = whatChanged(since: collectionFiles) else { return }
        dropOfferedFiles()
        tell(change)
    }

    /// Files the app takes back without the user having changed anything: the form had offered them for saving, so they
    /// may be at the bank. Every such place goes through here, except a cancel that came too late: there the form is
    /// gone too, and the notice says it (`UnconfirmedTransferCancel.unsentFiles`).
    func dropOfferedFiles() {
        guard !collectionFiles.isEmpty else { return }
        collectionFiles = []
        droppedFilesMayBeHandedIn = true
    }

    /// Open returns of one mandate, newest first.
    func openReturns(of m: Mandate) -> [MandateBooking] {
        openMandateReturns.filter { $0.mandateId == m.id }
    }

    func loadMandateBookings(_ m: Mandate?) async {
        guard let m else { mandateBookings = []; return }
        let r = try? await vaultOffMain { try $0.mandateBookings(mandateId: m.id) }
        guard selectedMandateID == m.id else { return }
        mandateBookings = r ?? []
    }

    /// The user looked at the returns of this mandate.
    func acknowledgeReturns(_ m: Mandate) {
        Task { @MainActor in
            _ = try? await vaultOffMain { try $0.acknowledgeMandateReturns(mandateId: m.id) }
            mandatesVersion += 1
        }
    }

    /// ↑/↓ in the mandate list; stops at both ends like the booking list.
    func moveMandateSelection(_ delta: Int) {
        guard !mandates.isEmpty else { return }
        let idx = selectedMandateID.flatMap { id in mandates.firstIndex { $0.id == id } } ?? -1
        selectedMandateID = mandates[max(0, min(mandates.count - 1, idx + delta))].id
    }

    func newMandate() {
        guard let acc = effectiveMandateAccount else { return }
        mandateError = nil
        mandateDraft = MandateDraft(accountID: acc.id)
    }

    func editMandate(_ m: Mandate) {
        mandateError = nil
        // iOS: the editor cannot present over the detail sheet it was opened from; the selection
        // stays. (Never set on macOS, so a no-op there.)
        showBookingSheet = false
        mandateDraft = MandateDraft(m)
    }

    func saveMandateDraft() {
        guard let draft = mandateDraft else { return }
        let input = draft.input
        let id = draft.id
        Task { @MainActor in
            do {
                guard let saved = try await vaultOffMain({ try $0.saveMandate(id: id, input: input) }) else { return }
                mandateDraft = nil
                mandateError = nil
                selectedMandateID = saved.id
                mandatesVersion += 1
            } catch {
                mandateError = describe(error)
            }
        }
    }

    func setMandateActive(_ m: Mandate, _ active: Bool) {
        var d = MandateDraft(m)
        d.active = active
        let input = d.input
        let pin = pinVault()
        Task { @MainActor in
            do {
                _ = try await run(in: pin) { try $0.saveMandate(id: m.id, input: input) }
                guard isShown(pin) else { return }
                mandateError = nil
            } catch {
                guard isShown(pin) else { return }
                showBookingSheet = false  // iPhone: the details would cover the message on the page
                mandateError = describe(error)
            }
            mandatesVersion += 1
        }
    }

    /// Runs in the vault the user acted in, also when another one is shown by now.
    private func run<T: Sendable>(in pin: VaultPin?, _ work: @escaping @Sendable (Vault) throws -> T) async throws -> T {
        guard let pin else { throw CoreError.Database(message: "vault locked") }
        return try await pin.run(work)
    }

    /// Whether the outcome may be shown: not in another vault than the one it belongs to.
    private func isShown(_ pin: VaultPin?) -> Bool { pin.map(isCurrent) ?? true }

    func deleteMandate(_ m: Mandate) {
        Task { @MainActor in
            _ = try? await vaultOffMain { try $0.deleteMandate(id: m.id) }
            if selectedMandateID == m.id { selectedMandateID = nil }
            mandatesVersion += 1
        }
    }

    /// Saves the creditor ID of the account shown ("" removes it).
    func saveCreditorID(_ text: String) {
        guard let acc = effectiveMandateAccount?.id else { return }
        Task { @MainActor in
            do {
                _ = try await vaultOffMain { try $0.setCreditorId(accountId: acc, creditorId: text) }
                mandateError = nil
            } catch {
                mandateError = describe(error)
            }
            mandatesVersion += 1
        }
    }

    /// A dropped or chosen file: a `pain.008` file (.xml) or a CSV member list.
    func importMandateFile(_ url: URL) {
        url.pathExtension.lowercased() == "xml" ? importPain008(url) : importMandateCSV(url)
    }

    func importPain008(_ url: URL) {
        guard let acc = effectiveMandateAccount?.id else { return }
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url), let xml = String(data: data, encoding: .utf8) else {
            mandateError = String(localized: "Die Datei konnte nicht gelesen werden.")
            return
        }
        let name = url.lastPathComponent
        Task { @MainActor in
            do {
                guard let r = try await vaultOffMain({ try $0.importPain008(accountId: acc, xml: xml) }) else { return }
                mandatesVersion += 1
                var note = String(localized: "„\(name)“: \(r.created) neu, \(r.updated) aktualisiert")
                if !r.failed.isEmpty {
                    note += String(localized: ", \(r.failed.count) nicht übernommen (Zeile \(r.failed[0]))")
                }
                mandateNote = note
                mandateError = nil
            } catch {
                mandateError = describe(error)
            }
        }
    }

    func exportMandates() {
        guard let acc = effectiveMandateAccount?.id else { return }
        Task { @MainActor in
            do {
                guard let csv = try await vaultOffMain({ try $0.exportMandatesCsv(accountId: acc) }) else { return }
                mandateExport = CSVFileDocument(data: Data(csv.utf8))
                showMandateExport = true
            } catch {
                mandateError = describe(error)
            }
        }
    }

    func importMandateCSV(_ url: URL) {
        guard let acc = effectiveMandateAccount?.id else { return }
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url) else {
            mandateError = String(localized: "Die Datei konnte nicht gelesen werden.")
            return
        }
        let text = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .windowsCP1252) ?? ""
        let parsed = parseMandateCsv(text: text)
        if let problem = parsed.problems.first {
            mandateError = problem
            return
        }
        let name = url.lastPathComponent
        Task { @MainActor in
            do {
                guard let r = try await vaultOffMain({ try $0.importMandateRows(accountId: acc, rows: parsed.rows) }) else { return }
                mandatesVersion += 1
                var note = String(localized: "„\(name)“: \(r.created) neu, \(r.updated) aktualisiert")
                if !r.failed.isEmpty {
                    note += String(localized: ", \(r.failed.count) nicht übernommen (Zeile \(r.failed[0]))")
                }
                mandateNote = note
                mandateError = nil
            } catch {
                mandateError = describe(error)
            }
        }
    }

    // MARK: Einzug

    /// See `dropForms`: these two would come back with the page.
    func dropMandateForms() {
        mandates = []
        mandateDraft = nil
        mandateError = nil
        showCollectionSheet = false
        collectionLines = []
        collectionFiles = []
        droppedFilesMayBeHandedIn = false
    }

    /// Not during a running collection: it still needs its lines and date.
    var canOpenCollection: Bool { mandates.contains(where: \.active) && !orderEnding && debitRun == nil }

    func openCollection() {
        let active = mandates.filter(\.active)
        guard canOpenCollection else { return }
        collectionLines = active.map {
            CollectionLine(mandate: $0, included: $0.openCollectionHint == nil,
                           amountText: $0.defaultAmountCents > 0 ? Money.plain($0.defaultAmountCents) : "",
                           purpose: $0.defaultPurpose)
        }
        collectionFiles = []
        collectionDue = Calendar.current.date(byAdding: .day, value: 5, to: Date()) ?? Date()
        mandateError = nil
        droppedFilesMayBeHandedIn = false
        showCollectionSheet = true
    }

    /// The form comes back with what is left of its collection. Files for a day that has passed meanwhile do not:
    /// the date picker cannot show it, so the form would say another date than the one that is submitted.
    func reopenCollection() {
        if DateText.iso(collectionDue) < DateText.iso(Date()) {
            collectionDue = Date()
            dropOfferedFiles()
        }
        dropOutdatedFiles()
        showCollectionSheet = true
        mandatesVersion += 1
    }

    /// What the form collects as it is now.
    var collectionItems: [CollectionItem] {
        collectionLines.filter(\.included).compactMap { l in
            l.cents.map { CollectionItem(mandateId: l.mandate.id, amountCents: $0, purpose: l.purpose, lastCollection: l.lastCollection) }
        }
    }

    /// Builds the files for the included lines. Files that no longer fit the lines when they are done are dropped:
    /// what is submitted or marked must be what the file list shows.
    func buildCollection(dueDate: Date) {
        guard let acc = effectiveMandateAccount?.id else { return }
        let items = collectionItems
        let due = DateText.iso(dueDate)
        collectionBuild &+= 1
        let build = collectionBuild
        let mandates = Dictionary(uniqueKeysWithValues: collectionLines.map { ($0.id, $0.mandate) })
        Task { @MainActor in
            do {
                guard let files = try await vaultOffMain({ try $0.buildCollectionFiles(accountId: acc, items: items, collectionDate: due) }),
                      build == collectionBuild, items == collectionItems else { return }
                collectionFileMandates = mandates
                mandateError = nil
                if let change = whatChanged(since: files) {  // a mandate changed while they were being built
                    dropOfferedFiles()
                    tell(change)
                } else {
                    collectionFiles = files
                }
            } catch {
                guard build == collectionBuild, items == collectionItems else { return }
                dropOfferedFiles()
                mandateError = describe(error)
            }
        }
    }

    /// After the files were handed to the bank: the next collection of these mandates is a follow-up (`RCUR`),
    /// after the final one (`FNAL`) the mandate is done. The core stores all of it or nothing.
    func markCollected(_ files: [DebitFile], dueDate: Date) {
        let due = DateText.iso(dueDate)
        let pin = pinVault()
        Task { @MainActor in
            defer { mandatesVersion += 1 }  // also after an error: a mandate may be gone
            do {
                try await run(in: pin) { try $0.markFilesCollected(files: files, dueDate: due) }
            } catch {
                guard isShown(pin) else { return }
                // nothing was marked: the form stays open, else the mandates are ticked again next time
                mandateError = describe(error)
                return
            }
            guard isShown(pin) else { return }
            mandateError = nil
            untick(files)
            let marked = Set(files.flatMap(\.mandateIds))
            collectionFiles.removeAll { !marked.isDisjoint(with: $0.mandateIds) }
            guard collectionFiles.isEmpty else { return }  // the others can still be submitted or marked
            showCollectionSheet = false
            droppedFilesMayBeHandedIn = false
        }
    }
}
