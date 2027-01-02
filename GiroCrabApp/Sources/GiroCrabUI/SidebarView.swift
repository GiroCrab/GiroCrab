import SwiftUI
import GiroCrabCore
#if os(macOS)
import AppKit
#endif

/// Modifier inspection shared by sidebar disclosure controls.
enum SidebarInput {
    /// Option-click (macOS) collapses/expands a node together with every descendant.
    static var isOptionPressed: Bool {
        #if os(macOS)
        NSEvent.modifierFlags.contains(.option)
        #else
        false
        #endif
    }
}

#if os(macOS)
/// Handles sidebar double-clicks, clicks AppKit does not report and select-all without changing row gestures.
private struct SidebarInputMonitor: NSViewRepresentable {
    let chevronIndent: () -> CGFloat?
    let onDoubleClick: (Bool) -> Void
    /// Mouse down on the only selected row of the table; what it returns runs once it was a single click.
    let onOnlySelectedRow: (SidebarItem) -> (() -> Void)?
    let onSelectAll: () -> Bool

    final class Coordinator {
        var chevronIndent: () -> CGFloat?
        var onDoubleClick: (Bool) -> Void
        var onOnlySelectedRow: (SidebarItem) -> (() -> Void)?
        var onSelectAll: () -> Bool
        weak var hostView: NSView?
        private var monitor: Any?
        private var pendingClick: DispatchWorkItem?
        /// The click of the latest mouse down, as long as its mouse up may still show that the table did not take it.
        private var latestClick: DispatchWorkItem?

        init(chevronIndent: @escaping () -> CGFloat?, onDoubleClick: @escaping (Bool) -> Void,
             onOnlySelectedRow: @escaping (SidebarItem) -> (() -> Void)?,
             onSelectAll: @escaping () -> Bool) {
            self.chevronIndent = chevronIndent
            self.onDoubleClick = onDoubleClick
            self.onOnlySelectedRow = onOnlySelectedRow
            self.onSelectAll = onSelectAll
        }

        func install() {
            guard monitor == nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .leftMouseUp, .keyDown]) { [weak self] event in
                guard let self else { return event }
                if event.type == .keyDown {
                    guard event.charactersIgnoringModifiers?.lowercased() == "a",
                          event.modifierFlags.intersection([.command, .shift, .option, .control]) == .command,
                          let window = self.hostView?.window, event.window === window,
                          window.isKeyWindow, window.attachedSheet == nil,
                          window.firstResponder is NSTableView,
                          self.onSelectAll() else { return event }
                    return nil
                }
                if event.type == .leftMouseUp {
                    self.latestClick?.cancel()
                    return event
                }
                self.latestClick = nil
                self.handle(event)
                return event
            }
        }

        func remove() {
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
        }

        deinit { remove() }

        private func handle(_ event: NSEvent) {
            // a double-click takes back its own first click, not an earlier click on another row
            if event.clickCount > 1 { pendingClick?.cancel() } else { pendingClick = nil }
            guard event.clickCount <= 2,
                  let host = hostView,
                  let window = host.window,
                  event.window === window,
                  window.attachedSheet == nil,
                  window.contentLayoutRect.contains(event.locationInWindow) else { return }
            let localPt = host.convert(event.locationInWindow, from: nil)
            guard host.bounds.contains(localPt) else { return }
            guard let table = enclosingTableView(from: host, windowPoint: event.locationInWindow) else { return }
            let tablePt = table.convert(event.locationInWindow, from: nil)
            let row = table.row(at: tablePt)
            guard row >= 0, table.isRowSelected(row) else { return }
            guard event.clickCount == 2 else { return handleClick(event, in: table, row: row) }
            guard let indent = chevronIndent() else { return }
            // Leave double-clicks on the disclosure chevron itself to the chevron button.
            if let rowView = table.rowView(atRow: row, makeIfNecessary: false),
               let cellView = rowView.view(atColumn: 0) as? NSView {
                let cellPt = cellView.convert(event.locationInWindow, from: nil)
                if cellPt.x < SidebarView.captionInsets.leading + indent + DisclosureChevron.width + 4 {
                    return
                }
            }
            let recursive = event.modifierFlags.contains(.option)
            DispatchQueue.main.async { [weak self] in
                self?.onDoubleClick(recursive)
            }
        }

        /// A click that leaves the table's selection as it is never reaches the List's binding. When the
        /// table takes a click, it tracks the mouse and swallows the mouse up; the default mode runs again once
        /// the click or drag is over. A click that only activates the app is not tracked: its mouse up arrives
        /// here, and it selects nothing, as on any other row. Then wait for a second click, as AppKit does before
        /// it reduces several selected rows to one.
        private func handleClick(_ event: NSEvent, in table: NSTableView, row: Int) {
            guard event.modifierFlags.isDisjoint(with: [.command, .shift, .option, .control]),
                  table.numberOfSelectedRows == 1,
                  let rowView = table.rowView(atRow: row, makeIfNecessary: false),
                  let item = SidebarHighlightOverride.item(in: rowView),
                  let completeClick = onOnlySelectedRow(item) else { return }
            let drags = NSPasteboard(name: .drag).changeCount
            let click = DispatchWorkItem { [weak self] in
                // the model outlives a window closed meanwhile
                if self?.hostView?.window?.isVisible == true { completeClick() }
            }
            latestClick = click
            RunLoop.main.perform(inModes: [.default]) { [weak self] in
                guard let self, !click.isCancelled, NSEvent.pressedMouseButtons & 1 == 0,
                      NSPasteboard(name: .drag).changeCount == drags else { return }
                self.pendingClick = click
                DispatchQueue.main.asyncAfter(deadline: .now() + NSEvent.doubleClickInterval, execute: click)
            }
        }

        private func enclosingTableView(from host: NSView, windowPoint: NSPoint) -> NSTableView? {
            var v = host.window?.contentView?.hitTest(windowPoint)
            while let cur = v {
                if cur is NSTextView || cur is NSTextField { return nil }
                if let table = cur as? NSTableView { return table }
                v = cur.superview
            }
            return nil
        }
    }

    func makeCoordinator() -> Coordinator {
        Coordinator(chevronIndent: chevronIndent, onDoubleClick: onDoubleClick,
                    onOnlySelectedRow: onOnlySelectedRow, onSelectAll: onSelectAll)
    }

    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        context.coordinator.hostView = view
        context.coordinator.install()
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {
        context.coordinator.hostView = nsView
        context.coordinator.chevronIndent = chevronIndent
        context.coordinator.onDoubleClick = onDoubleClick
        context.coordinator.onOnlySelectedRow = onOnlySelectedRow
        context.coordinator.onSelectAll = onSelectAll
    }

    static func dismantleNSView(_ nsView: NSView, coordinator: Coordinator) {
        coordinator.remove()
    }
}
#endif

/// Column 1: collapsible account sections with subtotals, then categories.
struct SidebarView: View {
    @Environment(AppModel.self) private var model
    /// The one sidebar dialog on screen (group dialogs live in `model.groupDialog`).
    @State private var dialog: SidebarDialog?
    @State private var budgetCategory: IDBox?
    /// The account whose settings sheet is open.
    @State private var editedAccount: IDBox?
    @AppStorage(ViewLayout.budgetsKey) private var showBudgets = true
    @AppStorage(ViewLayout.usedCreditAccountsKey) private var usedCreditAccounts = ""
    private var usedCreditIDs: Set<Int64> { UsedCreditDisplay.ids(usedCreditAccounts) }
    @AppStorage(SidebarDensity.defaultsKey) private var density: SidebarDensity = .defaultValue
    /// Where a drop would land: a thin line above or below one row.
    @State private var dropLine: DropLine?
    /// Collapsed state of the section headers (Kategorien lives in the model).
    @AppStorage("sidebar.accountsCollapsed") private var accountsCollapsed = false
    @AppStorage("sidebar.paymentsCollapsed") private var paymentsCollapsed = false
    @AppStorage("sidebar.documentsCollapsed") private var documentsCollapsed = false

    /// One inset for every sidebar row, so chevrons and icons share their columns.
    static let captionInsets = rowInsets
    #if os(macOS)
    private static let rowInsets = EdgeInsets(top: 0, leading: 6, bottom: 0, trailing: 6)
    #else
    private static let rowInsets = EdgeInsets(top: 0, leading: 4, bottom: 0, trailing: 6)
    #endif

    private var footerSpacing: CGFloat? {
        #if os(macOS)
        0
        #else
        nil
        #endif
    }

    private func groupVerticalPadding(depth: UInt32 = 0) -> CGFloat {
        depth == 0 ? 3 : 2
    }

    private func toggler(_ flag: Binding<Bool>) -> () -> Void {
        { withAnimation(Motion.animation(.easeInOut(duration: 0.15))) { flag.wrappedValue.toggle() } }
    }

    var body: some View {
        @Bindable var model = model
        SidebarSelectionList(density: density) {
            // Pages across all accounts that are opened daily or as a starting point stay above the
            // account tree: with many accounts they must not end up below the visible part.
            // „Neue Umsätze“ (#352)
            if model.showsInSidebar(.newBookings) {
            HStack(spacing: DisclosureChevron.gap) {
                SidebarLeadingSlot()
                SidebarNavigationIcon(systemName: "tray.full")
                Text("Neue Umsätze").fontWeight(ViewLayout.navigationWeight).appDefaultFont()
                Spacer()
                #if os(macOS)
                if model.newCount > 0 {
                    SidebarCountBadge(count: model.newCount, tint: Theme.accent)
                        .accessibilityLabel(Text("\(model.newCount) neu"))
                }
                #endif
            }
            #if !os(macOS)
            .badge(model.newCount)
            #endif
            .sidebarItem(.newBookings)
            .listRowInsets(Self.rowInsets)
            .contextMenu {
                Button("Alle Buchungen als gelesen markieren", systemImage: "checkmark.circle") { model.markAllChecked(accountIDs: model.allAccounts.map(\.id)) }
                    .disabled(model.newCount == 0)
            }
            }
            // „Vermögen“ (#348): the counterpart of „Alle Konten“
            if model.showsInSidebar(.wealth) {
            HStack(spacing: DisclosureChevron.gap) {
                SidebarLeadingSlot()
                SidebarNavigationIcon(systemName: "chart.pie")
                Text("Vermögen").fontWeight(ViewLayout.navigationWeight).appDefaultFont()
                Spacer()
            }
            .sidebarOptionsMenu(model)
            .sidebarItem(.wealth)
            .listRowInsets(Self.rowInsets)
            }
            if !model.allAccounts.isEmpty {
                AccountsSectionHeader(open: !accountsCollapsed) {
                    let recursive = SidebarInput.isOptionPressed
                    withAnimation(Motion.animation(.easeInOut(duration: 0.15))) {
                        accountsCollapsed.toggle()
                        if recursive {
                            model.allAccountsCollapsed = accountsCollapsed
                            model.setAllCurrentAccountGroupsCollapsed(accountsCollapsed)
                        }
                    }
                }
                .listRowInsets(Self.rowInsets)
            }
            if !accountsCollapsed || model.isSidebarAccountSearching || model.allAccounts.isEmpty {
            // the root of the account tree
            // no system badge here: it took the room of the name („All…“); „Neue Umsätze“ and the accounts show the count
            AllAccountsRow()
                .modifier(SidebarRowMinHeight())
                .listRowInsets(Self.rowInsets)
                .sidebarItem(.allAccounts)
                .contextMenu {
                    Button("Alle Buchungen als gelesen markieren", systemImage: "checkmark.circle") { model.markAllChecked(accountIDs: model.allAccounts.map(\.id)) }
                        .disabled(model.newCount == 0)
                    ExportBookingsMenuItem(item: .allAccounts)
                }
            if model.showsAccountTree {
                Group {
                    switch model.accountView {
                    case .byGroup: userGroupRows
                    case .byBank: bankGroupRows
                    case .byKind: kindGroupRows
                    }
                }
            }
            }
            // payments and documents are used less often: below the accounts, each under its heading
            if model.showsInSidebar(.payments) {
            SidebarCaption("Zahlungen", open: !paymentsCollapsed, toggle: toggler($paymentsCollapsed))
            if !paymentsCollapsed {
            // „Geplant“ (#240): ordered at the bank, not booked yet
            HStack(spacing: DisclosureChevron.gap) {
                SidebarLeadingSlot()
                SidebarNavigationIcon(systemName: "calendar.badge.clock")
                Text("Geplant").fontWeight(ViewLayout.navigationWeight).appDefaultFont()
                Spacer()
            }
            .modifier(SidebarBadge(count: model.plannedCount))
            .sidebarOptionsMenu(model)
            .sidebarItem(.planned)
            .listRowInsets(Self.rowInsets)
            // „Lastschriften“ (#143): mandates and collections
            HStack(spacing: DisclosureChevron.gap) {
                SidebarLeadingSlot()
                SidebarNavigationIcon(systemName: "arrow.down.left.arrow.up.right.square")
                Text("Lastschriften").fontWeight(ViewLayout.navigationWeight).appDefaultFont()
                Spacer()
            }
            .modifier(SidebarBadge(count: model.mandateCount))
            .sidebarOptionsMenu(model)
            .sidebarItem(.directDebits)
            .listRowInsets(Self.rowInsets)
            // „Abos“ (#1787): marked recurring expenses
            HStack(spacing: DisclosureChevron.gap) {
                SidebarLeadingSlot()
                SidebarNavigationIcon(systemName: "repeat.circle")
                Text("Abos & Verträge").fontWeight(ViewLayout.navigationWeight).appDefaultFont()
                Spacer()
            }
            .sidebarOptionsMenu(model)
            .sidebarItem(.subscriptions)
            .listRowInsets(Self.rowInsets)
            }
            }
            if model.showsInSidebar(.documents) {
            SidebarCaption("Dokumente", open: !documentsCollapsed, toggle: toggler($documentsCollapsed))
            if !documentsCollapsed {
            HStack(spacing: DisclosureChevron.gap) {
                SidebarLeadingSlot()
                SidebarNavigationIcon(systemName: "doc.on.doc")
                Text("Belege & Postbox").fontWeight(ViewLayout.navigationWeight).appDefaultFont()
                Spacer()
            }
            .modifier(SidebarBadge(count: model.unseenDocumentCount))
            .contextMenu {
                Button("Alle als gelesen markieren") { model.markAllDocumentsSeen() }
                    .disabled(model.unseenDocumentCount == 0)
            }
            .sidebarItem(.documents)
            .listRowInsets(Self.rowInsets)
            }
            }
            // The MoneyMoney import is an action, not a place: it lives in
            // Ablage › Vorhandene Daten importieren …, the command palette and
            // the welcome card (HIG: sidebar rows are navigation destinations).


            let pending = model.connections.filter { c in !model.allAccounts.contains { $0.connectionId == c.id } }
            if !pending.isEmpty {
                Section {
                ForEach(pending) { c in
                    HStack(spacing: 9) {
                        SymbolTile(symbol: c.sfSymbol, tint: c.tint, size: 24)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(c.displayName).lineLimit(1).appDefaultFont()
                            Text(model.missingSettings(for: c).isEmpty ? "Noch nicht abgerufen" : "Einrichtung fehlt")
                                .appFont(.caption2)
                                .foregroundStyle(model.missingSettings(for: c).isEmpty ? Theme.secondary : Theme.warning)
                        }
                        Spacer()
                        Button(model.missingSettings(for: c).isEmpty ? "Abrufen" : "Einrichten") { model.requestFullSync(c) }
                            .controlSize(.small)
                            .disabled(model.bankingGate(for: c) != nil)
                            .help(model.bankingGate(for: c)?.message ?? "")
                    }
                    .contextMenu {
                        Button("Bankzugang entfernen …", systemImage: "trash", role: .destructive) { dialog = .removeConnection(c.id) }
                    }
                }
                } header: {
                    Text("Neue Bankzugänge").sidebarOptionsMenu(model)
                }
            }

            if model.showsInSidebar(.categories) {
            // a plain row styled like the group headers (not a List section
            // header, whose small caption style can't match them)
            CategoriesHeader()
            if !model.categoriesCollapsed, let note = model.categorySumNote {
                Text(note)
                    .appFont(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
                    .padding(.leading, DisclosureChevron.iconInset)
                    .listRowInsets(Self.rowInsets)
                    .selectionDisabled()
            }
            if !model.categoriesCollapsed, model.scope != .all {
                Text("Diese Kategorien gehören zu „\(model.scope.title)“.")
                    .appFont(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
                    .padding(.leading, DisclosureChevron.iconInset)
                    .listRowInsets(Self.rowInsets)
                    .selectionDisabled()
            }
            if !model.categoriesCollapsed {
                Group {
                    // with a booking filter on, only that filter's categories are listed (no "Ohne Kategorie")
                    if model.scope == .all {
                        HStack(spacing: DisclosureChevron.gap) {
                            SidebarLeadingSlot()
                            HStack(spacing: CategoryRow.symbolGap) { // same gap as the rows below (#1534)
                                Image(systemName: "questionmark.folder")
                                    .foregroundStyle(SidebarInk(Theme.warning))
                                    .modifier(SidebarIconColumn())
                                let pinned = model.pinnedCategoryKeys.contains("u")
                                HStack(spacing: 4) {
                                    Text(model.uncategorizedLabel).appDefaultFont().sensitive(.labels)
                                    if pinned { PinnedFilterMark() }
                                }
                                .help(pinned ? model.pinnedFilterSummary(forKey: "u") : "")
                                Spacer()
                            }
                        }
                        .modifier(SidebarBadge(count: model.uncategorizedCount))
                        .contextMenu {
                            Button("Umbenennen …", systemImage: "pencil") { model.groupDialog = .renameUncategorized }
                            if !model.uncategorizedName.isEmpty {
                                Button("Standardbezeichnung", systemImage: "arrow.uturn.backward") { model.setUncategorizedName("") }
                            }
                        }
                        .sidebarItem(.uncategorized)
                        .listRowInsets(Self.rowInsets)
                    }
                    // Only `.all` shows the full tree. With a filter on, a missing set (still loading or
                    // the load failed) must not fall back to every category, so the list stays empty.
                    categoryRows(
                        model.scope == .all
                            ? model.categoryTree
                            : (model.scopeCategoryIDs.map { model.categoryTree.limited(to: $0) } ?? []),
                        depth: 0
                    )
                }
            }
            }

            #if os(macOS)
            if model.showsInSidebar(.tags), !model.tags.isEmpty {
                TagsHeader()
                if !model.tagsCollapsed {
                    ForEach(model.tags, id: \.id) { tag in
                        SidebarTagRow(tag: tag)
                            .listRowInsets(Self.rowInsets)
                            .sidebarItem(.tag(tag.id))
                            .contextMenu {
                                Button("Tags verwalten …", systemImage: "tag") { model.showTagManager = true }
                            }
                    }
                }
            }
            #endif
        }
        .scrollContentBackground(.hidden)
        .refreshable { await model.refreshCurrentView() }
        .background(sidebarFill)
        .navigationTitle("GiroCrab")
        #if os(iOS)
        .modifier(AppMenuToolbar(inSidebar: true))
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                Menu {
                    creationActions
                } label: {
                    Label("Hinzufügen", systemImage: "plus")
                }
                .disabled(!model.isUnlocked)
            }
        }
        #endif
        .safeAreaInset(edge: .bottom, spacing: footerSpacing) {
            HStack(spacing: 6) {
                // Marketing screenshots (`--screenshot`) look like a real vault: no demo banner.
                if model.isDemo && !LaunchOptions.current.hidesDemoBanner {
                    Image(systemName: "theatermasks")
                    Text("Demo-Daten – keine echte Bank verbunden")
                    Button(model.hasOwnVault ? "Eigener Tresor" : "Tresor öffnen") { model.showOwnVault() }
                        .buttonStyle(.borderless)
                } else {
                    Image(systemName: "lock.fill")
                    // redrawn every minute: the text ages without any change in the model (#4295)
                    TimelineView(.everyMinute) { _ in
                        Text("Verschlüsselt · \(model.lastSyncText)")
                    }
                }
                Spacer(minLength: 0)
                #if os(macOS)
                Menu {
                    creationActions
                } label: {
                    Image(systemName: "plus").frame(width: 24, height: 18).contentShape(Rectangle())
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
                .help("Hinzufügen …")
                .accessibilityLabel("Hinzufügen")
                .disabled(!model.isUnlocked)
                #else
                SidebarOptionsButton(model: model)
                #endif
            }
            .appFont(.caption)
            .foregroundStyle(Theme.secondary)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity)
            .sidebarOptionsMenu(model)
            #if os(macOS)
            .background(Theme.sidebar)
            .overlay(alignment: .top) { Divider() }
            #else
            .background(.bar)
            #endif
        }
        .confirmationDialog(
            dialog?.title ?? Text(verbatim: ""),
            isPresented: Binding(get: { dialog != nil }, set: { if !$0 { dialog = nil } }),
            titleVisibility: .visible,
            presenting: dialog
        ) { d in
            switch d {
            case .archiveAccount(let a): Button("Archivieren") { model.setAccountArchived(a, true) }
            case .deleteAccount(let a): AccountDeletionPrompt.confirmButton { model.deleteAccount(a.id) }
            case .removeConnection(let id): Button("Entfernen", role: .destructive) { model.removeConnection(id) }
            case .deleteCategory(let c): Button("Löschen", role: .destructive) { model.deleteCategory(c.id) }
            }
            Button("Abbrechen", role: .cancel) {}
        } message: { d in
            switch d {
            case .archiveAccount:
                Text("Das Konto wird nicht mehr abgerufen, von Regeln nicht mehr verändert und zählt nicht mehr zur Gesamtsumme. Buchungen, Kategorien, Belege und die Gruppe bleiben erhalten. Es lässt sich jederzeit reaktivieren.")
            case .deleteAccount(let a): AccountDeletionPrompt.message(a)
            case .deleteCategory:
                Text("Die Kategorie wird samt ihren Unterkategorien und Regeln unwiderruflich gelöscht. Zugeordnete Buchungen bleiben erhalten und stehen danach ohne Kategorie da.")
            case .removeConnection:
                Text("Alle Konten dieses Bankzugangs werden samt Buchungen, Belegen und gespeicherten Zugangsdaten aus dem Tresor gelöscht. Das lässt sich nicht widerrufen.")
            }
        }
        .capturableSheet(item: $editedAccount) { box in AccountSettingsView(accountID: box.id).environment(model) }
        .capturableSheet(item: $budgetCategory) { box in BudgetEditorSheet(categoryID: box.id).environment(model) }
    }

    @ViewBuilder
    private var creationActions: some View {
        Button("Neues Konto …", systemImage: "building.columns") { model.showAddBank = true }
        Button("Neues Offline-Konto …", systemImage: "banknote") { model.runInOwnVault { model.offlineStore.showNewAccount = true } }
        Button("Neuer Crypto-Bestand …", systemImage: "bitcoinsign.circle") { model.runInOwnVault { model.cryptoStore.showNewAccount = true } }
        Button("Neue Kontengruppe …", systemImage: "folder.badge.plus") { model.groupDialog = .create() }
        Divider()
        Button("Neue Kategorie …", systemImage: "tag") { model.newCategoryRequest = NewCategoryRequest(parent: selectedCategoryID) }
        Button("Neue Hauptkategorie", systemImage: "tag.circle") { model.newCategoryRequest = NewCategoryRequest(parent: nil) }
    }

    /// A selected category becomes the parent of „Neue Kategorie“; otherwise a main category.
    private var selectedCategoryID: Int64? {
        if case .category(let id) = model.sidebarSelection { id } else { nil }
    }

    /// "Nach Kontoart": the fixed kind sections.
    @ViewBuilder
    private var kindGroupRows: some View {
        ForEach(model.groups) { group in
            let listed = group.accounts.filter(isShown)
            // Hide kind sections without a hit while searching, and ones holding
            // only archived accounts while those are hidden (#814).
            if model.isSidebarSectionListed(group.accounts) {
            let open = model.isKindGroupOpen(group.id)
            let toggle = {
                withAnimation(Motion.animation(.easeInOut(duration: 0.15))) {
                    if open { model.collapsedGroups.insert(group.id) } else { model.collapsedGroups.remove(group.id) }
                }
            }
            // Plain rows instead of List sections: macOS would otherwise
            // restore its own saved collapse state for sidebar sections.
            SectionHeader(
                name: group.name, sfSymbol: group.sfSymbol, balances: AppModel.displaySectionBalances(group.accounts, enabled: usedCreditIDs),
                item: .group(group.id),
                isLoanGroup: !group.accounts.isEmpty && group.accounts.allSatisfy { $0.kind == .loan },
                isOrderSection: !group.accounts.isEmpty && group.accounts.allSatisfy { $0.kind == .order },
                open: open, toggle: toggle
            )
                .padding(.vertical, groupVerticalPadding())
                .modifier(SidebarRowMinHeight())
                .listRowInsets(Self.rowInsets)
                .groupHeaderTap(SidebarItem.group(group.id), toggle: toggle)
                .contextMenu {
                    #if os(iOS)
                    Button("Gruppenübersicht", systemImage: "list.bullet.rectangle") { model.interactiveSidebarSelection = .group(group.id) }
                    #endif
                    ExportBookingsMenuItem(item: .group(group.id))
                }
            ForEach(open ? listed : []) { account in
                accountRow(account)
                    // one step in from the section header's icon, as under „Gruppen“ and „Banken“
                    .padding(.leading, accountInset)
            }
            }
        }
    }

    /// "Nach Bank": one section per bank name / connection.
    @ViewBuilder
    private var bankGroupRows: some View {
        ForEach(model.bankGroups) { group in
            let listed = group.accounts.filter(isShown)
            if model.isSidebarSectionListed(group.accounts) {
                let open = model.isBankGroupOpen(group.id)
                let toggle = {
                    withAnimation(Motion.animation(.easeInOut(duration: 0.15))) {
                        model.toggleCollapsedBank(group.id)
                    }
                }
                SectionHeader(
                    name: group.name, sfSymbol: group.sfSymbol, balances: AppModel.displaySectionBalances(group.accounts, enabled: usedCreditIDs),
                    item: .bank(group.id),
                    isLoanGroup: !group.accounts.isEmpty && group.accounts.allSatisfy { $0.kind == .loan },
                    isOrderSection: !group.accounts.isEmpty && group.accounts.allSatisfy { $0.kind == .order },
                    logoDomain: group.logoDomain,
                    nameRedaction: [],
                    open: open, toggle: toggle
                )
                .padding(.vertical, groupVerticalPadding())
                .modifier(SidebarRowMinHeight())
                .listRowInsets(Self.rowInsets)
                .groupHeaderTap(SidebarItem.bank(group.id), toggle: toggle)
                .contextMenu {
                    #if os(iOS)
                    Button("Bankübersicht", systemImage: "list.bullet.rectangle") { model.interactiveSidebarSelection = .bank(group.id) }
                    #endif
                    ExportBookingsMenuItem(item: .bank(group.id))
                }
                ForEach(open ? listed : []) { account in
                    accountRow(account)
                        // one step in from the bank header's icon, as under „Gruppen“ and „Kontoart“
                        .padding(.leading, accountInset)
                }
            }
        }
    }

    /// "Nach Gruppe": user groups, then "Ohne Gruppe".
    @ViewBuilder
    private var userGroupRows: some View {
        // a flattened tree: subgroups follow their group, indented by depth
        ForEach(model.userGroups.filter(model.isUserGroupListed)) { group in
            let open = model.isUserGroupOpen(group)
            let toggle = {
                let recursive = SidebarInput.isOptionPressed
                withAnimation(Motion.animation(.easeInOut(duration: 0.15))) {
                    model.toggleCollapsed(group, recursive: recursive)
                }
            }
            let indent = CGFloat(group.depth) * DisclosureChevron.indentStep
            UserGroupHeader(group: group, open: open, toggle: toggle)
                // The same room above and below, so the selection pill sits around the text, and a taller
                // hit area for the drop zones (#1534)
                .padding(.vertical, groupVerticalPadding(depth: group.depth))
                .modifier(SidebarRowMinHeight())
                // an account goes to the top of this group; a group above it
                // (upper half) or into it as a subgroup (lower half)
                .modifier(DropSlot(key: "g:" + group.uuid, inset: 0, line: $dropLine, edge: { half in
                    guard let dragged = GroupDrag.draggedGroup else { return .below }
                    let into = half == .below && !group.isUngrouped
                    return model.canDropGroup(dragged, on: group, into: into) ? (into ? .into : .above) : nil
                }, perform: { items, edge in
                    handleDrop(items, into: group, row: nil, edge: edge)
                }, freeLeading: DisclosureChevron.width))  // the expand/collapse arrow
                .padding(.leading, indent)
                .listRowInsets(Self.rowInsets)
                .groupHeaderTap(SidebarItem.userGroup(group.uuid), toggle: toggle)
                .contextMenu {
                    UserGroupMenu(group: group)
                }
                .capturablePopover(isPresented: model.iconColorBinding(.group(group.uuid)), arrowEdge: IconColorPopover.arrowEdge) {
                    IconColorPopover(target: .group(group.uuid)).environment(model)
                }
                // no custom preview: the drag shows the row itself, like MoneyMoney
                .draggable(GroupDrag.group(group.uuid))
            if open {
                if !model.isSidebarAccountSearching,
                   group.accounts.isEmpty && !group.isUngrouped && model.userGroupSubtree(group.uuid).count == 1 {
                    Text(emptyHint)
                        .appFont(.caption)
                        .foregroundStyle(Theme.tertiary)
                        .padding(.leading, emptyHintInset + indent)
                        // an account goes here; a group into the group (header lights up)
                        .modifier(DropSlot(key: "e:" + group.uuid, inset: emptyHintInset + indent, line: $dropLine, edge: { _ in
                            if let dragged = GroupDrag.draggedGroup {
                                return model.canDropGroup(dragged, on: group, into: true) ? .into : nil
                            }
                            return .above
                        }, perform: { items, edge in
                            handleDrop(items, into: group, row: nil, edge: edge)
                        }, intoKey: "g:" + group.uuid))
                }
                // offsets of the full list: a drop position counts hidden archived accounts too
                ForEach(Array(group.accounts.enumerated()).filter { isShown($0.element) }, id: \.element.id) { i, account in
                    // an account: the line follows the half of the row under the pointer,
                    // also over the dragged row itself so it shows from the start;
                    // a group: into this group, its header lights up
                    accountRow(account, drop: DropSlot(key: "a:\(account.id)", inset: 0, line: $dropLine, edge: { half in
                        if let dragged = GroupDrag.draggedGroup {
                            return model.canDropGroup(dragged, on: group, into: true) ? .into : nil
                        }
                        return half
                    }, perform: { items, edge in
                        handleDrop(items, into: group, row: i, edge: edge)
                    }, intoKey: "g:" + group.uuid))
                        // one step in from the group header's icon, like a subgroup
                        .padding(.leading, accountInset + indent)
                        .draggable(GroupDrag.account(account.id))
                }
            }
        }
    }

    /// Leading offset of the „no accounts“ hint of an empty group: on the accounts' indent, like the rows it stands for.
    private var emptyHintInset: CGFloat { accountInset + 4 }

    private var accountInset: CGFloat { density.accountInset(logos: model.sidebarShowsLogos) }

    /// The account a confirmation dialog is about: its row stays highlighted (#668).
    private var dialogAccountID: Int64? {
        switch dialog {
        case .archiveAccount(let a), .deleteAccount(let a): a.id
        default: nil
        }
    }

    private var emptyHint: LocalizedStringKey {
        #if os(macOS)
        "Konten hierher ziehen"
        #else
        "Keine Konten – Konto lange drücken, um es zuzuordnen"
        #endif
    }

    /// A drop next to or onto a sidebar row. An account lands at the line
    /// next to row `row` (`row` nil = a header: top of the group). A group goes
    /// into `group` (`.into`, becomes its subgroup) or right above it as its
    /// sibling; onto "Ohne Gruppe" it moves to the top level, at the end.
    private func handleDrop(_ items: [String], into group: UserGroup, row: Int?, edge: DropLine.Edge = .above) -> Bool {
        var handled = false
        for item in items {
            if let id = GroupDrag.accountID(item) {
                let from = group.accounts.firstIndex { $0.id == id }
                let index = row.map { GroupDrag.insertionIndex(row: $0, below: edge == .below, from: from) } ?? 0
                model.moveAccount(id, to: group.uuid, at: index)
                handled = true
            } else if let uuid = GroupDrag.groupUUID(item) {
                handled = model.dropUserGroup(uuid, onto: group, before: edge != .into) || handled
            }
        }
        return handled
    }

    /// Archived accounts can be hidden; the sidebar search filters by name,
    /// Kontoinhaber, IBAN and account number (spaces ignored).
    private func isShown(_ account: Account) -> Bool {
        model.isSidebarAccountListed(account)
    }

    /// `drop` sits inside the context menu (and the caller's drag), so its drop
    /// zones don't cover the row for clicks.
    private func accountRow(_ account: Account, drop: DropSlot? = nil) -> some View {
        AccountRow(account: account, syncing: model.isSyncing(account))
            .modifier(SidebarRowMinHeight())
            .dropSlot(drop)
            .background {
                if dialogAccountID == account.id {
                    SidebarTargetHighlight(isDrop: false).allowsHitTesting(false)
                }
            }
            .listRowInsets(Self.rowInsets)
            .sidebarItem(.account(account.id))
            .contextMenu { accountMenu(account) }
            .capturablePopover(isPresented: model.iconColorBinding(.account(account.id)), arrowEdge: IconColorPopover.arrowEdge) {
                IconColorPopover(target: .account(account.id)).environment(model)
            }
            #if os(iOS)
            .swipeActions(edge: .trailing) {
                Button("Gruppe …", systemImage: "folder") { model.groupDialog = .moveAccount(account) }
                    .tint(Theme.accent)
            }
            #endif
    }

    @ViewBuilder
    private func accountMenu(_ account: Account) -> some View {
        // name, symbol & colour, Kontoart, Kontoinhaber, Startsaldo and the rest of the
        // account's data live in the settings window; the menu keeps the actions
        Button("Einstellungen …", systemImage: "gearshape") { editedAccount = IDBox(id: account.id) }
        CategoryChipToggle(accountID: account.id)
        AccountGroupMenu(account: account)
        // the account's own switch for the overall money totals (#337); the
        // group (or a group that group is in) and archiving can still keep it
        // out — the row's tooltip explains that precedence
        Toggle(isOn: Binding(
            get: { account.includeInTotal },
            set: { model.setAccountIncludeInTotal(account, $0) }
        )) {
            Label("In Gesamtsummen zählen", systemImage: "plus.forwardslash.minus")
        }
        Divider()
        Button("Alle Buchungen als gelesen markieren", systemImage: "checkmark.circle") { model.markAllChecked(accountIDs: [account.id]) }
        ExportBookingsMenuItem(item: .account(account.id))
        ManualLoanAccountMenu(model: model, account: account)
        OfflineAccountMenuItems(model: model, account: account)
        AccountFetchMenuItem(model: model, account: account)
        AccountCopyMenu(account: account)
        Button("Belege anzeigen", systemImage: "doc.text.magnifyingglass") {
            model.documentsAccountFilter = account.id
            model.documentsConnectionFilter = nil
            model.interactiveSidebarSelection = .documents
        }
        Divider()
        if account.isArchived {
            Button("Reaktivieren", systemImage: "arrow.uturn.backward") { model.setAccountArchived(account, false) }
            // only archived accounts can be deleted (GiroCrab/GiroCrab#43)
            Button("Konto löschen …", systemImage: "trash", role: .destructive) { dialog = .deleteAccount(account) }
        } else {
            Button("Konto archivieren …", systemImage: "archivebox") { dialog = .archiveAccount(account) }
        }
    }

    /// The category tree at any depth (#101): a node with sub-categories is a
    /// disclosure group whose content recurses into its children.
    private func categoryRows(_ nodes: [CategoryNode], depth: Int) -> AnyView {
        let indent = CGFloat(depth) * DisclosureChevron.indentStep
        return AnyView(ForEach(nodes) { node in
            if let kids = node.children {
                let open = model.expandedCategories.contains(node.id)
                let toggle = {
                    let recursive = SidebarInput.isOptionPressed
                    withAnimation(Motion.animation(.easeInOut(duration: 0.15))) {
                        model.toggleExpandedCategory(node.id, recursive: recursive)
                    }
                }
                HStack(alignment: .sidebarTreeTitle, spacing: DisclosureChevron.gap) {
                    Button(action: toggle) {
                        DisclosureChevron(open: open)
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(SidebarInk.secondary)
                    .accessibilityLabel(open ? "„\(node.category.name)“ einklappen" : "„\(node.category.name)“ ausklappen")
                    .accessibilityValue(open ? "Ausgeklappt" : "Eingeklappt")
                    CategoryRow(category: node.category)
                }
                .padding(.leading, indent)
                .listRowInsets(Self.rowInsets)
                #if os(macOS)
                // a category dragged here goes above this row, or into it (lower half)
                .modifier(categoryDropSlot(node, indent: indent, takesBookings: false, chevron: true))
                #endif
                .sidebarItem(.category(node.id))
                .contextMenu { categoryMenu(node.category) }
                .modifier(CategoryIconColorPopover(id: node.id))
                #if os(macOS)
                .draggable(GroupDrag.category(node.id))
                #endif
                if open {
                    categoryRows(kids, depth: depth + 1)
                }
            } else {
                HStack(alignment: .sidebarTreeTitle, spacing: DisclosureChevron.gap) {
                    SidebarLeadingSlot()
                    CategoryRow(category: node.category)
                }
                .padding(.leading, indent)
                .listRowInsets(Self.rowInsets)
                #if os(macOS)
                // only leaves of the full tree take dragged bookings, as only those are assigned;
                // a booking filter may hide the children of a parent, which must not make it a leaf here.
                // A dragged category goes above or below, or into a main category (#977)
                .modifier(categoryDropSlot(node, indent: indent, takesBookings: model.categoryTree.node(node.id)?.children == nil))
                #endif
                .sidebarItem(.category(node.id))
                .contextMenu { categoryMenu(node.category) }
                .modifier(CategoryIconColorPopover(id: node.id))
                #if os(macOS)
                .draggable(GroupDrag.category(node.id))
                #endif
            }
        })
    }

    #if os(macOS)
    /// Drop zones of a category row (#977): a category goes above the row (upper
    /// half), below it or – on a row with sub-categories or a main category – into
    /// it as its last sub-category (lower half). Bookings (`takesBookings`, leaves
    /// only) are assigned to the row's category. The slot sits outside the row's
    /// `indent` padding, so on a row with a `chevron` the zones leave the indent
    /// and the arrow free, else it takes no clicks below the first level (#1137).
    private func categoryDropSlot(_ node: CategoryNode, indent: CGFloat, takesBookings: Bool, chevron: Bool = false) -> DropSlot {
        DropSlot(key: "c:\(node.id)", inset: indent, line: $dropLine, edge: { half in
            guard let dragged = GroupDrag.draggedCategory else { return .into }
            guard model.canDropCategory(dragged, on: node.id) else { return nil }
            return half == .below && model.categoryTakesDropInto(node.id) ? .into : half
        }, perform: { items, edge in
            if items.contains(where: { GroupDrag.categoryID($0) != nil }) {
                return model.dropCategory(items, onto: node.id, place: edge == .into ? .into : edge == .below ? .after : .before)
            }
            return takesBookings && model.dropBookings(items, onCategory: node.id)
        }, freeLeading: chevron ? indent + DisclosureChevron.width : 0, takesBookings: takesBookings, takesCategories: true,
           bookingBranch: chevron ? node.id : nil)
    }
    #endif

    @ViewBuilder
    private func categoryMenu(_ category: GiroCrabCore.Category) -> some View {
        // same order as the menus of accounts and groups (#183): rename, look,
        // place – then what only categories have – then delete
        Button("Umbenennen …", systemImage: "pencil") { model.groupDialog = .renameCategory(category) }
        Button("Symbol & Farbe …", systemImage: "paintpalette") { model.iconColorTarget = .category(category.id) }
        Menu("Verschieben nach", systemImage: "arrow.turn.down.right") {
            Toggle(isOn: Binding(
                get: { category.parentId == nil },
                set: { _ in model.moveCategory(category.id, to: nil) }
            )) {
                Label("Oberste Ebene", systemImage: "arrow.up.to.line")
            }
            Divider()
            ForEach(model.categoryMoveTargets(for: category.id)) { c in
                Toggle(isOn: Binding(
                    get: { category.parentId == c.id },
                    set: { _ in model.moveCategory(category.id, to: c.id) }
                )) {
                    Label(String(repeating: "\u{2003}", count: Int(c.depth)) + c.name, systemImage: c.sfSymbol)
                }
            }
        }
        Button("Nach oben", systemImage: "arrow.up") { model.shiftCategory(category.id, by: -1) }
            .disabled(!model.canShiftCategory(category.id, by: -1))
        Button("Nach unten", systemImage: "arrow.down") { model.shiftCategory(category.id, by: 1) }
            .disabled(!model.canShiftCategory(category.id, by: 1))
        Button("Duplizieren", systemImage: "plus.square.on.square") { model.duplicateCategory(category.id) }
        Divider()
        Button("Neue Unterkategorie …", systemImage: "plus") { model.newCategoryRequest = NewCategoryRequest(parent: category.id) }
        if showBudgets {
            Button("Monatsbudget festlegen …", systemImage: "gauge.with.dots.needle.67percent") { budgetCategory = IDBox(id: category.id) }
        }
        // the core builds and localizes the entries (#931): shown as they are
        Menu("Rolle in Auswertungen", systemImage: "chart.pie") {
            ForEach(categoryRoleChoices(
                role: category.role, inheritedRole: category.inheritedRole, hasParent: category.parentId != nil
            ), id: \.label) { choice in
                Toggle(isOn: Binding(
                    get: { choice.selected },
                    set: { _ in model.setCategoryRole(category.id, choice.role) }
                )) {
                    Text(verbatim: choice.label)
                }
            }
        }
        Divider()
        Button("Kategorie löschen …", systemImage: "trash", role: .destructive) { dialog = .deleteCategory(category) }
    }
}

/// One minimum height for every one-line row of the account tree (headers, accounts without a
/// second line, "Alle Konten"), so the rhythm of the list is the same in both densities; an
/// account with a second line is taller by that line, nothing else. Keeps the text centred in
/// the selection pill (#658).
private struct SidebarRowMinHeight: ViewModifier {
    @Environment(\.textScale) private var scale

    func body(content: Content) -> some View {
        content.frame(minHeight: 26 * scale)
    }
}

extension EnvironmentValues {
    /// Only set inside a selected Mac sidebar row. Booking selection is independent.
    @Entry var selectedSidebarPalette: ListSelectionPalette? = nil
    @Entry var sidebarListFocused = false
}

/// Keep the original colour (including hierarchical styles) everywhere else.
struct SidebarInk: ShapeStyle {
    private let normal: AnyShapeStyle
    private let secondaryInk: Bool

    init(_ normal: some ShapeStyle, secondary: Bool = false) {
        self.normal = AnyShapeStyle(normal)
        secondaryInk = secondary
    }

    static let primary = SidebarInk(.primary)
    static let secondary = SidebarInk(.secondary, secondary: true)

    func resolve(in environment: EnvironmentValues) -> AnyShapeStyle {
        guard let palette = environment.selectedSidebarPalette else { return normal }
        return AnyShapeStyle(secondaryInk ? palette.secondary : palette.primary)
    }
}

/// Native Mac badges may draw a separate background. Keep digits and capsule
/// inside the row, just like the count of new bookings, also when focus moves.
private struct SidebarBadge: ViewModifier {
    let count: Int

    func body(content: Content) -> some View {
        #if os(macOS)
        HStack(spacing: DisclosureChevron.gap) {
            content
            if count > 0 { SidebarCountBadge(count: count) }
        }
        #else
        content.badge(count)
        #endif
    }
}

#if os(macOS)
/// Keep List's selection, keyboard navigation and accessibility. Only suppress the
/// system highlight that AppKit paints above the row background, in this table alone.
struct SidebarHighlightOverride: NSViewRepresentable {
    var item: SidebarItem?

    final class Probe: NSView {
        var item: SidebarItem?

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            apply()
        }

        func apply() {
            guard window != nil, let table = enclosingScrollView?.documentView as? NSTableView,
                  table.selectionHighlightStyle != .none else { return }
            table.selectionHighlightStyle = .none
        }
    }

    func makeNSView(context: Context) -> Probe { Probe() }
    func updateNSView(_ view: Probe, context: Context) {
        view.item = item
        view.apply()
    }

    /// The item a selected row shows, from the row itself: row numbers shift while the outline changes.
    static func item(in view: NSView) -> SidebarItem? {
        (view as? Probe)?.item ?? view.subviews.lazy.compactMap { item(in: $0) }.first
    }
}

private struct SidebarRowFill: View {
    @Environment(\.sidebarListFocused) private var focused
    @Environment(\.controlActiveState) private var activeState
    let palette: ListSelectionPalette

    var body: some View {
        ListSelectionFill(palette: palette)
            .overlay {
                if focused && activeState == .key {
                    Rectangle().strokeBorder(palette.marker, lineWidth: 1)
                }
            }
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}

/// Observe selection per row so changing it does not rebuild the whole outline.
private struct SidebarItemStyle: ViewModifier {
    @Environment(AppModel.self) private var model
    @Environment(\.listSelectionPalette) private var palette
    let item: SidebarItem

    func body(content: Content) -> some View {
        let selected = model.sidebarRowSelection(for: item).isSelected
        content
            .foregroundStyle(SidebarInk.primary)
            .environment(\.selectedSidebarPalette, selected ? palette : nil)
            .background {
                if selected { SidebarHighlightOverride(item: item).allowsHitTesting(false).accessibilityHidden(true) }
            }
            .listRowBackground(selected ? SidebarRowFill(palette: palette) : nil)
    }
}
#endif

/// The sidebar `List` and its selection. Reading the selection binding made the reading view
/// depend on `sidebarSelection`: in `SidebarView` every click re-ran its whole body and rebuilt
/// the outline. Here only this wrapper re-runs; its rows are the value `SidebarView` built last,
/// so they stay as they are and only the selection highlight moves.
private struct SidebarSelectionList<Content: View>: View {
    @Environment(AppModel.self) private var model
    #if os(macOS)
    @FocusState private var focused: Bool
    @State private var sidebarWidth: CGFloat = 0
    @AppStorage(ViewLayout.usedCreditAccountsKey) private var usedCreditAccounts = ""
    private var usedCreditIDs: Set<Int64> { UsedCreditDisplay.ids(usedCreditAccounts) }

    private var valueColumns: SidebarValueColumns {
        if density == .compact {
            let largest = SidebarValueColumns.largestCount(in: model.allAccounts, includeArchived: model.showArchivedAccounts)
            return SidebarValueColumns(compactMaxCount: largest, textScale: textScale)
        }
        let amountFont = NSFont.monospacedDigitSystemFont(
            ofSize: Font.TextStyle.callout.macSize(scale: textScale), weight: .semibold)
        func amountWidth(_ value: Int64, currency: String = "EUR") -> CGFloat {
            (Money.format(value, currency: currency) as NSString).size(withAttributes: [.font: amountFont]).width
        }
        // Only a badge on the same row competes with the amount for space.
        let accountWidths = model.allAccounts.lazy.filter { !$0.isArchived }
            .map { account in
                let width = amountWidth(account.sidebarBalanceCents(showUsedCredit: usedCreditIDs),
                                        currency: account.currency)
                return SidebarValueColumns.accountValueWidth(width, newCount: Int(account.newCount), textScale: textScale)
            }
        let overallWidths = AllAccountsTotal.totals(of: model.allAccounts, showUsedCredit: usedCreditIDs)
            .map { amountWidth($0.cents, currency: $0.currency) }
        let groupWidths = model.userGroups.flatMap { group in
            model.displayUserGroupBalances(group, enabled: usedCreditIDs).map { amountWidth($0.cents, currency: $0.currency) }
        }
        let sectionWidths = (model.groups.map(\.accounts) + model.bankGroups.map(\.accounts)).flatMap { accounts in
            AppModel.displaySectionBalances(accounts, enabled: usedCreditIDs).map { amountWidth($0.cents, currency: $0.currency) }
        }
        func categoryWidth(_ nodes: [CategoryNode]) -> CGFloat {
            nodes.reduce(0) { widest, node in
                max(widest, amountWidth(node.category.totalCents, currency: model.categorySumCurrency),
                    categoryWidth(node.children ?? []))
            }
        }
        let widest = max(accountWidths.max() ?? 0, overallWidths.max() ?? 0, groupWidths.max() ?? 0,
                         sectionWidths.max() ?? 0,
                         model.categoriesCollapsed || !model.showsInSidebar(.categories) ? 0 : categoryWidth(model.categoryTree),
                         model.tagsCollapsed || !model.showsInSidebar(.tags) ? 0
                             : model.tagSums.values.map { amountWidth($0.netCents, currency: model.tagSumsCurrency) }.max() ?? 0)
        return SidebarValueColumns(sidebarWidth: sidebarWidth, valueWidth: ceil(widest), textScale: textScale)
    }
    #endif
    @Environment(\.textScale) private var textScale
    #if os(iOS)
    @Environment(\.sidebarPicked) private var sidebarPicked
    #endif
    let density: SidebarDensity
    let content: Content

    init(density: SidebarDensity, @ViewBuilder content: () -> Content) {
        self.density = density
        self.content = content()
    }

    var body: some View {
        #if os(macOS)
        // a set, so ⌘ and ⇧ click pick several accounts (#3884) or several categories
        let list = List(selection: Binding(
            get: { Set(model.sidebarSelection?.rows ?? []) },
            set: { rows in
                let selected = model.sidebarSelection
                guard let item = SidebarItem.combining(
                    rows, previous: selected, hidden: Set((selected?.categoryIDs ?? []).filter { !model.isShownInSidebar(category: $0) }.map(SidebarItem.category)),
                    extends: !ClickModifiers.ofCurrentEvent.isDisjoint(with: [.command, .shift])) else { return }
                model.selectFromSidebar(item)
            })) {
            // The first row starts at the height of the middle column's heading (#1544), e.g. „Belege & Postbox“:
            // just below the toolbar, which also keeps the traffic lights / sidebar toggle clear.
            // The list's own top margin does that; an extra row (the earlier 28 pt one) could not be
            // made smaller, as the list gives every row a minimum height. A content margin, not a
            // safe-area padding: the padding moved the scroll view itself 14 pt down, so the line
            // AppKit shows once the list is scrolled sat below the toolbar line, with a band above it.
            content.listRowSeparator(.hidden)
        }
        // free area only: a menu returned for rows here would replace the rows' own ones
        .contextMenu(forSelectionType: SidebarItem.self) { items in
            if items.isEmpty { CustomizeViewButton(model: model, tab: .sidebar) }
        }
        .contentMargins(.top, 14, for: .scrollContent)
        .contentMargins(.top, 14, for: .scrollIndicators)
        .contentMargins(.bottom, 4, for: .scrollIndicators)
        .environment(\.sidebarValueColumns, valueColumns)
        .environment(\.sidebarListFocused, focused)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { sidebarWidth = $0 }
        .focused($focused)
        .onChange(of: focused) { _, focused in model.sidebarHasKeyboardFocus = focused }
        .onAppear { ClickModifiers.install() }
        // locked: the state goes with the view, without a change
        .onDisappear { model.sidebarHasKeyboardFocus = false }
        // One flat list style for both densities: no inset panel exposing a differently
        // coloured rim around the account tree (#932). Compact only lowers the row height.
        let styled = list
            .listStyle(.plain)
            .background(SidebarInputMonitor(
                chevronIndent: { model.selectedSidebarChevronIndent() },
                onDoubleClick: { recursive in
                    withAnimation(Motion.animation(.easeInOut(duration: 0.15))) {
                        model.toggleSelectedSidebarNode(recursive: recursive)
                    }
                },
                // the other picked accounts are out of sight (folded group, search, archived): the table sees no change
                onOnlySelectedRow: { item in
                    guard let before = model.sidebarSelection, before != item, before.rows.contains(item) else { return nil }
                    return { if model.sidebarSelection == before { model.selectFromSidebar(item) } }
                },
                onSelectAll: {
                    guard model.sidebarHasKeyboardFocus, MainColumn(model.sidebarSelection) == .bookings else { return false }
                    if case .account(let id)? = model.sidebarSelection, model.depotKind(of: id) != nil { return false }
                    model.selectAllBookings()
                    return true
                }
            ))
        if density.usesTighterAccountSpacing {
            styled.environment(\.defaultMinListRowHeight, 27 * textScale)
        } else {
            styled
        }
        #else
        // A tap on the entry that is already selected also sets the binding: the sidebar sheet closes on every pick.
        List(selection: Binding(get: { model.interactiveSidebarSelection },
                                set: { model.interactiveSidebarSelection = $0; sidebarPicked?() })) { content }
            .listStyle(.sidebar)
        #endif
    }
}

/// Disclosure arrow of every collapsible sidebar header: `chevron.right` when
/// closed, `chevron.down` when open. One 12 pt column, so the icons of
/// all headers and accounts share one vertical axis.
struct DisclosureChevron: View {
    /// The one leading column of the sidebar: every chevron sits in it, and rows without one reserve it.
    static let leadingSlotWidth: CGFloat = 12
    /// Indent of a child account / sub-category / subgroup per depth level.
    static let indentStep: CGFloat = 12
    static let width: CGFloat = leadingSlotWidth
    /// Gap between the chevron column and the icon (HStack spacing of the headers).
    static let gap: CGFloat = 5
    /// Leading offset of a row whose icon sits on the headers' icon axis.
    static let iconInset: CGFloat = width + gap
    /// Leading offset of an account under its folder (group, bank or kind section): one
    /// `indentStep` in from the header's icon, so it reads as that folder's child, like a
    /// subgroup under „Gruppen“. Fixed like `indentStep`: it holds no text.
    static let accountInset: CGFloat = iconInset + indentStep
    let open: Bool
    var body: some View {
        Image(systemName: open ? "chevron.down" : "chevron.right")
            .appFont(.caption, weight: .bold)
            .frame(width: Self.width, height: 18)
            .contentShape(Rectangle())
    }
}

extension VerticalAlignment {
    private enum SidebarTitleCenter: AlignmentID {
        static func defaultValue(in dimensions: ViewDimensions) -> CGFloat {
            dimensions[VerticalAlignment.center]
        }
    }

    static let sidebarTitleCenter = VerticalAlignment(SidebarTitleCenter.self)

    static var sidebarTreeTitle: VerticalAlignment {
        #if os(macOS)
        .sidebarTitleCenter
        #else
        .center
        #endif
    }
}

#if os(macOS)
/// The sidebar chooses one arrangement for all financial rows.
struct SidebarValueColumns: Equatable {
    static let spacing: CGFloat = 6
    static let countSpacing: CGFloat = 4
    let stacked: Bool
    let countWidth: CGFloat?

    @MainActor private static func badgeWidth(_ count: Int, textScale: CGFloat) -> CGFloat {
        guard let label = NewCountBadge.label(for: count) else { return 0 }
        let badgeFont = NSFont.monospacedDigitSystemFont(
            ofSize: Font.TextStyle.caption2.macSize(scale: textScale), weight: .semibold)
        let labelWidth = ceil((label as NSString).size(withAttributes: [.font: badgeFont]).width)
        return labelWidth + 2 * NewCountBadge.horizontalPadding
    }

    @MainActor static func accountValueWidth(_ amountWidth: CGFloat, newCount: Int, textScale: CGFloat) -> CGFloat {
        let width = badgeWidth(newCount, textScale: textScale)
        return width == 0 ? amountWidth : amountWidth + countSpacing + width
    }

    /// Include collapsed groups and search misses, but respect the archive preference.
    static func largestCount(in accounts: [Account], includeArchived: Bool) -> Int {
        accounts.lazy.filter { includeArchived || !$0.isArchived }.map { Int($0.newCount) }.max() ?? 0
    }

    /// Compact never stacks (#3502). Keep a two-digit slot even as the last badge disappears.
    @MainActor init(compactMaxCount: Int, textScale: CGFloat) {
        stacked = false
        countWidth = Self.badgeWidth(max(99, compactMaxCount), textScale: textScale)
    }

    /// In spacious mode only an actual badge contributes to wrapping (#3163).
    init(sidebarWidth: CGFloat, valueWidth: CGFloat, textScale: CGFloat) {
        countWidth = nil
        // Leave room for list insets, disclosure, symbol and one level of
        // indentation, plus a readable name column at the current text size.
        let leadingSpace = 72 * textScale + SidebarIconColumn.titleInset(textScale: textScale)
        let minimumNameWidth = 128 * textScale
        stacked = sidebarWidth < leadingSpace + minimumNameWidth + valueWidth + Self.spacing
    }
}

extension EnvironmentValues {
    @Entry var sidebarValueColumns = SidebarValueColumns(sidebarWidth: 0, valueWidth: 0, textScale: 1)
}

struct SidebarValueRow<Title: View, Amount: View, Count: View>: View {
    @Environment(\.sidebarValueColumns) private var columns
    let hasAmount: Bool
    let hasCount: Bool
    @ViewBuilder let title: Title
    @ViewBuilder let amount: Amount
    @ViewBuilder let count: Count

    var body: some View {
        let stacked = columns.stacked && hasAmount
        let layout = stacked
            ? AnyLayout(VStackLayout(alignment: .trailing, spacing: 2))
            : AnyLayout(HStackLayout(alignment: .center, spacing: SidebarValueColumns.spacing))
        layout {
            title
                .frame(maxWidth: .infinity, alignment: .leading)
                // Icons and disclosure buttons follow the name even when the value is stacked.
                .alignmentGuide(.sidebarTitleCenter) { $0[VerticalAlignment.center] }
            HStack(alignment: .center, spacing: SidebarValueColumns.countSpacing) {
                amount
                if hasCount {
                    count.frame(width: columns.countWidth)
                } else if hasAmount, let width = columns.countWidth {
                    Color.clear.frame(width: width, height: 0)
                        .accessibilityHidden(true).allowsHitTesting(false)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

extension SidebarValueRow where Count == EmptyView {
    init(hasAmount: Bool = true,
         @ViewBuilder title: () -> Title, @ViewBuilder amount: () -> Amount) {
        self.init(hasAmount: hasAmount, hasCount: false,
                  title: title, amount: amount, count: { EmptyView() })
    }
}

/// Name and sum of a category or tag, and what the sum leaves out because it is in another currency (#569):
/// before the sum („10,63 $ · 26.573,53 €“), or at the left of its line where the sum is below the name.
/// Shortened to symbols where there is no room; the row is as high as with the sum alone.
struct SidebarSumRow<Title: View>: View {
    @Environment(\.sidebarValueColumns) private var columns
    @Environment(\.reportRedaction) private var redaction
    let cents: Int64
    let currency: String
    let others: [CurrencyAmount]
    @ViewBuilder let title: Title

    private var stacked: Bool { columns.stacked && (cents != 0 || !others.isEmpty) }

    /// How the other currencies are written, longest first. Beside the name only a single amount is written out.
    private func steps(_ amounts: String) -> [String] {
        let symbols = others.map { Money.symbol($0.currency) }
        return (stacked || others.count == 1 ? [amounts] : [])
            + (stacked || others.count < 3 ? [symbols.joined(separator: " ")] : [])
            + (others.count < 3 ? [] : [symbols.prefix(2).joined(separator: " ") + " …"])
    }

    /// For VoiceOver and the tooltip: hidden together with the drawn amounts.
    private func masked(_ amounts: String) -> String { redaction.masking(amounts, .amounts) }

    var body: some View {
        let sum = Money.format(cents, currency: currency)
        let amounts = others.map { Money.format($0.cents, currency: $0.currency) }.joined(separator: " · ")
        let additional = others.isEmpty ? nil : String(localized: "Zusätzlich: \(masked(amounts))")
        let spoken = [cents == 0 ? nil : masked(sum), additional].compactMap { $0 }.joined(separator: ", ")
        SidebarSumLayout(stacked: stacked) {
            title
            if cents != 0 {
                part(.sum, additional: additional, spoken: spoken) { Text(sum) }
            }
            if !others.isEmpty {
                part(.others, additional: additional, spoken: cents == 0 ? spoken : nil) {
                    ViewThatFits(in: .horizontal) {
                        ForEach(steps(amounts), id: \.self) { step in
                            // no-break spaces: an ordinary one at the end has no width
                            Text(verbatim: cents == 0 || stacked ? step : step + "\u{a0}·\u{a0}").fixedSize()
                        }
                    }
                }
            }
        }
    }

    /// The sum or the other currencies. What is drawn never reaches the accessibility tree, hidden or not:
    /// VoiceOver gets only `spoken`, which is masked. nil: the other part reads it.
    private func part(_ part: SidebarSumLayout.Part, additional: String?, spoken: String?,
                      @ViewBuilder drawn: () -> some View) -> some View {
        let explanation = String(localized: "Weitere Währungen werden nicht umgerechnet und nicht in die Summe einbezogen.")
        return drawn()
            .sensitive(.amounts)
            .appFont(.caption, monospacedDigit: true)
            .foregroundStyle(SidebarInk.secondary)
            .background { if let additional { tooltip(additional + "\n" + explanation) } }
            .accessibilityElement(children: .ignore)
            .accessibilityAddTraits(.isStaticText)
            .accessibilityLabel(Text(verbatim: spoken ?? ""))
            .accessibilityHint(Text(verbatim: additional == nil ? "" : explanation))
            .accessibilityHidden(spoken == nil)
            .layoutValue(key: SidebarSumLayout.Part.self, value: part)
    }

    /// Not `.help`: it never shows in a category row, whose drop zones lie on top of the row (`DropSlot`).
    private func tooltip(_ text: String) -> some View {
        Color.clear.toolbarHelp(text)
    }
}

/// The height comes from name and sum alone, or from the other currencies in place of the sum, so the row stays where it is when other currencies appear.
private struct SidebarSumLayout: Layout {
    enum Part: LayoutValueKey {
        case title, sum, others
        static let defaultValue = Part.title
    }
    /// Least room between the other currencies and the sum below the name, where no dot separates them.
    private static let stackedGap: CGFloat = 12
    let stacked: Bool

    private struct Arrangement {
        var size = CGSize.zero
        var titleCenter: CGFloat = 0, lineCenter: CGFloat = 0
        var titleProposal = ProposedViewSize.unspecified
        var sumWidth: CGFloat = 0, othersRoom: CGFloat = 0
    }

    private func arrange(_ width: CGFloat?, _ subviews: Subviews) -> Arrangement {
        let title = subviews[0], others = subviews.first { $0[Part.self] == .others }
        let sum = subviews.first { $0[Part.self] == .sum }?.sizeThatFits(.unspecified)
        let gap = SidebarValueColumns.spacing, stackedGap = sum == nil ? 0 : Self.stackedGap
        let sumWidth = sum?.width ?? 0
        var width = width ?? .infinity
        if !width.isFinite {
            let amounts = sumWidth + (others.map { $0.sizeThatFits(.unspecified).width + (stacked ? stackedGap : 0) } ?? 0), name = title.sizeThatFits(.unspecified).width
            width = stacked ? max(name, amounts) : name + (amounts > 0 ? gap + amounts : 0)
        }
        width = max(width, sumWidth)
        // the name as it is without other currencies
        let nameWidth = stacked || sum == nil ? width : max(0, width - gap - sumWidth)
        let name = title.sizeThatFits(ProposedViewSize(width: nameWidth, height: nil))
        var result = Arrangement()
        result.sumWidth = sumWidth
        result.titleProposal = ProposedViewSize(width: nameWidth, height: name.height)
        if stacked {
            result.othersRoom = max(0, width - sumWidth - stackedGap)
            let line = sum?.height ?? others?.sizeThatFits(ProposedViewSize(width: result.othersRoom, height: nil)).height ?? 0
            result.size = CGSize(width: width, height: name.height + 2 + line)
            result.titleCenter = name.height / 2
            result.lineCenter = result.size.height - line / 2
        } else {
            result.size = CGSize(width: width, height: max(name.height, sum?.height ?? 0))
            result.titleCenter = result.size.height / 2
            result.lineCenter = result.titleCenter
            let ownGap = sum == nil ? gap : 0
            result.othersRoom = max(0, nameWidth - name.width - ownGap)
            if let others {
                // even the shortest form can need more: then the name is cut off
                let taken = others.sizeThatFits(ProposedViewSize(width: result.othersRoom, height: nil)).width + ownGap
                result.titleProposal.width = max(0, nameWidth - taken)
            }
        }
        return result
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        arrange(proposal.width, subviews).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let layout = arrange(bounds.width, subviews)
        for view in subviews {
            switch view[Part.self] {
            case .title:
                view.place(at: CGPoint(x: bounds.minX, y: bounds.minY + layout.titleCenter), anchor: .leading, proposal: layout.titleProposal)
            case .sum:
                view.place(at: CGPoint(x: bounds.maxX, y: bounds.minY + layout.lineCenter), anchor: .trailing, proposal: .unspecified)
            case .others:
                view.place(at: CGPoint(x: stacked ? bounds.minX : bounds.maxX - layout.sumWidth, y: bounds.minY + layout.lineCenter),
                           anchor: stacked ? .leading : .trailing,
                           proposal: ProposedViewSize(width: layout.othersRoom, height: nil))
            }
        }
    }

    func explicitAlignment(of guide: VerticalAlignment, in bounds: CGRect, proposal: ProposedViewSize,
                           subviews: Subviews, cache: inout ()) -> CGFloat? {
        // icons and disclosure buttons follow the name even when the sum is below it
        guide == .sidebarTitleCenter ? bounds.minY + arrange(bounds.width, subviews).titleCenter : nil
    }
}
#endif

struct SectionHeader: View {
    @Environment(AppModel.self) private var model
    @AppStorage(SidebarDensity.defaultsKey) private var density: SidebarDensity = .defaultValue
    let name: String
    let sfSymbol: String
    let balances: [CurrencyAmount]
    /// The header's own sidebar item. Its selection flag (`sidebarRowSelection(for:)`) is read
    /// here, so a selection change re-runs only the old and the new header, not
    /// `SidebarView.body` (the whole outline).
    let item: SidebarItem
    var isLoanGroup: Bool = false
    /// Section of only order accounts: the sum is evidence (order values), a
    /// negative number is not a warning (#337).
    var isOrderSection: Bool = false
    /// Website domain of the provider of the connection ("Nach Bank"); its logo replaces the symbol once loaded.
    var logoDomain: String?
    /// Bug report screenshot (#301): category-like group names hide on request, bank names stay visible.
    var nameRedaction: ReportRedaction = .labels
    var open: Bool = true
    var toggle: () -> Void = {}

    private var selected: Bool { model.sidebarRowSelection(for: item).isSelected }

    private func sumColor(_ balanceCents: Int64) -> AnyShapeStyle {
        if balanceCents >= 0 || isOrderSection { return AnyShapeStyle(Theme.secondary) }
        if isLoanGroup { return AnyShapeStyle(Theme.loan) }
        return AnyShapeStyle(Theme.negative)
    }

    /// An order section's sum is evidence (order sum after credits): shown
    /// positive, without a minus that would read like debt (#337).
    private func displayCents(_ balanceCents: Int64) -> Int64 { isOrderSection ? abs(balanceCents) : balanceCents }

    var body: some View {
        HStack(alignment: .sidebarTreeTitle, spacing: DisclosureChevron.gap) {
            Button(action: toggle) {
                DisclosureChevron(open: open)
            }
            .buttonStyle(.plain)
            .foregroundStyle(SidebarInk.secondary)
            .accessibilityLabel(open ? "„\(name)“ einklappen" : "„\(name)“ ausklappen")
            .accessibilityValue(open ? "Ausgeklappt" : "Eingeklappt")
            // styled like the "Gruppen" headers (UserGroupHeader), so both
            // views read the same and no header is smaller than its accounts (#171)
            Group {
                if let logoDomain {
                    InstitutionLogoIcon(domain: logoDomain) {
                        Image(systemName: sfSymbol)
                            .appFont(.body, weight: .semibold)
                            .foregroundStyle(SidebarInk.secondary)
                    }
                } else {
                    Image(systemName: sfSymbol)
                        .appFont(.body, weight: .semibold)
                        .foregroundStyle(SidebarInk.secondary)
                }
            }
            .modifier(SidebarIconColumn())
            .accessibilityHidden(true)
            #if os(macOS)
            SidebarValueRow {
                groupTitle
            } amount: {
                groupAmount
            }
            #else
            groupTitle
            Spacer()
            groupAmount
            #endif
        }
        .appFont(.body, weight: .semibold) // as big as the account names
        .foregroundStyle(SidebarInk.secondary)
    }

    private var groupTitle: some View {
        Text(name)
            .sensitive(nameRedaction)
            .lineLimit(density.nameLineLimit)
            .fixedSize(horizontal: false, vertical: true)
            .foregroundStyle(SidebarInk.primary)
    }

    /// One amount per currency, stacked as in `UserGroupHeader`.
    private var groupAmount: some View {
        VStack(alignment: .trailing, spacing: 1) {
            ForEach(balances, id: \.currency) { balance in
                Text(Money.format(displayCents(balance.cents), currency: balance.currency))
                    .sensitive(.amounts)
                    .appFont(.footnote, weight: .semibold, monospacedDigit: true)
                    .fixedSize()
                    .foregroundStyle(selected ? AnyShapeStyle(SidebarInk.primary) : sumColor(balance.cents))
            }
        }
    }

}

/// A bank's or broker's logo in the sidebar; the group symbol shows while bank logos are off, the
/// logo is loading, missing or failed. Rules: `docs/BANKEN_EINSTELLUNGEN_UI.md`.
struct InstitutionLogoIcon<Fallback: View>: View {
    @Environment(AppModel.self) private var model
    @Environment(\.textScale) private var textScale
    let domain: String
    var size: CGFloat = 20
    /// Only a logo this device already has; the provider is not asked.
    var localOnly = false
    @ViewBuilder let fallback: () -> Fallback
    @State private var loaded: (domain: String, image: Image)?

    func load(using model: AppModel) async -> Image? {
        await model.institutionLogo(domain: domain, localOnly: localOnly)
    }

    var body: some View {
        let size = self.size * textScale
        let logo = model.cachedInstitutionLogo(domain: domain)
            ?? (model.onlineLogos ? loaded.flatMap { $0.domain == domain ? $0.image : nil } : nil)
        Group {
            if let logo {
                logo.resizable().interpolation(.high).scaledToFit()
                    .padding(size * 0.12)
                    .frame(width: size, height: size)
                    .background(RoundedRectangle(cornerRadius: size * 0.28, style: .continuous).fill(Color.white))
                    .overlay(RoundedRectangle(cornerRadius: size * 0.28, style: .continuous).strokeBorder(Theme.border, lineWidth: 1))
            } else {
                fallback()
            }
        }
        .task(id: domain + model.logoProvider) {
            // also for a logo already in memory: its cache is not observed, so without this a row
            // created after the logo arrived would keep the symbol
            let image = await load(using: model)
            guard !Task.isCancelled else { return }
            loaded = image.map { (domain, $0) }
        }
    }
}

struct SidebarNavigationIcon: View {
    let systemName: String

    var body: some View {
        Image(systemName: systemName)
            .foregroundStyle(SidebarInk(Theme.secondary, secondary: true))
            .modifier(SidebarIconColumn())
            .accessibilityHidden(true)
    }
}

/// Reserves at least the symbol’s intrinsic width when text scaling outgrows the column.
struct SidebarIconColumn: ViewModifier {
    @Environment(\.textScale) private var textScale
    var reservesTitleInset = true

    static func titleInset(textScale: CGFloat) -> CGFloat {
        #if os(macOS)
        1.5 * textScale
        #else
        0
        #endif
    }

    func body(content: Content) -> some View {
        content
            .fixedSize()
            .frame(minWidth: 20 * textScale)
            .padding(.trailing, reservesTitleInset ? Self.titleInset(textScale: textScale) : 0)
    }
}

extension EnvironmentValues {
    var sidebarUsesLargeText: Bool {
        #if os(macOS)
        textScale > 1
        #else
        dynamicTypeSize.isAccessibilitySize
        #endif
    }
}

struct AccountRow: View {
    @Environment(AppModel.self) private var model
    @Environment(\.selectedSidebarPalette) private var selection
    private var onSelection: Bool { model.sidebarRowSelection(for: .account(account.id)).isSelected }
    @Environment(\.reportRedaction) private var redaction
    @Environment(\.textScale) private var textScale
    @Environment(\.sidebarUsesLargeText) private var usesLargeText
    @AppStorage(SidebarDensity.defaultsKey) private var density: SidebarDensity = .defaultValue
    @AppStorage(ViewLayout.usedCreditAccountsKey) private var usedCreditAccounts = ""
    private var usedCreditIDs: Set<Int64> { UsedCreditDisplay.ids(usedCreditAccounts) }
    let account: Account
    var syncing: Bool = false

    private var repaid: Double? {
        guard account.kind == .loan, let p = account.initialBalanceCents, p > 0 else { return nil }
        return max(0, min(1, 1 - -Double(account.balanceCents) / Double(p)))
    }

    private var signetSize: CGFloat { density == .compact ? 20 : 24 }
    private var signetGap: CGFloat {
        let base = density == .compact ? DisclosureChevron.gap : 9
        return base + SidebarIconColumn.titleInset(textScale: textScale)
    }
    private var detailIndent: CGFloat { namesOnly ? 0 : signetSize * textScale + signetGap }
    private var namesOnly: Bool { !density.showsAccountIcons(logos: model.sidebarShowsLogos) }

    var body: some View {
        let line2 = secondLine
        // Keep the text legible on a selected row. The eye icon and archive line keep their meaning.
        let normalOpacity = account.isArchived ? 0.55 : (account.showsTotalExclusionIndicator ? 0.6 : 1)
        let dimming = selection == nil ? normalOpacity : 1
        // Keep the compact count legible even when the rest of the account is dimmed.
        let dimContent = density.usesTighterAccountSpacing
        let contentOpacity = dimContent ? dimming : 1
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: accountRowAlignment, spacing: namesOnly ? 0 : signetGap) {
                if !namesOnly { accountIcon.opacity(contentOpacity) }
                #if os(macOS)
                SidebarValueRow(hasAmount: !account.isArchived, hasCount: account.newCount > 0) {
                    HStack(alignment: .center, spacing: 4) {
                        accountName
                        indicators(line2)
                    }
                    .opacity(contentOpacity)
                } amount: {
                    accountBalance.opacity(contentOpacity)
                } count: {
                    NewCountBadge(count: Int(account.newCount), onSelection: onSelection)
                }
                #else
                if usesLargeText {
                    VStack(alignment: .leading, spacing: 2) {
                        accountName
                        ViewThatFits(in: .horizontal) {
                            HStack(spacing: 4) {
                                indicators(line2)
                                Spacer(minLength: 0)
                                accountBalance
                            }
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(spacing: 4) { indicators(line2) }
                                accountBalance.frame(maxWidth: .infinity, alignment: .trailing)
                            }
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    HStack(alignment: .firstTextBaseline, spacing: 4) {
                        HStack(spacing: 4) {
                            accountName
                            indicators(line2)
                        }
                        Spacer(minLength: 4)
                        accountBalance
                    }
                }
                #endif
            }
            detailLine(line2).opacity(contentOpacity)
        }
        // spacious: more air between two-line rows than between name and bank line, so the bank stays with its name
        .padding(.vertical, density == .spacious ? 1 : 0)
        .opacity(dimContent ? 1 : dimming)
        // reachable explanation (#337): why the account stays out of the totals
        // although its own switch is on — the group that wins, or archiving
        .helpIfPresent(model.totalExclusionReason(account, redaction: redaction))
        .accessibilityElement(children: .combine)
    }

    private var accountRowAlignment: VerticalAlignment {
        #if os(macOS)
        .sidebarTreeTitle
        #else
        usesLargeText ? .top : .center
        #endif
    }

    /// The bank's logo instead of the account's symbol when „Bank-Logos in der Seitenleiste“ is on, the
    /// accounts are not grouped by bank, the bank is known and the user picked no symbol of their own; the
    /// symbol shows while the logo loads or is missing (`docs/LOGOS_UI.md`).
    @ViewBuilder private var accountIcon: some View {
        #if os(macOS)
        Group {
            if let domain = model.sidebarLogoDomain(account) {
                InstitutionLogoIcon(domain: domain, size: signetSize) { accountSymbol }
            } else {
                accountSymbol
            }
        }
        .modifier(SidebarIconColumn(reservesTitleInset: false))
        // signetGap carries the title inset so the subtitle follows the same axis.
        .frame(width: signetSize * textScale, alignment: .leading)
        #else
        if let domain = model.sidebarLogoDomain(account) {
            InstitutionLogoIcon(domain: domain, size: signetSize) { accountSymbol }
        } else {
            accountSymbol
        }
        #endif
    }

    @ViewBuilder private var accountSymbol: some View {
        #if os(macOS)
        Image(systemName: account.sfSymbol)
            .appFont(.body, weight: .semibold)
            .foregroundStyle(selection?.primary ?? model.accountColor(account.id))
        #else
        AccountSignet(account: account, size: signetSize, color: model.accountColor(account.id), onSelection: onSelection)
        #endif
    }

    private var accountName: some View {
        Text(account.name)
            #if os(macOS)
            .appFont(density == .compact ? .callout : .body, weight: density == .compact ? .regular : .medium)
            #else
            .appFont(density == .compact ? .callout : .body, weight: .medium)
            #endif
            #if os(macOS)
            .lineLimit(density.nameLineLimit)
            .fixedSize(horizontal: false, vertical: true)
            #else
            .lineLimit(usesLargeText ? nil : 1)
            .fixedSize(horizontal: false, vertical: usesLargeText)
            #endif
            .sensitive()
            .help(redaction.masking(account.owner))
    }

    @ViewBuilder private func indicators(_ line2: SecondLine) -> some View {
        if density == .spacious && SidebarDensity.hasSeveralOwners(model.allAccounts.map(\.owner)) && showsInitials(line2) {
            Text(verbatim: SidebarDensity.initials(of: account.owner))
                .appFont(.caption2, weight: .semibold)
                .foregroundStyle(SidebarInk(.secondary))
                .padding(.horizontal, 4)
                .background(selection.map { AnyShapeStyle($0.tagFill) } ?? AnyShapeStyle(.secondary.opacity(0.15)),
                            in: Capsule())
                .fixedSize()
                .sensitive()
        }
        revokedIcon
        #if !os(macOS)
        NewCountBadge(count: Int(account.newCount), onSelection: onSelection)
            .layoutPriority(1)
        #endif
        if syncing {
            ProgressView().controlSize(.mini)
                .accessibilityLabel(Text("Wird synchronisiert"))
        }
        exclusionIndicator
    }

    @ViewBuilder private var accountBalance: some View {
        // Archived accounts show no balance (#667).
        if !account.isArchived {
            balance(density == .compact ? .subheadline : .callout)
                .layoutPriority(1)
        }
    }

    private enum SecondLine {
        case archived(Date)
        case loan(Double)
        case subtitle(String)
    }

    private var secondLine: SecondLine {
        // compact has no repayment or archive line; a loan or archived account then still shows what
        // tells it apart (namesake distinction, search hit), like any other account
        if density.showsStatusLine {
            if let repaid { return .loan(repaid) }
            if let date = account.archivedDate { return .archived(date) }
        }
        return .subtitle(searchAwareSubtitle)
    }

    @ViewBuilder private func detailLine(_ line: SecondLine) -> some View {
        switch line {
        case .archived(let date):
            archivedLabel(date)
                .padding(.leading, detailIndent)
        case .loan(let repaid):
            HStack(spacing: 6) {
                ProgressView(value: repaid)
                    .progressViewStyle(.linear)
                    .tint(selection?.secondary ?? Theme.loan.opacity(0.7))
                    .controlSize(.mini)
                    .frame(maxWidth: density == .compact ? 44 : 110)
                    .sensitive(.amounts)
                    .help(redaction.masking(repaidText(repaid), .amounts))
                if density == .spacious {
                    Spacer(minLength: 4)
                }
                if density == .compact || !account.isArchived {
                    Text(repaidText(repaid))
                        .sensitive(.amounts)
                        .appFont(.caption2)
                        .foregroundStyle(SidebarInk.secondary)
                        .lineLimit(density == .compact ? 2 : 1)
                        .fixedSize(horizontal: density == .spacious, vertical: true)
                }
            }
            .padding(.leading, detailIndent)
        case .subtitle(let text):
            if density.showsSubtitle(text, bank: account.sidebarBankName, hasNamesake: model.hasNamesake(account)) {
                subtitle(text)
                    .padding(.leading, detailIndent)
            }
        }
    }

    private func repaidText(_ repaid: Double) -> String {
        String(localized: "\(repaid.formatted(.percent.precision(.fractionLength(0)))) getilgt")
    }

    @ViewBuilder private var revokedIcon: some View {
        if account.accessRevoked {
            Image(systemName: "lock.slash")
                .appFont(.caption2)
                .foregroundStyle(SidebarInk(Theme.warning))
                .help("Zugriff entzogen: Die Bank liefert dieses Konto nicht mehr. Buchungen bleiben erhalten.")
                .accessibilityLabel(Text("Zugriff entzogen"))
        }
    }

    /// Outside the overall money totals (#337): like a group's eye.slash —
    /// the effective flag (own switch, group, archiving).
    @ViewBuilder private var exclusionIndicator: some View {
        if account.showsTotalExclusionIndicator {
            AccountTotalExclusionIndicator(
                help: model.totalExclusionIconHelp(account, redaction: redaction))
        }
    }

    private func archivedLabel(_ date: Date) -> some View {
        Text("Archiviert \(date.formatted(.dateTime.day(.twoDigits).month(.twoDigits).year(.twoDigits)))")
            .appFont(.caption2).foregroundStyle(SidebarInk.secondary).lineLimit(1)
            .help("Archiviert – wird nicht mehr abgerufen")
    }

    /// Bank, account distinction or search hit below the name. Only the plain bank name stays
    /// visible in reports: owner / IBAN hits and the user's own bank label are personal.
    private func subtitle(_ text: String) -> some View {
        Text(text)
            .sensitive(text == account.bankName && account.bankLabel == nil ? [] : .personal)
            .appFont(.caption2, design: model.isSidebarAccountSearching && text == formatIBAN(account.iban) ? .monospaced : .default)
            .foregroundStyle(SidebarInk.secondary)
            .lineLimit(usesLargeText ? nil : 1)
            .fixedSize(horizontal: false, vertical: usesLargeText)
    }

    /// A negative balance is a warning only where money can run short: loans carry
    /// their own calm tone, an order account's negative balance is the evidence value
    /// (sum of the orders) — plain text colour, no alarm (#337).
    private var balanceColor: Color {
        if let used = account.usedCreditForDisplay(enabled: usedCreditIDs) {
            return used > 0 ? Theme.negative : Theme.text
        }
        if account.kind == .loan { return Theme.loan }
        if account.kind == .order || account.balanceCents >= 0 { return Theme.text }
        return Theme.negative
    }

    private func balance(_ style: Font.TextStyle) -> some View {
        let amount = Money.format(account.sidebarBalanceCents(showUsedCredit: usedCreditIDs), currency: account.currency)
        let used = account.usedCreditForDisplay(enabled: usedCreditIDs) != nil
        return Text(amount)
            .accessibilityLabel(Text(verbatim: used ? "\(String(localized: "Verbraucht")): \(amount)" : amount))
            .sensitive(.amounts)
            .appFont(style, monospacedDigit: true)
            .fixedSize() // the name / subtitle truncates, never the balance (#343)
            .foregroundStyle(onSelection ? AnyShapeStyle(SidebarInk.primary) : quietAmount ? AnyShapeStyle(SidebarInk.secondary) : AnyShapeStyle(balanceColor))
    }

    /// Compact Mac rows: ordinary balances step back behind the names; negative and loan ones keep their colour.
    private var quietAmount: Bool {
        #if os(macOS)
        density == .compact && balanceColor == Theme.text
        #else
        false
        #endif
    }

    /// The initials chip, unless the subtitle the row shows already names the owner
    /// (accounts of the same name told apart by owner, or an owner hit while searching).
    /// Archived accounts and loans show a date or the repayment bar there, so they keep it.
    private func showsInitials(_ line2: SecondLine) -> Bool {
        guard !SidebarDensity.initials(of: account.owner).isEmpty else { return false }
        guard case .subtitle(let text) = line2 else { return true }
        if text == account.owner { return false } // owner hit while searching
        // same-named accounts told apart by owner: the distinction is the owner itself
        return !(model.accountDistinction(account) == account.owner && text.contains(account.owner))
    }

    private var baseSubtitle: String {
        account.sidebarSubtitle(distinction: model.accountDistinction(account))
    }

    /// While searching, prefer Kontoinhaber or IBAN so the hit is obvious.
    private var searchAwareSubtitle: String {
        guard model.isSidebarAccountSearching else { return baseSubtitle }
        let q = model.sidebarAccountSearch.trimmingCharacters(in: .whitespacesAndNewlines)
        let compact = q.filter { !$0.isWhitespace }.lowercased()
        if !account.owner.isEmpty {
            let terms = q.split(whereSeparator: \.isWhitespace)
            if !terms.isEmpty, terms.allSatisfy({ account.owner.localizedCaseInsensitiveContains($0) }) {
                return account.owner
            }
        }
        if !compact.isEmpty, compact.count >= 3,
           account.compactAccountIds.contains(where: { $0.contains(compact) }) {
            return account.iban.isEmpty ? account.accountNumber : formatIBAN(account.iban)
        }
        return baseSubtitle
    }
}

/// Marks a category that counts by filters of its own (#1469), right of its name; the tooltip sits on name and mark.
struct PinnedFilterMark: View {
    var body: some View {
        Image(systemName: "pin.fill")
            .appFont(.caption2)
            .foregroundStyle(SidebarInk.secondary)
            .accessibilityLabel("Eigene Filter")
    }
}

struct CategoryRow: View {
    /// Gap between a category's symbol and its name.
    static let symbolGap: CGFloat = {
        #if os(macOS)
        DisclosureChevron.gap
        #else
        8
        #endif
    }()
    @Environment(AppModel.self) private var model
    @AppStorage(SidebarDensity.defaultsKey) private var density: SidebarDensity = .defaultValue
    @Environment(\.selectedSidebarPalette) private var selection
    let category: GiroCrabCore.Category

    var body: some View {
        let others = model.categoryOtherTotals[category.id] ?? []
        HStack(alignment: .sidebarTreeTitle, spacing: Self.symbolGap) {
            Image(systemName: category.sfSymbol)
                .foregroundStyle(selection?.readable(hex: category.colorHex)
                                 ?? Color.readable(hex: category.colorHex).opacity(0.85))
                .modifier(SidebarIconColumn())
            #if os(macOS)
            SidebarSumRow(cents: category.totalCents, currency: model.categorySumCurrency, others: others) { categoryTitle }
            #else
            categoryTitle
            Spacer(minLength: 4)
            if category.totalCents != 0 || !others.isEmpty {
                VStack(alignment: .trailing, spacing: 1) {
                    if category.totalCents != 0 { categoryAmount }
                    if !others.isEmpty { otherAmounts(others).fixedSize() }
                }
            }
            #endif
        }
    }

    private var categoryTitle: some View {
        let pinned = model.pinnedCategoryKeys.contains("c\(category.id)")
        return HStack(spacing: 4) {
            Text(category.name)
                #if os(macOS)
                .lineLimit(density.nameLineLimit)
                #else
                .lineLimit(1)
                #endif
                .appDefaultFont().sensitive(.labels)
            if pinned { PinnedFilterMark() }
        }
        .help(pinned ? model.pinnedFilterSummary(forKey: "c\(category.id)") : "")
    }

    #if os(iOS)
    private var categoryAmount: some View {
        Text(Money.format(category.totalCents, currency: model.categorySumCurrency))
            .sensitive(.amounts)
            .appFont(.caption, monospacedDigit: true)
            .fixedSize()
            .foregroundStyle(SidebarInk.secondary)
    }

    /// What the sum leaves out because it is in another currency (#569); a line of its own, as there is no tooltip here.
    private func otherAmounts(_ others: [CurrencyAmount]) -> some View {
        Text("Zusätzlich: \(others.map { Money.format($0.cents, currency: $0.currency) }.joined(separator: " · "))")
            .sensitive(.amounts)
            .appFont(.caption2, monospacedDigit: true)
            .foregroundStyle(SidebarInk.secondary)
            .help("Weitere Währungen werden nicht umgerechnet und nicht in die Summe einbezogen.") // the VoiceOver hint
    }
    #endif
}

private extension View {
    @ViewBuilder
    func sidebarItem(_ item: SidebarItem) -> some View {
        #if os(macOS)
        modifier(SidebarItemStyle(item: item)).tag(item)
        #else
        tag(item)
        #endif
    }

    /// macOS: clicking the header selects the group (the chevron collapses).
    /// iOS: the whole header collapses/expands – a bigger target than the
    /// chevron; the group overview is in the long-press menu.
    @ViewBuilder
    func groupHeaderTap(_ item: SidebarItem, toggle: @escaping () -> Void) -> some View {
        #if os(macOS)
        self.sidebarItem(item)
        #else
        self.contentShape(Rectangle()).onTapGesture(perform: toggle)
        #endif
    }
}

/// A drop or a confirmation dialog can target an already selected row. Outline
/// that target without tinting the surface its text colours were computed for.
private struct SidebarTargetHighlight: View {
    @Environment(\.selectedSidebarPalette) private var selection
    let isDrop: Bool

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: isDrop ? 5 : 6)
        if let selection {
            shape.strokeBorder(selection.primary, lineWidth: 1.5)
        } else if isDrop {
            shape.fill(Theme.accent.opacity(0.18)).strokeBorder(Theme.accent, lineWidth: 1.5)
        } else {
            shape.fill(Theme.accent.opacity(0.22))
        }
    }
}

/// The insertion line a drag shows: above or below one sidebar row.
private struct DropLine: Equatable {
    /// `into`: onto the row itself (a group becoming a subgroup).
    enum Edge { case above, below, into }
    /// The row that draws the mark.
    let key: String
    let edge: Edge
    /// The drop zone under the pointer (one row half; may mark another row).
    let zone: String
}

/// A sidebar row as drop target. Like MoneyMoney and Finder it marks the
/// spot with a thin line between rows instead of outlining the row. The row
/// gets two drop zones, its upper and lower half, so the line can follow the
/// pointer; the drops go through `MoveStringDrop` (a `DropDelegate` that
/// proposes `.move`, so no green "+" shows, #659).
private struct DropSlot: ViewModifier {
    @Environment(AppModel.self) private var model
    let key: String
    /// Where the line starts, so it lines up with the row's content.
    let inset: CGFloat
    @Binding var line: DropLine?
    /// The line's edge for the pointer over the given half; nil = no drop here.
    let edge: (_ half: DropLine.Edge) -> DropLine.Edge?
    let perform: (_ items: [String], _ edge: DropLine.Edge) -> Bool
    /// The row that lights up for `.into` (default: this one), e.g. the
    /// group's header while a group hovers over its accounts.
    var intoKey: String?
    /// Leading strip the drop zones leave free, so a button there still gets
    /// its clicks (the zones lie on top of the row).
    var freeLeading: CGFloat = 0
    /// Mark only booking drags (category rows), else only account and group
    /// drags. Gates just the mark: `perform` ignores foreign payloads itself.
    var takesBookings = false
    /// Also mark a category drag (#977; category rows).
    var takesCategories = false
    /// A collapsed branch hides all its drop targets. Open it after a short
    /// hover, without assigning anything to the branch itself (#3368).
    var bookingBranch: Int64?
    @State private var bookingHover: Set<DropLine.Edge> = []

    /// Whether the drag in progress is one this row marks: bookings only on
    /// `takesBookings` rows, categories only on `takesCategories` rows, else only
    /// account and group drags.
    private var acceptsDrag: Bool {
        if BookingDrag.isDragged { return takesBookings }
        if GroupDrag.draggedCategory != nil { return takesCategories }
        return !takesBookings && !takesCategories
    }

    /// Zones a drag is over right now. Not state: changing it must not redraw.
    @MainActor private static var hovered: Set<String> = []

    func body(content: Content) -> some View {
        content
            .overlay {
                VStack(spacing: 0) {
                    zone(.above)
                    zone(.below)
                }
                .padding(.leading, freeLeading)
                #if os(macOS)
                .background {
                    if !bookingHover.isEmpty, let bookingBranch {
                        Color.clear.task {
                            await model.expandCategoryForBookingDrag(bookingBranch, hoveredPayload: {
                                bookingHover.isEmpty ? nil : GroupDrag.draggedString
                            })
                        }
                    }
                }
                #endif
            }
            .background {
                // dropping into the row: a highlight, like Finder on a folder
                if line?.key == key, line?.edge == .into {
                    SidebarTargetHighlight(isDrop: true)
                        .padding(.leading, inset - 4)
                        .padding(.vertical, -2)
                        .allowsHitTesting(false)
                }
            }
            .overlay(alignment: line?.edge == .below ? .bottom : .top) {
                if line?.key == key, line?.edge != .into {
                    // a small ring, then a thin line, centred on the gap between two rows
                    HStack(spacing: 0) {
                        Circle().strokeBorder(Theme.secondary, lineWidth: 1.5).frame(width: 7, height: 7)
                        Rectangle().fill(Theme.secondary).frame(height: 1.5)
                    }
                    .padding(.leading, inset)
                    .offset(y: line?.edge == .below ? 3.5 : -3.5)
                    .allowsHitTesting(false)
                }
            }
    }

    private func zone(_ half: DropLine.Edge) -> some View {
        Color.clear
            .contentShape(Rectangle())
            .onDrop(of: [.plainText], delegate: MoveStringDrop(isTargeted: { targeted in
                setTargeted(targeted, half)
            }, perform: { items in
                line = nil
                guard let edge = edge(half) else { return false }
                return perform(items, edge)
            }))
    }

    private func setTargeted(_ targeted: Bool, _ half: DropLine.Edge) {
        if bookingBranch != nil {
            if targeted && BookingDrag.isDragged { bookingHover.insert(half) }
            else { bookingHover.remove(half) }
        }
        // SwiftUI reports a quick off/on while the pointer moves within a
        // zone: write only real changes and clear a tick later, unless the
        // zone came back meanwhile, so the mark doesn't flicker.
        let zone = key + (half == .above ? "↑" : "↓")
        if targeted, let edge = edge(half), acceptsDrag {
            Self.hovered.insert(zone)
            let next = DropLine(key: edge == .into ? intoKey ?? key : key, edge: edge, zone: zone)
            if line != next { line = next }
        } else {
            Self.hovered.remove(zone)
            DispatchQueue.main.async {
                if !Self.hovered.contains(zone), line?.zone == zone { line = nil }
            }
        }
    }
}

extension View {
    @ViewBuilder
    fileprivate func dropSlot(_ slot: DropSlot?) -> some View {
        if let slot { modifier(slot) } else { self }
    }
}

/// Sidebar-only dialogs (account, bank login, category). One state instead
/// of one flag per dialog.
private enum SidebarDialog {
    case archiveAccount(Account)
    case deleteAccount(Account)
    case removeConnection(Int64)
    case deleteCategory(GiroCrabCore.Category)

    var title: Text {
        switch self {
        case .archiveAccount(let a): Text("Konto „\(a.name)“ archivieren?")
        case .deleteAccount(let a): AccountDeletionPrompt.title(a)
        case .removeConnection: Text("Bankzugang entfernen?")
        case .deleteCategory(let c): Text("Kategorie „\(c.name)“ löschen?")
        }
    }
}

/// The "Symbol & Farbe" popover of a category row, anchored to the row like
/// those of accounts and groups.
private struct CategoryIconColorPopover: ViewModifier {
    @Environment(AppModel.self) private var model
    let id: Int64

    func body(content: Content) -> some View {
        content.capturablePopover(isPresented: model.iconColorBinding(.category(id)), arrowEdge: IconColorPopover.arrowEdge) {
            IconColorPopover(target: .category(id)).environment(model)
        }
    }
}

/// Header of the category tree: chevron, symbol and name like a group header
/// (`UserGroupHeader`), the „+“ for a new main category on the right.
/// Heading of a group of sidebar pages, in the style of the „Konten“ heading. Not selectable.
private struct SidebarCaption: View {
    @Environment(AppModel.self) private var model
    let title: LocalizedStringKey
    let open: Bool
    let toggle: () -> Void
    init(_ title: LocalizedStringKey, open: Bool, toggle: @escaping () -> Void) {
        self.title = title
        self.open = open
        self.toggle = toggle
    }

    var body: some View {
        HStack(spacing: DisclosureChevron.gap) {
            Button(action: toggle) { DisclosureChevron(open: open) }
                .buttonStyle(.plain)
                .accessibilityLabel(open ? Text("\(Text(title)) einklappen") : Text("\(Text(title)) ausklappen"))
                .accessibilityValue(open ? "Ausgeklappt" : "Eingeklappt")
            Text(title)
                .paneCaption()
                .accessibilityAddTraits(.isHeader)
            Spacer()
        }
        .foregroundStyle(Theme.secondary)
        .padding(.top, 10)
        .contentShape(Rectangle())
        .onTapGesture(perform: toggle)
        .sidebarOptionsMenu(model)
        .listRowInsets(SidebarView.captionInsets)
        .selectionDisabled()
    }
}

/// Empty stand-in for the chevron on rows that cannot expand, so their icons share the headers' icon axis.
private struct SidebarLeadingSlot: View {
    var body: some View {
        Color.clear.frame(width: DisclosureChevron.leadingSlotWidth, height: 18).accessibilityHidden(true)
    }
}

#if os(macOS)
/// A tag in the sidebar: its colour and name, and the sum of its bookings.
struct SidebarTagRow: View {
    @Environment(AppModel.self) private var model
    @AppStorage(SidebarDensity.defaultsKey) private var density: SidebarDensity = .defaultValue
    @Environment(\.selectedSidebarPalette) private var selection
    let tag: GiroCrabCore.Tag

    var body: some View {
        let total = model.tagSums[tag.id]
        HStack(alignment: .sidebarTreeTitle, spacing: DisclosureChevron.gap) {
            SidebarLeadingSlot()
            HStack(alignment: .sidebarTreeTitle, spacing: CategoryRow.symbolGap) {
                Image(systemName: "tag.fill")
                    .foregroundStyle(tag.colorHex.isEmpty ? AnyShapeStyle(SidebarInk.secondary)
                                     : AnyShapeStyle(selection?.readable(hex: tag.colorHex)
                                                     ?? Color.readable(hex: tag.colorHex).opacity(0.85)))
                    .modifier(SidebarIconColumn())
                SidebarSumRow(cents: total?.netCents ?? 0, currency: model.tagSumsCurrency, others: total?.netOtherCurrencies ?? []) { name }
            }
        }
    }

    private var name: some View {
        Text(tag.name)
            .lineLimit(density.nameLineLimit)
            .appDefaultFont().sensitive(.tagNames)
    }
}

/// Like `CategoriesHeader`.
private struct TagsHeader: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        let open = !model.tagsCollapsed
        let toggle = {
            withAnimation(Motion.animation(.easeInOut(duration: 0.15))) { model.tagsCollapsed.toggle() }
        }
        HStack(spacing: DisclosureChevron.gap) {
            Button(action: toggle) { DisclosureChevron(open: open) }
                .buttonStyle(.plain)
                .accessibilityLabel(open ? "Tags einklappen" : "Tags ausklappen")
                .accessibilityValue(open ? "Ausgeklappt" : "Eingeklappt")
            Text("Tags").lineLimit(1)
                .paneCaption()
                .accessibilityAddTraits(.isHeader)
            Spacer()
            Button { model.showTagManager = true } label: {
                Image(systemName: "slider.horizontal.3").frame(width: 24, height: 18).contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .help("Tags verwalten …")
            .accessibilityLabel("Tags verwalten")
        }
        .foregroundStyle(Theme.secondary)
        .padding(.top, 10)
        .contentShape(Rectangle())
        .onTapGesture(perform: toggle)
        .sidebarOptionsMenu(model)
        .listRowInsets(SidebarView.captionInsets)
        .selectionDisabled()
    }
}
#endif

private struct CategoriesHeader: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        let open = !model.categoriesCollapsed
        let toggle = {
            let recursive = SidebarInput.isOptionPressed
            withAnimation(Motion.animation(.easeInOut(duration: 0.15))) {
                model.toggleCategoriesCollapsed(recursive: recursive)
            }
        }
        HStack(spacing: DisclosureChevron.gap) {
            // folds the category tree away (rarely used, takes room)
            Button(action: toggle) {
                DisclosureChevron(open: open)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(open ? "Kategorien einklappen" : "Kategorien ausklappen")
            .accessibilityValue(open ? "Ausgeklappt" : "Eingeklappt")
            // caption style like „Konten“, „Zahlungen“ and „Dokumente“ (#676); „+“ lives in the bottom bar
            Text("Kategorien").lineLimit(1)
                .paneCaption()
                .accessibilityAddTraits(.isHeader)
            Spacer()
            Button { model.openCategoryManager() } label: {
                Image(systemName: "slider.horizontal.3").frame(width: 24, height: 18).contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .help("Kategorien bearbeiten …")
            .accessibilityLabel("Kategorien bearbeiten")
        }
        .foregroundStyle(Theme.secondary)
        .padding(.top, 10)
        .contentShape(Rectangle())
        .onTapGesture(perform: toggle)
        .sidebarOptionsMenu(model)
        .listRowInsets(SidebarView.captionInsets)
        .selectionDisabled()
    }
}

#if os(macOS)
/// An opaque tint keeps the same contrast on the sidebar and on the native selection.
struct CompactCountStyle: ViewModifier {
    @Environment(\.self) private var environment

    static func colors(accent: Color, contrast: ColorSchemeContrast,
                       in environment: EnvironmentValues) -> (ink: Color, fill: Color) {
        let surface = Theme.surfaces(environment.surfaceStyle).sidebar.color
        let fill = surface.mix(with: accent, by: 0.18)
        let background = TileInk.luminance(of: fill, in: environment)
        let target = contrast == .increased ? 7.0 : 4.6
        // Respect custom system accents. Move towards the theme text only as far as needed.
        for fraction in [0.0, 0.2, 0.35, 0.5, 0.75] {
            let ink = accent.mix(with: Theme.text, by: fraction)
            let foreground = TileInk.luminance(of: ink, in: environment)
            if (max(foreground, background) + 0.05) / (min(foreground, background) + 0.05) >= target {
                return (ink, fill)
            }
        }
        return (Theme.text, fill)
    }

    func body(content: Content) -> some View {
        let pair = Self.colors(accent: Theme.accent, contrast: environment.colorSchemeContrast, in: environment)
        content.foregroundStyle(pair.ink).background(pair.fill, in: Capsule())
    }
}
#endif

/// Small bubble with the number of new bookings for an account.
struct NewCountBadge: View {
    static let horizontalPadding: CGFloat = 5
    #if os(macOS)
    @Environment(\.sidebarValueColumns) private var columns
    @Environment(\.selectedSidebarPalette) private var selection
    #endif
    let count: Int
    var onSelection = false

    /// The text in the bubble; nil hides it. Long numbers are capped.
    static func label(for count: Int) -> String? {
        guard count > 0 else { return nil }
        return count > 999 ? "999+" : "\(count)"
    }

    var body: some View {
        if let text = Self.label(for: count) {
            let digits = Text(verbatim: text)
                .appFont(.caption2, weight: .semibold, monospacedDigit: true)
                .padding(.horizontal, Self.horizontalPadding)
                .padding(.vertical, 1)
                .fixedSize() // the name truncates, never the count
                .accessibilityLabel(Text("\(count) neue Buchungen"))
            #if os(macOS)
            if let selection {
                digits.foregroundStyle(selection.primary)
                    .background(selection.tagFill, in: Capsule())
                    .overlay {
                        if columns.countWidth == nil { Capsule().strokeBorder(selection.secondary, lineWidth: 1) }
                    }
            } else if columns.countWidth != nil {
                digits.modifier(CompactCountStyle())
            } else {
                outlined(digits)
            }
            #else
            outlined(digits)
            #endif
        }
    }

    private func outlined(_ digits: some View) -> some View {
        digits
            .foregroundStyle(onSelection ? AnyShapeStyle(.primary) : AnyShapeStyle(Theme.accent))
            .background(Capsule().fill(Theme.accent.opacity(onSelection ? 0.35 : 0.18)))
            .overlay(Capsule().strokeBorder(onSelection ? AnyShapeStyle(.primary) : AnyShapeStyle(Theme.accent), lineWidth: 1))
    }
}

/// „Kategorie in der Buchungszeile anzeigen“ in an account's menu (GitHub #604).
/// Reads the setting through `@AppStorage` so the checkmark follows the stored value;
/// a Binding over `UserDefaults` is not observed and kept a stale checkmark in the menu.
private struct CategoryChipToggle: View {
    let accountID: Int64
    @AppStorage(ViewLayout.hiddenCategoryChipAccountsKey) private var hiddenRaw = ""

    var body: some View {
        Toggle(isOn: Binding(
            get: { !hiddenIDs.contains(accountID) },
            set: { show in
                var ids = hiddenIDs
                if show { ids.remove(accountID) } else { ids.insert(accountID) }
                hiddenRaw = ids.sorted().map(String.init).joined(separator: ",")
            }
        )) {
            Label("Kategorie in der Buchungszeile anzeigen", systemImage: "tag")
        }
    }

    private var hiddenIDs: Set<Int64> { ViewLayout.hiddenCategoryChipAccounts(raw: hiddenRaw) }
}

extension SidebarView {
    /// An opaque shared surface avoids different colours behind the list, scroller and footer (#932).
    var sidebarFill: AnyShapeStyle { AnyShapeStyle(Theme.sidebar) }
}

extension View {
    /// Section caption of the sidebar and the inspector (Golden Gate): small semibold capitals in the tertiary colour.
    func paneCaption() -> some View {
        appFont(.caption2, weight: .semibold)
            .textCase(.uppercase)
            .tracking(0.6)
            .foregroundStyle(Theme.tertiary)
    }
}

#if os(macOS)
/// Only new bookings use the accent outside selection. Other navigation counts stay neutral.
private struct SidebarCountBadge: View {
    @Environment(\.selectedSidebarPalette) private var selection
    let count: Int
    var tint = Theme.secondary

    var body: some View {
        Text(count, format: .number)
            .appFont(.caption2, weight: .semibold, monospacedDigit: true)
            .foregroundStyle(selection?.primary ?? tint)
            .padding(.horizontal, 6)
            .padding(.vertical, 1)
            .fixedSize()
            .background(Capsule().fill(selection?.tagFill ?? tint.opacity(0.18)))
    }
}
#endif

#if os(iOS)
private struct SidebarPickedKey: EnvironmentKey { static let defaultValue: (() -> Void)? = nil }

extension EnvironmentValues {
    /// iPhone and iPad sheet: called when the user picks a sidebar entry, also the one that is already selected.
    var sidebarPicked: (() -> Void)? {
        get { self[SidebarPickedKey.self] }
        set { self[SidebarPickedKey.self] = newValue }
    }
}
#endif

/// "<Konto> abrufen", or "Ausgewählte Konten abrufen" on a row of a ⌘/⇧ selection. A view of its
/// own: read in the row's body, `sidebarSelection` would re-run every account row on each click.
private struct AccountFetchMenuItem: View {
    let model: AppModel
    let account: Account

    var body: some View {
        if case .accounts(let ids) = model.sidebarSelection, ids.contains(account.id) {
            Button("Ausgewählte Konten abrufen", systemImage: "arrow.triangle.2.circlepath") { model.requestPickedAccountsSync() }
                .disabled(!model.canSyncPickedAccounts)
        } else if !account.isArchived, let cid = account.connectionId, let conn = model.connections.first(where: { $0.id == cid }) {
            Button("\(account.name) abrufen", systemImage: "arrow.triangle.2.circlepath") { model.requestSyncAccount(account, by: .user) }
                .disabled(model.bankingGate(for: conn) != nil || model.syncingConnectionID != nil)
        }
    }
}
