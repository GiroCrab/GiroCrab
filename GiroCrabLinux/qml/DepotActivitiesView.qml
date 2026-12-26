import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// DepotActivitiesView.swift (#564): securities activities of one depot (`list_security_transactions`):
// never cash bookings of the clearing account, never used to rebuild positions. A booking on the
// clearing account is reachable through the transaction's own `cash_transaction_id` link.
ColumnLayout {
    id: av
    /// All activities of the depot; `shown` is the filtered subset.
    property var all: []
    property var shown: []
    /// DepotActivityFilter; the host owns it (`filterRequested`).
    property string filter: "all"
    signal filterRequested(string filter)
    /// Calendar year (null: all years) and the years with activities in the period, newest first.
    property var year: null
    property var years: []
    signal yearRequested(var year)
    property string query: ""
    property string periodTitle: ""
    property bool wide: true
    property string currency: "EUR"
    /// The CSV file name; "" shows no export button.
    property string exportName: ""
    property var expanded: ({})
    /// ActivitySort (#3096): newest first until a column header or the menu says otherwise
    property var sort: ({ key: "date", ascending: false })
    readonly property var rows: DepotMetrics.sortedActivities(shown, sort)
    spacing: 10

    readonly property string firstRecorded: all.map(t => t.booking_date).filter(d => d !== "").sort()[0] || ""
    readonly property real dateW: 92 * Theme.textScale
    readonly property real kindW: 124 * Theme.textScale
    readonly property real qtyW: 80 * Theme.textScale
    readonly property real valueW: 112 * Theme.textScale
    readonly property real costW: 76 * Theme.textScale
    readonly property real linkW: 28 * Theme.textScale

    /// `--expand-rows`: the first two rows start unfolded, once there are rows (screenshots).
    property bool expandedOnce: false
    onShownChanged: {
        if (expandedOnce || shown.length === 0 || AppModel.launchArgs.indexOf("--expand-rows") < 0) return
        expandedOnce = true
        const e = {}
        for (const t of rows.slice(0, 2)) e[t.id] = true
        expanded = e
    }

    function nameText(t) { return t.name !== "" ? t.name : (t.isin !== "" ? t.isin : t.wkn) }
    function idText(t) { return t.isin !== "" ? t.isin : t.wkn }
    function quantityText(t) { return t.quantity !== 0 ? NumberText.format(t.quantity) : "–" }
    function currencyOf(t) { return t.currency !== "" ? t.currency : "EUR" }
    /// Own fee and tax lines are costs, not a securities value.
    function isCostLine(t) { return t.direction === "Fee" || t.direction === "Tax" }
    function valueText(t) { return isCostLine(t) ? "–" : Fmt.money(t.value_cents, currencyOf(t)) }
    function feeText(t) { const c = DepotMetrics.feeCents(t); return c === 0 ? "–" : Fmt.money(c, currencyOf(t)) }
    function taxText(t) { const c = DepotMetrics.taxCents(t); return c === 0 ? "–" : Fmt.money(c, currencyOf(t)) }
    /// Narrow rows have one amount: the securities value, or the cost of a fee/tax line.
    function narrowAmountText(t) { return t.direction === "Fee" ? feeText(t) : t.direction === "Tax" ? taxText(t) : valueText(t) }
    function showsBankText(t) { return t.booking_text !== "" && t.booking_text !== DepotMetrics.kindTitle(t) }
    function toggle(id) { const e = Object.assign({}, expanded); if (e[id]) delete e[id]; else e[id] = true; expanded = e }

    // ContentUnavailableView „Keine Aktivitäten verfügbar“
    Unavailable {
        visible: av.all.length === 0
        symbol: "list.bullet.rectangle"; title: qsTr("Keine Aktivitäten verfügbar")
        message: qsTr("Für dieses Depot sind keine Wertpapieraktivitäten gespeichert. Nicht jede Bank liefert sie – das heißt nicht, dass es keine Geschäfte, Ausschüttungen oder Kosten gab.")
    }

    // MARK: controls
    ColumnLayout {
        visible: av.all.length > 0
        Layout.fillWidth: true
        spacing: 6
        RowLayout {
            Layout.fillWidth: true
            spacing: 12
            Item {
                implicitWidth: av.wide ? kindSeg.implicitWidth : kindMenuLabel.implicitWidth; implicitHeight: kindSeg.implicitHeight
                Segmented { id: kindSeg; visible: av.wide; options: DepotMetrics.activityFilters; current: av.filter; onActivated: id => av.filterRequested(id) }
                RowLayout {
                    id: kindMenuLabel
                    visible: !av.wide
                    spacing: 4
                    Text { text: (DepotMetrics.activityFilters.find(f => f.id === av.filter) || {}).title || ""; font.pixelSize: Theme.body; color: Theme.text }
                    SFIcon { symbol: "chevron.down"; size: 9 }
                    TapHandler { onTapped: kindMenu.popup() }
                    AppMenu { id: kindMenu
                        Repeater { model: DepotMetrics.activityFilters
                            AppMenuItem { required property var modelData; text: modelData.title; checkable: true; checked: av.filter === modelData.id
                                          onTriggered: av.filterRequested(modelData.id) } } }
                }
                HoverHandler { id: kindHover }
                ToolTip.visible: kindHover.hovered; ToolTip.delay: 600
                ToolTip.text: qsTr("Kosten: eigene Gebühren- und Steuerzeilen sowie Aktivitäten mit Gebühren oder Steuern")
            }
            // DepotActivitiesView.swift year picker: only when there is a choice
            // focusable like the sort button: Tab, then Space/Return opens the menu
            Item {
                id: yearButton
                visible: av.years.length > 1 || av.year !== null
                implicitWidth: yearRow.implicitWidth; implicitHeight: yearRow.implicitHeight
                activeFocusOnTab: true
                Keys.onSpacePressed: yearMenu.popup()
                Keys.onReturnPressed: yearMenu.popup()
                Keys.onEnterPressed: yearMenu.popup()
                Rectangle { visible: yearButton.activeFocus; anchors.fill: parent; anchors.margins: -2
                            radius: 4; color: "transparent"; border.width: 2; border.color: Theme.accent }
                RowLayout { id: yearRow
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 4
                    Text { text: av.year === null ? qsTr("Alle Jahre") : String(av.year); font.pixelSize: Theme.body; color: Theme.text }
                    SFIcon { symbol: "chevron.down"; size: 9 } }
                TapHandler { onTapped: yearMenu.popup() }
                HoverHandler { id: yearHover }
                ToolTip.visible: yearHover.hovered; ToolTip.delay: 600
                ToolTip.text: qsTr("Nur Aktivitäten dieses Kalenderjahres")
                Accessible.role: Accessible.ButtonMenu
                Accessible.name: qsTr("Jahr")
                Accessible.onPressAction: yearMenu.popup()
                AppMenu { id: yearMenu
                    AppMenuItem { text: qsTr("Alle Jahre"); checkable: true; checked: av.year === null; onTriggered: av.yearRequested(null) }
                    Repeater { model: av.years
                        AppMenuItem { required property var modelData; text: String(modelData); checkable: true; checked: av.year === modelData
                                      onTriggered: av.yearRequested(modelData) } } }
            }
            Item { Layout.fillWidth: true }
            // DepotActivitiesView.swift `export`: without room only the icon
            DepotCSVButton {
                visible: av.exportName !== ""
                titled: av.wide
                hasPeriod: true
                fileName: av.exportName
                csv: () => DepotCSV.activities(av.rows, av.currency)
            }
        }
        Text {
            text: [qsTr("%1 von %2 Aktivitäten").arg(av.shown.length).arg(av.all.length), qsTr("Zeitraum: %1").arg(av.periodTitle)]
                .concat(av.year !== null ? [qsTr("Jahr: %1").arg(String(av.year))] : [])
                .concat(av.firstRecorded !== "" ? [qsTr("erfasst ab %1").arg(Fmt.medium(av.firstRecorded))] : []).join(" · ")
            font.pixelSize: Theme.caption; color: Theme.secondary
        }
    }

    // Search without hits, period without activities and an empty filter are different things.
    Unavailable {
        visible: av.all.length > 0 && av.shown.length === 0 && av.query !== ""
        symbol: "magnifyingglass"; title: qsTr("Keine Treffer")
        message: qsTr("Keine Aktivität passt zu „%1“.").arg(AppModel.redactedSearch(av.query))
    }
    Unavailable {
        visible: av.all.length > 0 && av.shown.length === 0 && av.query === ""
        symbol: "tray"; title: qsTr("Keine Aktivitäten gefunden")
        message: qsTr("Im gewählten Zeitraum und Filter sind keine gespeicherten Aktivitäten. Das ist kein Nachweis, dass keine stattgefunden haben.")
    }

    // MARK: list
    Rectangle {
        visible: av.shown.length > 0
        Layout.fillWidth: true
        implicitHeight: listCol.implicitHeight
        radius: 12; color: Theme.card; border.color: Theme.border
        clip: true
        // column header in the day band, alternating row tints below it (#2477)
        TableBand { visible: av.wide; height: activitiesHead.y }
        TableStripes { rows: activityRows; roundTop: !av.wide; roundBottom: true }
        ColumnLayout {
            id: listCol
            width: parent.width
            spacing: 0
            RowLayout {
                visible: av.wide
                Layout.fillWidth: true; Layout.leftMargin: 14; Layout.rightMargin: 14; Layout.topMargin: 8; Layout.bottomMargin: 8
                spacing: 10
                SortHead { key: "date"; Layout.preferredWidth: av.dateW }
                SortHead { key: "security"; Layout.fillWidth: true; Layout.preferredWidth: 1 }
                SortHead { key: "kind"; Layout.preferredWidth: av.kindW }
                Head { title: qsTr("Menge"); Layout.preferredWidth: av.qtyW }
                SortHead { key: "value"; trailing: true; Layout.preferredWidth: av.valueW
                           tip: qsTr("Bruttobetrag der Aktivität ohne Gebühren und Steuern, bei Ausschüttungen vor Quellensteuer. Gebühren und Steuern stehen in eigenen Spalten; der tatsächliche Geldbetrag steht in der verknüpften Buchung des Verrechnungskontos.") }
                SortHead { key: "fees"; trailing: true; Layout.preferredWidth: av.costW }
                SortHead { key: "taxes"; trailing: true; Layout.preferredWidth: av.costW }
                Item { Layout.preferredWidth: av.linkW }
            }
            // narrow: the sort menu above the rows (sortMenu)
            RowLayout {
                visible: !av.wide
                Layout.fillWidth: true; Layout.leftMargin: 14; Layout.rightMargin: 14; Layout.topMargin: 8; Layout.bottomMargin: 8
                spacing: 6
                Text { text: qsTr("Sortierung"); font.pixelSize: Theme.caption; color: Theme.secondary }
                Item {
                    id: sortButton
                    implicitWidth: sortRow.implicitWidth; implicitHeight: sortRow.implicitHeight
                    activeFocusOnTab: true
                    Keys.onSpacePressed: sortMenu.popup()
                    Keys.onReturnPressed: sortMenu.popup()
                    Keys.onEnterPressed: sortMenu.popup()
                    Rectangle { visible: sortButton.activeFocus; anchors.fill: parent; anchors.margins: -2
                                radius: 4; color: "transparent"; border.width: 2; border.color: Theme.accent }
                    Accessible.role: Accessible.ButtonMenu
                    Accessible.name: qsTr("Sortieren nach")
                    Accessible.onPressAction: sortMenu.popup()
                    RowLayout { id: sortRow; spacing: 4
                        SFIcon { symbol: "chevron.down"; rotation: av.sort.ascending ? 180 : 0; size: 9; color: Theme.text }
                        Text { text: DepotMetrics.activitySortTitle(av.sort.key); font.pixelSize: Theme.caption; font.weight: Font.Medium; color: Theme.text } }
                    MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: sortMenu.popup() }
                    AppMenu {
                        id: sortMenu
                        AppMenuSeparator { contentItem: Text { text: qsTr("Sortieren nach"); font.pixelSize: Theme.caption; color: Theme.secondary; leftPadding: 8 } }
                        Repeater {
                            model: DepotMetrics.activitySortKeys
                            AppMenuItem { required property var modelData; text: modelData.title; checkable: true; checked: av.sort.key === modelData.id
                                          onTriggered: av.sort = { key: modelData.id, ascending: DepotMetrics.activityStartsAscending(modelData.id) } }
                        }
                        AppMenuSeparator {}
                        AppMenuItem { text: qsTr("Aufsteigend"); checkable: true; checked: av.sort.ascending
                                      onTriggered: av.sort = { key: av.sort.key, ascending: !av.sort.ascending } }
                    }
                }
                Item { Layout.fillWidth: true }
            }
            Rectangle { id: activitiesHead; visible: av.wide; Layout.fillWidth: true; implicitHeight: 1; color: Theme.border }
            Repeater {
                id: activityRows
                model: av.rows
                ColumnLayout {
                    id: row
                    required property var modelData
                    required property int index
                    readonly property var t: modelData
                    readonly property bool open: !!av.expanded[t.id]
                    Layout.fillWidth: true
                    spacing: 0
                    // .contextMenu { IsinCopyMenuItem(isin: t.isin) } (#3096)
                    TapHandler { acceptedButtons: Qt.RightButton; enabled: row.t.isin !== ""
                                 onTapped: { isinMenu.isin = row.t.isin; isinMenu.popup() } }
                    // wide: the columns
                    RowLayout {
                        visible: av.wide
                        Layout.fillWidth: true; Layout.leftMargin: 14; Layout.rightMargin: 14; Layout.topMargin: 5; Layout.bottomMargin: 5
                        Layout.minimumHeight: 44
                        spacing: 10
                        ColumnLayout { spacing: 1; Layout.preferredWidth: av.dateW; Layout.maximumWidth: av.dateW; Layout.minimumWidth: av.dateW
                            Text { text: Fmt.medium(row.t.booking_date); font.pixelSize: Theme.callout; color: Theme.text }
                            Text { visible: row.t.settlement_date !== "" && row.t.settlement_date !== row.t.booking_date
                                   text: qsTr("Valuta %1").arg(Fmt.medium(row.t.settlement_date)); font.pixelSize: Theme.caption2; color: Theme.tertiary } }
                        ColumnLayout { spacing: 1; Layout.fillWidth: true; Layout.preferredWidth: 1
                            Text { text: av.nameText(row.t); textFormat: Text.PlainText; Layout.fillWidth: true; elide: Text.ElideRight; font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text
                                   Sensitive { labels: true } }
                            Text { visible: av.idText(row.t) !== ""; text: av.idText(row.t); textFormat: Text.PlainText; Layout.fillWidth: true; elide: Text.ElideRight
                                   font.pixelSize: Theme.callout; color: Theme.secondary; Sensitive {} } }
                        ColumnLayout { spacing: 1; Layout.preferredWidth: av.kindW; Layout.maximumWidth: av.kindW; Layout.minimumWidth: av.kindW
                            Text { text: DepotMetrics.kindTitle(row.t); font.pixelSize: Theme.callout; color: Theme.text }
                            Text { visible: av.showsBankText(row.t); text: row.t.booking_text; textFormat: Text.PlainText; Layout.fillWidth: true; elide: Text.ElideRight
                                   font.pixelSize: Theme.caption2; color: Theme.tertiary; Sensitive {} } }
                        Cell { text: av.quantityText(row.t); Layout.preferredWidth: av.qtyW; color: Theme.secondary }
                        Cell { text: av.valueText(row.t); Layout.preferredWidth: av.valueW; color: Theme.text }
                        Cell { text: av.feeText(row.t); Layout.preferredWidth: av.costW; color: Theme.secondary }
                        Cell { text: av.taxText(row.t); Layout.preferredWidth: av.costW; color: Theme.secondary }
                        Jump { t: row.t; Layout.preferredWidth: av.linkW }
                    }
                    // narrow: name, date and kind on the left, the amount on the right; the chevron unfolds the rest
                    RowLayout {
                        visible: !av.wide
                        Layout.fillWidth: true; Layout.leftMargin: 14; Layout.rightMargin: 14; Layout.topMargin: 5
                        Layout.bottomMargin: row.open ? 0 : 5; Layout.minimumHeight: 44
                        spacing: 10
                        ColumnLayout { spacing: 2; Layout.fillWidth: true
                            Text { text: av.nameText(row.t); textFormat: Text.PlainText; Layout.fillWidth: true; elide: Text.ElideRight; wrapMode: row.open ? Text.WordWrap : Text.NoWrap
                                   maximumLineCount: row.open ? 3 : 1; font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text
                                   Sensitive { labels: true } }
                            Text { text: [Fmt.medium(row.t.booking_date), DepotMetrics.kindTitle(row.t)].join(" · "); Layout.fillWidth: true; elide: Text.ElideRight
                                   font.pixelSize: Theme.callout; color: Theme.secondary; Sensitive {} } }
                        Text { text: av.narrowAmountText(row.t); font.pixelSize: Theme.body; font.weight: Font.Medium; font.features: { "tnum": 1 }; color: Theme.text
                               Sensitive { amounts: true } }
                        // a narrow window keeps the jump at hand
                        Jump { t: row.t }
                        Item {
                            id: detailsButton
                            implicitWidth: 18; implicitHeight: 18
                            SFIcon { anchors.centerIn: parent; symbol: "chevron.right"; size: 10; color: Theme.secondary; rotation: row.open ? 90 : 0
                                     Behavior on rotation { NumberAnimation { duration: 200 } } }
                            MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: av.toggle(row.t.id) }
                            // a Button on the Mac: Tab reaches it, Space / Return opens the details
                            activeFocusOnTab: true
                            Keys.onSpacePressed: av.toggle(row.t.id)
                            Keys.onReturnPressed: av.toggle(row.t.id)
                            Keys.onEnterPressed: av.toggle(row.t.id)
                            Rectangle { visible: detailsButton.activeFocus; anchors.fill: parent; anchors.margins: -2
                                        radius: 4; color: "transparent"; border.width: 2; border.color: Theme.accent }
                            Accessible.role: Accessible.Button
                            Accessible.name: row.open ? qsTr("Details ausblenden") : qsTr("Details anzeigen")
                            Accessible.onPressAction: av.toggle(row.t.id)
                        }
                    }
                    ColumnLayout {
                        visible: !av.wide && row.open
                        Layout.fillWidth: true; Layout.leftMargin: 14; Layout.rightMargin: 14; Layout.topMargin: 6; Layout.bottomMargin: 8
                        spacing: 6
                        Line { visible: row.t.settlement_date !== "" && row.t.settlement_date !== row.t.booking_date; title: qsTr("Valuta"); value: Fmt.medium(row.t.settlement_date) }
                        Line { visible: row.t.quantity !== 0; title: qsTr("Menge"); value: av.quantityText(row.t) }
                        Line { visible: !av.isCostLine(row.t); title: qsTr("Bruttobetrag"); value: av.valueText(row.t) }
                        Line { visible: av.feeText(row.t) !== "–"; title: qsTr("Gebühren"); value: av.feeText(row.t) }
                        Line { visible: av.taxText(row.t) !== "–"; title: qsTr("Steuern"); value: av.taxText(row.t) }
                        Line { visible: av.idText(row.t) !== ""; title: row.t.isin !== "" ? qsTr("ISIN") : qsTr("WKN"); value: av.idText(row.t); personal: true }
                        Line { visible: av.showsBankText(row.t); title: qsTr("Bankhinweis"); value: row.t.booking_text; personal: true }
                    }
                }
            }
        }
    }

    AppMenu {
        id: isinMenu
        property string isin: ""
        AppMenuItem { text: qsTr("ISIN kopieren"); icon.name: SF.icon("number"); enabled: AppModel.exportAllowed
                      onTriggered: AppModel.copyHoldings(isinMenu.isin) }
    }

    component Head: Text {
        property string title
        text: title; horizontalAlignment: Text.AlignRight; elide: Text.ElideRight
        font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.secondary
    }
    /// SortHeaderButton: the active column shows the arrow of its direction.
    component SortHead: Item {
        id: sh
        property string key
        property bool trailing: false
        property string tip: ""
        readonly property bool active: av.sort.key === key
        implicitHeight: shRow.implicitHeight; implicitWidth: shRow.implicitWidth
        function toggle() { av.sort = DepotMetrics.toggledActivitySort(av.sort, sh.key) }
        RowLayout {
            id: shRow
            width: Math.min(implicitWidth, sh.width)
            anchors.right: sh.trailing ? parent.right : undefined
            anchors.left: sh.trailing ? undefined : parent.left
            spacing: 3
            Text { Layout.fillWidth: true; text: DepotMetrics.activitySortTitle(sh.key); elide: Text.ElideRight
                   font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: sh.active ? Theme.text : Theme.secondary }
            SFIcon { symbol: "chevron.down"; rotation: av.sort.ascending ? 180 : 0; size: 8; color: Theme.text; opacity: sh.active ? 1 : 0 }
        }
        MouseArea { id: shArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: sh.toggle() }
        ToolTip.visible: shArea.containsMouse; ToolTip.delay: 600; ToolTip.text: sh.tip !== "" ? sh.tip : qsTr("Nach dieser Spalte sortieren")
        activeFocusOnTab: true
        Keys.onSpacePressed: sh.toggle()
        Keys.onReturnPressed: sh.toggle()
        Keys.onEnterPressed: sh.toggle()
        Rectangle { visible: sh.activeFocus; anchors.fill: shRow; anchors.margins: -2
                    radius: 4; color: "transparent"; border.width: 2; border.color: Theme.accent }
        Accessible.role: Accessible.Button
        Accessible.name: DepotMetrics.activitySortTitle(sh.key)
        Accessible.onPressAction: sh.toggle()
    }
    component Cell: Text {
        Layout.minimumWidth: Layout.preferredWidth; Layout.maximumWidth: Layout.preferredWidth
        horizontalAlignment: Text.AlignRight; elide: Text.ElideLeft
        font.pixelSize: Theme.callout; font.features: { "tnum": 1 }
        Sensitive { amounts: true }
    }
    component Line: RowLayout {
        id: line
        property string title
        property string value
        /// ISIN / WKN and the bank's text are personal like in the wide row, the rest are amounts.
        property bool personal: false
        Layout.fillWidth: true
        Text { text: line.title; font.pixelSize: Theme.callout; color: Theme.secondary }
        Item { Layout.fillWidth: true; Layout.minimumWidth: 12 }
        Text { text: line.value; textFormat: Text.PlainText; font.pixelSize: Theme.callout; font.features: { "tnum": 1 }; color: Theme.text; horizontalAlignment: Text.AlignRight
               Layout.maximumWidth: 360 * Theme.textScale; wrapMode: Text.WordWrap; Sensitive { amounts: !line.personal } }
    }
    /// „Zur zugehörigen Buchung des Verrechnungskontos“
    component Jump: Item {
        id: jump
        property var t
        implicitWidth: 22; implicitHeight: 22
        IconButton {
            anchors.centerIn: parent
            visible: jump.t.cash_transaction_id !== null && jump.t.cash_transaction_id !== undefined
            symbol: "arrow.right.circle"; symbolSize: 15
            onClicked: AppModel.revealBooking(jump.t.cash_transaction_id)
            ToolTip.visible: hovered; ToolTip.delay: 600; ToolTip.text: qsTr("Zur zugehörigen Buchung des Verrechnungskontos")
            Accessible.name: qsTr("Zur Buchung des Verrechnungskontos springen")
        }
    }
    component Unavailable: ColumnLayout {
        id: un
        property string symbol
        property string title
        property string message
        Layout.alignment: Qt.AlignHCenter; Layout.topMargin: 20
        Layout.maximumWidth: 480
        spacing: 6
        SFIcon { Layout.alignment: Qt.AlignHCenter; symbol: un.symbol; size: 32 }
        Text { Layout.alignment: Qt.AlignHCenter; text: un.title; font.pixelSize: Theme.title2; font.weight: Font.Bold; color: Theme.text }
        Text { Layout.fillWidth: true; horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap; text: un.message; font.pixelSize: Theme.body; color: Theme.secondary }
    }
}
