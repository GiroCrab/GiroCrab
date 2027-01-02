import SwiftUI
import GiroCrabCore

/// ⌘K command palette: views, actions, accounts, categories, tags (Mac), merchants.
struct CommandPaletteView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.reportRedaction) private var redaction
    @Environment(\.dismiss) private var dismiss
    #if os(macOS)
    @Environment(\.openSettings) private var openSettings
    @Environment(\.openWindow) private var openWindow
    #endif
    @State private var query = ""
    @State private var index = 0
    @FocusState private var focused: Bool

    struct Item: Identifiable {
        let id = UUID()
        let title: String
        let subtitle: String
        let symbol: String
        /// What the bug report hides of the title (account, payee, group
        /// or category names) and of the subtitle (a category path).
        var hides: ReportRedaction = []
        var subtitleHides: ReportRedaction = []
        /// What the row shows instead of `title` (a name masked inside it);
        /// the search still matches `title`, so a capture keeps the list.
        var shownTitle: String?
        /// Commands that may open a bank prompt start after the palette sheet closes.
        var runsAfterDismiss = false
        let action: () -> Void
    }

    #if os(macOS)
    /// „Ansicht anpassen“ and one entry per option of its directory (`ViewOption`).
    static func customizeItems(_ model: AppModel, open: @escaping () -> Void) -> [Item] {
        let window = String(localized: "Ansicht anpassen")
        func item(_ title: String, _ subtitle: String, _ tab: ViewTab) -> Item {
            Item(title: title, subtitle: subtitle, symbol: "slider.horizontal.3") {
                model.viewTab = tab
                open()
            }
        }
        return [item(window, String(localized: "Ansicht"), model.tabForOpenPage)]
            + [item(String(localized: "Seitenleiste anpassen"), "\(window) › \(ViewTab.sidebar.title)", .sidebar),
               item(String(localized: "Auswertungen in der Übersicht anzeigen"), "\(window) › \(ViewTab.list.title)", .list)]
            + ViewOption.all.compactMap { option in
                option.name.map { item($0, "\(window) › \(option.tab.title)", option.tab) }
            }
    }

    /// The bookings without a category, under the name the user gave them; the sidebar can hide their row.
    static func uncategorizedItem(_ model: AppModel) -> Item {
        Item(title: model.uncategorizedLabel, subtitle: String(localized: "Kategorien"), symbol: "questionmark.folder", hides: .labels) {
            model.selectScope(.all) // the entry covers every booking, like the sidebar's row and its count
            model.interactiveSidebarSelection = .uncategorized
        }
    }

    /// The tags of the sidebar; its „Tags“ section can be folded or hidden.
    static func tagItems(_ model: AppModel) -> [Item] {
        model.tags.map { tag in
            Item(title: tag.name, subtitle: String(localized: "Tags"), symbol: "tag", hides: .tagNames) {
                model.interactiveSidebarSelection = .tag(tag.id)
            }
        }
    }
    #endif

    private var items: [Item] {
        var out: [Item] = []
        let action = String(localized: "Aktion")
        switch model.presentation {
        case .securities:
            for tab in DepotTab.allCases {
                out.append(Item(title: tab.titleText, subtitle: String(localized: "Ansicht"), symbol: "rectangle.split.3x1") { model.depotTab = tab })
            }
        case .tangible:
            break
        case .bookings:
            for s in BookingScope.ordered {
                out.append(Item(title: s.title, subtitle: String(localized: "Ansicht"), symbol: "rectangle.split.3x1") { model.selectScope(s) })
            }
        }
        if model.canOpenNewTransfer {
            out.append(Item(title: String(localized: "Überweisung senden"), subtitle: "\(action) · ⌘N", symbol: "paperplane") { model.openTransfer() })
        }
        if !model.bankingBlocksAll {
            out.append(Item(title: String(localized: "Alle Konten abrufen"), subtitle: "\(action) · ⌘R", symbol: "arrow.triangle.2.circlepath") { model.requestSyncAll() })
        }
        #if os(macOS)
        if let accountID = model.selectedAccountForSync?.id {
            let vaultRevision = model.vaultRevision
            out.append(Item(title: String(localized: "Ausgewähltes Konto abrufen"), subtitle: "\(action) · ⇧⌘R",
                            symbol: "arrow.clockwise", runsAfterDismiss: true) {
                guard model.vaultRevision == vaultRevision else { return }
                model.requestSelectedAccountSync(expectedAccountID: accountID)
            })
        } else if model.canSyncPickedAccounts {
            out.append(Item(title: String(localized: "Ausgewählte Konten abrufen"), subtitle: "\(action) · ⇧⌘R",
                            symbol: "arrow.clockwise", runsAfterDismiss: true) { model.requestPickedAccountsSync() })
        }
        #endif
        out.append(Item(title: String(localized: "Regeln bearbeiten"), subtitle: action, symbol: "wand.and.stars") { model.openRuleEditor() })
        out.append(Item(title: String(localized: "Umsätze exportieren"), subtitle: action, symbol: "square.and.arrow.up") {
            model.afterPaletteDismiss = { model.openBookingExport() }
        })
        out.append(Item(title: String(localized: "Buchungen drucken"), subtitle: "\(action) · ⌘P", symbol: "printer") {
            // once the palette sheet is gone: one sheet at a time
            model.afterPaletteDismiss = { model.showPrintSheet = true }
        })
        out.append(Item(title: String(localized: "Wiederkehrende Buchungen"), subtitle: action, symbol: "repeat") { model.showRecurringSheet = true })
        out.append(Item(title: String(localized: "Zeitraum: Seit letztem Gehalt"), subtitle: String(localized: "Ansicht"), symbol: "banknote") { model.interactivePeriod = .sinceSalary })
        out.append(Item(title: String(localized: "Zeitraum: 12 Monate"), subtitle: String(localized: "Ansicht"), symbol: "calendar") { model.interactivePeriod = .months12 })
        let previousYear = Period.previousYear()
        out.append(Item(title: String(localized: "Zeitraum: \(previousYear.title)"), subtitle: String(localized: "Ansicht"), symbol: "calendar") { model.interactivePeriod = previousYear })
        out.append(Item(title: String(localized: "Zeitraum: Benutzerdefiniert …"), subtitle: String(localized: "Ansicht"), symbol: "calendar.badge.clock") {
            // once the palette sheet is gone, so the popover can anchor
            model.afterPaletteDismiss = { model.showCustomPeriod = true }
        })
        if let b = model.selectedBooking {
            out.append(Item(title: String(localized: "„\(b.merchant.name)“ kategorisieren"), subtitle: "\(action) · C", symbol: "tag", hides: .personal) { model.showCategorizer = true })
            out.append(Item(title: String(localized: "Regel für „\(b.merchant.name)“ erstellen"), subtitle: "\(action) · R", symbol: "wand.and.stars", hides: .personal) { model.openRuleEditor(from: b) })
        }
        out.append(Item(title: String(localized: "Historie & Kategorien importieren"), subtitle: action, symbol: "square.and.arrow.down.on.square") { model.openMoneyMoneyImport() })
        out.append(Item(title: String(localized: "Regeln jetzt anwenden"), subtitle: action, symbol: "play") { model.applyAllRules() })
        #if os(macOS)
        out.append(Item(title: String(localized: "Einstellungen"), subtitle: "\(action) · ⌘,", symbol: "gearshape") { openSettings() })
        #else
        out.append(Item(title: String(localized: "Einstellungen"), subtitle: action, symbol: "gearshape") { model.showSettings = true })
        #endif
        #if os(macOS)
        for mode in ViewMode.allCases where mode != model.viewMode {
            out.append(Item(title: mode.menuTitle, subtitle: String(localized: "Ansicht") + " · ⌥⌘E", symbol: "switch.2") {
                model.switchView(to: mode)
            })
        }
        out += Self.customizeItems(model) { openWindow(id: ViewCustomizeWindow.id) }
        #endif
        out.append(Item(title: String(localized: "Alle Konten"), subtitle: String(localized: "Konten"), symbol: "square.grid.2x2") { model.interactiveSidebarSelection = .allAccounts })
        out.append(Item(title: String(localized: "Neue Umsätze"), subtitle: String(localized: "Konten"), symbol: "tray.full") { model.interactiveSidebarSelection = .newBookings })
        #if os(macOS)
        out.append(Item(title: String(localized: "Vermögen"), subtitle: String(localized: "Konten"), symbol: "chart.pie") { model.interactiveSidebarSelection = .wealth })
        #endif
        out.append(Item(title: String(localized: "Geplant"), subtitle: String(localized: "Konten"), symbol: "calendar.badge.clock") { model.interactiveSidebarSelection = .planned })
        out.append(Item(title: String(localized: "Lastschriften"), subtitle: String(localized: "Konten"), symbol: "arrow.down.left.arrow.up.right.square") { model.interactiveSidebarSelection = .directDebits })
        out.append(Item(title: String(localized: "Abos & Verträge"), subtitle: String(localized: "Konten"), symbol: "repeat.circle") { model.interactiveSidebarSelection = .subscriptions })
        #if os(macOS)
        out.append(Item(title: String(localized: "Belege & Postbox"), subtitle: String(localized: "Konten"), symbol: "doc.on.doc") { model.interactiveSidebarSelection = .documents })
        #endif
        out.append(Item(title: String(localized: "Neue Kontogruppe"), subtitle: "\(action) · ⇧⌘N", symbol: "folder.badge.plus") { model.groupDialog = .create() })
        out.append(Item(title: String(localized: "Kontogruppen bearbeiten"), subtitle: action, symbol: "slider.horizontal.3") { model.openGroupManager() })
        out.append(Item(title: String(localized: "Kategorien bearbeiten"), subtitle: action, symbol: "slider.horizontal.3") { model.openCategoryManager() })
        out.append(Item(title: String(localized: "Neue Hauptkategorie"), subtitle: action, symbol: "plus.square") {
            model.afterPaletteDismiss = { model.newCategoryRequest = NewCategoryRequest(parent: nil) }
        })
        out.append(Item(title: String(localized: "Neues Darlehen"), subtitle: action, symbol: "car") { model.openLoanEditor(.create) })
        out.append(Item(title: String(localized: "Neues Sachwerte-Konto"), subtitle: action, symbol: "diamond") { model.createTangibleAccount() })
        out.append(Item(title: String(localized: "Neues Offline-Konto"), subtitle: action, symbol: "banknote") {
            model.afterPaletteDismiss = { model.runInOwnVault { model.offlineStore.showNewAccount = true } }
        })
        if model.canAddManualBooking {
            out.append(Item(title: String(localized: "Neue Buchung"), subtitle: "\(action) · ⌥⌘N", symbol: "plus") {
                model.afterPaletteDismiss = { model.openManualBooking() }
            })
        }
        if case .account(let id) = model.sidebarSelection, model.isTangible(id) {
            out.append(Item(title: String(localized: "Sachwert hinzufügen"), subtitle: action, symbol: "plus") { model.openAssetEditor(accountId: id) })
        }
        if case .account(let id) = model.sidebarSelection, let loan = model.manualLoan(id) {
            out.append(Item(title: String(localized: "Stand von „\(loan.setup.name)“ neu setzen"), subtitle: action, symbol: "calendar.badge.clock", hides: .personal) { model.openLoanEditor(.anchor, accountId: id) })
        }
        for m in AccountSidebarMode.allCases where m != model.accountView {
            out.append(Item(title: m.switchTitle, subtitle: String(localized: "Ansicht"), symbol: m.symbol) { model.accountView = m })
        }
        for b in model.bankGroups {
            out.append(Item(title: b.name, subtitle: String(localized: "Bank · \(accountCountText(b.accounts.count))"), symbol: b.sfSymbol) {
                model.accountView = .byBank
                model.interactiveSidebarSelection = .bank(b.id)
            })
        }
        for g in model.namedUserGroups {
            out.append(Item(title: g.name, subtitle: String(localized: "Gruppe · \(accountCountText(g.accounts.count))"), symbol: g.sfSymbol, hides: .labels) {
                model.accountView = .byGroup
                model.interactiveSidebarSelection = .userGroup(g.uuid)
            })
        }
        if case .account(let id) = model.sidebarSelection, let a = model.account(for: id) {
            for g in model.namedUserGroups where g.uuid != a.userGroupUuid {
                out.append(Item(title: String(localized: "„\(a.name)“ nach „\(g.name)“ verschieben"), subtitle: action, symbol: "folder", hides: .labels,
                                shownTitle: String(localized: "„\(redaction.masking(a.name))“ nach „\(g.name)“ verschieben")) { model.moveAccount(a.id, to: g.uuid) })
            }
        }
        for a in model.allAccounts {
            out.append(Item(title: a.name, subtitle: String(localized: "Konto · \(a.bankName)"), symbol: a.sfSymbol, hides: .personal) { model.interactiveSidebarSelection = .account(a.id) })
        }
        #if os(macOS)
        out.append(Self.uncategorizedItem(model))
        #endif
        for c in model.categories {
            out.append(Item(title: c.name, subtitle: String(localized: "Kategorie · \(c.path)"), symbol: c.sfSymbol, hides: .labels, subtitleHides: .labels) { model.interactiveSidebarSelection = .category(c.id) })
        }
        #if os(macOS)
        out += Self.tagItems(model)
        #endif
        var seen = Set<String>()
        for b in model.bookings where seen.insert(b.merchant.key).inserted && seen.count < 300 {
            let name = b.merchant.name
            out.append(Item(title: name, subtitle: String(localized: "Händler suchen"), symbol: "magnifyingglass", hides: .personal) { model.searchText = name })
        }
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        guard !q.isEmpty else { return Array(out.prefix(14)) }
        return out.filter { $0.title.lowercased().contains(q) || $0.subtitle.lowercased().contains(q) }.prefix(14).map { $0 }
    }

    var body: some View {
        let list = items
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Image(systemName: "command").foregroundStyle(Theme.secondary)
                TextField("Befehl, Konto, Kategorie oder Händler …", text: $query)
                    .textFieldStyle(.plain)
                    .appFont(.title3)
                    .focused($focused)
                    .onSubmit { run(list) }
                    .onKeyPress(.downArrow) { index = min(index + 1, max(list.count - 1, 0)); return .handled }
                    .onKeyPress(.upArrow) { index = max(index - 1, 0); return .handled }
                    .onKeyPress(.escape) { dismiss(); return .handled }
            }
            .padding(14)
            Divider()
            ScrollView {
                VStack(spacing: 2) {
                    ForEach(Array(list.enumerated()), id: \.element.id) { i, item in
                        // A real button: VoiceOver and Full Keyboard Access can run it.
                        Button { index = i; run(list) } label: {
                        HStack(spacing: 10) {
                            Image(systemName: item.symbol).frame(width: 20).foregroundStyle(i == index ? Theme.accent : Theme.secondary)
                            Text(item.shownTitle ?? item.title).foregroundStyle(Theme.text).sensitive(item.hides)
                            Spacer()
                            Text(item.subtitle).appFont(.caption).foregroundStyle(Theme.secondary).sensitive(item.subtitleHides)
                        }
                        .padding(.horizontal, 12).padding(.vertical, 7)
                        .background(RoundedRectangle(cornerRadius: 7).fill(i == index ? Theme.selection : Color.clear))
                        .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(i == index ? .isSelected : [])
                    }
                }
                .padding(8)
            }
            .frame(height: 380)
        }
        .macFrame(width: 560)
        .background(Theme.card)
        .onAppear {
            #if os(iOS)
            // screenshot inventory (`scripts/ui-shots.py`): the keyboard would cover the list
            focused = LaunchOptions.current.demoSheetName != "palette"
            #else
            focused = true
            #endif
        }
        .onChange(of: query) { _, _ in index = 0 }
    }

    private func run(_ list: [Item]) {
        guard list.indices.contains(index) else { return }
        let item = list[index]
        if item.runsAfterDismiss {
            model.afterPaletteDismiss = item.action
            dismiss()
            return
        }
        let action = item.action
        dismiss()
        DispatchQueue.main.async { action() }
    }
}

/// The sheet needs only the balance per currency, independent of the async KPI shares.
struct CategorizerAmounts: View {
    @Environment(\.reportRedaction) private var redaction
    let amounts: [String]

    init(_ bookings: [Booking]) {
        amounts = SelectionTotal.grouped(bookings, shares: [:]).map {
            Money.format($0.cents, currency: $0.currency)
        }
    }

    var body: some View {
        TagFlow(spacing: 8) {
            ForEach(amounts.indices, id: \.self) { index in
                // Keep mask widths and line breaks independent of the hidden values.
                Text(redaction.masking(amounts[index], .amounts))
                    .appFont(.caption, monospacedDigit: true)
                    .foregroundStyle(Theme.secondary)
                    .sensitive(.amounts)
            }
        }
    }
}

/// "C": pick a category for the selected booking (type to filter).
struct CategorizerSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @FocusState private var focused: Bool
    /// "Neue Kategorie „…“ anlegen" (#3053): shown over this sheet, so the selection stays.
    @State private var newCategory: NewCategoryRequest?
    @State private var created = false
    @State private var highlighted: Choice?

    /// Arrow keys follow the visible chips in reading order, skipping headers.
    /// Keep the keyboard cursor separate from the category already assigned.
    enum Choice: Hashable {
        case category(Int64)
        case create

        /// With no offset, Return confirms the cursor or the first result.
        static func target(from current: Choice?, by step: Int = 0, in choices: [Choice]) -> Choice? {
            guard let current, let index = choices.firstIndex(of: current) else {
                return step < 0 ? choices.last : choices.first
            }
            return choices[min(max(index + step, 0), choices.count - 1)]
        }
    }

    /// The name a new category would get from `query`: nil when it is empty or a
    /// category already has that name or path (ignoring case).
    static func newCategoryName(for query: String, among categories: [GiroCrabCore.Category]) -> String? {
        let name = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return nil }
        let taken = categories.contains {
            $0.editName.caseInsensitiveCompare(name) == .orderedSame || $0.path.caseInsensitiveCompare(name) == .orderedSame
        }
        return taken ? nil : name
    }

    /// Pickable categories under one top-level category (`root == nil`:
    /// top-level categories without sub-categories, shown first without a header).
    struct Group: Identifiable {
        var root: GiroCrabCore.Category?
        var items: [GiroCrabCore.Category]
        var id: Int64 { root?.id ?? -1 }
    }

    /// Pickable categories (sub-categories and childless top-level ones)
    /// matching the query, grouped by their top-level category in sidebar order.
    private var groups: [Group] {
        let all = model.categories
        let byID = Dictionary(all.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        let parents = Set(all.compactMap(\.parentId))
        let q = query.lowercased()
        var loose: [GiroCrabCore.Category] = []
        var order: [Int64] = []
        var byRoot: [Int64: [GiroCrabCore.Category]] = [:]
        for c in all where c.parentId != nil || !parents.contains(c.id) {
            if !q.isEmpty, !c.path.lowercased().contains(q) { continue }
            guard c.parentId != nil else { loose.append(c); continue }
            var root = c
            for _ in 0..<32 { guard let p = root.parentId, let parent = byID[p] else { break }; root = parent }
            if byRoot[root.id] == nil { order.append(root.id) }
            byRoot[root.id, default: []].append(c)
        }
        var out: [Group] = loose.isEmpty ? [] : [Group(root: nil, items: loose)]
        out += order.map { Group(root: byID[$0], items: byRoot[$0] ?? []) }
        return out
    }

    /// Chip label: the path below the top-level category ("Restaurant › Lieferdienst"),
    /// so deeper levels stay recognisable inside their group.
    private func title(for c: GiroCrabCore.Category) -> String {
        guard c.depth > 1 else { return c.name }
        var names = [c.name]
        var next = c.parentId
        while let id = next, names.count < 32, let p = model.categories.first(where: { $0.id == id }), p.parentId != nil {
            names.insert(p.name, at: 0)
            next = p.parentId
        }
        return names.joined(separator: " › ")
    }

    var body: some View {
        let groups = groups
        let newName = Self.newCategoryName(for: query, among: model.categories)
        let choices: [Choice] = groups.flatMap { $0.items.map { Choice.category($0.id) } }
            + (newName == nil ? [] : [.create])
        VStack(alignment: .leading, spacing: 12) {
            if model.isMultiSelection {
                let many = model.selectedBookings
                VStack(alignment: .leading, spacing: 2) {
                    Text("\(many.count) Buchungen kategorisieren").appFont(.headline)
                    CategorizerAmounts(many)
                }
            } else if let b = model.selectedBooking {
                HStack(spacing: 10) {
                    MerchantSignet(merchant: b.merchant, categorySymbol: b.categorySymbol)
                    VStack(alignment: .leading) {
                        Text(b.merchant.name).appFont(.headline).sensitive()
                        CategorizerAmounts([b])
                    }
                    Spacer()
                }
            }
            TextField("Kategorie suchen …", text: $query)
                .textFieldStyle(.roundedBorder)
                .focused($focused)
                #if os(macOS)
                .onKeyPress(keys: [.downArrow, .upArrow, .leftArrow, .rightArrow]) { press in
                    guard press.modifiers.isDisjoint(with: [.command, .control, .option, .shift]),
                          !choices.isEmpty else { return .ignored }
                    if !query.isEmpty && (press.key == .leftArrow || press.key == .rightArrow) { return .ignored }
                    let forward = press.key == .downArrow || press.key == .rightArrow
                    highlighted = Choice.target(from: highlighted, by: forward ? 1 : -1, in: choices)
                    return .handled
                }
                .onChange(of: query) { _, _ in highlighted = nil }
                #endif
                .onSubmit {
                    switch Choice.target(from: highlighted, in: choices) {
                    case .category(let id): pick(id)
                    case .create: if let newName { create(newName) }
                    case nil: break
                    }
                }
            ScrollViewReader { proxy in
                ScrollView {
                    results(groups, newName: newName)
                        .id("results")
                }
                #if os(macOS)
                .onChange(of: highlighted) { _, choice in
                    switch choice {
                    case .category(let id): proxy.scrollTo(id)
                    case .create: proxy.scrollTo(Choice.create)
                    case nil: break
                    }
                }
                .onChange(of: query) { _, _ in proxy.scrollTo("results", anchor: .top) }
                #endif
            }
            .frame(height: 300)
            HStack {
                Button("Kategorie entfernen") { pick(nil) }
                Spacer()
                Button("Abbrechen", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
            }
        }
        .padding(20)
        .macFrame(width: 560)
        .onAppear { focused = true }
        .capturableSheet(item: $newCategory, onDismiss: { if created { dismiss() } }) { request in
            NewCategorySheet(request: request, onCreate: { created = true }).environment(model)
        }
    }

    private func results(_ groups: [Group], newName: String?) -> some View {
        let assigned = currentCategory
        // Keep every group's grid reachable by scrollTo, even when its header
        // is offscreen. Each grid still creates its chips lazily.
        return VStack(alignment: .leading, spacing: 10) {
            ForEach(groups) { group in
                VStack(alignment: .leading, spacing: 6) {
                    if let root = group.root {
                        Label(root.name, systemImage: root.sfSymbol)
                            .appFont(.caption, weight: .semibold)
                            .foregroundStyle(Theme.secondary)
                            .sensitive(.labels)
                            .accessibilityAddTraits(.isHeader)
                    }
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 6)], spacing: 6) {
                        ForEach(group.items) { c in
                            CategoryChip(category: c, selected: assigned == c.id, title: title(for: c)) { pick(c.id) }
                                .help(c.path)
                                .accessibilityLabel(c.path)
                                .overlay { cursor(.category(c.id)) }
                        }
                    }
                }
            }
            if let newName {
                Button { create(newName) } label: {
                    Label("Neue Kategorie „\(newName)“ anlegen …", systemImage: "plus.circle")
                        .appFont(.body)
                        .sensitive(.labels)
                }
                .buttonStyle(.borderless)
                .overlay { cursor(.create) }
                .id(Choice.create)
            }
        }
    }

    @ViewBuilder private func cursor(_ choice: Choice) -> some View {
        if highlighted == choice {
            RoundedRectangle(cornerRadius: 9)
                .strokeBorder(Theme.accent, style: StrokeStyle(lineWidth: 2, dash: [4, 2]))
                .allowsHitTesting(false)
        }
    }

    /// The new category's sheet for the bookings this dialog categorizes.
    private func create(_ name: String) {
        let targets = model.isMultiSelection ? model.selectedBookings : model.selectedBooking.map { [$0] } ?? []
        newCategory = NewCategoryRequest(parent: nil, bookings: targets, name: name, choosesParent: true)
    }

    /// The category all selected bookings share (marked), else none.
    private var currentCategory: Int64? {
        let ids = Set((model.isMultiSelection ? model.selectedBookings : model.selectedBooking.map { [$0] } ?? []).map(\.categoryId))
        return ids.count == 1 ? ids.first! : nil
    }

    private func pick(_ id: Int64?) {
        if model.isMultiSelection {
            model.setCategory(id, for: model.selectedBookings)
        } else if let b = model.selectedBooking {
            model.setCategory(id, for: b)
        }
        dismiss()
    }
}
