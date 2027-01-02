import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// PlanningUI.swift › SplitCategoryPicker (#3807): category picker of the split dialog. The popover
// opens with the search field focused; typing filters all categories by their full path while the
// list stays visible. Keyboard: ↑/↓ move, Return picks, Esc clears the filter, then closes.
AbstractButton {
    id: picker
    /// id of the chosen category, null for „Ohne Kategorie“
    property var categoryID: null
    signal picked(var id)

    readonly property var selected: categoryID === null ? null : AppModel.categories.find(c => c.id === categoryID) || null
    readonly property string title: selected ? selected.path : SidebarModel.uncategorizedLabel

    /// SplitCategoryFilter.matches: a contiguous part of the full path, ignoring case and diacritics.
    function matches(path, query) {
        const needle = Fmt.fold(query.trim())
        return needle === "" || Fmt.fold(path).indexOf(needle) >= 0
    }
    /// „Ohne Kategorie“ first, then the categories in their usual order.
    function hits(query) {
        const none = { id: null, path: SidebarModel.uncategorizedLabel, symbol: "questionmark.folder", color: "" }
        return [none].concat(AppModel.categories.map(c => ({ id: c.id, path: c.path, symbol: c.sf_symbol, color: c.color_hex })))
                     .filter(o => matches(o.path, query))
    }
    function choose(option) {
        if (!option) return
        pop.close()
        if (option.id !== categoryID) picked(option.id)
    }

    implicitHeight: Math.max(28, Math.ceil(label.implicitHeight) + 10)
    leftPadding: 8; rightPadding: 8
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.ComboBox
    Accessible.name: qsTr("Kategorie") + ": " + AppModel.masking(title, AppModel.redactCategoryNames)
    onClicked: pop.open()
    Keys.onDownPressed: pop.open()
    ToolTip.visible: hovered && label.truncated && !pop.visible; ToolTip.delay: 600
    ToolTip.text: AppModel.masking(title, AppModel.redactCategoryNames)
    background: Rectangle {
        radius: 6; color: Theme.card
        border.color: picker.visualFocus || pop.visible ? Theme.accent : Theme.border
    }
    contentItem: RowLayout {
        spacing: 6
        SFIcon {
            symbol: picker.selected ? (picker.selected.sf_symbol || "tag.fill") : "questionmark.folder"
            size: 12; color: picker.selected ? Theme.readable(picker.selected.color_hex) : Theme.warning
            Layout.preferredWidth: 16 * Theme.textScale
        }
        Text {
            id: label
            text: picker.title; textFormat: Text.PlainText
            font.pixelSize: Theme.callout + 1; color: Theme.text
            elide: Text.ElideRight; Layout.fillWidth: true
            Sensitive { categoryName: true }
        }
        SFIcon { symbol: "chevron.down"; size: 9; color: Theme.secondary }
    }

    Popup {
        id: pop
        property var shown: []
        function filter() { shown = picker.hits(query.text); list.currentIndex = query.text.trim() !== "" && shown.length ? 0 : -1 }
        /// The categories were loaded again while the list is open: a deleted one goes, the highlighted one stays.
        function refresh() {
            if (!visible) return
            const at = list.currentIndex, row = at >= 0 && at < shown.length ? shown[at].id : undefined
            filter()
            const i = row === undefined ? -1 : shown.findIndex(o => o.id === row)
            if (i >= 0) list.currentIndex = i
        }
        readonly property Connections reload: Connections {
            target: AppModel
            function onCategoriesChanged() { pop.refresh() }
        }
        /// Above the button when the whole list has no room below; decided once on opening, so the
        /// popover stays at its button while typing makes the list shorter.
        property bool above: false
        function place() {
            const top = picker.mapToItem(null, 0, 0).y
            const room = picker.Window.height
            // search field, line and list with their margins: implicitHeight follows only after the layout
            const full = searchPill.implicitHeight + 20 + 1 + list.wantedHeight + 12
            above = top + picker.height + 4 + full > room - 8 && top - full - 4 >= 8
        }
        x: 0; y: above ? -implicitHeight - 4 : picker.height + 4
        margins: 8; padding: 0
        width: 340 * Theme.textScale
        focus: true
        closePolicy: Popup.CloseOnPressOutside   // Esc: handled below
        background: Rectangle { radius: 9; color: Theme.card; border.color: Theme.border }
        // ReportDialogs.swift › capturablePopover (#384): drawn into the bug report picture
        onAboutToShow: { query.text = ""; filter(); place() }
        onOpened: {
            ReportDialogs.track(pop)
            query.forceActiveFocus()
            const i = shown.findIndex(o => o.id === picker.categoryID)
            // the arrow keys go on from the chosen category
            if (i >= 0) { list.currentIndex = i; list.positionViewAtIndex(i, ListView.Center) }
        }
        onClosed: { ReportDialogs.untrack(pop); query.text = ""; shown = []; picker.forceActiveFocus() }
        Component.onDestruction: ReportDialogs.untrack(pop)

        contentItem: ColumnLayout {
            spacing: 0
            Rectangle {
                id: searchPill
                Layout.fillWidth: true; Layout.margins: 10
                implicitHeight: query.implicitHeight + 12
                radius: height / 2; color: Theme.withAlpha(Theme.tertiary, 0.12)
                RowLayout {
                    anchors.fill: parent; anchors.leftMargin: 10; anchors.rightMargin: 8; spacing: 6
                    SFIcon { symbol: "magnifyingglass"; size: Theme.callout; color: Theme.tertiary }
                    TextField {
                        id: query
                        Layout.fillWidth: true
                        padding: 0; background: null
                        placeholderText: qsTr("Kategorie suchen …")
                        font.pixelSize: Theme.callout + 1; color: Theme.text
                        onTextEdited: pop.filter()
                        Keys.onEscapePressed: { if (text === "") pop.close(); else { text = ""; pop.filter() } }
                        Keys.onDownPressed: list.currentIndex = Math.min(list.count - 1, list.currentIndex + 1)
                        Keys.onUpPressed: list.currentIndex = Math.max(0, list.currentIndex - 1)
                        Keys.onReturnPressed: picker.choose(pop.shown[list.currentIndex])
                        Keys.onEnterPressed: picker.choose(pop.shown[list.currentIndex])
                        Sensitive { categoryName: true; when: query.text !== "" }
                    }
                    IconButton {
                        visible: query.text !== ""
                        symbol: "xmark.circle.fill"; symbolSize: Theme.caption; tint: Theme.tertiary
                        implicitWidth: 16; implicitHeight: 16; focusPolicy: Qt.NoFocus
                        Accessible.name: qsTr("Suche löschen")
                        onClicked: { query.text = ""; pop.filter() }
                    }
                }
            }
            Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.border }
            ListView {
                id: list
                Layout.fillWidth: true; Layout.margins: 6
                readonly property real wantedHeight: Math.min(340, Math.max(84, pop.shown.length * 28)) * Theme.textScale
                Layout.preferredHeight: wantedHeight
                clip: true; spacing: 2
                boundsBehavior: Flickable.StopAtBounds
                model: pop.shown
                currentIndex: -1
                highlightMoveDuration: 0
                ScrollBar.vertical: AppScrollBar {}
                Text {
                    visible: list.count === 0
                    anchors.horizontalCenter: parent.horizontalCenter; y: 28
                    text: qsTr("Keine Treffer")
                    font.pixelSize: Theme.callout + 1; color: Theme.secondary
                }
                delegate: Rectangle {
                    id: entry
                    required property var modelData
                    required property int index
                    readonly property bool chosen: modelData.id === picker.categoryID
                    readonly property color tint: modelData.id === null ? Theme.warning : Theme.readable(modelData.color)
                    width: ListView.view.width
                    implicitHeight: option.implicitHeight + 8
                    radius: 5
                    color: chosen ? Theme.withAlpha(Theme.accent, 0.14)
                         : list.currentIndex === index || mouse.containsMouse ? Theme.withAlpha(Theme.accent, 0.08) : "transparent"
                    border.width: list.currentIndex === index ? 1 : 0
                    border.color: Theme.withAlpha(Theme.accent, 0.5)
                    Accessible.role: Accessible.ListItem
                    Accessible.name: AppModel.masking(modelData.path, AppModel.redactCategoryNames)
                    Accessible.selected: chosen
                    Accessible.onPressAction: picker.choose(entry.modelData)
                    RowLayout {
                        id: option
                        anchors.verticalCenter: parent.verticalCenter
                        x: 8; width: parent.width - 16; spacing: 7
                        SFIcon { symbol: entry.modelData.symbol || "tag.fill"; size: 12; color: entry.tint; Layout.preferredWidth: 16 * Theme.textScale }
                        // a long path wraps: the telling name is at its end
                        Text { text: entry.modelData.path; textFormat: Text.PlainText; font.pixelSize: Theme.callout + 1; color: entry.tint
                               wrapMode: Text.Wrap; Layout.fillWidth: true
                               Sensitive { categoryName: true } }
                        SFIcon { visible: entry.chosen; symbol: "checkmark"; size: 11; color: Theme.accent }
                    }
                    MouseArea { id: mouse; anchors.fill: parent; hoverEnabled: true; onClicked: picker.choose(entry.modelData) }
                }
            }
        }
    }
}
