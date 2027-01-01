import SwiftUI
import PDFKit
import UniformTypeIdentifiers
import GiroCrabCore

/// PDF handed to `.fileExporter` (save / export).
struct PDFFileDocument: FileDocument {
    static var readableContentTypes: [UTType] { [.pdf] }
    var data: Data
    init(data: Data) { self.data = data }
    init(configuration: ReadConfiguration) throws { data = configuration.file.regularFileContents ?? Data() }
    func fileWrapper(configuration: WriteConfiguration) -> FileWrapper { FileWrapper(regularFileWithContents: data) }
}

/// Same time ranges and busy states in the account sheet and the document list.
struct StatementFetchAction<Title: View>: View {
    @Environment(AppModel.self) private var model
    let account: Account
    let didStart: () -> Void
    @ViewBuilder let label: () -> Title

    var body: some View {
        if account.connector == .advanzia {
            Menu {
                Button("Letzte 12 Monate") { fetch(months: 12) }
                Button("Alle Kontoauszüge laden") { fetch() }
            } label: { label() }
            .disabled(model.advanziaWorkflow != nil || model.syncingConnectionID != nil)
        } else {
            Button { fetch() } label: { label() }
                .disabled(model.statementsAccountID == account.id || model.syncingConnectionID != nil)
        }
    }

    private func fetch(months: UInt8 = 0) {
        // ING offers no statements via FinTS: with the Post-Box switched on, fetch from there (#1465)
        if account.connector == .finTsGeneric, let cid = account.connectionId,
           let connection = model.connections.first(where: { $0.id == cid }),
           connection.bankCode == "50010517", model.comdirectPostboxEnabled(cid) {
            model.fetchComdirectPostbox(connection)
            didStart()
            return
        }
        model.fetchStatements(for: account, months: months)
        didStart()
    }
}

/// "Dokumente / Kontoauszüge" of one account: list, FinTS fetch (HKEKA), PDFKit preview, export.
struct AccountDocumentsSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let account: Account
    @State private var preview: DocumentInfo?
    /// Online banking whose Postfach holds this account's statements (norisbank, #2379).
    @State private var postboxURL: URL?
    @State private var showPostbox = false

    var body: some View {
        let docs = model.accountDocuments(account.id)
        VStack(spacing: 0) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Dokumente / Kontoauszüge").appFont(.title3, weight: .semibold)
                    Text(account.name).appFont(.caption).foregroundStyle(Theme.secondary).sensitive()
                }
                Spacer()
                if postboxURL != nil {
                    Button { showPostbox = true } label: {
                        Label("Aus dem Postfach abrufen", systemImage: "arrow.down.doc")
                    }
                } else if model.canFetchStatements(account) {
                    StatementFetchAction(account: account, didStart: { dismiss() }) {
                        Label("Kontoauszüge abrufen", systemImage: "arrow.down.doc")
                    }
                }
                Button("Fertig") { dismiss() }.keyboardShortcut(.defaultAction)
            }
            .padding()
            if postboxURL == nil && account.connector != .advanzia && account.connector != .enableBanking && account.connector != .scalableCapital && model.canFetchStatements(account) {
                AutoStatementsToggle(account: account)
                    .padding(.horizontal)
                    .padding(.bottom, 10)
            }
            Divider()
            if docs.isEmpty {
                ContentUnavailableView(
                    "Keine Dokumente",
                    systemImage: "doc.text",
                    description: Text(postboxURL != nil
                        ? String(localized: "Die Bank bietet Kontoauszüge nur im Postfach ihres Online-Bankings an. „Aus dem Postfach abrufen“ öffnet es; jedes dort heruntergeladene PDF landet beim Konto, zu dem es gehört.")
                        : Self.emptyHint(account.connector, canFetch: model.canFetchStatements(account)))
                )
            } else {
                List(docs) { d in
                    Button { preview = d } label: {
                        HStack(spacing: 10) {
                            Image(systemName: docSymbol(d)).foregroundStyle(Theme.accent).frame(width: 20)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(d.title).lineLimit(1).sensitive()
                                Text("\(DateText.medium(d.docDate)) · \(ByteCountFormatter.string(fromByteCount: Int64(d.sizeBytes), countStyle: .file))")
                                    .appFont(.caption2).foregroundStyle(Theme.secondary)
                            }
                            Spacer()
                            Image(systemName: "chevron.right").appFont(.caption).foregroundStyle(Theme.secondary)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        #if os(macOS)
        .desktopFrame(minWidth: 520, minHeight: 440)
        #endif
        .capturableSheet(item: $preview) { d in DocumentPreviewSheet(doc: d) }
        .capturableSheet(isPresented: $showPostbox) {
            if let postboxURL, let id = account.connectionId { PostboxDownloadSheet(connectionID: id, url: postboxURL) }
        }
        // The login belongs to this vault: another vault (lock, demo switch) closes the Postfach.
        .onChange(of: model.vaultRevision) { showPostbox = false }
        .task(id: account.connectionId) {
            guard let id = account.connectionId,
                  let url = try? await model.vaultOffMain({ try $0.postboxWebUrl(connectionId: id) }) else { return }
            postboxURL = url.flatMap(URL.init(string:))
        }
    }

    /// Empty list: how statements arrive here, or why none can be fetched (#2413).
    /// Not every bank with "Kontoauszüge abrufen" uses FinTS.
    static func emptyHint(_ connector: ConnectorKind?, canFetch: Bool) -> String {
        if connector != .advanzia && canFetch {
            return String(localized: "Mit „Kontoauszüge abrufen“ lädt GiroCrab die PDF-Kontoauszüge von der Bank (ggf. mit TAN oder Freigabe).")
        }
        if connector == .enableBanking {
            return String(localized: "Die PSD2-Schnittstelle der Banken liefert keine PDF-Kontoauszüge. Importierte oder abgelegte Dokumente dieses Kontos erscheinen hier.")
        }
        return String(localized: "Importierte oder abgelegte Dokumente dieses Kontos erscheinen hier.")
    }
}

/// Opt-in: fetch this account's PDF statements during regular syncs (GitHub #57).
struct AutoStatementsToggle: View {
    @Environment(AppModel.self) private var model
    let account: Account
    @State private var on = false

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Toggle("Kontoauszüge automatisch beim Sync abrufen", isOn: $on)
                .onChange(of: on) { _, new in model.setAutoStatements(account, new) }
            Text("Höchstens einmal pro Woche. Je nach Bank ist dafür eine zusätzliche TAN nötig. Ist ein Dokumentenordner eingestellt, landen die PDFs auch dort.")
                .appFont(.caption)
                .foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .onAppear { on = model.autoStatements(account) }
    }
}

/// Native PDFKit preview with save / export.
struct DocumentPreviewSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let doc: DocumentInfo
    @State private var data: Data?
    @State private var exporting = false

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(doc.title).appFont(.headline).lineLimit(1).sensitive()
                Spacer()
                Button { exporting = true } label: { Label("Sichern …", systemImage: "square.and.arrow.down") }
                    .disabled(data == nil)
                Button("Schließen") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            .padding()
            Divider()
            if let data {
                DocumentPreview(doc: doc, data: data)
            } else {
                ContentUnavailableView("Keine Vorschau", systemImage: "doc")
            }
        }
        #if os(macOS)
        .desktopFrame(minWidth: 640, minHeight: 520)
        #endif
        .task { data = model.documentData(doc) }
        .fileExporter(
            isPresented: $exporting,
            document: PDFFileDocument(data: data ?? Data()),
            contentType: .pdf,
            defaultFilename: doc.fileName.replacingOccurrences(of: ".pdf", with: "")
        ) { result in
            if case .failure(let e) = result { model.showError(String(localized: "Dokument konnte nicht gesichert werden"), e.localizedDescription) }
        }
    }
}
