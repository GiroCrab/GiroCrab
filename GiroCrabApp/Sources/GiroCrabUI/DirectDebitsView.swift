import SwiftUI
import UniformTypeIdentifiers
import GiroCrabCore

/// „Lastschrifteinzug“ (GitHub #143): mandates of a creditor account, the creditor
/// ID and the preparation of a collection (`pain.008` files).
struct DirectDebitsView: View {
    @Environment(AppModel.self) private var model
    @FocusState private var listFocused: Bool
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var creditorText = ""
    /// `creditorText` holds the saved creditor ID of the shown account (not yet the initial `""`).
    @State private var creditorLoaded = false
    @State private var showImporter = false
    @State private var deleting: Mandate?

    private struct ReloadKey: Equatable {
        let account: Int64?
        let version: Int
    }

    /// „Speichern“ next to the creditor ID: active only once the saved ID is loaded into the field
    /// and the text differs from it (#2630).
    nonisolated static func canSaveCreditor(text: String, saved: String, loaded: Bool) -> Bool {
        loaded && text.trimmingCharacters(in: .whitespaces) != saved
    }

    /// Field text after a reload: what the user typed while it ran stays (and can be saved),
    /// otherwise the saved ID of the account (#2630).
    nonisolated static func creditorTextAfterReload(current: String, atStart: String, saved: String) -> String {
        current == atStart ? saved : current
    }

    var body: some View {
        @Bindable var model = model
        VStack(alignment: .leading, spacing: 12) {
            if model.debitAccounts.isEmpty {
                overview
                ContentUnavailableView(
                    "Kein Konto zum Einziehen",
                    systemImage: "building.columns",
                    description: Text("Lastschriften ziehst du von einem Girokonto mit IBAN ein."))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if model.mandates.isEmpty {
                // the explanation in the middle of the free space; where there is not enough (small iPhone, large text)
                // the page scrolls
                GeometryReader { page in
                    ScrollView {
                        VStack(alignment: .leading, spacing: 12) {
                            AmpleHeight { overview }
                            emptyMandates.frame(maxWidth: .infinity, maxHeight: .infinity)
                                #if os(iOS)
                                .padding(.bottom, 18) // clear of the tab bar at the end
                                #endif
                        }
                        .frame(minHeight: page.size.height)
                    }
                    .scrollBounceBehavior(.basedOnSize)
                }
            } else {
                if !typeSize.isAccessibilitySize { overview }
                list
            }
        }
        .padding(.top, 16)
        .safeAreaInset(edge: .top, spacing: 0) { band }
        .background(Theme.canvas)
        .task(id: ReloadKey(account: model.effectiveMandateAccount?.id, version: model.mandatesVersion)) {
            creditorLoaded = false
            let textAtStart = creditorText
            // a failed or superseded reload keeps „Speichern“ closed; the next account or
            // version change loads again
            guard await model.reloadMandates(), !Task.isCancelled else { return }
            creditorText = Self.creditorTextAfterReload(current: creditorText, atStart: textAtStart,
                                                        saved: model.creditorID)
            creditorLoaded = true
        }
        // a sync can bring another ID: an untouched field follows, a typed text stays
        .onChange(of: model.creditorID) { old, new in
            creditorText = Self.creditorTextAfterReload(current: creditorText, atStart: old, saved: new)
        }
        .capturableSheet(item: $model.mandateDraft, onDismiss: model.bookingWindowDismissed) { MandateEditorSheet(initial: $0) }
        .capturableSheet(isPresented: $model.showCollectionSheet, onDismiss: model.bookingWindowDismissed) {
            CollectionSheet().interactiveDismissDisabled(model.transferBusy)
        }
        .fileImporter(isPresented: $showImporter, allowedContentTypes: [.commaSeparatedText, .plainText, .text, .xml]) { result in
            if case .success(let url) = result { model.importMandateFile(url) }
        }
        .fileExporter(isPresented: $model.showMandateExport, document: model.mandateExport, contentType: .commaSeparatedText,
                      defaultFilename: "mandate.csv") { _ in }
        .onDrop(of: [.fileURL], isTargeted: nil) { providers in
            guard model.effectiveMandateAccount != nil, let p = providers.first else { return false }
            _ = p.loadObject(ofClass: URL.self) { url, _ in
                guard let url else { return }
                Task { @MainActor in model.importMandateFile(url) }
            }
            return true
        }
        .confirmationDialog("Mandat löschen?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                            presenting: deleting) { m in
            Button("Löschen", role: .destructive) { model.deleteMandate(m) }
        } message: { m in
            Text("Das Mandat „\(m.reference)“ wird entfernt. Bereits eingereichte Einzüge bleiben unverändert.")
        }
    }

    private var band: some View {
        let active = model.mandates.filter(\.active).count
        let inactive = model.mandates.count - active
        return PlainViewBand(title: Text("Lastschrifteinzug"),
                             value: Text("\(active)"),
                             caption: Text("aktive Mandate"),
                             extra: inactive > 0 ? Text("\(inactive) inaktiv") : nil)
    }

    /// A scroll view asks for the ideal height; a menu `Picker` on the iPhone then takes one line for an account name
    /// that it draws on two, over the button below. Offered enough height, it takes both.
    private struct AmpleHeight: Layout {
        private func proposal(_ width: CGFloat?) -> ProposedViewSize { ProposedViewSize(width: width, height: 10_000) }

        func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
            subviews.first?.sizeThatFits(self.proposal(proposal.width)) ?? .zero
        }

        func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
            subviews.first?.place(at: bounds.origin, proposal: self.proposal(bounds.width))
        }
    }

    private var overview: some View {
        VStack(alignment: .leading, spacing: 12) {
            #if os(iOS)
            Text("Mandate verwalten und Einzüge als SEPA-Lastschrift-Datei (pain.008) vorbereiten. Dateien lassen sich hierher ziehen.")
                .appFont(.caption).foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true)
            #endif
            if !model.debitAccounts.isEmpty {
                controls
                if let error = model.mandateError {
                    Label(error, systemImage: "exclamationmark.triangle.fill")
                        .appFont(.callout).foregroundStyle(Theme.negative)
                } else if let note = model.mandateNote {
                    Label(note, systemImage: "checkmark.circle")
                        .appFont(.callout).foregroundStyle(Theme.secondary)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, ViewLayout.controlInset)
    }

    private var emptyMandates: some View {
        ContentUnavailableView {
            Label("Keine Mandate", systemImage: "doc.text")
        } description: {
            Text("Mit dem Lastschrifteinzug lassen sich fällige Beträge von anderen Konten einziehen, etwa Mitgliedsbeiträge oder Mieten. Voraussetzung sind eine Gläubiger-ID und eine Vereinbarung mit der Bank. Abbuchungen vom eigenen Konto stehen in den Umsätzen.")
            Text("Lege ein Mandat an oder importiere eine Mitgliederliste (CSV) oder eine SEPA-Lastschriftdatei.")
        } actions: {
            Button("Mandat hinzufügen") { model.newMandate() }
            Button("Importieren …") { showImporter = true }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    // MARK: controls

    private var controls: some View {
        let creditorLayout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
            : AnyLayout(HStackLayout(spacing: 8))
        return VStack(alignment: .leading, spacing: 10) {
            // One row when it fits; a narrow column (iPhone, half an iPad or an unfolded
            // iPhone Duo next to the detail column) stacks the account and the actions.
            if typeSize.isAccessibilitySize {
                accountPicker
                importButton
                exportButton
                addButton
                collectButton
            } else {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 12) {
                        accountPicker
                        Spacer(minLength: 0)
                        importButton
                        exportButton
                        addButton
                        collectButton
                    }
                    VStack(alignment: .leading, spacing: 10) {
                        // import and export are rare: in a menu next to the account, so the
                        // two main actions below keep their room
                        HStack(spacing: 12) {
                            accountPicker
                            Spacer(minLength: 0)
                            transferMenu
                        }
                        ViewThatFits(in: .horizontal) {
                            HStack(spacing: 12) {
                                addButton
                                Spacer(minLength: 0)
                                collectButton
                            }
                            VStack(alignment: .leading, spacing: 10) {
                                addButton
                                collectButton
                            }
                        }
                    }
                }
            }
            creditorLayout {
                Text("Gläubiger-ID").appFont(.callout).foregroundStyle(Theme.secondary)
                TextField("z. B. DE98ZZZ09999999999", text: $creditorText)
                    .textFieldStyle(.roundedBorder)
                    .appFont(.callout, monospacedDigit: true)
                    .frame(maxWidth: 280)
                    .sensitive()
                    .onSubmit { model.saveCreditorID(creditorText) }
                Button("Speichern") { model.saveCreditorID(creditorText) }
                    .disabled(!Self.canSaveCreditor(text: creditorText, saved: model.creditorID, loaded: creditorLoaded))
                if model.creditorID.isEmpty, !model.suggestedCreditorID.isEmpty, creditorText.isEmpty {
                    Button("„\(model.suggestedCreditorID)“ übernehmen") {
                        creditorText = model.suggestedCreditorID
                        model.saveCreditorID(creditorText)
                    }
                    .sensitive()
                }
                if !typeSize.isAccessibilitySize { Spacer(minLength: 0) }
            }
        }
    }

    private var accountSelection: Binding<Int64?> {
        Binding(
            get: { model.effectiveMandateAccount?.id },
            set: { model.mandateAccountID = $0; model.mandateError = nil; model.mandateNote = nil })
    }

    private var accountOptions: some View {
        ForEach(model.debitAccounts) { account in
            Label(account.name, systemImage: account.sfSymbol).tag(Int64?.some(account.id))
        }
    }

    @ViewBuilder private var accountPicker: some View {
        if typeSize.isAccessibilitySize, let account = model.effectiveMandateAccount {
            Menu {
                Picker("Gläubigerkonto", selection: accountSelection) { accountOptions }
                    .pickerStyle(.inline)
            } label: {
                Label {
                    Text(account.name).fixedSize(horizontal: false, vertical: true)
                } icon: {
                    Image(systemName: account.sfSymbol)
                }
                .appFont(.body)
                .multilineTextAlignment(.leading)
            }
            .sensitive([.personal, .labels])
        } else {
            Picker("Gläubigerkonto", selection: accountSelection) { accountOptions }
                .pickerStyle(.menu)
                .labelsHidden()
                .sensitive([.personal, .labels])
                .frame(minWidth: 150, maxWidth: 260)
        }
    }

    private var importButton: some View {
        Button("Importieren …", systemImage: "square.and.arrow.down") { showImporter = true }
            .help("CSV-Mitgliederliste oder SEPA-Lastschriftdatei (pain.008)")
    }

    private var transferMenu: some View {
        Menu {
            importButton
            exportButton
        } label: { Label("Importieren und Exportieren", systemImage: "ellipsis.circle").labelStyle(.iconOnly) }
            .menuIndicator(.hidden)
            .fixedSize()
    }

    private var exportButton: some View {
        Button("Exportieren …", systemImage: "square.and.arrow.up") { model.exportMandates() }
            .disabled(model.mandates.isEmpty)
    }

    private var addButton: some View {
        Button("Mandat hinzufügen", systemImage: "plus") { model.newMandate() }
    }

    private var collectButton: some View {
        Button("Einzug vorbereiten …", systemImage: "arrow.down.doc") { model.openCollection() }
            .buttonStyle(.borderedProminent)
            .disabled(!model.canOpenCollection || model.creditorID.isEmpty)
            .help(model.creditorID.isEmpty ? "Zuerst die Gläubiger-ID eintragen." : "")
    }

    // MARK: list

    private var list: some View {
        ScrollViewReader { proxy in
            ScrollView {
                if typeSize.isAccessibilitySize { overview.padding(.bottom, 12) }
                LazyVStack(spacing: 0) {
                    header
                    ForEach(Array(model.mandates.enumerated()), id: \.element.id) { index, m in
                        MandateRow(mandate: m, index: index, isLast: index == model.mandates.count - 1, onDelete: { deleting = $0 })
                            .id(m.id)
                    }
                }
                .padding(.horizontal, ViewLayout.listInset)
                .padding(.bottom, 18)
            }
            .focusable(ViewLayout.listsTakeFocus)
            .focusEffectDisabled()
            .focused($listFocused)
            .onKeyPress(.downArrow) { model.moveMandateSelection(1); return .handled }
            .onKeyPress(.upArrow) { model.moveMandateSelection(-1); return .handled }
            .onKeyPress(.escape) {
                guard model.selectedMandateID != nil else { return .ignored }
                model.selectedMandateID = nil
                return .handled
            }
            .onChange(of: model.selectedMandateID) { _, id in
                // not when a reload drops the selection
                guard let id else { return }
                listFocused = true
                withAnimation(Motion.animation(.easeOut(duration: 0.15))) { proxy.scrollTo(id) }
            }
            .onAppear { if model.listMayTakeFocusOnAppear { listFocused = true } }
        }
    }

    private var header: some View {
        VStack(spacing: 0) {
            HStack {
                Text("Mandate").appFont(.subheadline, weight: .semibold).foregroundStyle(Theme.text)
                Spacer()
            }
            .padding(.horizontal, ViewLayout.listHeadingPadding)
            .padding(.vertical, 10)
            Rectangle().fill(Theme.border).frame(height: 1)
        }
        .modifier(DayCardSegment())
    }
}

extension MandateScheme {
    var title: String {
        switch self {
        case .core: String(localized: "Basislastschrift")
        case .cor1: String(localized: "COR1")
        case .b2b: String(localized: "Firmenlastschrift")
        }
    }
}

extension Mandate {
    /// Due date of a collection already submitted that is due today or later, else nil. Collecting again
    /// before it has passed would most likely charge the debtor twice.
    func pendingDueDate(today: String = DateText.iso(Date())) -> String? {
        lastCollected.flatMap { $0 >= today ? $0 : nil }
    }

    /// Why "Einzug vorbereiten" does not tick this mandate by itself, else nil: the bank has a collection that
    /// is not due yet, or may have one (`unclearDue`; the core drops it once settled or past), or it is a one-off
    /// mandate that was collected: the core refuses to collect it again.
    var openCollectionHint: String? {
        if let due = unclearDue, due >= DateText.iso(Date()) { return String(localized: "Status unklar, bitte bei der Bank prüfen (fällig am \(DateText.medium(due)))") }
        if let due = pendingDueDate() { return String(localized: "bereits eingereicht, fällig am \(DateText.medium(due))") }
        return oneOff ? lastCollected.map { String(localized: "Einmalmandat, bereits eingezogen am \(DateText.medium($0))") } : nil
    }

    /// Whether the bank has, or may have, a collection that `known`, an earlier state of this mandate, does not show.
    func hasCollectionUnknown(to known: Mandate) -> Bool {
        (lastCollected ?? "") > (known.lastCollected ?? "") || !Set(unclearDues).isSubset(of: known.unclearDues)
    }

    /// Whether a debit file built from `other` is right for this mandate. Everything counts, also what is added to
    /// `Mandate` later, except what no file contains; a new collection is `hasCollectionUnknown`.
    /// `purpose`: what the form says, the default only fills an empty one.
    func givesSameDebit(as other: Mandate, purpose: String) -> Bool {
        var m = self
        if !purpose.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { m.defaultPurpose = other.defaultPurpose }
        (m.note, m.defaultAmountCents) = (other.note, other.defaultAmountCents)
        (m.lastCollected, m.unclearDue, m.unclearDues) = (other.lastCollected, other.unclearDue, other.unclearDues)
        return m == other
    }

    /// "Erster Einzug" / "Folgeeinzug" / "Einmalig".
    var sequenceText: String {
        switch nextSequence {
        case "OOFF": String(localized: "Einmalig")
        case "RCUR": String(localized: "Folgeeinzug")
        default: String(localized: "Erster Einzug")
        }
    }

    /// "Einmalmandat (EM)" / "Dauermandat (AM)": the abbreviations banks print on direct debits.
    var typeText: String {
        oneOff ? String(localized: "Einmalmandat (EM)") : String(localized: "Dauermandat (AM)")
    }

    var typeHelp: String {
        oneOff
            ? String(localized: "EM = Einmalmandat: gilt nur für eine einzelne Lastschrift.")
            : String(localized: "AM = Dauermandat: gilt für wiederkehrende Lastschriften.")
    }
}

private struct MandateRow: View {
    @Environment(AppModel.self) private var model
    @Environment(\.listSelectionPalette) private var palette
    let mandate: Mandate
    let index: Int
    let isLast: Bool
    let onDelete: (Mandate) -> Void

    var body: some View {
        let m = mandate
        let row = PaymentRowStyle(selected: model.selectedMandateID == m.id, palette: palette,
                                  active: m.active, hasOpenReturn: !model.openReturns(of: m).isEmpty)
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                if row.showsInactiveReturn {
                    row.icon("pause.circle").accessibilityLabel("Inaktiv")
                } else {
                    row.icon("doc.text")
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(m.debtorName).appFont(.body, weight: ViewLayout.rowTitleWeight).lineLimit(1).sensitive()
                    Text("\(m.reference) · \(m.scheme.title) · \(m.typeText)")
                        .appFont(.callout).foregroundStyle(RowText.secondary).lineLimit(1).sensitive()
                        .help(m.typeHelp)
                    if row.hasOpenReturn {
                        Label("Rücklastschrift – bitte prüfen", systemImage: "exclamationmark.triangle.fill")
                            .appFont(.caption, weight: .semibold).foregroundStyle(row.returnWarning)
                    } else {
                        Text(m.active ? m.sequenceText : String(localized: "Inaktiv"))
                            .appFont(.caption).foregroundStyle(RowText.tertiary)
                    }
                }
                Spacer(minLength: 8)
                VStack(alignment: .trailing, spacing: 2) {
                    if m.defaultAmountCents > 0 {
                        Text(Money.format(m.defaultAmountCents))
                            .appFont(.body, weight: ViewLayout.rowTitleWeight, monospacedDigit: true).fixedSize().sensitive(.amounts)
                    }
                    Text(m.lastCollected.map { String(localized: "zuletzt \(DateText.medium($0))") } ?? String(localized: "noch nie eingezogen"))
                        .appFont(.caption).foregroundStyle(RowText.secondary)
                }
            }
            .frame(minHeight: 44, alignment: .top)
            .padding(.horizontal, ViewLayout.listRowPadding)
            .padding(.vertical, 5)
            .modifier(row)
            .contentShape(Rectangle())
            .onTapGesture {
                model.selectedMandateID = m.id
                #if os(iOS)
                model.showBookingSheet = true
                #endif
            }
            .simultaneousGesture(TapGesture(count: 2).onEnded { model.editMandate(m) })
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(row.selected ? [.isButton, .isSelected] : .isButton)
            .contextMenu {
                Button("Bearbeiten …", systemImage: "pencil") { model.editMandate(m) }
                Button(m.active ? "Deaktivieren" : "Aktivieren", systemImage: m.active ? "pause.circle" : "play.circle") {
                    model.setMandateActive(m, !m.active)
                }
                Divider()
                Button("Löschen …", systemImage: "trash", role: .destructive) { onDelete(m) }
            }
            if !isLast {
                Rectangle().fill(Theme.border.opacity(0.7)).frame(height: 1).padding(.leading, 64).touchRowLine()
            }
        }
        .modifier(DayCardSegment())
        .listRowGround(index)
    }
}
