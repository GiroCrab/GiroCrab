import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Qt.labs.qmlmodels

// SidebarView.swift: column 1 – collapsible account sections with subtotals, then categories.
Rectangle {
    id: sidebar
    color: Theme.sidebar

    /// The List of the Swift view, flattened into typed rows. The accounts header with
    /// the search field is the ListView header, so typing does not rebuild it.
    /// The pages above the account tree (#521): opened daily or as a starting point, so with
    /// many accounts they must not end up below the visible part. They sit in the floating
    /// header together with the „Konten“ heading (see `accountsHeader`).
    readonly property var topRows: [
        // „Neue Umsätze“ (#352)
        { type: "nav", key: "newBookings", symbol: "tray.full", title: qsTr("Neue Umsätze"), badge: AppModel.newCount },
        // „Vermögen“ (#348): the counterpart of „Alle Konten“
        { type: "nav", key: "wealth", symbol: "chart.pie", title: qsTr("Vermögen"), badge: 0 }
    ].filter(r => SidebarModel.shows(r.key))
    readonly property var rows: {
        const m = AppModel
        const sm = SidebarModel
        const out = []
        const shown = a => m.isSidebarAccountListed(a)
        if (!sm.accountsCollapsed || m.isSidebarAccountSearching || !m.allAccounts.length) {
            // the root of the account tree: „Alle Konten“
            out.push({ type: "allAccounts" })
            if (m.showsAccountTree) {
                if (m.accountView === "byGroup") {
                    // a flattened tree: subgroups follow their group, indented by depth
                    for (const g of m.userGroups) {
                        if (!m.isUserGroupListed(g)) continue
                        const open = m.isUserGroupOpen(g)
                        out.push({ type: "userGroup", group: g, open: open })
                        if (!open) continue
                        if (!m.isSidebarAccountSearching && !g.accounts.length && !g.is_ungrouped && m.userGroupSubtree(g.uuid).length === 1)
                            out.push({ type: "hint", depth: g.depth, text: qsTr("Konten hierher ziehen"), group: g })
                        // one indentStep in from the group header's icon, like DisclosureChevron.accountInset
                        g.accounts.forEach((a, i) => { if (shown(a)) out.push({ type: "account", account: a, indent: (g.depth + 1) * sm.iconInset + sm.indentStep, group: g, row: i }) })
                    }
                } else {
                    const byBank = m.accountView === "byBank"
                    for (const g of (byBank ? m.bankGroups : m.groups)) {
                        const listed = g.accounts.filter(shown)
                        // hide sections without a hit while searching, and ones holding only
                        // archived accounts while those are hidden (#814)
                        if (!m.isSidebarSectionListed(g.accounts)) continue
                        const open = byBank ? m.isBankGroupOpen(g.id) : m.isKindGroupOpen(g.id)
                        out.push({ type: "kindGroup", group: g, open: open, bank: byBank })
                        if (open) for (const a of listed) out.push({ type: "account", account: a, indent: 0 })
                    }
                }
            }
        }
        // payments and documents are used less often: below the accounts, each under its heading
        if (sm.shows("payments")) out.push({ type: "caption", key: "payments", title: qsTr("Zahlungen"), open: !sm.paymentsCollapsed })
        if (sm.shows("payments") && !sm.paymentsCollapsed) {
            // „Geplant“ (#240): ordered at the bank, not booked yet
            out.push({ type: "nav", key: "planned", symbol: "calendar.badge.clock", title: qsTr("Geplant"), badge: sm.plannedCount })
            // „Lastschriften“ (#143): mandates and collections
            out.push({ type: "nav", key: "directDebits", symbol: "arrow.down.left.arrow.up.right.square", title: qsTr("Lastschriften"), badge: sm.mandateCount })
            // „Abos & Verträge“ (#1787): marked recurring expenses and incomes
            out.push({ type: "nav", key: "subscriptions", symbol: "repeat.circle", title: qsTr("Abos & Verträge"), badge: 0 })
        }
        if (sm.shows("documents")) out.push({ type: "caption", key: "documents", title: qsTr("Dokumente"), open: !sm.documentsCollapsed })
        if (sm.shows("documents") && !sm.documentsCollapsed)
            out.push({ type: "nav", key: "documents", symbol: "doc.on.doc", title: qsTr("Belege & Postbox"), badge: sm.unseenDocumentCount })
        const pending = m.connections.filter(c => !m.allAccounts.some(a => a.connection_id === c.id))
        if (pending.length) {
            out.push({ type: "section", title: qsTr("Neue Bankzugänge") })
            for (const c of pending) out.push({ type: "connection", connection: c })
        }
        if (!sm.shows("categories")) return out
        // caption style like „Konten“, „Zahlungen“ and „Dokumente“ (#676); „+“ lives in the bottom bar
        out.push({ type: "caption", key: "categories", title: qsTr("Kategorien"), open: !m.categoriesCollapsed })
        // SidebarView.swift › categorySumNote: the sums follow the active filters (#621)
        if (!m.categoriesCollapsed && m.categorySumNote !== "") out.push({ type: "sumNote", text: m.categorySumNote })
        if (!m.categoriesCollapsed) {
            out.push({ type: "nav", key: "uncategorized", symbol: "questionmark.folder", title: sm.uncategorizedLabel,
                       badge: m.uncategorizedCount, tint: Theme.warning, regular: true, labels: true })
            function walk(nodes, depth) {
                for (const n of nodes) {
                    const open = !!m.expandedCategories[n.category.id]
                    out.push({ type: "category", category: n.category, depth: depth, hasChildren: !!n.children, open: open })
                    if (n.children && open) walk(n.children, depth + 1)
                }
            }
            walk(m.categoryTree, 0)
        }
        return out
    }
    /// SidebarView.swift › selectedCategoryID: a selected category becomes the parent of „Neue Kategorie“.
    readonly property var selectedCategoryID: AppModel.sidebarSelection.startsWith("category:") ? Number(AppModel.sidebarSelection.slice(9)) : null
    function toggleCaption(key, recursive) {
        if (key === "payments") SidebarModel.paymentsCollapsed = !SidebarModel.paymentsCollapsed
        else if (key === "documents") SidebarModel.documentsCollapsed = !SidebarModel.documentsCollapsed
        else if (key === "categories") AppModel.toggleCategoriesCollapsed(!!recursive)
    }

    /// The selection key of a row, "" for rows that cannot be selected.
    function rowKey(r) {
        switch (r.type) {
        case "allAccounts": return "all"
        case "nav": return r.key
        case "userGroup": return "userGroup:" + r.group.uuid
        case "kindGroup": return (r.bank ? "bank:" : "group:") + r.group.id
        case "account": return "account:" + r.account.id
        case "category": return "category:" + r.category.id
        default: return ""
        }
    }
    /// Rows that open a menu of their own on a right click; everywhere else the sidebar's opens (#3933).
    function hasOwnMenu(r) {
        if (r.type === "nav") return r.key === "newBookings" || r.key === "uncategorized" || r.key === "documents"
        return ["allAccounts", "userGroup", "kindGroup", "account", "connection", "category"].indexOf(r.type) >= 0
    }
    /// (x, y) in the list's viewport: free area, a heading, beside a row's content or a row without a menu of its own.
    function opensOptionsAt(x, y) {
        const inHeader = y - accountsHeader.y
        if (inHeader >= 0 && inHeader < accountsHeader.height) {
            const item = accountsHeader.childAt(x, inHeader)
            if (item && item.modelData) return !hasOwnMenu(item.modelData) || !item.onContent(x - item.x, inHeader - item.y)
            return !(item && item.isSearchField && item.isSearchField(accountsHeader.mapToItem(item, x, inHeader)))
        }
        const i = list.indexAt(x, y + list.contentY)
        if (i < 0 || i >= rows.length || !hasOwnMenu(rows[i])) return true
        // a login's row is no SidebarRow: its menu opens on all of it
        const row = list.itemAtIndex(i)
        return !!row && !!row.onContent && !row.onContent(x - row.x, y + list.contentY - row.y)
    }
    /// ↑/↓: the next selectable row, kept in view.
    function moveSelection(delta) {
        const sel = AppModel.sidebarSelection
        // the pages in the header first, then the list rows
        const all = topRows.concat(rows)
        const top = topRows.length
        // several picked accounts: on from the row last clicked, or the first picked one when that was taken away
        const from = sel.startsWith("accounts:") ? AccountPicking.startRow(sel, all.map(rowKey), AccountPicking.lead) : sel
        // "": none of them is on screen (section folded), and captions have that key too
        let i = from === "" ? -1 : all.findIndex(r => rowKey(r) === from)
        if (i < 0) i = delta > 0 ? -1 : all.length
        for (i += delta; i >= 0 && i < all.length; i += delta) {
            const key = rowKey(all[i])
            if (key === "") continue
            AppModel.selectFromSidebar(AccountPicking.clicked(sel, key, [], false, false))
            // a header page or the first row bring the header back into view
            if (i <= top) list.contentY = -list.topMargin
            else list.positionViewAtIndex(i - top, ListView.Contain)
            return
        }
    }
    /// Umschalt+↑/↓: picks the next account too, or lets it go again (#3884).
    function extendSelection(delta) {
        const next = AccountPicking.extended(AppModel.sidebarSelection, rows.map(rowKey), delta)
        if (next === null) return
        AppModel.selectFromSidebar(next)
        list.positionViewAtIndex(rows.findIndex(r => rowKey(r) === AccountPicking.lead), ListView.Contain)
    }
    /// →/←: expand / collapse the selected disclosure row (Shift+→/← acts recursively on
    /// the entire subtree); ← on a sub-category selects its parent.
    function foldSelection(expand, recursive) {
        const sel = AppModel.sidebarSelection
        const i = rows.findIndex(r => rowKey(r) === sel)
        if (i < 0) return false
        const r = rows[i]
        if (r.type === "allAccounts") {
            if (AppModel.allAccounts.length === 0) return false
            if (AppModel.showsAccountTree !== expand || recursive) {
                if (AppModel.showsAccountTree === expand && recursive)
                    AppModel.setAllCurrentAccountGroupsCollapsed(!expand)
                else
                    AppModel.toggleAllAccountsCollapsed(!!recursive)
                return true
            }
            return false
        }
        if (r.type === "userGroup") {
            if (r.open !== expand || recursive) {
                if (r.open === expand && recursive) {
                    const c = Object.assign({}, AppModel.collapsedUserGroups)
                    for (const g of AppModel.userGroupSubtree(r.group.uuid)) {
                        if (expand) delete c[g.uuid]; else c[g.uuid] = true
                    }
                    AppModel.collapsedUserGroups = c
                } else {
                    AppModel.toggleCollapsedUserGroup(r.group.uuid, !!recursive)
                }
                return true
            }
            return false
        }
        if (r.type === "kindGroup") {
            if (r.open !== expand) {
                if (r.bank) AppModel.toggleCollapsedBank(r.group.id)
                else AppModel.toggleCollapsedGroup(r.group.id)
                return true
            }
            return false
        }
        if (r.type !== "category") return false
        if (r.hasChildren && (r.open !== expand || recursive)) {
            if (r.open === expand && recursive) {
                const c = Object.assign({}, AppModel.expandedCategories)
                const node = AppModel._findCategoryNode(AppModel.categoryTree, r.category.id)
                const ids = []
                if (node) AppModel._collectCategoryBranchIDs([node], ids)
                for (const cid of ids) { if (expand) c[cid] = true; else delete c[cid] }
                AppModel.expandedCategories = c
            } else {
                AppModel.toggleExpandedCategory(r.category.id, !!recursive)
            }
            return true
        }
        if (expand) return false
        for (let j = i - 1; j >= 0 && rows[j].type === "category"; j--) {
            if (rows[j].depth === r.depth - 1) {
                AppModel.sidebarSelection = rowKey(rows[j])
                list.positionViewAtIndex(j, ListView.Contain)
                return true
            }
        }
        return false
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        // The accounts header (with the search field) scrolls with the list but is not part of
        // the ListView: a rebuilt model gives the view's current item the focus, which would take
        // it from the search field after every keystroke.
        Item {
            id: keyNav
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            // List(selection:): ↑/↓ walk the selectable rows, ←/→ fold a category with
            // sub-categories (its DisclosureGroup); ← on a sub-category goes to its parent.
            // The focus sits here, not on the ListView (see the comment above).
            Keys.onPressed: e => {
                // keys the search field (a child) does not take stay with the field
                if (!keyNav.activeFocus) return
                if (e.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier)) return
                const shift = !!(e.modifiers & Qt.ShiftModifier)
                if (shift && (e.key === Qt.Key_Down || e.key === Qt.Key_Up)) { sidebar.extendSelection(e.key === Qt.Key_Down ? 1 : -1); e.accepted = true }
                else if (!shift && e.key === Qt.Key_Down) { sidebar.moveSelection(1); e.accepted = true }
                else if (!shift && e.key === Qt.Key_Up) { sidebar.moveSelection(-1); e.accepted = true }
                else if (e.key === Qt.Key_Right || e.key === Qt.Key_Left) e.accepted = sidebar.foldSelection(e.key === Qt.Key_Right, shift)
            }
            // Mouse drags move accounts and groups (like the Mac sidebar); the wheel scrolls –
            // over the rows (handler on the ListView, which as a non-interactive Flickable does
            // not pass the wheel on) and over the accounts header (this one). All devices: the
            // default filter (mouse, touchpad) let no wheel through under Wayland.
            function scrollBy(e) {
                const max = Math.max(0, list.contentHeight - list.height + list.topMargin + list.bottomMargin)
                list.contentY = Math.max(-list.topMargin, Math.min(max - list.topMargin, list.contentY - e.angleDelta.y / 120 * 48))
            }
            WheelHandler { acceptedDevices: PointerDevice.AllDevices; onWheel: e => keyNav.scrollBy(e) }
            // one handler for all places without a menu of their own: two never open at once
            TapHandler { acceptedButtons: Qt.RightButton
                         onTapped: p => { if (sidebar.opensOptionsAt(p.position.x, p.position.y)) optionsMenu.popup() } }
        ListView {
            id: list
            anchors.fill: parent
            clip: true
            topMargin: accountsHeader.height
            bottomMargin: 10
            // set by hand, not bound: a new array resets the view to its top, and the sidebar is
            // rebuilt on every count, balance or fold change – the scroll position stays
            /// Scrolled to the very top (accounts header in view): stays there when the header grows.
            property bool pinnedTop: true
            onContentYChanged: pinnedTop = contentY <= -topMargin + 1
            onTopMarginChanged: if (pinnedTop) contentY = -topMargin
            function applyRows() {
                const y = contentY
                const atTop = pinnedTop
                model = sidebar.rows
                if (atTop) { contentY = -topMargin; return }
                forceLayout()
                const max = Math.max(-topMargin, contentHeight - height + bottomMargin)
                contentY = Math.max(-topMargin, Math.min(y, max))
            }
            Component.onCompleted: model = sidebar.rows
            Connections { target: sidebar; function onRowsChanged() { list.applyRows() } }
            boundsBehavior: Flickable.StopAtBounds
            interactive: false
            WheelHandler { acceptedDevices: PointerDevice.AllDevices; onWheel: e => keyNav.scrollBy(e) }
            /// A click on a row gives the sidebar the keyboard (SidebarRow).
            /// The rows from top to bottom, for a range of accounts (AccountPicking.qml).
            function rowKeys() { return sidebar.rows.map(sidebar.rowKey) }
            function takeKeyFocus() { keyNav.forceActiveFocus(Qt.MouseFocusReason) }
            ScrollBar.vertical: AppScrollBar {}
            delegate: DelegateChooser {
                role: "type"
                DelegateChoice { roleValue: "nav"; delegate: NavRow { onMenuRequested: key => sidebar.openNavMenu(key) } }
                // AllAccountsRoot.swift › AllAccountsRow: folds the tree, total per currency;
                // no count badge (it took the room of the name) – „Neue Umsätze“ and the accounts show it
                DelegateChoice { roleValue: "allAccounts"; delegate: SidebarRow {
                    id: allRow
                    selectionKey: "all"
                    // the height of an account row, text centred (#658); SidebarView.swift › AccountRowHeight (#884)
                    rowHeight: Math.round((SidebarModel.compact ? 26 : 34) * Theme.textScale)
                    chevronEnd: 8 + SidebarModel.rowLeading + SidebarModel.slot + 4
                    onDoubleClicked: recursive => { if (AppModel.allAccounts.length > 0) AppModel.toggleAllAccountsCollapsed(recursive) }
                    TapHandler { acceptedButtons: Qt.RightButton; onTapped: allMenu.popup() }
                    RowLayout {
                        anchors.fill: parent; anchors.leftMargin: SidebarModel.rowLeading; anchors.rightMargin: SidebarModel.rowTrailing
                        spacing: SidebarModel.gap
                        SidebarChevron { visible: AppModel.allAccounts.length > 0; open: AppModel.showsAccountTree
                                         onToggled: recursive => AppModel.toggleAllAccountsCollapsed(recursive)
                                         accessibleName: open ? qsTr("Alle Konten einklappen") : qsTr("Alle Konten ausklappen") }
                        Item { visible: AppModel.allAccounts.length === 0; implicitWidth: SidebarModel.slot }   // keeps the icon axis
                        SFIcon { symbol: "square.grid.2x2"; size: 16; color: Theme.secondary; Layout.preferredWidth: 20 }
                        // #2076: black and semibold like the group headers
                        Text { text: qsTr("Alle Konten"); font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text
                               elide: Text.ElideRight; Layout.fillWidth: true; Layout.minimumWidth: 30 }
                        // amounts never truncate; the name gives way (#343)
                        Repeater {
                            model: AppModel.displayAllAccountsTotals
                            Text { required property var modelData
                                   text: Fmt.sum(modelData.cents, modelData.currency, AppModel.allAccounts.filter(a => a.in_total))
                                   font.pixelSize: Theme.caption; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                                   color: allRow.selected ? Theme.text : (modelData.cents < 0 ? Theme.negative : Theme.secondary)
                                   Sensitive { amounts: true } }
                        }
                    }
                } }
                // AccountGroupsUI.swift › UserGroupHeader
                DelegateChoice { roleValue: "userGroup"; delegate: SidebarRow {
                    id: groupRow
                    required property var modelData
                    readonly property var g: modelData.group
                    selectionKey: "userGroup:" + g.uuid
                    // taller hit area for the drop zones (.padding(.vertical, 3))
                    topGap: g.depth === 0 ? 10 : 4
                    rowHeight: Math.max(30, Math.ceil(userGroupName.implicitHeight) + 10, Math.ceil(groupBalances.implicitHeight) + 10)   // a second line instead of "…" (#650); one line per currency (#1844)
                    chevronEnd: 8 + SidebarModel.rowLeading + g.depth * SidebarModel.iconInset + SidebarModel.slot + 4
                    onDoubleClicked: recursive => AppModel.toggleCollapsedUserGroup(g.uuid, recursive)
                    TapHandler { acceptedButtons: Qt.RightButton; onTapped: sidebar.openGroupMenu(groupRow.g, groupRow) }
                    // an account goes to the top of this group; a group above it
                    // (upper half) or into it as a subgroup (lower half); placed
                    // before RowLayout (like category rows) so its DragHandler does
                    // not swallow clicks on SidebarChevron
                    DropSlot {
                        key: "g:" + g.uuid
                        freeLeading: SidebarModel.rowLeading + SidebarModel.slot + g.depth * SidebarModel.iconInset
                        payload: g.is_ungrouped ? null : { type: "group", uuid: g.uuid, label: g.name }
                        edgeFor: (half, p) => {
                            if (p.type !== "group") return "below"
                            const into = half === "below" && !g.is_ungrouped
                            return AppModel.canDropGroup(p.uuid, g, into) ? (into ? "into" : "above") : null
                        }
                        onPerform: (p, edge) => {
                            if (p.type === "account") AppModel.moveAccount(p.id, g.uuid, 0)
                            else AppModel.dropUserGroup(p.uuid, g, edge !== "into")
                        }
                    }
                    RowLayout {
                        anchors.fill: parent; anchors.leftMargin: SidebarModel.rowLeading + g.depth * SidebarModel.iconInset; anchors.rightMargin: SidebarModel.rowTrailing
                        spacing: SidebarModel.gap
                        SidebarChevron { open: modelData.open; onToggled: recursive => AppModel.toggleCollapsedUserGroup(g.uuid, recursive)
                                         accessibleName: open ? qsTr("Gruppe einklappen") : qsTr("Gruppe ausklappen") }
                        // the group's colour, like an account's icon
                        SFIcon { symbol: g.sf_symbol; size: 15; Layout.preferredWidth: 20
                                 color: selected || !g.color_hex ? Theme.secondary : Theme.readable(g.color_hex) }
                        Text { id: userGroupName; text: g.name; font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text; elide: Text.ElideRight; Layout.fillWidth: true
                               wrapMode: Text.Wrap; maximumLineCount: 2
                               Sensitive { labels: true } }
                        SFIcon { visible: !g.in_total; symbol: "eye.slash"; size: 10
                                 Accessible.name: qsTr("Nicht in der Gesamtsumme")
                                 HoverHandler { id: eyeHover }
                                 ToolTip.visible: eyeHover.hovered; ToolTip.delay: 600; ToolTip.text: qsTr("Nicht in der Gesamtsumme") }
                        // one sum per currency, EUR last, like „Alle Konten“ (#1844);
                        // stacked, so several currencies never widen the row
                        ColumnLayout {
                            id: groupBalances
                            spacing: 1
                            Repeater {
                                model: AppModel.displayUserGroupBalances(g)
                                // same size as in SectionHeader (#602)
                                delegate: Text {
                                    required property var modelData
                                    Layout.alignment: Qt.AlignRight
                                    text: Fmt.sum(modelData.cents, modelData.currency, AppModel.userGroupBalanceAccounts(g.uuid))
                                    font.pixelSize: Theme.caption; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                                    opacity: g.in_total ? 1 : 0.6
                                    color: selected ? Theme.text : (modelData.cents < 0 ? Theme.negative : Theme.secondary)
                                    Sensitive { amounts: true }
                                }
                            }
                        }
                    }
                } }
                // "Nach Kontoart" or "Nach Bank": the same SectionHeader
                DelegateChoice { roleValue: "kindGroup"; delegate: SidebarRow {
                    id: kindRow
                    required property var modelData
                    readonly property var g: modelData.group
                    readonly property bool isLoanGroup: g.accounts.length > 0 && g.accounts.every(a => a.kind === "Loan")
                    selectionKey: modelData.bank ? "bank:" + g.id : "group:" + g.id
                    topGap: 10
                    rowHeight: Math.max(30, Math.ceil(kindGroupName.implicitHeight) + 10)   // SectionHeader: .lineLimit(2) (#650)
                    chevronEnd: 8 + SidebarModel.rowLeading + SidebarModel.slot + 4
                    onDoubleClicked: _ => modelData.bank ? AppModel.toggleCollapsedBank(g.id) : AppModel.toggleCollapsedGroup(g.id)
                    TapHandler { acceptedButtons: Qt.RightButton; onTapped: sidebar.openKindGroupMenu(kindRow.g) }
                    RowLayout {
                        anchors.fill: parent; anchors.leftMargin: SidebarModel.rowLeading; anchors.rightMargin: SidebarModel.rowTrailing
                        spacing: SidebarModel.gap
                        SidebarChevron { open: modelData.open
                                         onToggled: _ => modelData.bank ? AppModel.toggleCollapsedBank(g.id) : AppModel.toggleCollapsedGroup(g.id)
                                         readonly property string spokenName: modelData.bank ? g.name : AppModel.masking(g.name, AppModel.redactLabels)
                                         accessibleName: open ? qsTr("„%1“ einklappen").arg(spokenName) : qsTr("„%1“ ausklappen").arg(spokenName) }
                        SFIcon { symbol: g.sf_symbol; size: 15; Layout.preferredWidth: 20 }
                        Text { id: kindGroupName; text: g.name; font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text; elide: Text.ElideRight; Layout.fillWidth: true
                               wrapMode: Text.Wrap; maximumLineCount: 2
                               Sensitive { labels: true; when: !modelData.bank } }   // bank names stay visible
                        Text { text: Fmt.sum(AppModel.displaySectionBalance(g), "EUR", g.accounts.filter(AppModel.activeInHeader)); font.pixelSize: Theme.caption; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                               color: selected ? Theme.text : (AppModel.displaySectionBalance(g) < 0 && isLoanGroup ? Theme.loan : (AppModel.displaySectionBalance(g) < 0 ? Theme.negative : Theme.secondary))
                               Sensitive { amounts: true } }
                    }
                } }
                DelegateChoice { roleValue: "hint"; delegate: Item {
                    required property var modelData
                    readonly property int inset: 8 + SidebarModel.rowLeading + 33 + modelData.depth * SidebarModel.iconInset
                    width: ListView.view.width; height: 20
                    Text { x: parent.inset; anchors.verticalCenter: parent.verticalCenter; text: modelData.text; font.pixelSize: Theme.caption; color: Theme.tertiary }
                    // an account goes here; a group into the group (header lights up)
                    DropSlot {
                        key: "e:" + modelData.group.uuid
                        intoKey: "g:" + modelData.group.uuid
                        inset: parent.inset
                        edgeFor: (half, p) => p.type === "group" ? (AppModel.canDropGroup(p.uuid, modelData.group, true) ? "into" : null) : "above"
                        onPerform: (p, edge) => {
                            if (p.type === "account") AppModel.moveAccount(p.id, modelData.group.uuid, 0)
                            else AppModel.dropUserGroup(p.uuid, modelData.group, false)
                        }
                    }
                } }
                DelegateChoice { roleValue: "account"; delegate: AccountRow {
                    id: accountRow
                    onContextMenuRequested: sidebar.openAccountMenu(accountRow.account, accountRow)
                } }
                DelegateChoice { roleValue: "section"; delegate: Item {
                    required property var modelData
                    width: ListView.view.width; height: 30
                    Text { x: 8 + SidebarModel.rowLeading; anchors.bottom: parent.bottom; anchors.bottomMargin: 4; text: modelData.title; font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.secondary }
                } }
                DelegateChoice { roleValue: "connection"; delegate: Item {
                    id: connectionRow
                    required property var modelData
                    width: ListView.view.width; height: 40
                    TapHandler { acceptedButtons: Qt.RightButton; onTapped: sidebar.openConnectionMenu(connectionRow.modelData.connection) }
                    RowLayout {
                        anchors.fill: parent; anchors.leftMargin: 8 + SidebarModel.rowLeading; anchors.rightMargin: 10; spacing: 9
                        SymbolTile { symbol: modelData.connection.sf_symbol; size: 24 }
                        ColumnLayout { spacing: 1; Layout.fillWidth: true
                            Text { text: modelData.connection.display_name; font.pixelSize: Theme.body; color: Theme.text; elide: Text.ElideRight; Layout.fillWidth: true }
                            Text { readonly property bool setup: AppModel.missingSettings(modelData.connection).length > 0
                                   text: setup ? qsTr("Einrichtung fehlt") : qsTr("Noch nicht abgerufen"); font.pixelSize: Theme.caption2; color: setup ? Theme.warning : Theme.secondary }
                        }
                        // .disabled(bankingGate != nil).help(gate.message); the wrapper sees the hover of the disabled button
                        Item {
                            readonly property var gate: { void AppModel.bankingPolicy; return AppModel.bankingGate(modelData.connection) }
                            implicitWidth: pendingSync.implicitWidth; implicitHeight: pendingSync.implicitHeight
                            HoverHandler { id: pendingHover }
                            Button { id: pendingSync; anchors.fill: parent
                                     text: AppModel.missingSettings(modelData.connection).length ? qsTr("Einrichten") : qsTr("Abrufen")
                                     enabled: parent.gate === null
                                     ToolTip.text: parent.gate ? parent.gate.message : ""
                                     ToolTip.visible: pendingHover.hovered && ToolTip.text !== ""
                                     onClicked: AppModel.requestFullSync(modelData.connection) }
                        }
                    }
                } }
                // SidebarCaption / CategoriesHeader: heading of a group of sidebar pages in the style of
                // the „Konten“ heading; not selectable, a tap anywhere folds it
                DelegateChoice { roleValue: "caption"; delegate: Item {
                    id: captionRow
                    required property var modelData
                    width: ListView.view.width; height: 32
                    TapHandler { id: capTap; onTapped: sidebar.toggleCaption(captionRow.modelData.key, !!(capTap.point.modifiers & Qt.AltModifier)) }
                    RowLayout {
                        x: 8 + SidebarModel.rowLeading; y: 12; width: parent.width - x - 14; height: 20
                        spacing: SidebarModel.gap
                        SidebarChevron { open: captionRow.modelData.open; onToggled: recursive => sidebar.toggleCaption(captionRow.modelData.key, recursive)
                                         accessibleName: open ? qsTr("%1 einklappen").arg(captionRow.modelData.title) : qsTr("%1 ausklappen").arg(captionRow.modelData.title) }
                        Text { text: captionRow.modelData.title; font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.secondary
                               elide: Text.ElideRight; Layout.fillWidth: true; Accessible.role: Accessible.Heading }
                        // SidebarView.swift: „Kategorien bearbeiten …“ in the categories' header (#2596)
                        IconButton {
                            visible: captionRow.modelData.key === "categories"
                            symbol: "slider.horizontal.3"; symbolSize: Theme.caption + 2
                            implicitWidth: 24; implicitHeight: 18
                            ToolTip.text: qsTr("Kategorien bearbeiten …"); Accessible.name: qsTr("Kategorien bearbeiten")
                            onClicked: AppModel.openCategoryManager()
                        }
                    }
                } }
                // SidebarView.swift › categorySumNote (#621): caption, secondary, at most two lines,
                // on the heading's text axis; not selectable
                DelegateChoice { roleValue: "sumNote"; delegate: Item {
                    id: sumNoteRow
                    required property var modelData
                    width: ListView.view.width; height: sumNoteText.implicitHeight + 4
                    Text {
                        id: sumNoteText
                        x: 8 + SidebarModel.rowLeading + SidebarModel.iconInset; y: 2; width: parent.width - x - 14
                        text: sumNoteRow.modelData.text
                        font.pixelSize: Theme.caption; color: Theme.secondary
                        wrapMode: Text.Wrap; maximumLineCount: 2; elide: Text.ElideRight
                    }
                } }
                // SidebarView.swift › categoryRows: one icon axis per level – a leaf reserves the chevron column
                DelegateChoice { roleValue: "category"; delegate: SidebarRow {
                    id: catRow
                    required property var modelData
                    readonly property var c: modelData.category
                    selectionKey: "category:" + c.id
                    chevronEnd: modelData.hasChildren ? 8 + SidebarModel.rowLeading + modelData.depth * SidebarModel.iconInset + SidebarModel.slot + 4 : 0
                    onDoubleClicked: recursive => { if (modelData.hasChildren) AppModel.toggleExpandedCategory(c.id, recursive) }
                    TapHandler { acceptedButtons: Qt.RightButton; onTapped: sidebar.openCategoryMenu(catRow.c, catRow) }
                    // WP3 (#366): bookings dragged from the list onto a category (leaves only)
                    BookingDropTarget { categoryID: catRow.c.id; enabled: !catRow.modelData.hasChildren }
                    // categoryDropSlot (#977): a dragged category goes above this row (upper half),
                    // below it or – on a main category or a row with sub-categories – into it as
                    // its last sub-category (lower half)
                    DropSlot {
                        key: "c:" + catRow.c.id
                        inset: SidebarModel.rowLeading + catRow.modelData.depth * SidebarModel.iconInset
                        freeLeading: catRow.modelData.hasChildren ? 12 : 0
                        payload: ({ type: "category", id: catRow.c.id, label: catRow.c.name })
                        accepts: ["category"]
                        edgeFor: (half, p) => {
                            if (!SidebarModel.canDropCategory(p.id, catRow.c.id)) return null
                            return half === "below" && SidebarModel.categoryTakesDropInto(catRow.c.id) ? "into" : half
                        }
                        onPerform: (p, edge) => SidebarModel.placeCategory(p.id, catRow.c.id, edge === "into" ? "into" : edge === "below" ? "after" : "before")
                    }
                    RowLayout {
                        anchors.fill: parent; anchors.leftMargin: SidebarModel.rowLeading + modelData.depth * SidebarModel.iconInset; anchors.rightMargin: SidebarModel.rowTrailing
                        spacing: SidebarModel.gap
                        SidebarChevron { visible: modelData.hasChildren; open: modelData.open; onToggled: recursive => AppModel.toggleExpandedCategory(c.id, recursive)
                                         accessibleName: open ? qsTr("„%1“ einklappen").arg(AppModel.masking(c.name, AppModel.redactLabels)) : qsTr("„%1“ ausklappen").arg(AppModel.masking(c.name, AppModel.redactLabels)) }
                        Item { visible: !modelData.hasChildren; implicitWidth: SidebarModel.slot }
                        // CategoryRow: HStack(spacing: 8)
                        RowLayout {
                            spacing: 8
                            Layout.fillWidth: true
                            SFIcon { symbol: c.sf_symbol; size: 15; color: Theme.withAlpha(Theme.readable(c.color_hex), 0.85); Layout.preferredWidth: 20 }
                            Text { text: c.name; font.pixelSize: Theme.body; color: Theme.text; elide: Text.ElideRight; Layout.fillWidth: true; Sensitive { labels: true } }
                            Text { visible: c.total_cents !== 0; text: Fmt.money(c.total_cents); font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.secondary; Sensitive { amounts: true } }
                        }
                    }
                } }
            }
        }
        // The pages above the accounts and the „Konten“ heading with the search field: floating
        // above the first row (content y -height), 10 px below the top when scrolled up.
        Column {
            id: accountsHeader
            width: list.width
            y: -height - list.contentY
            Item { width: 1; height: 10 }
            Repeater {
                model: sidebar.topRows
                NavRow { width: accountsHeader.width; focusTarget: keyNav; onMenuRequested: key => sidebar.openNavMenu(key) }
            }
            AccountsSectionHeader { width: accountsHeader.width }
        }
        }

        // safeAreaInset(edge: .bottom): lock state + "Bank hinzufügen"
        Rectangle {
            Layout.fillWidth: true
            implicitHeight: 34
            color: Theme.withAlpha(Theme.card, 0.6)
            Rectangle { anchors.top: parent.top; width: parent.width; height: 1; color: Theme.border }
            TapHandler { acceptedButtons: Qt.RightButton; enabled: AppModel.isUnlocked; onTapped: optionsMenu.popup() }
            RowLayout {
                anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 8; spacing: 6
                // Marketing screenshots (`--screenshot`) look like a real vault: no demo banner.
                readonly property bool demo: AppModel.isDemo && !AppModel.screenshotMode
                SFIcon { symbol: parent.demo ? "theatermasks" : "lock.fill"; size: 12 }
                Text {
                    text: parent.demo ? qsTr("Demo-Daten – keine echte Bank verbunden")
                                      : qsTr("Verschlüsselt · %1").arg(AppModel.lastSyncText)
                    font.pixelSize: Theme.caption; color: Theme.secondary; elide: Text.ElideRight; Layout.fillWidth: true
                }
                IconButton { visible: parent.demo; text: AppModel.hasOwnVault ? qsTr("Eigener Tresor") : qsTr("Tresor öffnen"); symbol: ""; font.pixelSize: Theme.caption
                             onClicked: AppModel.showOwnVault() }
                // SidebarOptionsButton (#3933): a full sidebar has no free area to right-click
                IconButton { id: optionsButton; symbol: "switch.2"; symbolSize: 12; implicitWidth: 24; implicitHeight: 20
                             ToolTip.text: qsTr("Seitenleiste anpassen"); ToolTip.visible: hovered && !optionsMenu.visible; enabled: AppModel.isUnlocked
                             Accessible.name: qsTr("Seitenleiste anpassen")
                             onClicked: optionsMenu.popup(optionsButton, 0, -optionsMenu.implicitHeight) }
                // the „+“ menu (#680): accounts and groups, then categories
                IconButton { id: addButton; symbol: "plus"; symbolSize: 12; implicitWidth: 24; implicitHeight: 20
                             ToolTip.text: qsTr("Hinzufügen …"); ToolTip.visible: hovered; enabled: AppModel.isUnlocked
                             Accessible.name: qsTr("Hinzufügen")
                             onClicked: addMenu.popup(addButton, 0, -addMenu.implicitHeight) }
            }
        }
    }
    SidebarOptionsMenu { id: optionsMenu }
    AppMenu {
        id: addMenu
        AppMenuItem { text: qsTr("Neues Konto …"); icon.name: SF.icon("building.columns"); onTriggered: AppModel.showAddBank = true }
        AppMenuItem { text: qsTr("Neues Offline-Konto …"); icon.name: SF.icon("banknote"); onTriggered: OfflineAccounts.openNewAccount() }
        AppMenuItem { text: qsTr("Neuer Crypto-Bestand …"); icon.name: SF.icon("bitcoinsign"); onTriggered: Crypto.openNewAccount() }
        AppMenuItem { text: qsTr("Neue Kontengruppe …"); icon.name: SF.icon("folder.badge.plus")
                      onTriggered: AppModel.groupDialog = { kind: "create", movingAccount: null, parent: null } }
        AppMenuSeparator {}
        AppMenuItem { text: qsTr("Neue Kategorie …"); icon.name: SF.icon("tag"); onTriggered: AppModel.newCategoryRequest = { parent: sidebar.selectedCategoryID } }
        AppMenuItem { text: qsTr("Neue Kategoriengruppe …"); icon.name: SF.icon("tag.circle"); onTriggered: AppModel.newCategoryRequest = { parent: null } }
    }
    function openNavMenu(key) { if (key === "newBookings") allMenu.popup(); else if (key === "documents") documentsMenu.popup(); else uncategorizedMenu.popup() }
    /// „Neue Umsätze“, „Vermögen“, „Geplant“, „Lastschriften“, „Belege & Postbox“ and „Ohne Kategorie“:
    /// a page row with the empty chevron column, icon, title and count badge.
    component NavRow: SidebarRow {
        id: navRow
        required property var modelData
        /// right click on „Neue Umsätze“ or „Ohne Kategorie“
        signal menuRequested(string key)
        selectionKey: modelData.key
        TapHandler {
            enabled: navRow.modelData.key === "newBookings" || navRow.modelData.key === "uncategorized" || navRow.modelData.key === "documents"
            acceptedButtons: Qt.RightButton
            onTapped: navRow.menuRequested(navRow.modelData.key)
        }
        RowLayout {
            anchors.fill: parent; anchors.leftMargin: SidebarModel.rowLeading; anchors.rightMargin: SidebarModel.rowTrailing
            spacing: SidebarModel.gap
            Item { implicitWidth: SidebarModel.slot }
            SFIcon { symbol: navRow.modelData.symbol; size: 15; color: navRow.modelData.tint || Theme.secondary; Layout.preferredWidth: 20 }
            Text { text: navRow.modelData.title; font.pixelSize: Theme.body; font.weight: navRow.modelData.regular ? Font.Normal : Font.Medium; color: Theme.text
                   Layout.fillWidth: true; elide: Text.ElideRight
                   Sensitive { labels: true; when: !!navRow.modelData.labels } }
            Badge { count: navRow.modelData.badge }
        }
    }
    // „Ohne Kategorie“ (#597): its own label; empty restores the default
    AppMenu {
        id: uncategorizedMenu
        AppMenuItem { text: qsTr("Umbenennen …"); icon.name: SF.icon("pencil"); onTriggered: AppModel.groupDialog = { kind: "renameUncategorized" } }
        AppMenuItem { visible: SidebarModel.uncategorizedName !== ""; height: visible ? implicitHeight : 0
                      text: qsTr("Standardbezeichnung"); icon.name: SF.icon("arrow.uturn.backward"); onTriggered: SidebarModel.setUncategorizedName("") }
    }

    // The drag image: the row title in a capsule, following the pointer.
    Rectangle {
        id: ghost
        readonly property point pos: sidebar.mapFromItem(null, AppModel.dragScenePos.x, AppModel.dragScenePos.y)
        visible: AppModel.dragPayload !== null
        x: pos.x - 12; y: pos.y - height / 2
        width: ghostText.implicitWidth + 20; height: 24; radius: 12
        color: Theme.card; border.color: Theme.border; opacity: 0.92
        Text { id: ghostText; anchors.centerIn: parent; text: AppModel.dragLabel; font.pixelSize: Theme.body; color: Theme.text }
        Drag.active: AppModel.dragPayload !== null
        Drag.keys: ["girocrab-sidebar"]
        Drag.hotSpot.x: 12; Drag.hotSpot.y: height / 2
        Drag.dragType: Drag.Internal
        Connections {
            target: AppModel
            function onDragEnded() { ghost.Drag.drop(); AppModel.dragPayload = null; AppModel.dropLine = null }
        }
    }
    // categoryMenu(_:) – same order as the menus of accounts and groups: rename,
    // look, place – then what only categories have – then delete
    property var menuCategory: null
    property var moveTargets: []
    property bool menuCanShiftUp: false
    property bool menuCanShiftDown: false
    property var roleChoices: []
    function openCategoryMenu(c, row) {
        menuCategory = c
        moveTargets = AppModel.categoryMoveTargets(c.id)
        roleChoices = AppModel.categoryRoleChoices(c)
        menuCanShiftUp = SidebarModel.canShiftCategory(c.id, -1)
        menuCanShiftDown = SidebarModel.canShiftCategory(c.id, 1)
        iconPopover.y = Math.max(8, Math.min(sidebar.height - 520, row.mapToItem(sidebar, 0, 0).y))
        categoryMenu.popup()
    }
    AppMenu {
        id: categoryMenu
        AppMenuItem { text: qsTr("Umbenennen …"); icon.name: SF.icon("pencil"); onTriggered: AppModel.renameCategoryTarget = sidebar.menuCategory }
        AppMenuItem { text: qsTr("Symbol && Farbe …"); icon.name: SF.icon("paintpalette"); onTriggered: AppModel.iconColorCategoryID = sidebar.menuCategory.id }
        AppMenu {
            id: moveMenu
            title: qsTr("Verschieben nach")
            icon.name: SF.icon("arrow.turn.down.right")
            AppMenuItem {
                text: qsTr("Oberste Ebene"); icon.name: SF.icon("arrow.up.to.line")
                checkable: true; checked: sidebar.menuCategory !== null && sidebar.menuCategory.parent_id === null
                onTriggered: AppModel.moveCategory(sidebar.menuCategory.id, null)
            }
            AppMenuSeparator {}
            Instantiator {
                model: sidebar.moveTargets
                delegate: AppMenuItem {
                    required property var modelData
                    text: AppModel.menuText("\u2003".repeat(modelData.depth) + modelData.name)
                    icon.name: SF.icon(modelData.sf_symbol)
                    checkable: true
                    checked: sidebar.menuCategory !== null && sidebar.menuCategory.parent_id === modelData.id
                    onTriggered: AppModel.moveCategory(sidebar.menuCategory.id, modelData.id)
                }
                onObjectAdded: (index, object) => moveMenu.insertItem(index + 2, object)
                onObjectRemoved: (index, object) => moveMenu.removeItem(object)
            }
        }
        // „Nach oben“ / „Nach unten“ (#977): the menu twin of the drag, also for the keyboard
        AppMenuItem { text: qsTr("Nach oben"); icon.name: "go-up" // arrow.up
                      enabled: sidebar.menuCategory !== null && sidebar.menuCanShiftUp
                      onTriggered: SidebarModel.shiftCategory(sidebar.menuCategory.id, -1) }
        AppMenuItem { text: qsTr("Nach unten"); icon.name: "go-down" // arrow.down (SF maps it to the income icon)
                      enabled: sidebar.menuCategory !== null && sidebar.menuCanShiftDown
                      onTriggered: SidebarModel.shiftCategory(sidebar.menuCategory.id, 1) }
        AppMenuItem { text: qsTr("Duplizieren"); icon.name: SF.icon("plus.square.on.square"); onTriggered: SidebarModel.duplicateCategory(sidebar.menuCategory.id) }
        AppMenuSeparator {}
        AppMenuItem { text: qsTr("Neue Unterkategorie …"); icon.name: SF.icon("plus"); onTriggered: AppModel.newCategoryRequest = { parent: sidebar.menuCategory.id } }
        AppMenuItem { visible: AppModel.showBudgets; height: visible ? implicitHeight : 0
                   text: qsTr("Monatsbudget festlegen …"); icon.name: SF.icon("gauge.with.dots.needle.67percent"); onTriggered: AppModel.budgetCategoryID = sidebar.menuCategory.id }
        // „Rolle in Auswertungen“ (#931, ADR 0003): the role from the core's list, "inherit" first
        AppMenu {
            id: roleMenu
            title: qsTr("Rolle in Auswertungen")
            icon.name: SF.icon("chart.pie")
            Instantiator {
                model: sidebar.roleChoices
                delegate: AppMenuItem {
                    required property var modelData
                    text: AppModel.menuText(modelData.label)
                    checkable: true
                    checked: modelData.selected
                    onTriggered: AppModel.setCategoryRole(sidebar.menuCategory.id, modelData.role ?? null)
                }
                onObjectAdded: (index, object) => roleMenu.insertItem(index, object)
                onObjectRemoved: (index, object) => roleMenu.removeItem(object)
            }
        }
        AppMenuSeparator {}
        AppMenuItem { text: qsTr("Kategorie löschen …"); icon.name: SF.icon("trash"); onTriggered: AppModel.deleteCategoryTarget = sidebar.menuCategory }
    }
    // MARK: account & group menus (SidebarView.swift › accountMenu, AccountGroupsUI.swift › UserGroupMenu)
    property var menuAccount: null
    property var menuGroup: null
    property var menuConnection: null
    property string menuBIC: ""
    /// The "Symbol & Farbe" popover sits next to the row the menu was opened on.
    function placePopover(row) { iconPopover.y = Math.max(8, Math.min(sidebar.height - 520, row.mapToItem(sidebar, 0, 0).y)) }
    function openAccountMenu(a, row, x, y) {
        menuAccount = a
        menuBIC = AppModel.bicForIban(a.iban) || ""
        placePopover(row)
        if (x === undefined) accountMenu.popup(); else accountMenu.popup(row, x, y)
    }
    function openGroupMenu(g, row, x, y) {
        menuGroup = g
        placePopover(row)
        const menu = g.is_ungrouped ? ungroupedMenu : groupMenu
        if (x === undefined) menu.popup(); else menu.popup(row, x, y)
    }
    function openConnectionMenu(c) { menuConnection = c; connectionMenu.popup() }
    /// Right click on a „Nach Kontoart“ / „Nach Bank“ section header (#2400).
    property var menuKindGroup: null
    function openKindGroupMenu(g) { menuKindGroup = g; kindGroupMenu.popup() }
    readonly property var menuConnectionOfAccount: menuAccount && menuAccount.archived_unix === null && menuAccount.connection_id !== null
        ? (AppModel.connections.find(c => c.id === menuAccount.connection_id) || null) : null

    // „Alle Konten“ and „Neue Umsätze“: every account, whatever the list shows
    AppMenu {
        id: allMenu
        AppMenuItem { text: qsTr("Alle Buchungen als gelesen markieren"); icon.name: SF.icon("checkmark.circle"); enabled: AppModel.newCount > 0
                   onTriggered: AppModel.markAllChecked(AppModel.allAccounts.map(a => a.id)) }
        AppMenuItem { text: qsTr("Umsätze exportieren …"); icon.name: SF.icon("square.and.arrow.up")
                   enabled: AppModel.exportAllowed && AppModel.allAccounts.length > 0
                   onTriggered: AppModel.openBookingExportForAccounts(AppModel.allAccounts.map(a => a.id)) }
    }
    // „Belege & Postbox“ (#934): the unread documents
    AppMenu {
        id: documentsMenu
        AppMenuItem { text: qsTr("Alle als gelesen markieren"); enabled: SidebarModel.unseenDocumentCount > 0
                      onTriggered: AppModel.markAllDocumentsSeen() }
    }
    // pending bank logins ("Neue Bankzugänge")
    AppMenu {
        id: connectionMenu
        AppMenuItem { text: qsTr("Bankzugang entfernen …"); icon.name: SF.icon("trash")
                   onTriggered: AppModel.sidebarDialog = { kind: "removeConnection", id: sidebar.menuConnection.id } }
    }
    // „Nach Kontoart“ / „Nach Bank“ section headers (#2400): the accounts of the section
    AppMenu {
        id: kindGroupMenu
        AppMenuItem { text: qsTr("Umsätze exportieren …"); icon.name: SF.icon("square.and.arrow.up")
                   enabled: AppModel.exportAllowed && sidebar.menuKindGroup !== null && sidebar.menuKindGroup.accounts.length > 0
                   onTriggered: AppModel.openBookingExportForAccounts(sidebar.menuKindGroup.accounts.map(a => a.id)) }
    }
    // SidebarView.swift › accountMenu (#981): name, symbol & colour, Kontoart, Kontoinhaber,
    // Startsaldo and the rest of the account's data live in the settings sheet; the menu
    // keeps the actions
    AppMenu {
        id: accountMenu
        readonly property var a: sidebar.menuAccount
        readonly property bool archived: a !== null && a.archived_unix !== null
        /// takes manual bookings (#679): not archived, no bank connection
        readonly property bool offline: a !== null && !archived && OfflineAccounts.isOffline(a.id)
        AppMenuItem { text: qsTr("Einstellungen …"); icon.name: SF.icon("gearshape"); onTriggered: accountSettingsView.edit(accountMenu.a.id) }
        // WP3: CategoryChipToggle (#336, #604) – the tick follows the stored value
        CategoryChipToggle { account: accountMenu.a }
        // AccountGroupMenu: named like the group menu's entry, so both menus read the same
        AppMenu {
            id: accountMoveMenu
            title: qsTr("Verschieben nach")
            icon.name: SF.icon("arrow.turn.down.right")
            Instantiator {
                model: AppModel.namedUserGroups
                delegate: AppMenuItem {
                    required property var modelData
                    text: AppModel.menuText(AppModel.indentedName(modelData))
                    icon.name: SF.icon(modelData.sf_symbol)
                    checkable: true
                    checked: accountMenu.a !== null && accountMenu.a.user_group_uuid === modelData.uuid
                    onTriggered: AppModel.moveAccount(accountMenu.a.id, modelData.uuid, null)
                }
                onObjectAdded: (index, object) => accountMoveMenu.insertItem(index, object)
                onObjectRemoved: (index, object) => accountMoveMenu.removeItem(object)
            }
            AppMenuItem { text: qsTr("Ohne Gruppe"); icon.name: SF.icon("tray"); checkable: true
                       checked: accountMenu.a !== null && !accountMenu.a.user_group_uuid
                       onTriggered: AppModel.moveAccount(accountMenu.a.id, null, null) }
            AppMenuSeparator {}
            AppMenuItem { text: qsTr("Neue Gruppe …"); icon.name: SF.icon("folder.badge.plus")
                       onTriggered: AppModel.groupDialog = { kind: "create", movingAccount: accountMenu.a.id, parent: null } }
        }
        AppMenuSeparator {}
        AppMenuItem { text: qsTr("Alle Buchungen als gelesen markieren"); icon.name: SF.icon("checkmark.circle"); onTriggered: AppModel.markAllChecked([accountMenu.a.id]) }
        AppMenuItem { text: qsTr("Umsätze exportieren …"); icon.name: SF.icon("square.and.arrow.up")
                   enabled: AppModel.exportAllowed && accountMenu.a !== null
                   onTriggered: AppModel.openBookingExportForAccounts([accountMenu.a.id]) }
        // ManualLoanAccountMenu (ManualLoansUI.swift)
        AppMenuItem { readonly property bool shown: AppModel.isEditableManualLoan(accountMenu.a)
                   visible: shown; height: shown ? implicitHeight : 0
                   text: qsTr("Darlehen bearbeiten …"); icon.name: SF.icon("pencil")
                   onTriggered: AppModel.openLoanEditor("edit", accountMenu.a.id) }
        AppMenuItem { readonly property bool shown: AppModel.isEditableManualLoan(accountMenu.a)
                   visible: shown; height: shown ? implicitHeight : 0
                   text: qsTr("Stand neu setzen …"); icon.name: SF.icon("calendar.badge.clock")
                   onTriggered: AppModel.openLoanEditor("anchor", accountMenu.a.id) }
        AppMenuSeparator { visible: AppModel.isEditableManualLoan(accountMenu.a); height: visible ? implicitHeight : 0 }
        // OfflineAccountMenuItems (OfflineAccountsUI.swift, #679)
        AppMenuItem { readonly property bool shown: accountMenu.offline
                   visible: shown; height: shown ? implicitHeight : 0
                   text: qsTr("Neue Buchung …"); icon.name: SF.icon("plus")
                   onTriggered: OfflineAccounts.openManualBooking(accountMenu.a.id) }
        AppMenuItem { readonly property bool shown: accountMenu.offline
                   visible: shown; height: shown ? implicitHeight : 0
                   text: qsTr("Saldo korrigieren …"); icon.name: SF.icon("equal.circle")
                   onTriggered: OfflineAccounts.openBalanceCorrection(accountMenu.a.id) }
        // SavingsAccountMenuItems (SavingsInterestUI.swift, #1785)
        AppMenuItem { readonly property bool shown: SavingsInterest.canConfigure(accountMenu.a)
                   visible: shown; height: shown ? implicitHeight : 0
                   text: shown && SavingsInterest.info(accountMenu.a.id) !== null ? qsTr("Zinsen bearbeiten …") : qsTr("Zinsen automatisch berechnen …")
                   icon.name: SF.icon("percent")
                   onTriggered: SavingsInterest.openEditor(accountMenu.a.id) }
        AppMenuItem {
            readonly property var conn: sidebar.menuConnectionOfAccount
            visible: conn !== null; height: visible ? implicitHeight : 0
            text: conn ? qsTr("%1 abrufen").arg(AppModel.menuText(AppModel.masking(accountMenu.a.name))) : ""
            icon.name: SF.icon("arrow.triangle.2.circlepath")
            enabled: conn !== null && AppModel.bankingGate(conn) === null
            onTriggered: AppModel.requestSyncAccount(accountMenu.a)
        }
        // AccountCopyMenu (BalanceHeaderView.swift)
        AppMenu {
            id: copyMenu
            title: qsTr("In Zwischenablage kopieren")
            icon.name: SF.icon("doc.on.clipboard")
            AppMenuItem { visible: accountMenu.a !== null && accountMenu.a.iban !== ""; height: visible ? implicitHeight : 0
                       text: qsTr("Bankverbindung"); onTriggered: AppModel.copyToClipboard(AppModel.accountBankDetails(accountMenu.a, sidebar.menuBIC)) }
            AppMenuItem { visible: accountMenu.a !== null && accountMenu.a.iban !== ""; height: visible ? implicitHeight : 0
                       text: qsTr("IBAN"); onTriggered: AppModel.copyToClipboard(accountMenu.a.iban) }
            AppMenuItem { visible: sidebar.menuBIC !== ""; height: visible ? implicitHeight : 0
                       text: qsTr("BIC"); onTriggered: AppModel.copyToClipboard(sidebar.menuBIC) }
            AppMenuItem { text: qsTr("Kontostand"); enabled: accountMenu.a !== null && !accountMenu.a.balance_unknown; onTriggered: AppModel.copyToClipboard(Fmt.clipboard(accountMenu.a.balance_cents)) }
        }
        AppMenuItem { text: qsTr("Belege anzeigen"); icon.name: SF.icon("doc.text.magnifyingglass")
                   onTriggered: { AppModel.documentsAccountFilter = accountMenu.a.id; AppModel.documentsConnectionFilter = null; AppModel.sidebarSelection = "documents" } }
        AppMenuSeparator {}
        AppMenuItem { visible: accountMenu.archived; height: visible ? implicitHeight : 0
                   text: qsTr("Reaktivieren"); icon.name: SF.icon("arrow.uturn.backward"); onTriggered: AppModel.setAccountArchived(accountMenu.a, false) }
        // only archived accounts can be deleted (GiroCrab/GiroCrab#43)
        AppMenuItem { visible: accountMenu.archived; height: visible ? implicitHeight : 0
                   text: qsTr("Konto löschen …"); icon.name: SF.icon("trash"); onTriggered: AppModel.sidebarDialog = { kind: "deleteAccount", account: accountMenu.a } }
        AppMenuItem { visible: !accountMenu.archived; height: visible ? implicitHeight : 0
                   text: qsTr("Konto archivieren …"); icon.name: SF.icon("archivebox"); onTriggered: AppModel.sidebarDialog = { kind: "archiveAccount", account: accountMenu.a } }
    }
    // UserGroupMenu: same order as an account's menu: rename, look, place – then
    // what only groups have – then delete
    AppMenu {
        id: groupMenu
        readonly property var g: sidebar.menuGroup
        AppMenuItem { text: qsTr("Umbenennen …"); icon.name: SF.icon("pencil"); onTriggered: AppModel.groupDialog = { kind: "rename", group: groupMenu.g } }
        AppMenuItem { text: qsTr("Symbol && Farbe …"); icon.name: SF.icon("paintpalette"); onTriggered: AppModel.iconColorTarget = { type: "group", uuid: groupMenu.g.uuid } }
        AppMenuItem { text: qsTr("Alle Buchungen als gelesen markieren"); icon.name: SF.icon("checkmark.circle")
                   onTriggered: AppModel.markAllChecked(AppModel.userGroupAccountIDs(groupMenu.g.uuid)) }
        AppMenuItem { text: qsTr("Umsätze exportieren …"); icon.name: SF.icon("square.and.arrow.up")
                   enabled: AppModel.exportAllowed && groupMenu.g !== null && AppModel.userGroupAccountIDs(groupMenu.g.uuid).length > 0
                   onTriggered: AppModel.openBookingExportForAccounts(AppModel.userGroupAccountIDs(groupMenu.g.uuid)) }
        AppMenu {
            id: groupMoveMenu
            title: qsTr("Verschieben nach")
            icon.name: SF.icon("arrow.turn.down.right")
            AppMenuItem {
                text: qsTr("Oberste Ebene"); icon.name: SF.icon("arrow.up.to.line")
                checkable: true; checked: groupMenu.g !== null && !groupMenu.g.parent_uuid
                onTriggered: AppModel.setUserGroupParent(groupMenu.g, null)
            }
            AppMenuSeparator {}
            Instantiator {
                model: groupMenu.g ? AppModel.parentCandidates(groupMenu.g) : []
                delegate: AppMenuItem {
                    required property var modelData
                    text: AppModel.menuText(AppModel.indentedName(modelData))
                    icon.name: SF.icon(modelData.sf_symbol)
                    checkable: true
                    checked: groupMenu.g !== null && groupMenu.g.parent_uuid === modelData.uuid
                    onTriggered: AppModel.setUserGroupParent(groupMenu.g, modelData.uuid)
                }
                onObjectAdded: (index, object) => groupMoveMenu.insertItem(index + 2, object)
                onObjectRemoved: (index, object) => groupMoveMenu.removeItem(object)
            }
        }
        AppMenuSeparator {}
        GroupFetchItem { group: groupMenu.g }
        AppMenuItem { text: qsTr("In Gesamtsumme einbeziehen"); checkable: true
                   checked: groupMenu.g !== null && groupMenu.g.include_in_total
                   onTriggered: AppModel.updateUserGroup(groupMenu.g, { includeInTotal: !groupMenu.g.include_in_total }) }
        AppMenuItem { text: qsTr("Neue Untergruppe …"); icon.name: SF.icon("folder.badge.plus")
                   onTriggered: AppModel.groupDialog = { kind: "create", movingAccount: null, parent: groupMenu.g } }
        AppMenuSeparator {}
        AppMenuItem { text: qsTr("Gruppe löschen …"); icon.name: SF.icon("trash"); onTriggered: AppModel.groupDialog = { kind: "delete", group: groupMenu.g } }
    }
    // "Ohne Gruppe": the fetch button and the group's export
    AppMenu {
        id: ungroupedMenu
        GroupFetchItem { group: sidebar.menuGroup }
        AppMenuItem { text: qsTr("Umsätze exportieren …"); icon.name: SF.icon("square.and.arrow.up")
                   enabled: AppModel.exportAllowed && sidebar.menuGroup !== null && AppModel.userGroupAccountIDs(sidebar.menuGroup.uuid).length > 0
                   onTriggered: AppModel.openBookingExportForAccounts(AppModel.userGroupAccountIDs(sidebar.menuGroup.uuid)) }
    }
    /// Fetches every login behind the group's accounts, like "Alle abrufen".
    component GroupFetchItem: AppMenuItem {
        property var group: null
        text: qsTr("Konten abrufen"); icon.name: SF.icon("arrow.triangle.2.circlepath")
        enabled: group !== null && AppModel.syncingConnectionID === null
                 && AppModel.groupSyncConnections(group).some(c => AppModel.bankingGate(c) === null)
        onTriggered: AppModel.requestSyncGroup(group)
    }
    AccountSettingsView { id: accountSettingsView }
    // the "Symbol & Farbe" popover, anchored next to the category row
    IconColorPopover {
        id: iconPopover
        x: sidebar.width - 12
        y: 80
    }

    component Badge: Rectangle {
        property int count: 0
        visible: count > 0
        implicitWidth: Math.max(20, t.implicitWidth + 10); implicitHeight: 16
        radius: 8
        color: Theme.withAlpha(Theme.secondary, 0.15)
        Text { id: t; anchors.centerIn: parent; text: parent.count; font.pixelSize: Theme.caption; color: Theme.secondary }
    }
}
