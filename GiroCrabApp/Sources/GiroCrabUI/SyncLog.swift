import SwiftUI
import UniformTypeIdentifiers
import GiroCrabCore

// Fully qualified instead of `@retroactive`: that attribute warns wherever the
// core counts as the same package, a plain conformance warns wherever it does not.
extension GiroCrabCore.SyncLogEntry: Swift.Identifiable {}

extension AppModel {
    /// What started the sync that is running for `connectionID`.
    func syncLogSource(for connectionID: Int64?) -> SyncLogSource {
        if statementsAccountID != nil { return .statements }
        if let connectionID, quietSyncConnectionID == connectionID { return .automatic }
        return .manual
    }

    /// Appends a finished sync to the Abrufprotokoll (#238). The core scrubs the
    /// text of logins, PINs, TANs, tokens and long numbers before it is stored.
    func logSync(connectionID: Int64?, source: SyncLogSource, outcome: SyncLogOutcome, message: String = "", imported: Int = 0) {
        guard let vault else { return }
        do {
            try vault.logSync(connectionId: connectionID, source: source, outcome: outcome,
                              message: message, imported: UInt32(max(0, imported)))
            syncLogVersion &+= 1
        } catch {
            // the log must never get in the way of a sync
        }
    }

    /// What a finished sync tells the Abrufprotokoll: the bookings, then what else it delivered
    /// (documents, securities transactions, depot positions). Zero counts stay out.
    static func syncLogMessage(_ s: SyncSummary) -> String {
        var parts = [s.transactionsImported == 0 ? String(localized: "Keine neuen Buchungen")
                     : String(localized: "\(Int(s.transactionsImported)) neue Buchungen")]
        if s.documentsImported > 0 { parts.append(String(localized: "\(Int(s.documentsImported)) neue Dokumente")) }
        // content the vault already had under another name: not stored again (#4111)
        if s.documentsDuplicate > 0 { parts.append(duplicatesText(s)) }
        if s.securityTransactions > 0 { parts.append(String(localized: "\(Int(s.securityTransactions)) Wertpapiergeschäfte")) }
        if s.holdings > 0 { parts.append(String(localized: "\(Int(s.holdings)) Positionen")) }
        // the log must show why no document came: the retrieval is switched off for this login
        if s.documentsOff { parts.append(String(localized: "Dokumentenabruf aus")) }
        if s.historyIncomplete {
            let progress = HistoryProgress(remaining: Int(s.historyRemaining), total: Int(s.historyTotal)).text
            parts.append(String(localized: "Historie noch nicht vollständig") + (progress.isEmpty ? "" : " (\(progress))"))
        }
        parts.append(contentsOf: s.warnings + s.hints)
        return parts.joined(separator: " · ")
    }

    /// The log text of a sync other than Trade Republic: skipped duplicates (#4111), then the
    /// warnings and hints.
    static func syncLogNotes(_ s: SyncSummary) -> String {
        ((s.documentsDuplicate > 0 ? [duplicatesText(s)] : []) + s.warnings + s.hints).joined(separator: " / ")
    }

    private static func duplicatesText(_ s: SyncSummary) -> String {
        String(localized: "\(Int(s.documentsDuplicate)) Dubletten übersprungen")
    }

    /// CSV of the rows the log window shows.
    static func syncLogCSV(_ entries: [SyncLogEntry]) -> String {
        func field(_ s: String) -> String { "\"" + s.replacingOccurrences(of: "\"", with: "\"\"") + "\"" }
        let df = ISO8601DateFormatter()
        df.timeZone = .current
        var lines = ["Zeit;Konto;Auslöser;Ergebnis;Neue Buchungen;Meldung"]
        for e in entries {
            let date = df.string(from: Date(timeIntervalSince1970: TimeInterval(e.timestampMs) / 1000))
            lines.append([date, field(e.connectionName), e.source.title, e.outcome.title, String(e.imported), field(e.message)]
                .joined(separator: ";"))
        }
        return lines.joined(separator: "\n") + "\n"
    }
}

extension SyncLogOutcome {
    var title: String {
        switch self {
        case .ok: String(localized: "Erfolgreich")
        case .partial: String(localized: "Teilweise")
        case .error: String(localized: "Fehler")
        case .cancelled: String(localized: "Abgebrochen")
        case .skipped: String(localized: "Übersprungen")
        }
    }

    /// Shape and colour together: the result is not told by colour alone (HIG, Color and contrast).
    var symbol: String {
        switch self {
        case .ok: "checkmark.circle.fill"
        case .partial: "exclamationmark.circle.fill"
        case .error: "exclamationmark.triangle.fill"
        case .cancelled: "minus.circle.fill"
        case .skipped: "forward.circle.fill"
        }
    }

    var tint: Color {
        switch self {
        case .ok: .green
        case .partial: .orange
        case .error: .red
        case .cancelled, .skipped: .secondary
        }
    }
}

extension SyncLogSource {
    var title: String {
        switch self {
        case .manual: String(localized: "Manuell")
        case .automatic: String(localized: "Automatisch")
        case .statements: String(localized: "Kontoauszüge")
        }
    }
}

#if os(macOS)
/// "Abruf-Protokoll" window (Fenster ▸ Abruf-Protokoll, GitHub #238): when a fetch ran,
/// for which connection, how it ended and with which error text. Searchable,
/// filterable by connection and errors, exportable as CSV. Rows older than seven days
/// and anything beyond 10 MB are dropped by the core; no logins, PINs or TANs are kept.
struct SyncLogView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.reportRedaction) private var redaction
    @State private var entries: [SyncLogEntry] = []
    @State private var search = ""
    /// The search `entries` were read with: still a subset of hits while the next read runs.
    @State private var loadedSearch = ""
    @State private var onlyErrors = false
    @State private var connectionID: Int64?
    @State private var sortOrder = [KeyPathComparator(\SyncLogEntry.timestampMs, order: .reverse)]
    @State private var selection: Set<SyncLogEntry.ID> = []
    @State private var confirmClear = false
    @State private var export = CSVFileDocument(data: Data())
    @State private var exporting = false

    private var filter: SyncLogFilter {
        SyncLogFilter(connectionId: connectionID, onlyErrors: onlyErrors,
                      search: search.isEmpty ? nil : search, limit: 0)
    }

    /// Privacy mode covers names and messages, so a search must not tell which rows hold a text.
    static func hidesSearchHits(_ search: String, loaded: String, _ redaction: ReportRedaction) -> Bool {
        !(search.isEmpty && loaded.isEmpty) && redaction.effective.contains(.personal)
    }

    private var sorted: [SyncLogEntry] {
        Self.hidesSearchHits(search, loaded: loadedSearch, redaction) ? [] : entries.sorted(using: sortOrder)
    }

    var body: some View {
        Table(sorted, selection: $selection, sortOrder: $sortOrder) {
            TableColumn("Zeit", value: \.timestampMs) { e in
                Text(Date(timeIntervalSince1970: TimeInterval(e.timestampMs) / 1000)
                    .formatted(date: .abbreviated, time: .standard))
                    .monospacedDigit()
            }
            .width(min: 150, ideal: 170)
            TableColumn("Konto", value: \.connectionName) { e in
                Text(e.connectionName.isEmpty ? "–" : e.connectionName)
                    .sensitive(e.connectionName.isEmpty ? [] : .personal)
            }
            .width(min: 100, ideal: 150)
            TableColumn("Ergebnis") { e in
                Label(e.outcome.title, systemImage: e.outcome.symbol)
                    .foregroundStyle(e.outcome.tint)
            }
            .width(min: 110, ideal: 120)
            TableColumn("Meldung") { e in
                // a stored message can name accounts; the booking count that stands in for none does not
                Text(message(of: e)).lineLimit(3).textSelection(.enabled)
                    .sensitive(e.message.isEmpty ? [] : .personal)
            }
        }
        .contextMenu(forSelectionType: SyncLogEntry.ID.self) { ids in
            Button("Meldung kopieren", systemImage: "doc.on.doc") { copy(ids) }
                .disabled(ids.isEmpty || !model.exportAllowed)
        }
        .overlay {
            if sorted.isEmpty {
                if search.isEmpty && !onlyErrors && connectionID == nil {
                    ContentUnavailableView("Noch keine Abrufe", systemImage: "list.bullet.clipboard",
                                           description: Text("Hier erscheinen Abrufe der letzten sieben Tage – mit Ergebnis und Fehlertext."))
                } else {
                    ContentUnavailableView.search
                }
            }
        }
        .searchable(text: $search, prompt: "Protokoll durchsuchen")
        .toolbar {
            ToolbarItem {
                Picker("Konto", selection: $connectionID) {
                    Text("Alle Konten").tag(Int64?.none)
                    Divider()
                    ForEach(model.connections) { c in Text(redaction.masking(c.displayName)).tag(Int64?.some(c.id)) }
                }
                .pickerStyle(.menu)
            }
            ToolbarItem {
                Toggle(isOn: $onlyErrors) { Label("Nur Fehler und Teilweise", systemImage: "exclamationmark.triangle") }
                    .help("Nur fehlgeschlagene und unvollständige Abrufe zeigen")
            }
            ToolbarItem {
                Button { startExport() } label: { Label("Exportieren …", systemImage: "square.and.arrow.up") }
                    .help("Angezeigte Einträge als CSV exportieren")
                    .disabled(sorted.isEmpty || !model.exportAllowed)
            }
            ToolbarItem {
                Button { confirmClear = true } label: { Label("Protokoll leeren …", systemImage: "trash") }
                    .help("Alle Einträge löschen")
                    .disabled(sorted.isEmpty && search.isEmpty && !onlyErrors && connectionID == nil
                        && !Self.hidesSearchHits(search, loaded: loadedSearch, redaction))
            }
        }
        .confirmationDialog("Protokoll leeren?", isPresented: $confirmClear) {
            Button("Protokoll leeren", role: .destructive) {
                Task {
                    _ = try? await model.vaultOffMain { try $0.clearSyncLog() }
                    reload()
                }
            }
        } message: {
            Text("Alle Einträge des Abruf-Protokolls werden gelöscht. Das lässt sich nicht widerrufen.")
        }
        .fileExporter(isPresented: $exporting, document: export, contentType: .commaSeparatedText,
                      defaultFilename: "GiroCrab-Abrufprotokoll") { _ in }
        // privacy mode switched on while the save panel is open: nothing left to write
        .onChange(of: model.exportAllowed) { if !model.exportAllowed { exporting = false; export = CSVFileDocument(data: Data()) } }
        .navigationTitle("Abruf-Protokoll")
        .desktopFrame(minWidth: 680, minHeight: 320)
        .task(id: model.syncLogVersion) { reload() }
        .onChange(of: search) { _, _ in reload() }
        .onChange(of: onlyErrors) { _, _ in reload() }
        .onChange(of: connectionID) { _, _ in reload() }
    }

    private func message(of e: SyncLogEntry) -> String {
        if !e.message.isEmpty { return e.message }
        if e.outcome == .ok {
            return e.imported == 0 ? String(localized: "Keine neuen Buchungen")
                : String(localized: "\(Int(e.imported)) neue Buchungen")
        }
        return ""
    }

    private func reload() {
        guard model.isUnlocked else { entries = []; return }
        let filter = filter
        Task {
            guard let loaded = try? await model.vaultOffMain({ try $0.listSyncLog(filter: filter) }),
                  filter == self.filter else { return } // a later read may already have answered
            entries = loaded
            loadedSearch = filter.search ?? ""
            selection = selection.filter { id in entries.contains { $0.id == id } }
        }
    }

    private func copy(_ ids: Set<SyncLogEntry.ID>) {
        guard model.exportAllowed else { return }
        let text = sorted.filter { ids.contains($0.id) }.map(message(of:)).joined(separator: "\n")
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    private func startExport() {
        guard model.exportAllowed else { return }
        export = CSVFileDocument(data: Data(AppModel.syncLogCSV(sorted).utf8))
        exporting = true
    }
}
#endif
