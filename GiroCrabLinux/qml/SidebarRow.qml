import QtQuick

// A selectable sidebar row (List(selection:) with .listStyle(.sidebar)):
// rounded selection fill, click selects `selectionKey`. Content goes into
// the row area below `topGap`.
Item {
    id: row
    default property alias content: area.data
    property string selectionKey
    property int topGap: 0
    property int rowHeight: 30
    readonly property bool selected: AppModel.sidebarSelection === selectionKey || AppModel.pickedAccountKeys[selectionKey] === true
    /// Takes the keyboard on a click when the row is not in a ListView (the sidebar's header rows).
    property Item focusTarget: null
    /// Right edge of the disclosure chevron (in row coordinates); double-clicks
    /// inside the chevron zone are ignored so rapid chevron clicks do not triple-toggle.
    property real chevronEnd: 0
    signal doubleClicked(bool recursive)
    /// (x, y) in the row lies on its content, where its own menu opens: not beside it or in `topGap`.
    function onContent(x, y) { return x >= area.x && x < area.x + area.width && y >= area.y }
    width: ListView.view ? ListView.view.width : 200
    height: rowHeight + topGap

    Rectangle {
        x: 8; y: row.topGap
        width: row.width - 16; height: row.rowHeight
        radius: 6
        color: row.selected ? Theme.withAlpha(Theme.secondary, Theme.dark ? 0.28 : 0.16)
             : hover.hovered ? Theme.withAlpha(Theme.secondary, 0.07) : "transparent"
    }
    HoverHandler { id: hover }
    TapHandler {
        id: leftTap
        onTapped: {
            // a click on the row already selected („Alle Konten“ under the merchant list) ends
            // that list like the Mac's didSet, which fires on every assignment
            if (AppModel.sidebarSelection === row.selectionKey && MerchantFocus.focus !== null) {
                MerchantFocus.sidebarChanged()
                AppModel.reloadSelection(false)
            }
            const view = row.ListView.view, modifiers = leftTap.point.modifiers
            AppModel.selectFromSidebar(AccountPicking.clicked(AppModel.sidebarSelection, row.selectionKey, view && view.rowKeys ? view.rowKeys() : [],
                                                              !!(modifiers & Qt.ControlModifier), !!(modifiers & Qt.ShiftModifier)))
            // the sidebar takes the keyboard (↑/↓) like a clicked List
            if (row.ListView.view && row.ListView.view.takeKeyFocus) row.ListView.view.takeKeyFocus()
            else if (row.focusTarget) row.focusTarget.forceActiveFocus(Qt.MouseFocusReason)
        }
        onDoubleTapped: {
            if (leftTap.point.position.x >= row.chevronEnd)
                row.doubleClicked(!!(leftTap.point.modifiers & Qt.AltModifier))
        }
    }
    Item {
        id: area
        x: 8; y: row.topGap
        width: row.width - 16; height: row.rowHeight
    }
}
