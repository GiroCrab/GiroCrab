import SwiftUI
import PDFKit
import Vision
import UniformTypeIdentifiers
import GiroCrabCore

extension DocumentInfo: @retroactive Identifiable {}

// MARK: - Text for receipt matching (PDF text layer / OCR for photos)

enum ReceiptText {
    /// PDFKit text layer for PDFs, Vision OCR (de-DE) for images.
    static func extract(data: Data, fileName: String) async -> String? {
        if data.starts(with: [0x25, 0x50, 0x44, 0x46]) { // %PDF
            return PDFDocument(data: data)?.string
        }
        #if os(macOS)
        guard let img = NSImage(data: data), let cg = img.cgImage(forProposedRect: nil, context: nil, hints: nil) else { return nil }
        #else
        guard let cg = UIImage(data: data)?.cgImage else { return nil }
        #endif
        return await withCheckedContinuation { cont in
            let req = VNRecognizeTextRequest { req, _ in
                let lines = (req.results as? [VNRecognizedTextObservation])?.compactMap { $0.topCandidates(1).first?.string } ?? []
                cont.resume(returning: lines.joined(separator: "\n"))
            }
            req.recognitionLanguages = ["de-DE", "en-US"]
            req.recognitionLevel = .accurate
            do {
                try VNImageRequestHandler(cgImage: cg).perform([req])
            } catch {
                cont.resume(returning: nil)
            }
        }
    }
}

// MARK: - PDFKit preview

/// Remembers what a `PDFView` shows. Asking PDFKit (`dataRepresentation()`) rewrites the whole
/// PDF on the main thread and need not return the original bytes (#3257).
@MainActor
final class PDFPreviewCoordinator {
    private var shown: Data?
    /// The latest replacement, which runs after the view update (tests await it).
    private(set) var replacement: Task<Void, Never>?

    func show(_ data: Data, in view: PDFView) {
        guard shown != data else { return }
        shown = data
        guard view.document != nil else {
            view.document = PDFDocument(data: data)
            return
        }
        // Replacing a document removes the page view, which may hold the focus. UIKit then
        // calls into SwiftUI, and inside a view update that loops forever (iPad, #2669).
        replacement = Task { [weak self] in
            guard self?.shown == data else { return }
            view.document = PDFDocument(data: data)
        }
    }
}

#if os(macOS)
struct PDFPreview: NSViewRepresentable {
    let data: Data
    func makeCoordinator() -> PDFPreviewCoordinator { PDFPreviewCoordinator() }
    func makeNSView(context: Context) -> PDFView {
        let v = PDFView()
        v.autoScales = true
        v.displayMode = .singlePageContinuous
        v.backgroundColor = .windowBackgroundColor
        context.coordinator.show(data, in: v)
        return v
    }
    func updateNSView(_ v: PDFView, context: Context) {
        context.coordinator.show(data, in: v)
    }
}
#else
struct PDFPreview: UIViewRepresentable {
    let data: Data
    func makeCoordinator() -> PDFPreviewCoordinator { PDFPreviewCoordinator() }
    func makeUIView(context: Context) -> PDFView {
        let v = PDFView()
        v.autoScales = true
        v.displayMode = .singlePageContinuous
        context.coordinator.show(data, in: v)
        return v
    }
    func updateUIView(_ v: PDFView, context: Context) {
        context.coordinator.show(data, in: v)
    }
}
#endif

struct DocumentPreview: View {
    let doc: DocumentInfo
    let data: Data

    var body: some View {
        Group {
            if doc.mimeType == "application/pdf" {
                PDFPreview(data: data)
                    #if os(iOS)
                    // A new view per document: a view that had text selected keeps a PDFKit thread
                    // busy for good once its document is replaced and the iPad is turned.
                    .id(doc.id)
                    #endif
            } else if let img = AppModel.image(from: data) {
                img.resizable().scaledToFit()
            } else {
                ContentUnavailableView("Keine Vorschau", systemImage: "doc")
            }
        }
        // statements and receipts are full of names, IBANs and amounts (#301)
        .sensitive([.personal, .amounts])
    }
}

func docSymbol(_ doc: DocumentInfo) -> String {
    if !doc.linkUrl.isEmpty { return "link" } // only linked, no file (#590)
    switch doc.docType {
    case "abrechnung": return "chart.line.uptrend.xyaxis.circle"
    case "kontoauszug": return "list.bullet.rectangle"
    case "postbox": return "tray.full"
    case "steuer": return "percent"
    default: return doc.mimeType.hasPrefix("image") ? "photo" : "doc.text.fill"
    }
}

// MARK: - Inspector card

/// The first attachment can be visible in the preview without being selected.
struct InspectorDocumentSelection {
    var selectedID: Int64?

    mutating func toggle(_ id: Int64) {
        selectedID = selectedID == id ? nil : id
    }

    func previewID(first: Int64?) -> Int64? { selectedID ?? first }
}

/// "Belege & Abrechnungen": attached PDFs with inline preview, drop zone,
/// QuickLook and export for the tax return.
struct DocumentsCard: View {
    @Environment(AppModel.self) private var model
    let booking: Booking
    @State private var selection = InspectorDocumentSelection()
    @Environment(\.listSelectionPalette) private var palette
    @State private var targeted = false
    @State private var exporting = false
    /// iOS: the file picker behind "Beleg hinzufügen …" (an iPhone has no drag & drop from Files, #2668).
    @State private var importing = false
    @State private var docToDelete: DocumentInfo?
    /// "Link hinzufügen …": a receipt that stays in the user's own archive (#590).
    @State private var addingLink = false
    @AppStorage(PrivacyMode.enabledKey) private var privacyMode = false

    /// Privacy mode or a locked vault: no decrypted copy or link leaves the app (Finder, pasteboard).
    private var fileActionsOff: Bool { privacyMode || !model.isUnlocked }

    var body: some View {
        let docs = model.documents(for: booking)
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Belege & Abrechnungen").paneCaption()
                Spacer()
                if !docs.isEmpty {
                    Text("\(docs.count)").appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
                }
            }
            ForEach(Array(docs.enumerated()), id: \.element.id) { index, d in
                if index > 0 { InspectorRowDivider() }
                let selected = selection.selectedID == d.id
                #if os(macOS)
                let ink = selected ? palette : nil
                #else
                let ink: ListSelectionPalette? = nil
                #endif
                HStack(spacing: 8) {
                    Image(systemName: docSymbol(d)).foregroundStyle(ink?.primary ?? Theme.accent).frame(width: 18)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(d.title).appFont(.callout).lineLimit(1).sensitive()
                        if let link = model.linkURL(d) {
                            // the host tells where the receipt lives; it can name a person or a firm
                            Text("\(DateText.medium(d.docDate)) · \(link.host() ?? link.absoluteString)")
                                .appFont(.caption2).foregroundStyle(ink?.secondary ?? Theme.secondary).lineLimit(1).sensitive()
                        } else {
                            Text("\(DateText.medium(d.docDate)) · \(ByteCountFormatter.string(fromByteCount: Int64(d.sizeBytes), countStyle: .file))")
                                .appFont(.caption2).foregroundStyle(ink?.secondary ?? Theme.secondary)
                        }
                    }
                    #if os(macOS)
                    .foregroundStyle(ink?.primary ?? Color.primary)
                    .accessibilityAddTraits(selected ? .isSelected : [])
                    #endif
                    Spacer()
                    if model.linkURL(d) != nil {
                        Button { model.openLink(d) } label: { Image(systemName: "arrow.up.forward.square") }
                            .buttonStyle(.borderless).help("Im Browser öffnen (Leertaste)")
                            .accessibilityLabel("Im Browser öffnen")
                    } else {
                        Button { model.quickLook(d) } label: { Image(systemName: "eye") }
                            .buttonStyle(.borderless).help("Vorschau (Leertaste)")
                            .accessibilityLabel("Vorschau")
                    }
                    Menu {
                        if model.linkURL(d) != nil {
                            Button("Link kopieren") { model.copyLink(d) }
                                .disabled(fileActionsOff)
                        } else {
                            #if os(macOS)
                            Button("Im Finder anzeigen") { model.showInFinder(d) }
                                .disabled(fileActionsOff)
                            Button("Pfad kopieren") { model.copyDocumentPath(d) }
                                .disabled(fileActionsOff)
                            #endif
                        }
                        Button("Zuordnung aufheben") { model.linkDocument(d, to: nil) }
                            .disabled(d.bookingId == nil)
                        Divider()
                        Button("Beleg löschen …", role: .destructive) { docToDelete = d }
                    } label: { Label("Aktionen", systemImage: "ellipsis.circle").labelStyle(.iconOnly) }
                        .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                        .help("Aktionen")
                }
                .padding(6)
                #if os(macOS)
                .tint(ink?.primary)
                .background {
                    if let ink {
                        ListSelectionFill(palette: ink).clipShape(RoundedRectangle(cornerRadius: 7))
                    }
                }
                #else
                .background(RoundedRectangle(cornerRadius: 7).fill(selected ? Theme.selection : Color.clear))
                #endif
                .contentShape(Rectangle())
                .onTapGesture { selection.toggle(d.id) }
            }
            if let id = selection.previewID(first: docs.first?.id), let d = docs.first(where: { $0.id == id }),
               model.linkURL(d) == nil, let data = model.documentData(d) {
                DocumentPreview(doc: d, data: data)
                    .frame(height: 300)
                    .clipShape(RoundedRectangle(cornerRadius: 8))
                    .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Theme.border))
            }
            #if os(iOS)
            // iPhone: pick files instead of dragging them (#2668); iPad drag & drop still lands here.
            Button { importing = true } label: {
                Label("Beleg hinzufügen …", systemImage: "plus.circle")
                    .frame(maxWidth: .infinity)
            }
            .disabled(!model.isUnlocked)
            .dropDestination(for: URL.self) { urls, _ in
                model.attach(urls, to: booking)
            }
            #else
            // Drop zone
            VStack(spacing: 4) {
                Image(systemName: "arrow.down.doc").appFont(.title3)
                Text("PDF-Rechnung oder Kassenbon hierher ziehen").appFont(.caption)
            }
            .foregroundStyle(targeted ? Theme.accent : Theme.secondary)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 12)
            .background(RoundedRectangle(cornerRadius: 9).fill(targeted ? Theme.selection : Theme.canvas))
            .overlay(RoundedRectangle(cornerRadius: 9).strokeBorder(targeted ? Theme.accent : Theme.border, style: StrokeStyle(lineWidth: 1, dash: [4, 3])))
            .dropDestination(for: URL.self) { urls, _ in
                model.attach(urls, to: booking)
            } isTargeted: { targeted = $0 }
            #endif
            Button { addingLink = true } label: {
                Label("Link hinzufügen …", systemImage: "link.badge.plus")
                    .frame(maxWidth: .infinity)
            }
            .disabled(!model.isUnlocked)
            .help("Einen Beleg verlinken, der im eigenen Archiv bleibt")
            Button {
                chooseExportFolder(model: model, fallback: $exporting)
            } label: {
                Label("Alle Belege exportieren …", systemImage: "square.and.arrow.up.on.square")
                    .frame(maxWidth: .infinity)
            }
            .help("Für die Steuererklärung: alle Belege nach Jahr sortiert in einen Ordner")
        }
        .inspectorGroup()
        .fileImporter(isPresented: $exporting, allowedContentTypes: [.folder]) { result in
            if case .success(let url) = result { model.exportAllDocuments(to: url) }
        }
        // Beside the export's importer, not on the same view (as in `DocumentsView`): two
        // importers on one view do not both present.
        .background {
            Color.clear
                .fileImporter(isPresented: $importing, allowedContentTypes: [.pdf, .png, .jpeg, .heic], allowsMultipleSelection: true) { result in
                    switch result {
                    case .success(let urls):
                        model.attach(urls, to: booking)
                    case .failure(let error):
                        guard (error as NSError).code != NSUserCancelledError else { return }
                        model.showError(String(localized: "Beleg konnte nicht importiert werden"), error.localizedDescription)
                    }
                }
        }
        .confirmationDialog("Beleg löschen?", isPresented: Binding(get: { docToDelete != nil }, set: { if !$0 { docToDelete = nil } }), presenting: docToDelete) { d in
            Button("Löschen", role: .destructive) { model.deleteDocument(d) }
            Button("Abbrechen", role: .cancel) {}
        } message: { d in
            Text("„\(d.title)“ wird unwiderruflich gelöscht.")
        }
        .capturableSheet(isPresented: $addingLink) { DocumentLinkSheet(booking: booking) }
        .onChange(of: booking.id) { _, _ in selection = InspectorDocumentSelection() }
    }
}

/// What "Belege & Postbox" shows instead of a preview when a linked receipt is selected (#590).
private struct LinkedDocumentView: View {
    @Environment(AppModel.self) private var model
    let doc: DocumentInfo

    var body: some View {
        ContentUnavailableView {
            Label("Verlinkter Beleg", systemImage: "link")
        } description: {
            Text("Der Beleg liegt außerhalb von GiroCrab und öffnet sich im Browser.")
        } actions: {
            Button("Im Browser öffnen") { model.openLink(doc) }
        }
    }
}

/// "Link hinzufügen …" in the inspector (#590): a receipt that stays in the user's own archive is
/// only linked, GiroCrab stores its address and title. Rules: `docs/BELEGE_UND_POSTBOX_UI.md` (Verlinkte Belege).
struct DocumentLinkSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.textScale) private var textScale
    let booking: Booking
    @State private var address = ""
    @State private var title = ""

    private var valid: Bool {
        URL(string: address.trimmingCharacters(in: .whitespacesAndNewlines)).map(AppModel.isWebLink) ?? false
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Adresse", text: $address, prompt: Text(verbatim: "https://"))
                        #if os(iOS)
                        .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                        #endif
                        .sensitive()
                    TextField("Titel (optional)", text: $title)
                        .sensitive()
                } footer: {
                    Text("GiroCrab speichert nur die Adresse und den Titel, nicht das Dokument, und ruft die Adresse nie selbst ab. Sie öffnet sich im Browser.")
                        .appFont(.caption).foregroundStyle(Theme.secondary).leadingFooter()
                }
            }
            .formStyle(.grouped)
            .navigationTitle("Link hinzufügen")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Abbrechen") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Hinzufügen") {
                        if model.attachLink(address, title: title, to: booking) { dismiss() }
                    }
                    .disabled(!valid || !model.isUnlocked)
                }
            }
        }
        #if os(macOS)
        .frame(width: 460 * textScale)
        #endif
    }
}

// MARK: - "Belege & Postbox" view (center column)

struct DocumentsScopePicker: View {
    var compact = false
    @Environment(AppModel.self) private var model

    var body: some View {
        @Bindable var model = model
        #if os(iOS)
        MobileScopePicker(title: "Dokumente", values: DocumentsScope.allCases, selection: $model.documentsScope) { scope in
            Text(compact && scope == .all ? String(localized: "Alle") : scope.title)
                .accessibilityLabel(scope.title)
        }
        #else
        Picker("Dokumente", selection: $model.documentsScope) {
            ForEach(DocumentsScope.allCases) { scope in
                Text(compact && scope == .all ? String(localized: "Alle") : scope.title)
                    .accessibilityLabel(scope.title).tag(scope)
            }
        }
        .modifier(ToolbarPickerStyle())
        .labelsHidden()
        .fixedSize()
        .help("Alle Dokumente, eigene Belege oder Bankdokumente anzeigen")
        #endif
    }
}

#if os(macOS)
/// The bank's web mailbox takes precedence over FinTS. Resolve it once per login,
/// off the main thread, before enabling an action for that login (#3137).
private struct DocumentImportButtons<ImportButton: View>: View {
    @Environment(AppModel.self) private var model
    let accounts: [Account]
    let importButton: ImportButton
    @State private var routes: [Int64: AppModel.StatementRoute] = [:]
    @State private var browser: BankConnection?

    var body: some View {
        let ids = Set(accounts.filter { $0.connector == .finTsGeneric }.compactMap(\.connectionId))
        let fetch = fetchButton.fixedSize()
            .disabled(model.syncingConnectionID != nil || model.advanziaWorkflow != nil)
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { importButton; fetch }
            VStack(alignment: .leading, spacing: 8) { importButton; fetch }
        }
        .task(id: ids) {
            let result = await model.statementRoutes(for: ids)
            guard !Task.isCancelled else { return }
            routes = result
        }
        .capturableSheet(item: $browser) { login in
            if case let .postbox(url) = routes[login.id] {
                PostboxDownloadSheet(connectionID: login.id, url: url)
            }
        }
    }

    @ViewBuilder private var fetchButton: some View {
        if model.documentsAccountFilter != nil, let account = accounts.first {
            action(account, inMenu: false)
        } else {
            Menu {
                ForEach(accounts) { account in action(account, inMenu: true) }
            } label: {
                Label("Kontoauszüge abrufen", systemImage: "arrow.down.doc")
            }
        }
    }

    @ViewBuilder private func action(_ account: Account, inMenu: Bool) -> some View {
        if let id = account.connectionId {
            let route: AppModel.StatementRoute? = account.connector == .finTsGeneric ? routes[id] : .sync
            let title = Group {
                if inMenu {
                    Text(model.accountLabel(account)).sensitive()
                } else if case .postbox = route {
                    Label("Aus dem Postfach abrufen", systemImage: "arrow.down.doc")
                } else {
                    Label("Kontoauszüge abrufen", systemImage: "arrow.down.doc")
                }
            }
            if case .postbox = route {
                Button { browser = model.connections.first { $0.id == id } } label: { title }
            } else {
                StatementFetchAction(account: account, didStart: {}) { title }
                    .disabled(route == nil)
            }
        }
    }
}
#endif

/// The view state of `DocumentsView` on iPhone/iPad, kept in `AppModel` so it outlives the view.
@Observable
final class DocumentsUIState {
    var search = ""
    var unlinkedOnly = false
    var unseenOnly = false
    var typeFilter: String?
    var yearFilter: Int?
    var selected: Set<Int64> = []
    var previewDoc: DocumentInfo?

    func reset() {
        search = ""; unlinkedOnly = false; unseenOnly = false
        typeFilter = nil; yearFilter = nil; selected = []; previewDoc = nil
    }
}

#if os(iOS)
/// Like `@State`, but stored in `AppModel.documentsUI` (the default value lives in `DocumentsUIState`).
@propertyWrapper
struct DocumentsField<Value>: DynamicProperty {
    @Environment(AppModel.self) private var model
    private let keyPath: ReferenceWritableKeyPath<DocumentsUIState, Value>

    init(wrappedValue: Value, _ keyPath: ReferenceWritableKeyPath<DocumentsUIState, Value>) {
        self.keyPath = keyPath
    }

    var wrappedValue: Value {
        get { model.documentsUI[keyPath: keyPath] }
        nonmutating set { model.documentsUI[keyPath: keyPath] = newValue }
    }

    var projectedValue: Binding<Value> {
        Binding(get: { wrappedValue }, set: { wrappedValue = $0 })
    }
}
#else
/// macOS: plain `@State`, the view state is lost when the section closes.
@propertyWrapper
struct DocumentsField<Value>: DynamicProperty {
    @State private var value: Value

    init(wrappedValue: Value, _ keyPath: ReferenceWritableKeyPath<DocumentsUIState, Value>) { _value = State(initialValue: wrappedValue) }

    var wrappedValue: Value {
        get { value }
        nonmutating set { value = newValue }
    }

    var projectedValue: Binding<Value> { $value }
}
#endif

/// „Belege & Postbox“: documents, not bookings. Layout, filters, read status, export and the rules for
/// changing this view (no booking inspector here, nothing assigned in the view): `docs/BELEGE_UND_POSTBOX_UI.md`.
struct DocumentsView: View {
    @Environment(\.reportRedaction) private var redaction
    @Environment(AppModel.self) private var model
    @DocumentsField(\.search) private var search = ""
    @DocumentsField(\.unlinkedOnly) private var unlinkedOnly = false
    @DocumentsField(\.unseenOnly) private var unseenOnly = false
    /// Document type (`DocumentFilters.types`) and calendar year of the document date; nil = all.
    @DocumentsField(\.typeFilter) private var typeFilter: String? = nil
    @DocumentsField(\.yearFilter) private var yearFilter: Int? = nil
    /// The documents the export was started for (nil: all); the iOS folder dialog answers later.
    @State private var exportIDs: [Int64]?
    /// Several documents: no preview, only delete, unlink and move to an account (#1968).
    @DocumentsField(\.selected) private var selected: Set<Int64> = []
    @State private var importing = false
    @State private var exporting = false
    @State private var targeted = false
    @State private var docsToDelete: [DocumentInfo] = []
    @DocumentsField(\.previewDoc) private var previewDoc: DocumentInfo? = nil
    @AppStorage(PrivacyMode.enabledKey) private var privacyMode = false

    /// Privacy mode or a locked vault: no decrypted copy leaves the app (Finder, pasteboard).
    private var fileActionsOff: Bool { privacyMode || !model.isUnlocked }
    #if os(macOS)
    /// The list has the focus: only then macOS draws its selection in the accent colour (`DocumentRow`).
    @FocusState private var listFocused: Bool
    #endif
    /// (demo) `--pick` selects a document once per launch, not on every return to the view
    @MainActor private static var pickedDemoDocument = false
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    private var isCompact: Bool { horizontalSizeClass == .compact }
    #else
    private var isCompact: Bool { false }
    #endif

    /// iPad: the preview pane appears with a selection, without one the list gets the width.
    /// The Mac keeps its fixed two-pane layout.
    static func showsPreviewPane(hasSelection: Bool) -> Bool {
        #if os(iOS)
        hasSelection
        #else
        true
        #endif
    }

    var body: some View {
        @Bindable var model = model
        let found = model.allDocuments(search: search, unlinkedOnly: unlinkedOnly, accountId: model.documentsAccountFilter, connectionId: model.documentsConnectionFilter, scope: model.documentsScope)
        let docs = DocumentFilters.apply(found, type: typeFilter, year: yearFilter, unseenOnly: unseenOnly, keeping: selected.union(previewDoc.map { [$0.id] } ?? []))
        let choices = typeAndYearChoices(found)
        let showsPreviewPane = Self.showsPreviewPane(hasSelection: !selected.isEmpty)
        VStack(spacing: 0) {
        PlainViewBand(title: Text(model.documentsScope.heading), value: Text("\(docs.count)"), caption: Text("Dokumente"))
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 12) {
                if !isCompact { header(docs, found: found.count, choices) }
                List(selection: $selected) {
                    // iPhone: scrolls away with the list, which otherwise has hardly any room (#1526)
                    if isCompact {
                        Group {
                            header(docs, found: found.count, choices)
                            if docs.isEmpty { emptyState }
                        }
                        .buttonStyle(.borderless) // in one row iOS otherwise fires all its buttons on a tap
                        .listRowInsets(EdgeInsets(top: 0, leading: 0, bottom: 12, trailing: 2))
                        .listRowSeparator(.hidden)
                        .listRowBackground(Theme.canvas)
                        .selectionDisabled()
                    }
                    ForEach(Array(docs.enumerated()), id: \.element.id) { index, d in
                        DocumentRow(doc: d, account: accountText(d), focusedSelection: selected.contains(d.id) && listHasFocus,
                                    showsUnlinked: unlinkedOnly)
                            .tag(d.id)
                            .contentShape(Rectangle())
                            #if os(iOS)
                            // the system's solid accent fill leaves the row's own colours unreadable:
                            // the soft fill of the booking list instead
                            .listRowBackground(selected.contains(d.id) ? Theme.selection : nil)
                            #else
                            // tints instead of the system's lines; a selected row keeps the system's highlight
                            .listRowSeparator(.hidden)
                            .listRowBackground(selected.contains(d.id) ? nil : Color.clear.listRowGround(index))
                            #endif
                    }
                }
                // the clicked row, or the whole selection when the click is inside it
                .contextMenu(forSelectionType: Int64.self) { ids in documentMenu(docs.filter { ids.contains($0.id) }) }
                .listStyle(.inset)
                #if os(macOS)
                .focused($listFocused)
                // the system's list colour would show above and below the tinted rows
                .scrollContentBackground(.hidden).background(Theme.row)
                #endif
                // Don't put a tap gesture on the rows: it swallows the click
                // before List selection sees it, leaving only the row padding
                // clickable (GitHub #174). On compact iOS, turn the selection
                // into the preview sheet instead and clear it so the same
                // document can be opened again.
                .onChange(of: selected) { _, ids in
                    guard ids.count == 1, let id = ids.first, let d = docs.first(where: { $0.id == id }) else { return }
                    // opened = read
                    if !d.seen { model.markDocumentsSeen([id], seen: true) }
                    guard isCompact else { return }
                    previewDoc = d
                    selected = []
                }
                .overlay {
                    if docs.isEmpty && !isCompact { emptyState }
                }
                // (demo) `--pick <text>`: the document whose title contains it starts selected (screenshots)
                .task {
                    guard model.options.demoSeed, !Self.pickedDemoDocument, let q = model.options.pickBooking else { return }
                    Self.pickedDemoDocument = true
                    selected = Set(docs.first { $0.title.lowercased().contains(q) }.map { [$0.id] } ?? [])
                }
                .onChange(of: docs.map(\.id)) { _, ids in
                    selected.formIntersection(ids)
                    if let previewDoc, !ids.contains(previewDoc.id) { self.previewDoc = nil }
                }
            }
            .padding(.horizontal, ViewLayout.sectionInset)
            .padding(.vertical, isCompact ? 12 : 18)
            .frame(minWidth: 0, maxWidth: isCompact || !showsPreviewPane ? .infinity : 520, alignment: .leading)
            if !isCompact && showsPreviewPane {
            Divider()
            Group {
                if selected.count == 1, let id = selected.first, let d = docs.first(where: { $0.id == id }), let data = model.documentData(d) {
                    DocumentPreview(doc: d, data: data)
                } else if selected.count == 1, let d = docs.first(where: { selected.contains($0.id) }), model.linkURL(d) != nil {
                    LinkedDocumentView(doc: d)
                } else if selected.count > 1 {
                    ContentUnavailableView("\(selected.count) Dokumente ausgewählt", systemImage: "doc.on.doc", description: Text("Die Vorschau zeigt ein einzelnes Dokument."))
                } else {
                    ContentUnavailableView("Dokument auswählen", systemImage: "doc.richtext", description: Text("Ein Dokument aus der Liste auswählen, um die Vorschau zu öffnen."))
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Theme.canvas)
            }
        }
        .animation(Motion.animation(.snappy(duration: 0.25)), value: showsPreviewPane)
        }
        .background(Theme.canvas)
        .capturableSheet(item: $previewDoc) { d in
            NavigationStack {
                Group {
                    if let data = model.documentData(d) { DocumentPreview(doc: d, data: data) }
                    else if model.linkURL(d) != nil { LinkedDocumentView(doc: d) }
                    else { ContentUnavailableView("Beleg nicht verfügbar", systemImage: "doc") }
                }
                .navigationTitle(redaction.masking(d.title))
                #if os(iOS)
                .navigationBarTitleDisplayMode(.inline)
                #endif
                .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Fertig") { previewDoc = nil } } }
            }
        }
        .overlay {
            if targeted {
                RoundedRectangle(cornerRadius: 14).strokeBorder(Theme.accent, style: StrokeStyle(lineWidth: 2, dash: [6, 4])).padding(8)
            }
        }
        .dropDestination(for: URL.self) { urls, _ in
            // a dropped receipt is stored as read: no filter may hide it
            unseenOnly = false
            typeFilter = nil
            yearFilter = nil
            return model.dropAnywhere(urls, account: model.documentsAccountFilter)
        } isTargeted: { targeted = $0 }
        .fileImporter(isPresented: $exporting, allowedContentTypes: [.folder]) { result in
            if case .success(let url) = result { model.exportAllDocuments(to: url, ids: exportIDs, subfolder: exportSubfolder) }
        }
        // Beside the export's importer, not inside its view: on the button, iOS never presented it
        // (and the button scrolls away with the header).
        .background {
            Color.clear
                .fileImporter(isPresented: $importing, allowedContentTypes: [.pdf, .png, .jpeg, .heic], allowsMultipleSelection: true) { result in
                    switch result {
                    case .success(let urls):
                        guard !urls.isEmpty else { return }
                        // An unmatched upload stays on the chosen account (#1967), else it has
                        // none. Make it visible even when the dialog was opened from Postbox.
                        let account = model.documentsAccountFilter
                        model.documentsScope = .receipts
                        if account == nil || account == AppModel.documentsWithoutAccount {
                            model.documentsAccountFilter = nil
                            model.documentsConnectionFilter = nil
                        }
                        search = ""
                        unlinkedOnly = false
                        // a new receipt is stored as read, with today's type and year: no filter may hide it
                        unseenOnly = false
                        typeFilter = nil
                        yearFilter = nil
                        model.dropAnywhere(urls, account: account)
                    case .failure(let error):
                        guard (error as NSError).code != NSUserCancelledError else { return }
                        model.showError(String(localized: "Beleg konnte nicht importiert werden"), error.localizedDescription)
                    }
                }
        }
        .confirmationDialog(docsToDelete.count == 1 ? LocalizedStringKey("Beleg löschen?") : LocalizedStringKey("\(docsToDelete.count) Belege löschen?"),
                            isPresented: Binding(get: { !docsToDelete.isEmpty }, set: { if !$0 { docsToDelete = [] } }),
                            presenting: docsToDelete) { list in
            Button("Löschen", role: .destructive) {
                // bound to the vault open now: the IDs were confirmed for it, not for one opened meanwhile
                let pin = model.pinVault()
                Task { await model.deleteDocuments(list.map(\.id), in: pin) }
            }
            Button("Abbrechen", role: .cancel) {}
        } message: { list in
            if list.count == 1, let d = list.first {
                Text("„\(d.title)“ wird unwiderruflich gelöscht.")
            } else {
                Text("\(list.count) Belege werden unwiderruflich gelöscht.")
            }
        }
        #if os(iOS)
        .navigationTitle("")
        #endif
        // System search field in the toolbar, like the booking list: ⌘F, clear
        // button and Esc come with it.
        #if os(iOS)
        .mobileToolbarSearch(text: $search, prompt: "Belege durchsuchen")
        #else
        .searchable(text: $search, placement: .toolbar, prompt: "Belege durchsuchen")
        #endif
        // The account filter is only set on purpose ("Belege anzeigen" on an account);
        // opening the section later starts at "Alle Konten" again (#670).
        .onDisappear {
            #if os(iOS)
            // A rotation rebuilds the view under a new parent: only leaving the section starts over.
            guard model.mainColumn != .documents else { return }
            model.documentsUI.reset()
            #endif
            model.documentsAccountFilter = nil
            model.documentsConnectionFilter = nil
        }
    }

    /// Context menu of the clicked document or of the selection. With several documents only delete,
    /// unlink and move to an account work; the rest stays visible but off (#1968).
    @ViewBuilder
    private func documentMenu(_ chosen: [DocumentInfo]) -> some View {
        if !chosen.isEmpty {
            let single = chosen.count == 1 ? chosen.first : nil
            let linked = chosen.filter { $0.bookingId != nil }.map(\.id)
            let ids = chosen.map(\.id)
            let link = single.flatMap { model.linkURL($0) } != nil
            Button(link ? "Im Browser öffnen" : "Vorschau") { if let single { model.quickLook(single) } }
                .disabled(single == nil)
            Button(single?.seen == false ? "Als gelesen markieren" : "Als ungelesen markieren") {
                if let single { model.markDocumentsSeen([single.id], seen: !single.seen) }
            }
            .disabled(single == nil)
            if link {
                Button("Link kopieren") { if let single { model.copyLink(single) } }
                    .disabled(fileActionsOff)
            } else {
                #if os(macOS)
                Button("Im Finder anzeigen") { if let single { model.showInFinder(single) } }
                    .disabled(single == nil || fileActionsOff)
                Button("Pfad kopieren") { if let single { model.copyDocumentPath(single) } }
                    .disabled(single == nil || fileActionsOff)
                #endif
            }
            Button("Zuordnung aufheben") { Task { await model.unlinkDocuments(linked) } }
                .disabled(linked.isEmpty)
            Menu("Konto zuordnen") {
                Button("Ohne Konto") { Task { await model.setDocumentsAccount(ids, nil) } }
                    .disabled(chosen.allSatisfy { $0.accountId == nil })
                ForEach(model.accountMenuSections) { section in
                    Section(section.title) {
                        ForEach(section.accounts) { a in
                            Button(a.name) { Task { await model.setDocumentsAccount(ids, a.id) } }
                                .disabled(chosen.allSatisfy { $0.accountId == a.id })
                        }
                    }
                }
            }
            Divider()
            Button(single == nil ? LocalizedStringKey("\(chosen.count) Belege löschen …") : LocalizedStringKey("Beleg löschen …"),
                   role: .destructive) { docsToDelete = chosen }
        }
    }

    /// Heading, filters, actions and the number of documents.
    private func header(_ docs: [DocumentInfo], found: Int, _ choices: TypeAndYearChoices) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            #if os(iOS)
            DocumentsScopePicker(compact: isCompact)
            Text(model.documentsScope.description)
                .appFont(.caption).foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true)
            #endif
            VStack(alignment: .leading, spacing: 10) {
                if isCompact {
                    VStack(alignment: .leading, spacing: 8) {
                        Group {
                            connectionPicker
                            accountPicker
                        }
                        .labelsHidden()
                        if choices.showsType || choices.showsYear {
                            let pickers = Group {
                                if choices.showsType { typePicker(choices.types).fixedSize() }
                                if choices.showsYear { yearPicker(choices.years).fixedSize() }
                            }
                            ViewThatFits(in: .horizontal) {
                                HStack(spacing: 12) { pickers }
                                VStack(alignment: .leading, spacing: 8) { pickers }
                            }
                            .labelsHidden()
                        }
                        unseenToggle
                        unlinkedToggle
                    }
                } else {
                    filterRows(choices)
                }
                documentsOffHint
                if isCompact {
                    // iPhone: only the main action in the row, the export goes into the menu
                    HStack(spacing: 8) {
                        importButton
                        Spacer(minLength: 12)
                        moreMenu(docs, withExport: true)
                    }
                } else {
                    #if os(macOS)
                    let accounts = model.documentStatementAccounts
                    if !accounts.isEmpty {
                        DocumentImportButtons(accounts: accounts, importButton: importButton)
                            .id(model.vaultRevision)
                        HStack(spacing: 8) {
                            exportButton(docs)
                            moreMenu(docs)
                        }
                    } else {
                        regularActions(docs)
                    }
                    #else
                    regularActions(docs)
                    #endif
                }
                if docs.count != found {
                    Text("\(docs.count) von \(found) Dokumenten")
                        .appFont(.caption).foregroundStyle(Theme.secondary)
                }
            }
        }
    }

    private func regularActions(_ docs: [DocumentInfo]) -> some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                importButton
                Spacer(minLength: 12)
                exportButton(docs)
                moreMenu(docs)
            }
            VStack(alignment: .leading, spacing: 8) {
                importButton
                HStack(spacing: 8) {
                    exportButton(docs)
                    moreMenu(docs)
                }
            }
        }
    }

    @ViewBuilder private var emptyState: some View {
        if !isFiltered {
            ContentUnavailableView("Keine Belege", systemImage: "doc.on.doc", description: Text("Belege kommen beim Abruf (Trade Republic, comdirect-Postbox, FinTS-Kontoauszug) oder per Drag & Drop."))
        } else {
            ContentUnavailableView {
                Label("Keine passenden Dokumente", systemImage: "doc.on.doc")
            } description: {
                Text("Für diese Auswahl wurden keine Dokumente gefunden.")
            } actions: {
                Button("Alle Dokumente anzeigen") { showAllDocuments() }
            }
        }
    }

    private var importButton: some View {
        Button { importing = true } label: {
            Label("Beleg hinzufügen …", systemImage: "plus.circle")
                .lineLimit(isCompact ? nil : 1).fixedSize(horizontal: !isCompact, vertical: true)
        }
        .help("PDFs oder Fotos auswählen und einem passenden Umsatz zuordnen")
    }

    /// Without a filter: the whole collection. With one (account, type, year, search, "ohne Umsatz"):
    /// exactly the documents on screen, named by their number.
    /// The account's name while the list is narrowed to one account: the export puts its files there.
    private var exportSubfolder: String? {
        model.documentsAccountFilter.flatMap { model.accountsByID[$0]?.name }
    }

    private var listHasFocus: Bool {
        #if os(macOS)
        listFocused
        #else
        false
        #endif
    }

    /// Any filter, scope or search narrows the list.
    private var isFiltered: Bool {
        model.documentsAccountFilter != nil || model.documentsConnectionFilter != nil || model.documentsScope != .all || !search.isEmpty
            || unlinkedOnly || unseenOnly || typeFilter != nil || yearFilter != nil
    }

    private func showAllDocuments() {
        model.documentsScope = .all
        model.documentsAccountFilter = nil
        model.documentsConnectionFilter = nil
        unlinkedOnly = false
        unseenOnly = false
        typeFilter = nil
        yearFilter = nil
        search = ""
    }

    private func startExport(_ docs: [DocumentInfo]) {
        exportIDs = isFiltered ? docs.map(\.id) : nil
        chooseExportFolder(model: model, fallback: $exporting, ids: exportIDs, subfolder: exportSubfolder)
    }

    private func exportTitle(_ docs: [DocumentInfo]) -> String {
        isFiltered ? String(localized: "\(docs.count) exportieren …") : String(localized: "Alle exportieren …")
    }

    private func exportButton(_ docs: [DocumentInfo]) -> some View {
        let filtered = isFiltered
        return Button {
            startExport(docs)
        } label: {
            Label(exportTitle(docs), systemImage: "square.and.arrow.up")
                .lineLimit(isCompact ? nil : 1).fixedSize(horizontal: !isCompact, vertical: true)
        }
        .disabled(filtered && docs.isEmpty)
        .help(filtered ? String(localized: "Nur die Dokumente exportieren, die gerade in der Liste stehen")
                       : String(localized: "Die gesamte Dokumentensammlung exportieren"))
    }

    /// Less frequent list actions, next to the export (#1543).
    private func moreMenu(_ docs: [DocumentInfo], withExport: Bool = false) -> some View {
        let unread = docs.filter { !$0.seen }.map(\.id)
        return Menu {
            if withExport {
                Button(exportTitle(docs), systemImage: "square.and.arrow.up") { startExport(docs) }
                    .disabled(isFiltered && docs.isEmpty)
                Divider()
            }
            Button("Alle als gelesen markieren") { model.markDocumentsSeen(unread, seen: true) }
                .disabled(unread.isEmpty)
                .help("Markiert die Dokumente, die gerade in der Liste stehen, als gelesen")
            Button("Alle Dokumente anzeigen") { showAllDocuments() }
                .disabled(!isFiltered)
        } label: { Label("Aktionen", systemImage: "ellipsis.circle").labelStyle(.iconOnly) }
            .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
            .help("Aktionen")
    }

    /// The account of a document; with its owner when another account has the same name.
    private func accountText(_ d: DocumentInfo) -> String {
        if let id = d.accountId, let account = model.accountsByID[id] { return model.accountLabel(account) }
        return d.accountName.isEmpty ? String(localized: "Ohne Konto") : d.accountName
    }

    /// Retrieval switched off for a connection in view: otherwise nobody knows why nothing new arrives.
    @ViewBuilder private var documentsOffHint: some View {
        let off = model.connectionsWithDocumentsOff(accountFilter: model.documentsAccountFilter, connectionFilter: model.documentsConnectionFilter)
        if !off.isEmpty {
            VStack(alignment: .leading, spacing: 4) {
                Label {
                    Text("Dokumentenabruf ausgeschaltet für: \(off.map(\.displayName).joined(separator: ", ")). Neue Dokumente kommen erst wieder, wenn er eingeschaltet ist.")
                        .sensitive()
                } icon: {
                    Image(systemName: "info.circle")
                }
                .appFont(.caption).foregroundStyle(Theme.secondary)
                Button("Einstellungen › Banken öffnen") { model.openSettings(.banks) }
                    .buttonStyle(.plain).appFont(.caption).foregroundStyle(Theme.accent)
                    .help("Beim Zugang „Dokumente abrufen“ einschalten")
            }
        }
    }

    /// Mac and iPad: a label column (trailing) next to the controls, as in a macOS form, so every pop-up
    /// starts at the same edge and fills the rest of the width; labels sit on the baseline of the pop-up's
    /// text, which keeps the system size while the labels scale with the text size (#1543).
    private func filterRows(_ choices: TypeAndYearChoices) -> some View {
        let labels: [LocalizedStringKey] = (showsConnectionPicker ? ["Bankzugang"] : []) + ["Konto"]
            + (choices.showsType ? ["Typ"] : []) + (choices.showsYear ? ["Jahr"] : [])
        return VStack(alignment: .leading, spacing: 8) {
            if showsConnectionPicker {
                filterRow("Bankzugang", column: labels) { connectionPicker.labelsHidden() }
            }
            filterRow("Konto", column: labels, enabled: model.documentsConnectionFilter != AppModel.documentsWithoutAccount) {
                accountPicker.labelsHidden()
            }
            if choices.showsType {
                filterRow("Typ", column: labels) {
                    typePicker(choices.types).labelsHidden().frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            if choices.showsYear {
                filterRow("Jahr", column: labels) {
                    yearPicker(choices.years).labelsHidden().frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            filterRow(nil, column: labels) {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 16) {
                        unseenToggle
                        unlinkedToggle
                    }
                    // stacked: a long title wraps instead of running out of the column
                    VStack(alignment: .leading, spacing: 6) {
                        Toggle("Nur ungelesene", isOn: $unseenOnly).documentFilterToggle(wraps: true)
                        Toggle("Nur ohne zugeordneten Umsatz", isOn: $unlinkedOnly).documentFilterToggle(wraps: true)
                    }
                }
            }
        }
    }

    /// One filter row. The label cell holds every label of the column, hidden, so each cell is as wide as
    /// the widest one (text size, language) without measuring. VoiceOver reads the picker's own label.
    private func filterRow(_ label: LocalizedStringKey?, column: [LocalizedStringKey], enabled: Bool = true,
                           @ViewBuilder control: () -> some View) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            ZStack(alignment: .trailing) {
                ForEach(column.indices, id: \.self) { Text(column[$0]).hidden() }
                if let label {
                    // dimmed like the label of a disabled control in a macOS form
                    Text(label).foregroundStyle(enabled ? AnyShapeStyle(.primary) : AnyShapeStyle(.tertiary))
                }
            }
            .fixedSize()
            .accessibilityHidden(true)
            control()
        }
    }

    /// Type and year pickers: only with a choice, or while their filter is on, so an active filter
    /// never loses its control.
    private func typeAndYearChoices(_ found: [DocumentInfo]) -> TypeAndYearChoices {
        let types = DocumentFilters.types(of: found, active: typeFilter)
        let years = DocumentFilters.years(of: found, active: yearFilter)
        return TypeAndYearChoices(types: types, years: years,
                                  showsType: types.count > 1 || typeFilter != nil,
                                  showsYear: years.count > 1 || yearFilter != nil)
    }

    /// Bank connection filter (#1042). Only with more than one connection (or while one is chosen).
    private var showsConnectionPicker: Bool {
        model.documentsFilterConnections.count > 1 || model.documentsConnectionFilter != nil
    }

    /// "Ohne Konto": documents without an account have no connection and fall out of every other choice.
    @ViewBuilder private var connectionPicker: some View {
        if showsConnectionPicker {
            let selection = Binding<Int64?>(
                get: { model.documentsConnectionFilter },
                set: { model.selectDocumentsConnection($0) })
            Picker("Bankzugang", selection: selection) {
                Text("Alle Bankzugänge").tag(Int64?.none)
                Text("Ohne Konto").tag(Int64?.some(AppModel.documentsWithoutAccount))
                Divider()
                ForEach(model.documentsFilterConnections) { c in
                    Text(c.displayName).tag(Int64?.some(c.id))
                }
            }
            .pickerStyle(.menu)
            .sensitive(model.documentsConnectionFilter == nil || model.documentsConnectionFilter == AppModel.documentsWithoutAccount ? [] : .personal)
            .frame(maxWidth: .infinity, alignment: .leading)
            .help("Dokumente eines Bankzugangs anzeigen")
        }
    }

    private var accountPicker: some View {
        @Bindable var model = model
        return Picker("Konto", selection: $model.documentsAccountFilter) {
            Text("Alle Konten").tag(Int64?.none)
            if model.documentsConnectionFilter == nil {
                Text("Ohne Konto").tag(Int64?.some(AppModel.documentsWithoutAccount))
                Divider()
            }
            ForEach(model.documentsAccountSections) { section in
                Section(section.title) {
                    ForEach(section.accounts) { a in
                        Label(model.accountLabel(a), systemImage: a.sfSymbol).tag(Int64?.some(a.id))
                    }
                }
            }
        }
        .pickerStyle(.menu)
        .disabled(model.documentsConnectionFilter == AppModel.documentsWithoutAccount)
        .sensitive(model.documentsAccountFilter == nil || model.documentsAccountFilter == AppModel.documentsWithoutAccount ? [] : .personal)
        .frame(maxWidth: .infinity, alignment: .leading)
        .help("Dokumente eines Kontos anzeigen")
    }

    private func typePicker(_ types: [String]) -> some View {
        Picker("Typ", selection: $typeFilter) {
            Text("Alle Typen").tag(String?.none)
            ForEach(types, id: \.self) { Text(DocumentFilters.typeTitle($0)).tag(String?.some($0)) }
        }
        .pickerStyle(.menu).help("Nur Dokumente dieses Typs")
    }

    private func yearPicker(_ years: [Int]) -> some View {
        Picker("Jahr", selection: $yearFilter) {
            Text("Alle Jahre").tag(Int?.none)
            ForEach(years, id: \.self) { Text(String($0)).tag(Int?.some($0)) }
        }
        .pickerStyle(.menu).help("Nur Dokumente dieses Kalenderjahres")
    }

    private var unseenToggle: some View {
        Toggle("Nur ungelesene", isOn: $unseenOnly).documentFilterToggle(wraps: isCompact)
    }

    private var unlinkedToggle: some View {
        Toggle("Nur ohne zugeordneten Umsatz", isOn: $unlinkedOnly).documentFilterToggle(wraps: isCompact)
    }

}

private extension View {
    /// A list filter, not a setting: a checkbox on the Mac (HIG › Toggles: switches are for settings that
    /// need emphasis), a switch on iOS, which has no checkbox.
    func documentFilterToggle(wraps: Bool) -> some View {
        #if os(macOS)
        toggleStyle(.checkbox)
            .fixedSize(horizontal: false, vertical: true)
        #else
        toggleStyle(.switch).controlSize(.small)
            .lineLimit(wraps ? nil : 1).fixedSize(horizontal: !wraps, vertical: true)
            // on the iPhone the row is only as high as its text, and two switches then touch
            .frame(minHeight: 31)
        #endif
    }
}

/// Type and year pickers of the document list and what they offer (`DocumentsView.typeAndYearChoices`).
private struct TypeAndYearChoices {
    let types: [String]
    let years: [Int]
    let showsType: Bool
    let showsYear: Bool
}

/// One row of the document list; rules in `docs/BELEGE_UND_POSTBOX_UI.md` (Zeile, Farben in der Zeile).
/// On the accent-coloured highlight (selected row of the focused list) it draws with the hierarchical
/// styles, which the system lightens there; the theme colours would stay dark and the accent-coloured
/// symbol would vanish (#1543). The grey highlight of an unfocused list keeps the theme colours.
private struct DocumentRow: View {
    #if os(macOS)
    @Environment(\.controlActiveState) private var controlActiveState
    #elseif os(iOS)
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    #endif
    let doc: DocumentInfo
    let account: String
    /// Selected in the list that has the focus (macOS).
    let focusedSelection: Bool
    /// "Nur ohne zugeordneten Umsatz" is on: bank documents say why they are listed, too.
    let showsUnlinked: Bool

    /// macOS draws the selection in the accent colour while the list has the focus in the key window and
    /// leaves `backgroundProminence` unset there. iOS draws the soft `Theme.selection` fill instead.
    private var onAccentHighlight: Bool {
        #if os(macOS)
        focusedSelection && controlActiveState == .key
        #else
        false
        #endif
    }

    private func tint(_ normal: some ShapeStyle, highlighted: some ShapeStyle = .primary) -> AnyShapeStyle {
        onAccentHighlight ? AnyShapeStyle(highlighted) : AnyShapeStyle(normal)
    }

    private var stacksDate: Bool {
        #if os(iOS)
        horizontalSizeClass == .compact && dynamicTypeSize.isAccessibilitySize
        #else
        false
        #endif
    }

    var body: some View {
        let secondary = tint(Theme.secondary, highlighted: .secondary)
        let date = Text(DateText.medium(doc.docDate)).appFont(.caption, monospacedDigit: true).foregroundStyle(secondary)
        HStack(alignment: stacksDate ? .top : .center, spacing: 10) {
            Image(systemName: docSymbol(doc)).foregroundStyle(tint(Theme.accent))
                .frame(width: stacksDate ? nil : 22)
                .overlay(alignment: .topLeading) {
                    if !doc.seen {
                        Circle().fill(tint(Color.blue)).frame(width: 8, height: 8).offset(x: -4, y: -3)
                            .accessibilityLabel(Text("Ungelesen"))
                    }
                }
            VStack(alignment: .leading, spacing: 2) {
                Text(doc.title).fontWeight(doc.seen ? .medium : .bold).lineLimit(stacksDate ? nil : 2)
                    .frame(maxWidth: .infinity, alignment: .leading).sensitive()
                    #if os(iOS)
                    .foregroundStyle(Theme.text) // iOS turns the primary style of a selected row white
                    #endif
                Text("\(doc.originTitle) · \(account)")
                    .appFont(.caption).foregroundStyle(secondary).lineLimit(1).sensitive()
                if stacksDate { date }
                if !doc.bookingLabel.isEmpty {
                    Text(doc.bookingLabel)
                        .appFont(.caption).foregroundStyle(secondary).lineLimit(1)
                        .sensitive([.personal, .amounts]) // "merchant · amount"
                } else if !doc.isBankDocument {
                    // an own receipt waits for its booking; most bank documents never get one
                    Text("Ohne zugeordneten Umsatz")
                        .appFont(.caption).foregroundStyle(tint(Theme.warning)).lineLimit(1)
                } else if showsUnlinked {
                    Text("Ohne zugeordneten Umsatz")
                        .appFont(.caption).foregroundStyle(secondary).lineLimit(1)
                }
            }
            .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
            .multilineTextAlignment(.leading)
            if !stacksDate { date }
        }
    }
}

extension View {
    /// Ordner wählen für „Alle Belege exportieren …“. macOS: a save-style
    /// panel whose button says „Exportieren“ (a file importer would say
    /// „Öffnen“ for an export) and that can create a new folder.
    @MainActor
    func chooseExportFolder(model: AppModel, fallback: Binding<Bool>, ids: [Int64]? = nil, subfolder: String? = nil) {
        #if os(macOS)
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.allowsMultipleSelection = false
        panel.message = String(localized: "Ordner für die exportierten Belege wählen")
        panel.prompt = String(localized: "Exportieren")
        if panel.runModal() == .OK, let url = panel.url { model.exportAllDocuments(to: url, ids: ids, subfolder: subfolder) }
        #else
        fallback.wrappedValue = true
        #endif
    }
}

/// Type and year filter of the document list (client side: the list is already in memory).
enum DocumentFilters {
    /// Known types in reading order; others follow alphabetically.
    private static let order = ["abrechnung", "steuer", "kontoauszug", "postbox", "beleg"]

    /// The types to offer: those of `docs`, plus the one being filtered by (`active`), even when the
    /// documents found now have none of it: a picker needs an item for its selection (#1543).
    static func types(of docs: [DocumentInfo], active: String? = nil) -> [String] {
        var present = Set(docs.map(\.docType).filter { !$0.isEmpty })
        if let active, !active.isEmpty { present.insert(active) }
        return order.filter(present.contains) + present.subtracting(order).sorted()
    }

    /// The years to offer, newest first: those of `docs`, plus the one being filtered by (`active`).
    static func years(of docs: [DocumentInfo], active: Int? = nil) -> [Int] {
        var present = Set(docs.compactMap { Int($0.docDate.prefix(4)) })
        if let active { present.insert(active) }
        return present.sorted(by: >)
    }

    static func typeTitle(_ type: String) -> String {
        switch type {
        case "abrechnung": String(localized: "Abrechnung")
        case "steuer": String(localized: "Steuer")
        case "kontoauszug": String(localized: "Kontoauszug")
        case "postbox": String(localized: "Postbox")
        case "beleg": String(localized: "Beleg")
        default: type
        }
    }

    /// `unseenOnly`: only unread ones, plus those in `keeping` (a selected document must not vanish
    /// from the list the moment it is read).
    static func apply(_ docs: [DocumentInfo], type: String?, year: Int?, unseenOnly: Bool = false,
                      keeping: Set<Int64> = []) -> [DocumentInfo] {
        docs.filter { d in
            (type == nil || d.docType == type) && (year == nil || d.docDate.hasPrefix("\(year!)-"))
                && (!unseenOnly || !d.seen || keeping.contains(d.id))
        }
    }
}
