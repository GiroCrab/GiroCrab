import SwiftUI
import GiroCrabCore

/// Einstellungen › Händler (#1373): the master switch of the merchant recognition, the merchant
/// logos, the user's own merchants and the bundled ones with a switch each. Needs an open vault.
/// Layout and rules: `docs/HAENDLER_UI.md`.
struct MerchantRecognitionSettings: View {
    @Environment(AppModel.self) private var model
    @State private var recognition: MerchantRecognition?
    /// Why the last read failed; the rows of the last good read stay.
    @State private var loadError: String?
    /// Counts the loads: only the newest one may show its result (quick toggles).
    @State private var loads = 0
    @State private var search = ""
    /// Switches flipped here whose write and reload are still running ("" = master switch),
    /// so a toggle does not jump back for the length of a reload.
    @State private var pending: [String: Bool] = [:]
    @State private var editing: MerchantDraft?
    @State private var deleting: CustomMerchant?
    /// Why the last change could not be stored (shown here: an alert of the main window
    /// would hide behind the Settings window).
    @State private var writeError: String?
    /// Position of each bundled merchant in the list, fixed when the pane opens or the search
    /// changes: a switched row must not jump away under the pointer.
    @State private var order: [String: Int] = [:]
    /// Writes still running per switch: a read may only replace a shown switch position
    /// once its write is done.
    @State private var inFlight: [String: Int] = [:]
    /// Domain texts not saved yet: a row that scrolls out of view goes away with its own state.
    @State private var domainDrafts = MerchantDomainDrafts()
    #if os(macOS)
    /// The row the arrow keys are on; Tab goes on to its buttons and its switch.
    @State private var picked: String?
    @Environment(\.textScale) private var textScale
    #endif

    private var enabled: Bool { pending[""] ?? recognition?.enabled ?? model.merchantRecognitionEnabled }

    var body: some View {
        Form {
            Section {
                SettingsInfoRow("Händler erkennen",
                                help: Text("Zeigt Händlernamen und Logos anhand von Zahlungspartner und Verwendungszweck. Auswertungen bleiben gleich.")) {
                    Toggle("Händler erkennen", isOn: Binding(get: { enabled }, set: { setMaster($0) }))
                }
            } header: { Text("Händlererkennung").appSectionHeader() }
            if let writeError {
                Section {
                    Label("Die Änderung konnte nicht gespeichert werden", systemImage: "exclamationmark.triangle")
                        .appFont(.caption, weight: .semibold).foregroundStyle(Theme.warning)
                    Text(writeError).appFont(.caption2).foregroundStyle(Theme.tertiary).lineLimit(3)
                }
            }
            if let loadError {
                Section {
                    Label("Die Händlerliste konnte nicht geladen werden", systemImage: "exclamationmark.triangle")
                        .appFont(.caption, weight: .semibold).foregroundStyle(Theme.warning)
                    Text(loadError).appFont(.caption2).foregroundStyle(Theme.tertiary).lineLimit(2)
                    Button("Erneut versuchen") { Task { await reload(sorting: true) } }
                }
            }
            Group {
                Section {
                    TextField("Händler oder Suchwort suchen", text: $search)
                        .textFieldStyle(.roundedBorder)
                        .sensitive() // typed text
                }
                #if !os(macOS)
                customSection
                builtinSection
                #endif
            }
            .disabled(!enabled)
        }
        .formStyle(.grouped)
        #if os(macOS)
        .fixedSize(horizontal: false, vertical: true)
        .modifier(Above(list: merchantList))
        #endif
        // domain rows report failed writes at the top of the pane, like the switches (#2127)
        .environment(\.merchantDomainError, $writeError)
        // opened, locked, or a vault swap (demo ↔ own): forget the old vault's switches, read and sort
        .task(id: model.vaultRevision) {
            pending = [:]
            await reload(sorting: true)
        }
        // not in the task: it runs again whenever the settings tab comes back
        .onChange(of: model.vaultRevision) { domainDrafts = MerchantDomainDrafts() }
        // a change here or a merge from another device: read it again, rows stay in place
        .onChange(of: model.merchantSettingsRevision) { Task { await reload(sorting: false) } }
        .onChange(of: search) { sortBuiltin() }
        .capturableSheet(item: $editing) { draft in
            CustomMerchantEditor(draft: draft) { await reload(sorting: false) }
                .environment(model)
        }
        .confirmationDialog(
            Text("„\(deleting?.name ?? "")“ löschen?"),
            isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
            titleVisibility: .visible,
            presenting: deleting
        ) { m in
            Button("Löschen", role: .destructive) { delete(m) }
            Button("Abbrechen", role: .cancel) {}
        } message: { m in
            Text(deleteMessage(m))
        }
    }

    #if os(macOS)
    /// A `List` builds only the rows in view and still knows them all (scroll bar, VoiceOver, arrow keys);
    /// a grouped form builds all of the almost 300 at once.
    private var merchantList: some View {
        List(selection: $picked) { merchantRows }
            .listStyle(.inset)
            .scrollContentBackground(.hidden)
            .safeAreaPadding(.bottom, 10) // the form ends 20 pt below its last card, the list 10
            .font(nil) // a list ignores a row's font that equals its own: `CardColumn` sets the scaled one
            // a merchant's height (measured at the three text sizes): the list takes it for rows not built yet, so
            // its scroll bar is right from the start. No row may be lower (`merchantRows`).
            .environment(\.defaultMinListRowHeight, textScale == 1 ? 67 : textScale < 1.3 ? 74 : 77)
            .disabled(!enabled)
    }

    /// Both cards. The headings and the add button share a row with a neighbour: alone they would be lower than
    /// a merchant. The top row stays the same one: a list that gets a new, higher first row scrolls down a little.
    @ViewBuilder private var merchantRows: some View {
        let own = customRows, builtin = builtinRows
        VStack(alignment: .leading, spacing: 0) {
            heading(customHeading).frame(maxWidth: .infinity, alignment: .leading).overlay { NoRowMenu() }
            if let m = own.first { card(m.uuid, first: true, last: false, customRow(m)).id(m.uuid) } else { addAndBuiltinHeading }
        }
        .modifier(CardColumn())
        .tag(own.first?.uuid ?? "")
        ForEach(own.dropFirst(), id: \.uuid) { card($0.uuid, first: false, last: false, customRow($0)).modifier(CardColumn()) }
        if !own.isEmpty { addAndBuiltinHeading.modifier(CardColumn()).tag("") } // the arrow keys reach the button, too
        ForEach(builtin, id: \.key) {
            card($0.key, first: $0.key == builtin.first?.key, last: $0.key == builtin.last?.key, builtinRow($0))
                .modifier(CardColumn())
        }
    }

    private var addAndBuiltinHeading: some View {
        VStack(alignment: .leading, spacing: 0) {
            if noCustomHit { card(first: true, last: false, noCustomHitText) }
            card("", first: recognition?.custom.isEmpty != false, last: true, addButton)
            heading(builtinHeading).padding(.top, 30)
            if recognition != nil, builtinRows.isEmpty { card(first: true, last: true, noBuiltinHitText) }
        }
    }

    private func heading(_ label: some View) -> some View { label.accessibilityAddTraits(.isHeader).padding(.bottom, 10) }

    /// One line of a card, with the measures of the grouped form. Selected, it gets a soft fill: on the
    /// accent colour logos, the switch and the focus ring would not stand out.
    private func card(_ id: String? = nil, first: Bool, last: Bool, _ content: some View) -> some View {
        content.frame(minHeight: 16).padding(.vertical, 10).padding(.bottom, last ? 0 : 1)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background { CardRowBackground(first: first, last: last, selected: id != nil && picked == id) }
    }
    #endif

    // MARK: Own merchants

    /// The own merchants the search finds (by name and search word).
    private var customRows: [CustomMerchant] {
        let query = search.trimmingCharacters(in: .whitespaces)
        return (recognition?.custom ?? []).filter { m in
            query.isEmpty
                || m.name.localizedCaseInsensitiveContains(query)
                || m.needles.contains { $0.localizedCaseInsensitiveContains(query) }
        }
    }

    private var noCustomHit: Bool {
        !search.trimmingCharacters(in: .whitespaces).isEmpty && customRows.isEmpty && recognition?.custom.isEmpty == false
    }

    private var noCustomHitText: some View {
        Text("Kein eigener Händler passt zur Suche.").appFont(.callout).foregroundStyle(Theme.secondary)
    }

    private var addButton: some View {
        Button {
            editing = MerchantDraft()
        } label: {
            #if os(macOS)
            // as in a form; a list tints the symbol and sets the text 4 pt closer (measured)
            Label { Text("Eigenen Händler hinzufügen …").padding(.leading, 4) } icon: { Image(systemName: "plus").foregroundStyle(Color.primary) }
            #else
            Label("Eigenen Händler hinzufügen …", systemImage: "plus")
            #endif
        }
    }

    private var customHeading: some View {
        SettingsInfoLabel("Eigene Händler",
                        help: Text("Eigene Händler haben Vorrang. GiroCrab sucht zuerst im Zahlungspartner. Bei mehreren Treffern gewinnt das längste passende Suchwort. Mit iCloud-Abgleich gelten die Regeln auch auf anderen Geräten.")) {
            Text("Eigene Händler").appSectionHeader()
        }
    }

    #if !os(macOS)
    private var customSection: some View {
        Section {
            if noCustomHit { noCustomHitText }
            ForEach(customRows, id: \.uuid) { customRow($0) }
            addButton
        } header: { customHeading }
    }
    #endif

    private func customRow(_ m: CustomMerchant) -> some View {
        HStack(spacing: 10) {
            MerchantSignet(merchant: m.merchant, size: 28)
            VStack(alignment: .leading, spacing: 1) {
                Text(m.name).lineLimit(1)
                    .sensitive() // a name the user typed
                Text(m.needles.joined(separator: ", "))
                    .appFont(.caption).foregroundStyle(Theme.secondary).lineLimit(2)
                    .sensitive()
                if let base = baseName(m) {
                    Text("Kopie von „\(base)“").appFont(.caption2).foregroundStyle(Theme.tertiary)
                }
                // logo domain, set here or in a booking's inspector
                MerchantDomainRow(merchant: m.merchant, draft: domainDrafts[m.merchant.key])
            }
            Spacer()
            Button { editing = MerchantDraft(m) } label: {
                Label("Bearbeiten …", systemImage: "pencil").labelStyle(.iconOnly)
            }
            .buttonStyle(.borderless)
            .help("Name und Suchwörter ändern")
            .accessibilityLabel(Text("„\(m.name)“ bearbeiten …"))
            Button(role: .destructive) { deleting = m } label: {
                Label("Löschen …", systemImage: "trash").labelStyle(.iconOnly)
            }
            .buttonStyle(.borderless)
            .help("Eigenen Händler löschen")
            .accessibilityLabel(Text("„\(m.name)“ löschen …"))
        }
        .contextMenu {
            Button("Bearbeiten …", systemImage: "pencil") { editing = MerchantDraft(m) }
            Button("Löschen …", systemImage: "trash", role: .destructive) { deleting = m }
        }
    }

    // MARK: Bundled merchants

    /// Filtered by name, key and search word, in the order `sortBuiltin` fixed.
    private var builtinRows: [BuiltinMerchant] {
        let query = search.trimmingCharacters(in: .whitespaces)
        let rows = (recognition?.builtin ?? []).filter { m in
            query.isEmpty
                || m.name.localizedCaseInsensitiveContains(query)
                || m.key.localizedCaseInsensitiveContains(query)
                || m.needles.contains { $0.localizedCaseInsensitiveContains(query) }
        }
        return rows.sorted { (order[$0.key] ?? .max) < (order[$1.key] ?? .max) }
    }

    /// Switched-off and replaced ones first (undoing is near), then by name. Only when the
    /// pane opens or the search changes, never after a switch (`order`).
    private func sortBuiltin() {
        let sorted = (recognition?.builtin ?? []).sorted { a, b in
            let (onA, onB) = (isActive(a), isActive(b))
            if onA != onB { return !onA }
            return a.name.localizedStandardCompare(b.name) == .orderedAscending
        }
        order = Dictionary(uniqueKeysWithValues: sorted.enumerated().map { ($1.key, $0) })
    }

    private func isOn(_ m: BuiltinMerchant) -> Bool { pending[m.key] ?? m.enabled }

    /// Recognised: switched on and not replaced by an own copy.
    private func isActive(_ m: BuiltinMerchant) -> Bool { isOn(m) && !m.replaced }

    private var noBuiltinHitText: some View {
        Text("Kein eingebauter Händler passt zur Suche.").appFont(.callout).foregroundStyle(Theme.secondary)
    }

    private var builtinHeading: some View {
        let all = recognition?.builtin ?? []
        let off = all.filter { !isOn($0) }.count
        return SettingsInfoLabel("Eingebaute Händler",
                        help: Text("Ausgeschaltete Einträge werden bei der Erkennung übersprungen. Bearbeiten legt eine eigene Kopie an, die den eingebauten Eintrag ersetzt.")) {
            if off > 0 {
                Text("Eingebaute Händler (\(all.count), \(off) ausgeschaltet)").appSectionHeader()
            } else {
                Text("Eingebaute Händler (\(all.count))").appSectionHeader()
            }
        }
    }

    #if !os(macOS)
    private var builtinSection: some View {
        Section {
            let rows = builtinRows
            if recognition != nil && rows.isEmpty { noBuiltinHitText }
            ForEach(rows, id: \.key) { builtinRow($0) }
        } header: { builtinHeading }
    }
    #endif

    private func builtinRow(_ m: BuiltinMerchant) -> some View {
        HStack(spacing: 10) {
            MerchantSignet(merchant: m.merchant, size: 28)
            VStack(alignment: .leading, spacing: 1) {
                Text(m.name).lineLimit(1)
                    .foregroundStyle(isActive(m) ? .primary : Theme.secondary)
                Text(m.needles.joined(separator: ", "))
                    .appFont(.caption).foregroundStyle(Theme.secondary).lineLimit(2)
                if m.replaced {
                    Text("Ersetzt durch eigenen Händler").appFont(.caption2).foregroundStyle(Theme.tertiary)
                } else {
                    // a replaced one has no bookings of its own: its copy's row sets the domain
                    MerchantDomainRow(merchant: m.merchant, draft: domainDrafts[m.merchant.key])
                }
            }
            Spacer()
            Text(m.kind.title)
                .appFont(.caption).foregroundStyle(Theme.tertiary)
                .lineLimit(1)
            Button { editing = MerchantDraft(copying: m) } label: {
                Label("Bearbeiten …", systemImage: "pencil").labelStyle(.iconOnly)
            }
            .buttonStyle(.borderless)
            .help("Als eigenen Händler bearbeiten")
            .accessibilityLabel(Text("„\(m.name)“ als eigenen Händler bearbeiten"))
            Toggle(m.name, isOn: Binding(get: { isActive(m) }, set: { setBuiltin(m, $0) }))
                .labelsHidden()
                #if os(macOS)
                .toggleStyle(.switch).controlSize(.mini) // as in a form; a list would draw a checkbox
                #endif
                .disabled(m.replaced)
                .help(m.replaced ? "Ein eigener Händler ersetzt ihn; löschen Sie die Kopie, um ihn wieder zu erkennen."
                      : isOn(m) ? "Diesen Händler nicht mehr erkennen" : "Diesen Händler wieder erkennen")
        }
        .contextMenu {
            Button("Als eigenen Händler bearbeiten …", systemImage: "pencil") { editing = MerchantDraft(copying: m) }
            if !m.replaced {
                Button(isOn(m) ? "Ausschalten" : "Einschalten",
                       systemImage: isOn(m) ? "nosign" : "checkmark.circle") { setBuiltin(m, !isOn(m)) }
            }
        }
    }

    // MARK: Actions

    private func setMaster(_ on: Bool) {
        flip("", to: on) { try await model.setMerchantRecognitionEnabled(on) }
    }

    private func setBuiltin(_ m: BuiltinMerchant, _ on: Bool) {
        flip(m.key, to: on) { try await model.setBuiltinMerchantEnabled(m.key, on) }
    }

    /// Shows the switch `key` in its new position at once and stores it. The list reads
    /// again after the change (`merchantSettingsRevision`); a failed write puts the switch
    /// back, unless it was flipped again meanwhile, and says why.
    private func flip(_ key: String, to on: Bool, _ write: @escaping () async throws -> Void) {
        pending[key] = on
        inFlight[key, default: 0] += 1
        Task {
            defer { inFlight[key] = max(0, (inFlight[key] ?? 1) - 1) }
            do {
                try await write()
                writeError = nil
            } catch {
                if pending[key] == on { pending[key] = nil }
                writeError = describe(error)
                await reload(sorting: false)
            }
        }
    }

    private func delete(_ m: CustomMerchant) {
        Task {
            do {
                try await model.deleteCustomMerchant(m.uuid)
                writeError = nil
            } catch {
                writeError = describe(error)
            }
        }
    }

    private func baseName(_ m: CustomMerchant) -> String? {
        guard !m.basedOn.isEmpty else { return nil }
        return recognition?.builtin.first { $0.key == m.basedOn }?.name ?? m.basedOn
    }

    private func deleteMessage(_ m: CustomMerchant) -> String {
        let otherCopies = (recognition?.custom ?? []).contains { $0.uuid != m.uuid && $0.basedOn == m.basedOn }
        let originalOn = recognition?.builtin.first { $0.key == m.basedOn }?.enabled ?? false
        if let base = baseName(m), !otherCopies, originalOn {
            return String(localized: "Der eingebaute Händler „\(base)“ wird wieder erkannt.")
        }
        return String(localized: "Seine Buchungen zeigen wieder den erkannten Händler oder ihre Gegenseite.")
    }

    /// A load overtaken by a newer one drops its result; a failed one keeps the rows and says so.
    /// A failed write already took its switch out of `pending`. `sorting`: fix the order of
    /// the bundled list anew (see `order`).
    private func reload(sorting: Bool) async {
        loads += 1
        let load = loads
        do {
            let found = try await model.merchantRecognition()
            guard !Task.isCancelled, load == loads else { return }
            guard let found else {
                // locked or switched meanwhile: show nothing of that vault any more
                recognition = nil
                pending = [:]
                order = [:]
                return
            }
            recognition = found
            // a switch keeps its new position only while its write is still running
            pending = pending.filter { key, on in
                inFlight[key, default: 0] > 0
                    && (key.isEmpty ? found.enabled : found.builtin.first { $0.key == key }?.enabled) != on
            }
            if sorting || order.isEmpty { sortBuiltin() }
            loadError = nil
        } catch {
            guard !Task.isCancelled, load == loads else { return }
            loadError = describe(error)
        }
    }
}

#if os(macOS)
/// The form stands fixed above the list.
private struct Above<L: View>: ViewModifier {
    let list: L
    func body(content: Content) -> some View { VStack(spacing: 0) { content; list }.background(.windowBackground) }
}

/// The list opens a row's menu anywhere in the row. The heading above the first own merchant stands in that
/// merchant's row but is not part of it: this drops the clicks on it that would open the menu. Before the window
/// gets them: a table keeps a control click for itself, whatever view of the row it hits.
private struct NoRowMenu: NSViewRepresentable {
    final class Shield: NSView {
        private var monitor: Any?

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = window == nil ? nil : NSEvent.addLocalMonitorForEvents(matching: [.rightMouseDown, .leftMouseDown]) { [weak self] event in
                guard let self, event.window === window, event.type == .rightMouseDown || event.modifierFlags.contains(.control),
                      bounds.intersection(visibleRect).contains(convert(event.locationInWindow, from: nil)) else { return event }
                return nil
            }
        }
    }

    func makeNSView(context: Context) -> Shield { Shield() }
    func updateNSView(_ view: Shield, context: Context) {}
}

/// A row's content as wide as in the cards of the grouped form: 704 pt at most, 20 pt from the edges
/// of the window and 10 pt inside the card (measured; the list itself insets a row by 16 pt).
private struct CardColumn: ViewModifier {
    func body(content: Content) -> some View {
        content.appDefaultFont().frame(maxWidth: 684, alignment: .leading)
            // the last merchant is 1 pt lower than the minimum: at the top of its row it leaves no gap in the card
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .background { SidebarHighlightOverride().allowsHitTesting(false).accessibilityHidden(true) }
            .listRowInsets(EdgeInsets(top: 0, leading: 14, bottom: 0, trailing: 14))
            .listRowSeparator(.hidden)
    }
}

/// One row's part of a form card. The system draws the card (a `GroupBox` looks the same: fill, border,
/// corners); above and below the row it goes on past the edge and is cut off, except at the ends.
private struct CardRowBackground: View {
    let first: Bool, last: Bool, selected: Bool

    var body: some View {
        GroupBox { Color.clear }
            .padding(.top, first ? 0 : -20).padding(.bottom, last ? 0 : -20)
            .clipped()
            .overlay(alignment: .bottom) {
                if !last { Rectangle().fill(.quinary).frame(height: 1).padding(.horizontal, 10) }
            }
            .overlay { if selected { RoundedRectangle(cornerRadius: 6).fill(Theme.selection).padding(4) } }
            .padding(.horizontal, -10) // the content stands 10 pt inside the card
    }
}
#endif

/// What the editor of an own merchant starts with.
struct MerchantDraft: Identifiable {
    let id = UUID()
    /// The merchant changed; nil creates one.
    var uuid: String?
    /// Key of the bundled merchant a new one copies.
    var basedOn: String?
    /// Its name, for the hint in the editor.
    var basedOnName: String?
    var name = ""
    var needles = ""

    init() {}

    init(_ m: CustomMerchant) {
        uuid = m.uuid
        name = m.name
        needles = AppModel.merchantNeedlesText(m.needles)
    }

    init(copying m: BuiltinMerchant) {
        basedOn = m.key
        basedOnName = m.name
        name = m.name
        needles = AppModel.merchantNeedlesText(m.needles)
    }
}

/// Name and search words of an own merchant (new, changed or a copy of a bundled one).
struct CustomMerchantEditor: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let draft: MerchantDraft
    /// Runs after a successful save, before the sheet closes (the settings list reloads).
    let onSaved: () async -> Void

    @State private var name = ""
    @State private var needles = ""
    @State private var error: String?
    @State private var saving = false

    private var title: String {
        if draft.uuid != nil { return String(localized: "Händler bearbeiten") }
        if let base = draft.basedOnName { return String(localized: "„\(base)“ als eigenen Händler") }
        return String(localized: "Eigener Händler")
    }

    private var canSave: Bool {
        !saving && !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && !AppModel.merchantNeedles(needles).isEmpty
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Name", text: $name)
                        .sensitive()
                    TextField("Suchwörter", text: $needles, prompt: Text("z. B. muster gmbh, muster shop"), axis: .vertical)
                        .lineLimit(2...5)
                        .autocorrectionDisabled()
                        .sensitive()
                } footer: {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Suchwörter mit Komma trennen. GiroCrab sucht nach ganzen Wörtern oder Wortgruppen. Groß- und Kleinschreibung spielt keine Rolle.")
                        if let base = draft.basedOnName {
                            Text("Die Kopie behält Logo, Farbe und Art von „\(base)“ und ersetzt den eingebauten Händler, solange es sie gibt.")
                        }
                        if let error {
                            Text(error).foregroundStyle(Theme.warning)
                        }
                    }
                    .appFont(.footnote)
                    .foregroundStyle(.secondary)
                    .leadingFooter()
                }
            }
            .formStyle(.grouped)
            .navigationTitle(title)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Abbrechen") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(draft.uuid == nil ? "Anlegen" : "Sichern") { save() }
                        .keyboardShortcut(.defaultAction)
                        .disabled(!canSave)
                }
            }
        }
        #if os(macOS)
        .desktopFrame(minWidth: 460, minHeight: 300)
        #endif
        .onAppear {
            name = draft.name
            needles = draft.needles
        }
    }

    private func save() {
        saving = true
        error = nil
        Task {
            defer { saving = false }
            do {
                try await model.saveCustomMerchant(uuid: draft.uuid, name: name,
                                                   needles: AppModel.merchantNeedles(needles),
                                                   basedOn: draft.uuid == nil ? draft.basedOn : nil)
                await onSaved()
                dismiss()
            } catch {
                self.error = describe(error)
            }
        }
    }
}

extension MerchantKind {
    /// "Art" of a bundled merchant in Einstellungen › Händler.
    var title: String {
        switch self {
        case .supermarket: String(localized: "Supermarkt")
        case .butcher: String(localized: "Metzgerei")
        case .foodRescue: String(localized: "Lebensmittelrettung")
        case .restaurant: String(localized: "Restaurant")
        case .delivery: String(localized: "Lieferdienst")
        case .drugstore: String(localized: "Drogerie")
        case .insurance: String(localized: "Versicherung")
        case .mobility: String(localized: "Mobilität")
        case .fuel: String(localized: "Tankstelle")
        case .streaming: String(localized: "Streaming")
        case .telecom: String(localized: "Telekommunikation")
        case .utilities: String(localized: "Energie & Versorgung")
        case .onlineShop: String(localized: "Onlineshop")
        case .electronics: String(localized: "Elektronik")
        case .games: String(localized: "Spiele")
        case .fitness: String(localized: "Fitness")
        case .travel: String(localized: "Reisen")
        case .paymentService: String(localized: "Zahlungsdienst")
        case .bank: String(localized: "Bank")
        case .broker: String(localized: "Broker")
        case .etfIssuer: String(localized: "ETF-Anbieter")
        case .etf: String(localized: "ETF")
        case .crypto: String(localized: "Krypto")
        case .stock: String(localized: "Aktie")
        case .unknown: String(localized: "Sonstige")
        }
    }
}
