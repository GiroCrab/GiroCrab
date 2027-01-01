pragma Singleton
import QtQuick
import QtCore

// Sidebar state that came to the Mac app after 0.7.0, kept out of AppModel.qml:
// the collapsible section headers (SidebarView.swift), the badge counts of „Geplant“ and
// „Lastschriften“ (AppModel+Loading.swift › refreshSidebarCounts), the custom name of
// „Ohne Kategorie“ (AppModel.swift › uncategorizedLabel, #597), the remembered expanded
// categories (#633), „Duplizieren“ of a category (AppModel+CategoryDuplicate.swift, #510) and the order of the
// categories (drag & drop, „Nach oben“ / „Nach unten“, #977).
QtObject {
    id: sm

    /// SidebarView.swift › `@AppStorage("sidebar.accountsCollapsed")` etc.: read and written by
    /// key (see AppModel.sidebarDefaults – bound properties would write their defaults back).
    readonly property Settings store: Settings {
        category: "sidebar"
        function loadSet(key) {
            const out = {}
            try { for (const k of JSON.parse(value(key, "[]"))) out[k] = true } catch (e) {}
            return out
        }
    }
    property bool accountsCollapsed: String(store.value("accountsCollapsed", false)) === "true"
    onAccountsCollapsedChanged: store.setValue("accountsCollapsed", accountsCollapsed)
    property bool paymentsCollapsed: String(store.value("paymentsCollapsed", false)) === "true"
    onPaymentsCollapsedChanged: store.setValue("paymentsCollapsed", paymentsCollapsed)
    property bool documentsCollapsed: String(store.value("documentsCollapsed", false)) === "true"
    onDocumentsCollapsedChanged: store.setValue("documentsCollapsed", documentsCollapsed)

    // MARK: SidebarParts.swift (#3933): parts of the sidebar the user can hide; the accounts always stay
    /// In the order of the sidebar. "accountTools": the buttons beside „Konten“, the view picker and the search field.
    readonly property var parts: ["newBookings", "wealth", "accountTools", "payments", "documents", "categories"]
    /// { part: true }; unknown stored names are ignored.
    property var hiddenParts: knownParts(store.loadSet("hiddenParts"))
    function knownParts(stored) {
        const out = {}
        for (const p of parts) if (stored[p] === true) out[p] = true
        return out
    }
    function shows(part) { return hiddenParts[part] !== true }
    /// Changes only the sidebar: the selection and the filters stay, also when their row is hidden.
    function setShown(part, shown) {
        const next = knownParts(hiddenParts)
        if (shown) delete next[part]; else next[part] = true
        hiddenParts = knownParts(next)
        store.setValue("hiddenParts", JSON.stringify(Object.keys(hiddenParts).sort()))
        // without its field a search would keep accounts out of the list unseen
        if (!shows("accountTools")) AppModel.sidebarAccountSearch = ""
    }

    // MARK: SidebarDensity.swift (#884): layout of the account rows, `sidebarDensity` like the Mac's
    // UserDefaults key (GiroCrab.conf, never in the vault)
    readonly property Settings prefs: Settings { property string sidebarDensity: "spacious" }
    readonly property var densities: [
        { id: "spacious", title: qsTr("Großzügig") },
        { id: "compact", title: qsTr("Kompakt") }]
    /// "spacious" (default: name, owner initials, count and balance in one line) or "compact"
    /// (smaller signet and title); unknown values count as the default.
    readonly property string density: prefs.sidebarDensity === "compact" ? "compact" : "spacious"
    readonly property bool compact: density === "compact"
    /// SidebarDensity.hasSeveralOwners (#2076): the owner initials tell accounts apart only when
    /// the accounts have more than one owner
    readonly property bool severalOwners: {
        const owners = new Set()
        for (const a of AppModel.allAccounts) {
            const o = (a.owner || "").trim().toLowerCase()
            if (o !== "") owners.add(o)
        }
        return owners.size > 1
    }
    function setDensity(id) { prefs.sidebarDensity = id }
    /// SidebarDensity.initials(of:): first and last name ("Erika Mustermann" → "EM"). Skips titles and
    /// other abbreviations ("Dr."), words without a leading letter ("&") and reads "Mustermann, Erika"
    /// as "Erika Mustermann" (a comma between two single words only). In Rust (`owner_initials`): the
    /// letter test is Unicode's like `Character.isLetter`, the QML engine has no `\p{L}`. Owners repeat
    /// across accounts, so each one is asked once.
    /// Without a prototype: "toString" or "__proto__" are ordinary keys, never inherited members.
    property var initialsCache: Object.create(null)
    function initials(owner) {
        const text = owner || ""
        if (!Object.prototype.hasOwnProperty.call(initialsCache, text)) {   // not `in`: "toString" is no hit
            let result = ""
            try { result = AppModel.core("owner_initials", { owner: text }) } catch (e) {}
            initialsCache[text] = result
        }
        return initialsCache[text]
    }

    // MARK: layout (SidebarView.swift › DisclosureChevron, rowInsets)
    /// The one leading column of the sidebar: every chevron sits in it, rows without one reserve it.
    readonly property int slot: 14
    /// Gap between the chevron column and the icon.
    readonly property int gap: 5
    /// Leading offset of a child row: its icon sits on the headers' icon axis.
    readonly property int iconInset: slot + gap
    /// Indent per depth level; an account sits one step in from its folder's icon
    /// (SidebarView.swift › DisclosureChevron.indentStep / accountInset).
    readonly property int indentStep: 12
    /// Row insets inside the selection pill (EdgeInsets(leading: 2, trailing: 6) plus the list's own).
    readonly property int rowLeading: 4
    readonly property int rowTrailing: 6

    // MARK: badge counts (AppModel+Loading.swift › refreshSidebarCounts)
    property int plannedCount: 0
    property int mandateCount: 0
    /// Unread documents (badge of „Belege & Postbox“, #934), a partial-index COUNT.
    property int unseenDocumentCount: 0
    property int countGeneration: 0
    /// `COUNT(*)`s off the GUI thread. Call after planned payments, mandates or documents changed.
    function refreshCounts() {
        if (!AppModel.isUnlocked) { plannedCount = 0; mandateCount = 0; unseenDocumentCount = 0; return }
        const gen = ++countGeneration
        AppModel.coreAsync("count_planned_payments", {}, n => { if (gen === sm.countGeneration) sm.plannedCount = n }, () => {})
        AppModel.coreAsync("count_active_mandates", {}, n => { if (gen === sm.countGeneration) sm.mandateCount = n }, () => {})
        AppModel.coreAsync("unseen_document_count", {}, n => { if (gen === sm.countGeneration) sm.unseenDocumentCount = n }, () => {})
    }

    // MARK: „Ohne Kategorie“ (#597): vault setting `ui.uncategorized_name`, empty = default
    property string uncategorizedName: ""
    readonly property string uncategorizedLabel: uncategorizedName !== "" ? uncategorizedName : qsTr("Ohne Kategorie")
    /// AppModel.swift › setUncategorizedName: an empty text restores the default.
    function setUncategorizedName(name) {
        const t = (name || "").trim()
        if (AppModel.run(() => { AppModel.core("set_setting", { key: "ui.uncategorized_name", value: t }); return true }))
            uncategorizedName = t
    }

    /// The vault changed (unlocked, locked, demo ↔ own vault): its settings and counts.
    function reloadVaultState() {
        let name = ""
        if (AppModel.isUnlocked) {
            try { name = (AppModel.core("get_setting", { key: "ui.uncategorized_name" }) || "").trim() } catch (e) {}
        }
        uncategorizedName = name
        refreshCounts()
    }

    // MARK: expanded categories (#633): per vault, the demo vault has its own key
    function expandedKey(demo) { return demo ? "expandedCategories.demo" : "expandedCategories" }
    property bool loadingExpanded: false
    function loadExpanded() {
        loadingExpanded = true
        AppModel.expandedCategories = store.loadSet(expandedKey(AppModel.demoActive))
        loadingExpanded = false
    }
    /// AppModel+Editing.swift › expandCategoryPath(to:): opens `id` and every category above it.
    function expandCategoryPath(id) {
        const c = Object.assign({}, AppModel.expandedCategories)
        let next = id
        for (let steps = 0; next !== null && next !== undefined && steps < 64; steps++) {
            c[next] = true
            const cat = AppModel.categoryByID(next)
            next = cat ? cat.parent_id : null
        }
        AppModel.expandedCategories = c
    }

    readonly property Connections watch: Connections {
        target: AppModel
        function onExpandedCategoriesChanged() {
            if (sm.loadingExpanded) return
            sm.store.setValue(sm.expandedKey(AppModel.demoActive), JSON.stringify(Object.keys(AppModel.expandedCategories).map(Number)))
        }
        function onDemoActiveChanged() { sm.loadExpanded(); sm.reloadVaultState() }
        function onVaultStateChanged() { sm.reloadVaultState() }
        function onVaultReplaced() { sm.reloadVaultState() }
        // accounts reload after a sync, an import or an edit: the counts may have changed too
        function onGroupsChanged() { sm.refreshCounts() }
        // documents fetched, added, read (#934): the unread badge
        function onDocumentsVersionChanged() { sm.refreshCounts() }
    }

    // MARK: AppModel+CategoryDuplicate.swift › duplicateCategory (#510)
    /// Copies the category with all its sub-categories (name, symbol, colour, the role set on
    /// it; no bookings, rules or budgets) next to the original; the copy of the top one is
    /// "<name> Kopie".
    function duplicateCategory(id) {
        const root = AppModel.categoryByID(id)
        if (!root) return null
        const children = {}
        for (const c of AppModel.categories) {
            if (c.parent_id === null || c.parent_id === undefined) continue
            if (!children[c.parent_id]) children[c.parent_id] = []
            children[c.parent_id].push(c)
        }
        function copy(c, parent, name, depth) {
            const created = AppModel.core("create_category", { name: name, parent_id: parent, sf_symbol: c.sf_symbol, color_hex: c.color_hex })
            // a copy counts like the original (#931); one that inherits keeps inheriting
            if (c.role !== null && c.role !== undefined) AppModel.core("set_category_role", { category_id: created, role: c.role })
            if (depth < 16) for (const child of (children[c.id] || [])) copy(child, created, child.edit_name, depth + 1)
            return created
        }
        const newRoot = AppModel.run(() => copy(root, root.parent_id, root.edit_name + " " + qsTr("Kopie"), 0))
        AppModel.reloadCategories()
        if (root.parent_id !== null && root.parent_id !== undefined) expandCategoryPath(root.parent_id)
        return newRoot === undefined ? null : newRoot
    }

    // MARK: AppModel+Editing.swift › category drag & drop, „Nach oben“ / „Nach unten“ (#977)
    /// The ids of the categories under `parent` (null = top level) in sidebar order;
    /// `AppModel.categories` is in tree order, so a filter keeps the siblings' order.
    function siblingIDs(parent) {
        return AppModel.categories.filter(c => (c.parent_id ?? null) === parent).map(c => c.id)
    }
    /// canDropCategory(_:on:): never on itself or on one of its own sub-categories.
    function canDropCategory(id, target) {
        return AppModel.categoryMoveTargets(id).some(c => c.id === target)
    }
    /// categoryTakesDropInto(_:): a drop on the lower half goes into a main category or a
    /// row with sub-categories instead of right below it.
    function categoryTakesDropInto(target) {
        const c = AppModel.categoryByID(target)
        if (!c) return false
        return (c.parent_id ?? null) === null || AppModel.categories.some(x => x.parent_id === target)
    }
    /// placeCategory(_:relativeTo:place:): category `id` before / after `target` among its
    /// siblings, or last below it (`place` "into"), in one core call.
    function placeCategory(id, target, place) {
        const t = AppModel.categoryByID(target)
        if (!t || !canDropCategory(id, target)) return
        const parent = place === "into" ? target : (t.parent_id ?? null)
        const ids = siblingIDs(parent).filter(x => x !== id)
        const at = ids.indexOf(target)
        if (place === "into") ids.push(id)
        else if (place === "before") ids.splice(at < 0 ? ids.length : at, 0, id)
        else ids.splice(at < 0 ? ids.length : at + 1, 0, id)
        reorderCategories(parent, ids)
        if (parent !== null) expandCategoryPath(parent) // keep it in view
    }
    /// shiftCategory(_:by:): one place up (-1) or down (+1) among its siblings.
    function shiftCategory(id, step) {
        const c = AppModel.categoryByID(id)
        if (!c) return
        const parent = c.parent_id ?? null
        const ids = siblingIDs(parent)
        const i = ids.indexOf(id)
        if (i < 0 || i + step < 0 || i + step >= ids.length) return
        ids[i] = ids[i + step]; ids[i + step] = id
        reorderCategories(parent, ids)
    }
    /// canShiftCategory(_:by:): whether there is a sibling above (-1) or below (+1).
    function canShiftCategory(id, step) {
        const c = AppModel.categoryByID(id)
        if (!c) return false
        const ids = siblingIDs(c.parent_id ?? null)
        const i = ids.indexOf(id)
        return i >= 0 && i + step >= 0 && i + step < ids.length
    }
    function reorderCategories(parent, ids) {
        if (!AppModel.run(() => { AppModel.core("reorder_categories", { parent_id: parent, ids: ids }); return true })) return
        const moved = []
        for (let i = 0; i < ids.length; i++) {
            const c = AppModel.categoryByID(ids[i])
            if (c) moved.push(Object.assign({}, c, { parent_id: parent, sort_order: ids.length - i }))
        }
        for (let m of moved) AppModel.categories[AppModel.categories.findIndex(x => x.id === m.id)] = m
        AppModel.categoriesChanged()
        AppModel.reloadCategories()
        AppModel.reloadBookings() // the booking list shows a category's path
    }

    Component.onCompleted: { loadExpanded(); reloadVaultState() }
}
