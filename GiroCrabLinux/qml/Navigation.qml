pragma Singleton
import QtQuick

// NavigationHistory.swift / AppModel+Navigation.swift (#3102): the views the main window showed, for
// ‹ › in the toolbar and Darstellung › Zurück / Vor. A view is the sidebar entry and, where it has tabs,
// the tab (depot tab; Vermögen's scope and „Ausschüttungen“); filters and scroll position are not part of
// it. Kept in memory only; another vault starts it anew. Design page: docs/SYMBOLLEISTE_UI.md.
QtObject {
    id: nav
    readonly property int limit: 100

    /// { current, back: [location], forward: [location] }; a location is { item, depotTab, wealthScope, wealthDistributions }.
    property var history: ({ current: null, back: [], forward: [] })
    /// A step through the history is applying its view: not a new visit.
    property bool navigating: false

    // MARK: the history itself (NavigationHistory), pure: the functions return a new history

    function same(a, b) {
        return !!a && !!b && a.item === b.item && a.depotTab === b.depotTab && a.wealthScope === b.wealthScope
            && a.wealthDistributions === b.wealthDistributions
    }
    /// A view the user opened: the one before it goes onto the back stack, the forward stack ends.
    function visited(h, location) {
        if (same(location, h.current)) return h
        const back = h.current ? h.back.concat([h.current]) : h.back.slice()
        if (back.length > limit) back.shift()
        return { current: location, back: back, forward: [] }
    }
    function canMove(h, back, exists) {
        return (back ? h.back : h.forward).some(l => !same(l, h.current) && exists(l))
    }
    /// One step back (or forward): { history, target }. Views that no longer exist, and those equal to the
    /// current one (left next to each other by a removed view), are skipped and forgotten.
    function moved(h, back, exists) {
        if (!h.current || !canMove(h, back, exists)) return { history: h, target: null }
        const source = (back ? h.back : h.forward).slice()
        while (source.length) {
            const next = source.pop()
            if (same(next, h.current) || !exists(next)) continue
            return back ? { history: { current: next, back: source, forward: h.forward.concat([h.current]) }, target: next }
                        : { history: { current: next, back: h.back.concat([h.current]), forward: source }, target: next }
        }
        return { history: h, target: null }
    }

    // MARK: the app's side (AppModel+Navigation)

    /// The view the main window shows now.
    function location() {
        const item = AppModel.sidebarSelection
        const wealth = item === "wealth"
        return { item: item,
                 depotTab: DepotState.presentation === "securities" ? DepotState.depotTab : null,
                 wealthScope: wealth ? AppModel.wealthScope : null,
                 wealthDistributions: wealth && AppModel.wealthScope === "securities" && AppModel.wealthShowsDistributions }
    }
    /// Whether the account, group or category of a visited view is still there.
    function exists(l) {
        const item = l.item, rest = item.slice(item.indexOf(":") + 1)
        if (item.startsWith("account:")) return AppModel.account(Number(rest)) !== null
        if (item.startsWith("accounts:")) return AccountPicking.ids(item).every(id => AppModel.account(id) !== null)
        if (item.startsWith("category:")) return AppModel._findCategoryNode(AppModel.categoryTree, Number(rest)) !== null
        if (item.startsWith("group:")) { const g = AppModel.groups.find(x => String(x.id) === rest); return !!g && g.accounts.length > 0 }
        if (item.startsWith("bank:")) return AppModel.bankGroup(rest) !== null
        if (item.startsWith("userGroup:")) return AppModel.userGroups.some(g => g.uuid === rest)
        return true
    }
    /// Called when the sidebar selection or a view tab changed (after the bindings settled, so a new
    /// account counts once, on the tab it opens with).
    function note() { if (!navigating) Qt.callLater(record) }
    function record() { if (!navigating && AppModel.isUnlocked) history = visited(history, location()) }
    /// Another vault (unlock, lock, demo) or the start view of the launch arguments: the history begins here.
    /// Cleared at once; the current view is taken later, once a vault switch has reset the selection
    /// (else the previous vault's view would end up on the back stack).
    function reset() { history = { current: null, back: [], forward: [] }; Qt.callLater(record) }

    // re-read when the history or the accounts, groups and categories change
    readonly property bool canGoBack: { void AppModel.groups; void AppModel.categoryTree; void AppModel.userGroups
                                        return AppModel.isUnlocked && canMove(history, true, exists) }
    readonly property bool canGoForward: { void AppModel.groups; void AppModel.categoryTree; void AppModel.userGroups
                                           return AppModel.isUnlocked && canMove(history, false, exists) }
    function goBack() { show(true) }
    function goForward() { show(false) }
    function show(back) {
        if (!AppModel.isUnlocked) return
        const r = moved(history, back, exists)
        if (!r.target) return
        history = r.history
        navigating = true
        const t = r.target
        if (t.item !== AppModel.sidebarSelection) AppModel.selectFromSidebar(t.item)
        if (t.depotTab !== null) DepotState.depotTab = t.depotTab
        if (t.wealthScope !== null) { AppModel.wealthScope = t.wealthScope; AppModel.wealthShowsDistributions = t.wealthDistributions }
        // the change notifications of this step arrive before the flag drops
        Qt.callLater(() => navigating = false)
    }

    /// The column shows a header that „Kopfbereich minimieren“ folds to one line: the booking list's and a
    /// depot's or Sachwerte account's, except the depot's „Ausschüttungen“ tab.
    readonly property bool hasMinimizableHeader: {
        const sel = AppModel.sidebarSelection
        if (!AppModel.isUnlocked || ["wealth", "documents", "planned", "directDebits", "subscriptions"].indexOf(sel) >= 0) return false
        if (DepotState.presentation === "securities") return DepotState.depotTab !== "distributions"
        if (DepotState.presentation === "tangible") return true
        return AppModel.demoActive || AppModel.allAccounts.length > 0
    }

    property Connections appWatch: Connections {
        target: AppModel
        function onSidebarSelectionChanged() { nav.note() }
        function onWealthScopeChanged() { nav.note() }
        function onWealthShowsDistributionsChanged() { nav.note() }
        function onVaultGenerationChanged() { nav.reset() }
        function onIsUnlockedChanged() { nav.reset() }
    }
    property Connections depotWatch: Connections {
        target: DepotState
        function onDepotTabChanged() { nav.note() }
    }
}
