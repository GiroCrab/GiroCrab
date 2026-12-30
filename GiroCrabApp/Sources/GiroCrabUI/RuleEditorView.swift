import SwiftUI
import GiroCrabCore

extension RuleSkips {
    /// What applying a rule left alone, as "3 gesplittet, 1 schon kategorisiert" (#2376); nil without any.
    var summary: String? {
        let parts = [
            archivedAccount > 0 ? String(localized: "\(archivedAccount) in archivierten Konten") : nil,
            split > 0 ? String(localized: "\(split) gesplittet") : nil,
            alreadyApplied > 0 ? String(localized: "\(alreadyApplied) schon durch diese Regel zugeordnet") : nil,
            alreadyCategorized > 0 ? String(localized: "\(alreadyCategorized) schon kategorisiert") : nil,
            higherPriority > 0 ? String(localized: "\(higherPriority) durch eine Regel mit höherer Priorität") : nil,
        ].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: ", ")
    }
}

/// Wildcard- and token-aware matcher for the rules list filter (#435).
/// Supports `*` (any sequence of characters) and `?` (single character) as well
/// as space-separated tokens, matching case-insensitively across rule name,
/// pattern, and target category path.
enum RuleSearchMatcher {
    static func matches(query: String, name: String, pattern: String, categoryPath: String) -> Bool {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty { return true }
        let haystacks = [name, pattern, categoryPath]
        let combined = haystacks.joined(separator: " ")
        let tokens = trimmed.split(whereSeparator: \.isWhitespace).map(String.init)
        return tokens.allSatisfy { token in
            haystacks.contains { wildcardMatch(pattern: token, text: $0) }
                || wildcardMatch(pattern: token, text: combined)
        }
    }

    /// Returns true if `pattern` (with `*` and `?` wildcards) matches any substring of `text` (case-insensitive).
    static func wildcardMatch(pattern: String, text: String) -> Bool {
        let p = pattern.lowercased()
        let t = text.lowercased()
        if p.isEmpty { return true }
        if !p.contains("*") && !p.contains("?") {
            return t.contains(p)
        }
        var regex = ""
        for ch in p {
            switch ch {
            case "*": regex += ".*"
            case "?": regex += "."
            default: regex += NSRegularExpression.escapedPattern(for: String(ch))
            }
        }
        return t.range(of: regex, options: .regularExpression) != nil
    }

    /// Computes the reordered array when moving `ruleID` to a new index (#434).
    static func move(rules: [Rule], id: Int64, to destinationIndex: Int) -> [Rule] {
        guard let from = rules.firstIndex(where: { $0.id == id }) else { return rules }
        var copy = rules
        let item = copy.remove(at: from)
        let clamped = max(0, min(destinationIndex, copy.count))
        copy.insert(item, at: clamped)
        return copy
    }
}

#if os(macOS)
struct RuleEditorWindow: View {
    static let id = "rule-editor"

    @Environment(AppModel.self) private var model
    @Environment(\.dismissWindow) private var dismissWindow

    private var isPresented: Bool { model.showRuleEditor && model.vaultState == .open }

    var body: some View {
        Group {
            if isPresented {
                RuleEditorView()
                    .reportCapturable()
                    .toastOverlay()
            }
        }
        .onChange(of: isPresented, initial: true) {
            if !isPresented { dismissWindow(id: Self.id) }
        }
        .onDisappear {
            model.showRuleEditor = false
            model.ruleDraft = nil
        }
    }
}
#endif

/// Keyword / regex auto-categorisation rules with live preview.
struct RuleEditorView: View {
    @Environment(AppModel.self) private var model
    #if os(macOS)
    @Environment(\.dismissWindow) private var dismissWindow
    #else
    @Environment(\.dismiss) private var dismiss
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif

    @State private var selection: Int64?
    /// iPhone: the page on top. A new rule has no row to select, so nothing else opens its form.
    @State private var compactColumn = NavigationSplitViewColumn.sidebar
    @State private var draft: Rule?
    @State private var draftRevision = 0
    @State private var searchText: String = ""
    @State private var ruleToDelete: Rule?
    @State private var isSaving = false
    /// Matching bookings that carry all of a rule's tags (#580), loaded off main.
    @State private var tagCounts: [Int64: UInt32] = [:]
    /// Rules file being written / chosen (#1057).
    @State private var exchange: RuleTagExport?
    @State private var importing = false

    private var isFiltering: Bool {
        !searchText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private var filteredRules: [Rule] {
        guard isFiltering else { return model.rules }
        return model.rules.filter { rule in
            RuleSearchMatcher.matches(
                query: searchText,
                name: rule.name,
                pattern: rule.pattern,
                categoryPath: categoryName(rule.categoryId)
            )
        }
    }

    var body: some View {
        NavigationSplitView(preferredCompactColumn: $compactColumn) {
            VStack(spacing: 0) {
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .foregroundStyle(.secondary)
                    TextField("Regeln filtern (z. B. deu*b) …", text: $searchText)
                        .textFieldStyle(.plain)
                        .appFont(.callout)
                        .sensitive()
                    if !searchText.isEmpty {
                        Button {
                            searchText = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .foregroundStyle(.secondary)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(Text("Filter zurücksetzen"))
                    }
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
                Divider()

                List(selection: $selection) {
                    ForEach(Array(filteredRules.enumerated()), id: \.element.id) { idx, rule in
                        let rank = (model.rules.firstIndex(where: { $0.id == rule.id }) ?? idx) + 1
                        HStack(spacing: 8) {
                            Text("\(rank).")
                                .appFont(.caption, monospacedDigit: true)
                                .foregroundStyle(.secondary)
                                .frame(minWidth: 22, alignment: .trailing)
                            Image(systemName: rule.enabled ? "wand.and.stars" : "pause.circle")
                                .foregroundStyle(rule.enabled ? Color.readable(hex: color(of: rule)) : .secondary)
                                .accessibilityLabel(Text("Pausiert"))
                                .accessibilityHidden(rule.enabled)
                            VStack(alignment: .leading, spacing: 1) {
                                // rule names are mostly payees ("Miete Müller")
                                Text(rule.name).lineLimit(2).sensitive()
                                Text("→ " + categoryName(rule.categoryId)).appFont(.caption).foregroundStyle(.secondary).lineLimit(2)
                                    .sensitive(.labels)
                                if !rule.tagIds.isEmpty {
                                    Text(tagNames(rule.tagIds)).appFont(.caption).foregroundStyle(.secondary).lineLimit(1)
                                        .sensitive(.tagNames)
                                }
                            }
                            Spacer()
                            RuleCountBadge(rule: rule, tagged: tagCounts[rule.id])
                        }
                        .tag(rule.id)
                        .contextMenu {
                            let fullIndex = model.rules.firstIndex(where: { $0.id == rule.id }) ?? 0
                            Button {
                                moveRule(id: rule.id, to: 0)
                            } label: {
                                Label("An den Anfang", systemImage: "arrow.up.to.line")
                            }
                            .disabled(fullIndex == 0)

                            Button {
                                moveRule(id: rule.id, to: fullIndex - 1)
                            } label: {
                                Label("Nach oben", systemImage: "arrow.up")
                            }
                            .disabled(fullIndex == 0)

                            Button {
                                moveRule(id: rule.id, to: fullIndex + 1)
                            } label: {
                                Label("Nach unten", systemImage: "arrow.down")
                            }
                            .disabled(fullIndex >= model.rules.count - 1)

                            Button {
                                moveRule(id: rule.id, to: model.rules.count - 1)
                            } label: {
                                Label("Ans Ende", systemImage: "arrow.down.to.line")
                            }
                            .disabled(fullIndex >= model.rules.count - 1)

                            Divider()
                            Button {
                                exchange = .rules([rule.id])
                            } label: {
                                Label("Exportieren …", systemImage: "square.and.arrow.up")
                            }
                            Divider()
                            Button(role: .destructive) {
                                ruleToDelete = rule
                            } label: {
                                Label("Regel löschen …", systemImage: "trash")
                            }
                        }
                    }
                    .onMove(perform: isFiltering ? nil : moveRulesFromList)
                }
                Divider()
                exchangeBar
            }
            .disabled(isSaving)
            .navigationTitle("Regeln")
            .navigationSplitViewColumnWidth(min: 240, ideal: 280)
            .toolbar {
                ToolbarItem {
                    Button { newRule() } label: { Label("Neue Regel", systemImage: "plus") }
                        .disabled(isSaving)
                }
                #if os(iOS)
                // iOS shows only the toolbars of the columns, not one on the split view.
                ToolbarItem(placement: .topBarLeading) {
                    Menu { applyAllButton } label: { Label("Mehr", systemImage: "ellipsis") }
                }
                // side by side, the detail column's button is enough
                if sizeClass == .compact {
                    ToolbarItem(placement: .confirmationAction) { doneButton }
                }
                #endif
            }
        } detail: {
            Group {
                if let current = draft {
                    RuleForm(rule: Binding(get: { draft ?? current }, set: { draft = $0 }),
                             onSave: save, onDelete: { ruleToDelete = $0 })
                        .id(draftRevision)
                } else {
                    ContentUnavailableView("Keine Regel ausgewählt", systemImage: "wand.and.stars", description: Text("Regeln werden von oben nach unten ausgewertet – die erste passende Regel gewinnt. Reihenfolge per Drag & Drop in der Liste ändern."))
                }
            }
            .disabled(isSaving)
            #if os(iOS)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { doneButton }
            }
            #endif
        }
        .macFrame(minWidth: 860, minHeight: 600)
        // the detail column's toolbar background must not poke into the rule list (as in the main window, #1531)
        .sidebarDividerToTop()
        #if os(macOS)
        .disabled(isSaving) // on iOS this would block „Fertig“ too, which stays usable while a rule is saved
        #endif
        .overlay {
            if isSaving { ProgressView("Speichern & anwenden") }
        }
        #if os(macOS)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) { doneButton }
            ToolbarItem(placement: .automatic) { applyAllButton }
        }
        #endif
        // only „OK“ clears the error: an alert that goes down with the editor leaves it to the main view (`showRuleEditor`)
        .alert(model.ruleSaveError?.title ?? "", isPresented: Binding(
            get: { model.showRuleEditor && model.ruleSaveError != nil }, set: { _ in }
        )) {
            Button("OK", role: .cancel) { model.ruleSaveError = nil }
        } message: {
            Text(model.ruleSaveError?.message ?? "")
        }
        .confirmationDialog("Regel löschen?",
                            isPresented: Binding(get: { ruleToDelete != nil }, set: { if !$0 { ruleToDelete = nil } }),
                            titleVisibility: .visible, presenting: ruleToDelete) { rule in
            Button("Löschen", role: .destructive) { delete(rule) }
            Button("Abbrechen", role: .cancel) {}
        } message: { _ in
            Text("Buchungen, die diese Regel kategorisiert hat, sind danach wieder ohne Kategorie. Das lässt sich nicht widerrufen.")
        }
        .onChange(of: model.ruleDraft, initial: true) { _, incoming in
            guard let incoming else { return }
            compactColumn = .detail
            draft = incoming
            selection = incoming.id == 0 ? nil : incoming.id
            draftRevision &+= 1
            model.ruleDraft = nil
        }
        // rules saved or applied, tags set elsewhere: count again
        .task(id: tagCountsKey) {
            if let counts = await model.loadRuleTagCounts() { tagCounts = counts }
        }
        .onChange(of: selection) { _, new in
            if let new, let r = model.rules.first(where: { $0.id == new }) { draft = r }
        }
        .ruleTagExchange(export: $exchange, importing: $importing)
    }

    private var doneButton: some View {
        Button("Fertig") {
            #if os(macOS)
            dismissWindow(id: RuleEditorWindow.id)
            #else
            dismiss()
            #endif
        }
    }

    private var applyAllButton: some View {
        Button { model.applyAllRules() } label: { Label("Alle Regeln anwenden", systemImage: "play.fill") }
            .disabled(isSaving)
    }

    /// Bottom of the rule list: rules (with their tags) to and from a file (#1057),
    /// the same menu button as in the tag manager.
    private var exchangeBar: some View {
        HStack {
            Spacer(minLength: 0)
            Menu {
                Button("Regeln importieren …") { importing = true }
                Divider()
                Button("Alle Regeln exportieren …") { exchange = .rules([]) }
                    .disabled(model.rules.isEmpty)
                Button("Ausgewählte Regel exportieren …") {
                    if let selection { exchange = .rules([selection]) }
                }
                .disabled(selection == nil)
            } label: {
                Image(systemName: "square.and.arrow.up.on.square")
            }
            #if os(macOS)
            .menuStyle(.borderlessButton)
            #endif
            .fixedSize()
            .help(Text("Regeln importieren oder exportieren"))
            .accessibilityLabel(Text("Regeln importieren oder exportieren"))
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
    }

    private func moveRulesFromList(from source: IndexSet, to destination: Int) {
        var reordered = model.rules
        reordered.move(fromOffsets: source, toOffset: destination)
        model.reorderRules(reordered)
        if let sel = selection, let updated = model.rules.first(where: { $0.id == sel }) {
            draft = updated
        }
    }

    private func moveRule(id: Int64, to destinationIndex: Int) {
        let reordered = RuleSearchMatcher.move(rules: model.rules, id: id, to: destinationIndex)
        model.reorderRules(reordered)
        if let sel = selection, let updated = model.rules.first(where: { $0.id == sel }) {
            draft = updated
        }
    }

    /// Changes whenever the tag counts may have: a rule's tags, state or hits, or a
    /// tag's bookings.
    private var tagCountsKey: [Int64] {
        var key: [Int64] = []
        for r in model.rules where !r.tagIds.isEmpty {
            key += [r.id, r.enabled ? 1 : 0, Int64(r.matchCount)] + r.tagIds + [-1]
        }
        for t in model.tags { key += [t.id, Int64(t.bookingCount)] }
        return key
    }

    private func color(of rule: Rule) -> String {
        model.categories.first { $0.id == rule.categoryId }?.colorHex ?? "#8E8E93"
    }

    private func categoryName(_ id: Int64) -> String {
        if id == 0 { return String(localized: "Nur Tags") }
        return model.categories.first { $0.id == id }?.path ?? "?"
    }

    private func tagNames(_ ids: [Int64]) -> String {
        model.tags.filter { ids.contains($0.id) }.map { "#" + $0.name }.joined(separator: " ")
    }

    private func newRule() {
        compactColumn = .detail
        selection = nil
        draft = model.newRuleDraft()
        draftRevision &+= 1  // a fresh form, also when another new rule was open: its name gets the focus
    }

    private func save(_ rule: Rule, onlyUncategorized: Bool) {
        guard !isSaving else { return }
        isSaving = true
        let revision = draftRevision
        Task {
            defer { isSaving = false }
            do {
                guard let saved = try await model.saveRule(rule, onlyUncategorized: onlyUncategorized) else { return }
                if revision == draftRevision, let updated = model.rules.first(where: { $0.id == saved.id }) {
                    if !filteredRules.contains(where: { $0.id == saved.id }) { searchText = "" }
                    selection = saved.id
                    draft = updated
                }
                switch saved.application {
                case .success(0):
                    model.toast = saved.skips.summary.map { String(localized: "Regel gespeichert – keine Buchungen geändert. Übersprungen: \($0).") }
                        ?? String(localized: "Regel gespeichert – keine Buchungen geändert")
                case .success(let count):
                    model.toast = String(localized: "Regel gespeichert – geänderte Buchungen: \(count)")
                case .failure(let error):
                    model.ruleSaveFailed(String(localized: "Regel gespeichert, Anwenden fehlgeschlagen"), describe(error))
                }
            } catch {
                model.ruleSaveFailed(String(localized: "Regel konnte nicht gespeichert werden"), describe(error))
            }
        }
    }

    private func delete(_ rule: Rule) {
        model.deleteRule(rule.id)
        compactColumn = .sidebar
        selection = nil
        draft = nil
    }
}

struct RuleForm: View {
    @Environment(AppModel.self) private var model
    @Binding var rule: Rule
    let onSave: (Rule, Bool) -> Void
    let onDelete: (Rule) -> Void

    @State private var showSaveScope = false
    @State private var minText = ""
    @State private var maxText = ""
    @State private var direction = 0

    /// A search expression can name amounts (`amount<-500`). For every kind: switching the kind keeps the text.
    private static let patternPrivacy: ReportRedaction = [.personal, .amounts]

    var body: some View {
        let preview = model.preview(rule)
        VStack(spacing: 0) {
            Form {
                Section {
                    TextField("Name", text: $rule.name).sensitive().focusedOnAppear(rule.id == 0)
                    Picker("Kategorie", selection: $rule.categoryId) {
                        // a rule may only add tags (#580)
                        Text("Keine (nur Tags)").tag(Int64(0))
                        Divider()
                        ForEach(model.categories) { c in
                            Text(String(repeating: "    ", count: Int(c.depth)) + c.name).tag(c.id)
                        }
                    }
                    .sensitive(.labels)
                    RuleTagsField(tagIds: $rule.tagIds)
                    Toggle("Aktiv", isOn: $rule.enabled)
                } header: {
                    Text("Regel").appSectionHeader()
                } footer: {
                    Text(rule.categoryId == 0 && rule.tagIds.isEmpty
                         ? "Die Regel braucht eine Kategorie oder mindestens einen Tag."
                         : "Tags werden nur hinzugefügt, nie entfernt. Jede passende Regel gibt ihre Tags dazu; die Kategorie kommt von der ersten passenden Regel mit Kategorie.")
                        .appFont(.caption)
                        .foregroundStyle(rule.categoryId == 0 && rule.tagIds.isEmpty ? Theme.warning : .secondary)
                        .leadingFooter()
                }
                Section {
                    if rule.matchKind != .expression {
                        Picker("Suchen in", selection: $rule.field) {
                            Text("Name, Verwendungszweck und Buchungstext").tag(RuleField.any)
                            Text("Name").tag(RuleField.counterparty)
                            Text("Verwendungszweck").tag(RuleField.purpose)
                            Text("Buchungstext").tag(RuleField.bookingText)
                            Text("IBAN").tag(RuleField.counterpartyIban)
                        }
                    }
                    Picker("Art", selection: $rule.matchKind) {
                        Text("Stichwörter").tag(MatchKind.keyword)
                        Text("Regulärer Ausdruck").tag(MatchKind.regex)
                        Text("Suchausdruck").tag(MatchKind.expression)
                        Text("Umbuchungen").tag(MatchKind.counterBooking)
                    }
                    #if os(macOS)
                    .pickerStyle(.segmented)
                    #else
                    .pickerStyle(.menu) // four segments are too narrow on the iPhone
                    #endif
                    if rule.matchKind != .expression {
                        Toggle("Groß-/Kleinschreibung beachten", isOn: $rule.caseSensitive)
                    }
                } header: { Text("Treffer").appSectionHeader() }
                Section {
                    TextField("Muster", text: $rule.pattern, prompt: Text(placeholder), axis: .vertical)
                        .labelsHidden()
                        .textFieldStyle(.plain)
                        .multilineTextAlignment(.leading)
                        .lineLimit(3...10)
                        .appFont(.body, design: .monospaced)
                        .autocorrectionDisabled()
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .sensitive(Self.patternPrivacy)
                } header: {
                    Text("Muster").appSectionHeader()
                } footer: {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Beispiel: \(placeholder)")
                            .appFont(.caption, design: .monospaced)
                            .textSelection(.enabled)
                        if rule.matchKind == .expression {
                            Text("Mit AND, OR, NOT, Klammern, „Wortgruppen“, * und ?, /Regex/, Feldern wie name: oder purpose: und Beträgen wie amount<0.")
                        } else if rule.matchKind == .keyword {
                            #if os(macOS)
                            Text("Stichwörter mit | trennen oder eines pro Zeile (neue Zeile mit ⌥↩).")
                            #else
                            Text("Stichwörter mit | trennen oder eines pro Zeile.")
                            #endif
                        } else if rule.matchKind == .counterBooking {
                            Text("Erkennt Umbuchungen an der IBAN eines eigenen Kontos. Ohne IBAN braucht es eine eindeutige Gegenbuchung auf einem eigenen Konto und eines dieser Wörter oder eine neutrale Kategorie auf einer der beiden Seiten. Kreditkartenabrechnungen (bis 7 Tage Abstand) und Buchungen von Zahlungsdiensten wie PayPal erkennt sie auch ohne diese Wörter.")
                        }
                    }
                    .appFont(.caption)
                    .foregroundStyle(.secondary)
                    .leadingFooter()
                }
                Section {
                    Picker("Richtung", selection: $direction) {
                        Text("Alle").tag(0)
                        Text("Nur Ausgaben").tag(1)
                        Text("Nur Einnahmen").tag(2)
                    }
                    .pickerStyle(.segmented)
                    RuleAccountPicker(accountIds: $rule.accountIds)
                } header: { Text("Betrag").appSectionHeader() }
                Section {
                    if let err = preview.error {
                        Label {
                            Text(err).sensitive(Self.patternPrivacy) // quotes the pattern
                        } icon: {
                            Image(systemName: "exclamationmark.triangle.fill")
                        }
                        .foregroundStyle(Theme.warning)
                    } else {
                        Text("\(preview.matches.count >= 200 ? "200+" : String(preview.matches.count)) passende Buchungen")
                            .appFont(.headline)
                        ForEach(preview.matches.prefix(40)) { b in
                            HStack {
                                Text(DateText.medium(b.bookingDate)).foregroundStyle(.secondary).monospacedDigit()
                                Text(b.counterparty).lineLimit(1).sensitive()
                                Spacer()
                                if b.categorySource == .manual && rule.categoryId != 0 {
                                    Image(systemName: "hand.raised.fill").foregroundStyle(.secondary).help("Manuell kategorisiert")
                                }
                                Text(Money.format(b.amountCents, currency: b.currency)).monospacedDigit().foregroundStyle(Money.ink(b.amountCents))
                                    .sensitive(.amounts)
                            }
                            .appFont(.callout)
                        }
                    }
                } header: {
                    Text("Live-Vorschau").appSectionHeader()
                }
            }
            .formStyle(.grouped)
            Divider()
            HStack {
                if rule.id != 0 {
                    Button("Regel löschen …", role: .destructive) { onDelete(rule) }
                }
                Spacer()
                Button("Speichern & anwenden") { showSaveScope = true }
                    .keyboardShortcut(.defaultAction)
                    .buttonStyle(.borderedProminent)
                    .disabled(rule.pattern.trimmingCharacters(in: .whitespaces).isEmpty || preview.error != nil
                              || (rule.categoryId == 0 && rule.tagIds.isEmpty))
                    .confirmationDialog("Auf welche Buchungen soll die Regel angewendet werden?",
                                        isPresented: $showSaveScope, titleVisibility: .visible) {
                        Button("Nur unkategorisierte Buchungen") { onSave(rule, true) }
                        Button("Alle Buchungen", role: rule.categoryId == 0 ? nil : .destructive) {
                            onSave(rule, false)
                        }
                        Button("Abbrechen", role: .cancel) {}
                    } message: {
                        if rule.categoryId != 0 {
                            Text("Bei „Alle Buchungen“ kann die Regel auch manuell gesetzte Kategorien überschreiben.")
                        }
                    }
            }
            .padding(12)
        }
        .onAppear(perform: syncDirection)
        .onChange(of: rule.id) { _, _ in syncDirection() }
        .onChange(of: direction) { _, d in
            switch d {
            case 1: rule.minAmountCents = nil; rule.maxAmountCents = 0
            case 2: rule.minAmountCents = 1; rule.maxAmountCents = nil
            default: rule.minAmountCents = nil; rule.maxAmountCents = nil
            }
        }
    }

    private var placeholder: String {
        switch rule.matchKind {
        case .keyword: "REWE | EDEKA | ALDI"
        case .regex: #"^DB\s+(Fernverkehr|Vertrieb)"#
        case .expression: #"name:REWE OR purpose:"Bahn AG""#
        case .counterBooking: "Umbuchung | Übertrag"
        }
    }

    private func syncDirection() {
        if rule.maxAmountCents == 0 { direction = 1 } else if rule.minAmountCents == 1 { direction = 2 } else { direction = 0 }
    }
}

/// The rule list's counts: bookings the rule categorised and, for a rule that adds
/// tags, its matching bookings that carry all of them (#580) – "8", "1 | 3", "– | 2".
/// Which rule gave a tag is not stored, so the second number counts every matching
/// booking with those tags.
private struct RuleCountBadge: View {
    let rule: Rule
    /// nil: no tags, paused, or not counted yet.
    let tagged: UInt32?

    private var categorised: String? {
        rule.categoryId == 0 ? nil : "\(rule.matchCount)"
    }

    private var label: String? {
        switch (categorised, tagged) {
        case let (c?, t?): "\(c) | \(t)"
        case let (c?, nil): c
        case let (nil, t?): "– | \(t)"
        case (nil, nil): nil
        }
    }

    private var explanation: String {
        var parts: [String] = []
        if rule.categoryId != 0 {
            parts.append(String(localized: "Von dieser Regel kategorisiert: \(Int(rule.matchCount))"))
        }
        if let tagged {
            parts.append(String(localized: "Passend und mit ihren Tags: \(Int(tagged))"))
        }
        return parts.joined(separator: "\n")
    }

    var body: some View {
        if let label {
            Text(label)
                .appFont(.caption, monospacedDigit: true)
                .fixedSize()
                .padding(.horizontal, 6).padding(.vertical, 1)
                .background(Capsule().fill(.quaternary))
                .help(explanation)
                .accessibilityLabel(Text(explanation))
        }
    }
}
