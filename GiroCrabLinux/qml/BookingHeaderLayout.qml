pragma Singleton
import QtQuick
import QtCore

// BookingHeaderLayout.swift (#2876): order and visibility of the controls in the filter row of the
// booking-list header, stored per device (`booking/headerLayout` in GiroCrab.conf). Layout only, no
// vault data. A layout is { order: [row id], hidden: [row id] }; a row is a control or a separator
// ("separator:<id>"). Hidden controls keep their place.
QtObject {
    id: layout

    /// BookingHeaderLayout.Item, in the standard order: the controls this filter row has.
    readonly property var items: [
        { id: "period", title: qsTr("Zeitraum") },
        { id: "filters", title: qsTr("Filter") },
        { id: "tags", title: qsTr("Tags") },
        { id: "accounts", title: qsTr("Konten") },
        { id: "amount", title: qsTr("Betrag") },
        { id: "reset", title: qsTr("Filter zurücksetzen") },
        { id: "documents", title: qsTr("Dokumente") },
        { id: "analytics", title: qsTr("Analyse") }]
    readonly property var itemIDs: items.map(i => i.id)
    readonly property string separatorPrefix: "separator:"
    function title(id) { const i = items.find(x => x.id === id); return i ? i.title : qsTr("Trennbalken") }

    property Settings store: Settings { category: "booking"; property string headerLayout: "" }

    readonly property var current: parse(store.headerLayout)
    /// Every row once in order; controls of a later version (or lost in a broken value) at the end.
    readonly property var rows: rowsOf(current)
    readonly property var visibleRows: rows.filter(id => current.hidden.indexOf(id) < 0)
    readonly property bool isStandard: store.headerLayout === ""
    /// Darstellung › Kopfleiste anpassen … (BookingHeaderCustomizeWindow.qml)
    property bool showCustomizer: false

    function isSeparator(id) { return id.indexOf(separatorPrefix) === 0 && id.length > separatorPrefix.length }
    function isRow(id) { return typeof id === "string" && (itemIDs.indexOf(id) >= 0 || isSeparator(id)) }
    function rowsOf(l) {
        const seen = {}
        return l.order.concat(itemIDs).filter(id => isRow(id) && !seen[id] && (seen[id] = true))
    }
    /// The stored JSON; anything unreadable is the standard layout.
    function parse(value) {
        let saved = null
        try { saved = value ? JSON.parse(value) : null } catch (e) { saved = null }
        if (!saved || !Array.isArray(saved.order) || !Array.isArray(saved.hidden)) return { order: itemIDs.slice(), hidden: [] }
        return { order: saved.order.filter(isRow), hidden: saved.hidden.filter(isRow) }
    }
    /// The standard layout is stored empty, so controls of a later version take their standard place.
    function save(order, hidden) {
        store.headerLayout = !hidden.length && order.join() === itemIDs.join() ? "" : JSON.stringify({ order: order, hidden: hidden })
    }

    function isShown(id) { return current.hidden.indexOf(id) < 0 }
    function setShown(id, shown) {
        const hidden = current.hidden.filter(x => x !== id)
        save(rows, shown ? hidden : hidden.concat([id]))
    }
    /// A new separator at the front: the user moves it into place.
    function addSeparator() {
        save([separatorPrefix + Date.now().toString(36) + Math.floor(Math.random() * 1e6).toString(36)].concat(rows), current.hidden)
    }
    function removeSeparator(id) {
        if (isSeparator(id)) save(rows.filter(x => x !== id), current.hidden.filter(x => x !== id))
    }
    function canMove(id, step) {
        const at = rows.indexOf(id)
        return at >= 0 && at + step >= 0 && at + step < rows.length
    }
    /// Swaps `id` with its neighbour `step` rows away (-1 = up / left, 1 = down / right).
    function move(id, step) {
        if (!canMove(id, step)) return
        const list = rows.slice(), at = list.indexOf(id)
        list[at] = list[at + step]
        list[at + step] = id
        save(list, current.hidden)
    }
    function reset() { store.headerLayout = "" }
}
