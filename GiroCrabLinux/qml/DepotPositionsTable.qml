import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// DepotPositionsTable.swift (#564, #625): the positions of a holdings view – a compact sortable
// table in wide windows, two-line rows with unfoldable details in narrow ones. Shares are relative
// to the whole inventory, so a search changes the rows but never the percentages. One table for the
// depot, the Sachwerte account and the Vermögen tabs; a view that lets rows be selected or opened
// sets `selectable` and handles `selected` / `opened`, and adds its own menu entries (`rowActions`).
Rectangle {
    id: table
    /// DepotPosition list (DepotMetrics.makePositions / mergedPositions / tangiblePositions), sorted and filtered.
    property var positions: []
    /// Positions of the whole inventory (the rows shown may be a search result).
    property int totalCount: 0
    /// DepotSort { key, ascending }; the host owns it (`sortRequested`).
    property var sort: ({ key: "value", ascending: false })
    signal sortRequested(var sort)
    property bool wide: true
    property string currency: "EUR"
    /// Securities without a bank figure get one from the cost price: the table says so (not Sachwerte).
    property bool notesCalculatedGain: true
    property string selectedID: ""
    property bool selectable: false
    signal selected(var position)
    signal opened(var position)
    /// RowTaps (macOS): a double click first – a single click may leave the view, so it waits
    /// out the double-click interval before `selected`.
    Timer {
        id: clickTimer
        property var position: null
        interval: Qt.styleHints.mouseDoubleClickInterval
        onTriggered: { if (table.visible) table.selected(position) }
    }
    // a scope switch within the interval hides the table: the pending click no longer selects
    onVisibleChanged: if (!visible) clickTimer.stop()
    signal copyAll()
    /// Extra context-menu entries of the host: position => [{ title, action, separator }]
    property var rowActions: null
    /// valueHistory(available:open:) (#578): positions with a value history get a chart button and
    /// a menu item that emit `historyRequested`. null: no history column.
    property var historyAvailable: null
    signal historyRequested(var position)
    /// activities(show:) (#3096): the single depot leads from a position to its activities.
    property bool showsActivities: false
    signal activitiesRequested(var position)
    function hasHistory(p) { return !!historyAvailable && !!p && historyAvailable(p) }
    /// Which depot(s) hold a position, where the table spans several (Vermögen).
    property var depotLabel: null
    /// Rows unfolded in the narrow layout (`--expand-rows`: the first two).
    property var expanded: ({})
    /// `--expand-rows`: the first two rows start unfolded, once there are rows (screenshots).
    property bool expandedOnce: false
    onPositionsChanged: {
        if (expandedOnce || positions.length === 0 || AppModel.launchArgs.indexOf("--expand-rows") < 0) return
        expandedOnce = true
        const e = {}
        for (const p of positions.slice(0, 2)) e[p.id] = true
        expanded = e
    }

    readonly property real qtyW: 88 * Theme.textScale
    readonly property real priceW: 88 * Theme.textScale
    readonly property real valueW: 104 * Theme.textScale
    readonly property real shareW: 64 * Theme.textScale
    readonly property real gainW: 124 * Theme.textScale
    /// pencil, chart (with a value history) and the ISIN search (where a row has an ISIN)
    readonly property real editW: (22 + (historyAvailable ? 22 : 0) + (positions.some(p => DepotMetrics.isinSearchUrl(p.holding.isin) !== "") ? 22 : 0)) * Theme.textScale
    readonly property bool anyCalculatedGain: positions.some(p => p.gain && !p.gain.reported)

    implicitHeight: col.implicitHeight
    radius: 12
    color: Theme.card
    border.color: Theme.border
    clip: true

    // MARK: texts
    function quantityText(p) { return NumberText.format(p.holding.quantity) }
    function unitText(p) { return p.basis === "percentOfNominal" ? qsTr("Nominal") : qsTr("Stück") }
    function unitShort(p) { return p.basis === "percentOfNominal" ? qsTr("Nominal") : qsTr("Stk.") }
    /// Bonds quote a percentage of the nominal amount; the price in the position's own currency (#625).
    function priceText(p) {
        if (p.hidesPrice) return "–"
        if (p.basis === "percentOfNominal") return DepotMetrics.percent(p.holding.current_price_cents / 100)
        const trade = DepotMetrics.nativeCurrency(p.holding, currency)
        if (trade !== null && DepotMetrics.has(p.holding.native_price_cents)) return Fmt.money(p.holding.native_price_cents, trade)
        return Fmt.money(p.holding.current_price_cents, currency)
    }
    /// "–" where the shown day has no valuation: unknown, not 0.
    function valueText(p) {
        if (p.hidesValue) return "–"
        const trade = DepotMetrics.nativeCurrency(p.holding, currency)
        if (trade !== null && DepotMetrics.has(p.holding.native_value_cents)) return Fmt.money(p.holding.native_value_cents, trade)
        return Fmt.money(p.holding.value_cents, currency)
    }
    function shareText(p) { return p.share !== null ? DepotMetrics.percent(p.share * 100, false, 1) : "–" }
    /// "82,26 €", "" without a cost price; a percentage for bonds, like the price (#3096).
    function costText(p) {
        const cents = p.holding.purchase_price_cents
        if (!(cents > 0) || p.hidesPrice) return ""
        return p.basis === "percentOfNominal" ? DepotMetrics.percent(cents / 100) : Fmt.money(cents, currency)
    }
    function dayText(d) { return DepotMetrics.signedMoney(d.cents, currency) + " · " + DepotMetrics.percent(DepotMetrics.dayPercent(d), true) }
    readonly property bool anyDay: positions.some(p => !!p.day)
    function sortTitle(key) { return key === "gain" ? qsTr("GuV") : key === "day" ? qsTr("Vortag") : key === "name" ? qsTr("Name") : qsTr("Marktwert") }
    function gainText(p) {
        return p.gain ? [DepotMetrics.signedMoney(p.gain.cents, currency), p.gain.percent !== null ? DepotMetrics.percent(p.gain.percent, true) : null].filter(x => x).join(" · ") : ""
    }
    /// "160 Stk. · 104,25 € · Aktien · ETF"
    function narrowSubline(p) {
        const c = AssetClassification.compactTitle(p.asset.classification)
        return [p.hidesQuantity ? null : quantityText(p) + " " + unitShort(p), p.hidesPrice ? null : priceText(p), c === "" ? null : c].filter(x => x).join(" · ")
    }
    function classify(p) { AssetClassification.edit(p.holding.name, p.asset.classification) }
    /// DepotPositionsTable.purchasePrice(edit:) (#1987): set by a single depot; called with a
    /// position whose purchase price the user may set
    property var purchasePriceEdit: null
    /// Only securities with an ISIN or WKN, never a Sachwert (it has its own purchase data).
    function editsPurchasePrice(p) { return table.purchasePriceEdit !== null && !!p && !p.isOwnItem && !!p.identifier }
    /// DepotPositionsTable.ownPositions(edit:delete:) (#1836): positions the user keeps by hand (crypto
    /// holdings); { edit: p => …, remove: p => … } or null. The pencil and the context menu offer both.
    property var ownPositionEdit: null
    function toggle(id) { const e = Object.assign({}, expanded); if (e[id]) delete e[id]; else e[id] = true; expanded = e }

    // column header and totals in the day band, alternating row tints between them (#2477)
    TableBand { height: headLine.y }
    TableStripes { rows: positionRows }
    TableBand { atTop: false; y: footLine.y + 1; height: col.height - y }

    ColumnLayout {
        id: col
        width: parent.width
        spacing: 0

        // MARK: header
        RowLayout {
            visible: table.wide
            Layout.fillWidth: true; Layout.leftMargin: 14; Layout.rightMargin: 14; Layout.topMargin: 8; Layout.bottomMargin: 8
            spacing: 10
            SortHeader { title: qsTr("Position"); key: "name"; Layout.fillWidth: true; Layout.preferredWidth: 1 }
            HeadLabel { title: qsTr("Menge / Einheit"); Layout.preferredWidth: table.qtyW }
            HeadLabel { title: qsTr("Kurs"); Layout.preferredWidth: table.priceW }
            ColumnLayout { spacing: 1; Layout.preferredWidth: table.valueW; Layout.fillWidth: false
                SortHeader { title: qsTr("Marktwert"); key: "value"; trailing: true; Layout.fillWidth: true }
                SortHeader { visible: table.anyDay; title: qsTr("Vortag"); key: "day"; trailing: true; Layout.fillWidth: true } }
            HeadLabel { title: qsTr("Anteil"); Layout.preferredWidth: table.shareW }
            SortHeader { title: qsTr("GuV € / %"); key: "gain"; trailing: true; Layout.preferredWidth: table.gainW }
            Item { Layout.preferredWidth: table.editW }
        }
        RowLayout {
            visible: !table.wide
            Layout.fillWidth: true; Layout.leftMargin: 14; Layout.rightMargin: 14; Layout.topMargin: 8; Layout.bottomMargin: 8
            spacing: 6
            Text { text: qsTr("Sortierung"); font.pixelSize: Theme.caption; color: Theme.secondary }
            Item {
                id: sortButton
                implicitWidth: sortRow.implicitWidth; implicitHeight: sortRow.implicitHeight
                // a Menu on the Mac: Tab reaches it, Space / Return opens it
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
                    SFIcon { symbol: "chevron.down"; rotation: table.sort.ascending ? 180 : 0; size: 9; color: Theme.text }
                    Text { text: table.sortTitle(table.sort.key)
                           font.pixelSize: Theme.caption; font.weight: Font.Medium; color: Theme.text } }
                MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: sortMenu.popup() }
                AppMenu {
                    id: sortMenu
                    AppMenuSeparator { contentItem: Text { text: qsTr("Sortieren nach"); font.pixelSize: Theme.caption; color: Theme.secondary; leftPadding: 8 } }
                    Repeater {
                        model: [{ id: "value", title: qsTr("Marktwert") }, { id: "gain", title: qsTr("GuV") }]
                            .concat(table.anyDay ? [{ id: "day", title: qsTr("Vortag") }] : []).concat([{ id: "name", title: qsTr("Name") }])
                        AppMenuItem { required property var modelData; text: modelData.title; checkable: true; checked: table.sort.key === modelData.id
                                      onTriggered: table.sortRequested({ key: modelData.id, ascending: modelData.id === "name" }) }
                    }
                    AppMenuSeparator {}
                    AppMenuItem { text: qsTr("Aufsteigend"); checkable: true; checked: table.sort.ascending
                                  onTriggered: table.sortRequested({ key: table.sort.key, ascending: !table.sort.ascending }) }
                }
            }
            Item { Layout.fillWidth: true }
        }
        Rectangle { id: headLine; Layout.fillWidth: true; implicitHeight: 1; color: Theme.border }

        // MARK: rows
        Repeater {
            id: positionRows
            model: table.positions
            ColumnLayout {
                id: rowBox
                required property var modelData
                required property int index
                readonly property var p: modelData
                readonly property bool open: !!table.expanded[p.id]
                Layout.fillWidth: true
                spacing: 0
                Rectangle {
                    id: rowArea
                    Layout.fillWidth: true
                    implicitHeight: (table.wide ? Math.max(44, wideRow.implicitHeight) : Math.max(44, narrowRow.implicitHeight) + (rowBox.open ? details.implicitHeight + 14 : 0)) + 10
                    color: table.selectedID !== "" && table.selectedID === rowBox.p.id ? Theme.selection : "transparent"
                    // a selectable row is a button for the keyboard too: Tab reaches it, Space selects,
                    // Return / Enter opens like the double click
                    activeFocusOnTab: table.selectable
                    // a pending single click of the mouse must not override the key, the accessibility action or the context menu afterwards
                    Keys.onSpacePressed: { clickTimer.stop(); table.selected(rowBox.p) }
                    Keys.onReturnPressed: { clickTimer.stop(); table.opened(rowBox.p) }
                    Keys.onEnterPressed: { clickTimer.stop(); table.opened(rowBox.p) }
                    Accessible.role: table.selectable ? Accessible.Button : Accessible.Row
                    Accessible.name: AppModel.masking(rowBox.p.displayName, rowBox.p.isOwnItem ? undefined : AppModel.redactLabels)
                    Accessible.onPressAction: { if (table.selectable) { clickTimer.stop(); table.opened(rowBox.p) } }
                    Rectangle { visible: rowArea.activeFocus; anchors.fill: parent; anchors.margins: 1
                                radius: 4; color: "transparent"; border.width: 2; border.color: Theme.accent }
                    MouseArea {
                        anchors.fill: parent
                        acceptedButtons: Qt.LeftButton | Qt.RightButton
                        onClicked: m => {
                            if (m.button === Qt.RightButton) { clickTimer.stop(); rowMenu.position = rowBox.p; rowMenu.rebuild(); rowMenu.popup(); return }
                            if (table.selectable) { clickTimer.position = rowBox.p; clickTimer.restart() }
                        }
                        onDoubleClicked: m => {
                            if (m.button !== Qt.LeftButton || !table.selectable) return
                            clickTimer.stop()
                            table.opened(rowBox.p)
                        }
                    }
                    // wide: the columns
                    RowLayout {
                        id: wideRow
                        visible: table.wide
                        anchors.left: parent.left; anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
                        anchors.leftMargin: 14; anchors.rightMargin: 14
                        spacing: 10
                        PositionLogo { p: rowBox.p }
                        NameBlock { p: rowBox.p; Layout.fillWidth: true; Layout.preferredWidth: 1 }
                        ColumnLayout { spacing: 1; Layout.preferredWidth: table.qtyW
                            Text { Layout.alignment: Qt.AlignRight; visible: !!rowBox.p.hidesQuantity; text: "–"; font.pixelSize: Theme.callout; color: Theme.tertiary }
                            Text { Layout.alignment: Qt.AlignRight; visible: !rowBox.p.hidesQuantity; text: table.quantityText(rowBox.p); font.pixelSize: Theme.callout; font.features: { "tnum": 1 }; color: Theme.text
                                   Sensitive { amounts: true } }
                            Text { Layout.alignment: Qt.AlignRight; visible: !rowBox.p.hidesQuantity; text: table.unitText(rowBox.p); font.pixelSize: Theme.caption2; color: Theme.tertiary } }
                        ColumnLayout { spacing: 1; Layout.preferredWidth: table.priceW; Layout.fillWidth: false
                            Text { Layout.fillWidth: true; horizontalAlignment: Text.AlignRight; elide: Text.ElideLeft
                                   text: table.priceText(rowBox.p); font.pixelSize: Theme.callout; font.features: { "tnum": 1 }; color: Theme.text
                                   Sensitive { amounts: true } }
                            // the cost price under the price (#3096)
                            Text { readonly property string cost: table.costText(rowBox.p)
                                   visible: cost !== ""; Layout.fillWidth: true; horizontalAlignment: Text.AlignRight; elide: Text.ElideLeft
                                   text: qsTr("EK %1").arg(cost); font.pixelSize: Theme.caption2; font.features: { "tnum": 1 }; color: Theme.tertiary
                                   HoverHandler { id: costHover }
                                   ToolTip.visible: costHover.hovered; ToolTip.delay: 600; ToolTip.text: qsTr("Einstandskurs")
                                   Sensitive { amounts: true } } }
                        ColumnLayout { spacing: 1; Layout.preferredWidth: table.valueW; Layout.fillWidth: false
                            Text { Layout.fillWidth: true; horizontalAlignment: Text.AlignRight; elide: Text.ElideLeft
                                   text: table.valueText(rowBox.p); font.pixelSize: Theme.body; font.weight: Font.Medium; font.features: { "tnum": 1 }
                                   color: rowBox.p.hidesValue ? Theme.tertiary : Theme.text
                                   HoverHandler { id: valueHover; enabled: !!rowBox.p.hidesValue }
                                   ToolTip.visible: valueHover.hovered; ToolTip.delay: 600; ToolTip.text: qsTr("Keine historischen Daten")
                                   Sensitive { amounts: true } }
                            // the change against the previous day under the value (#3096)
                            Text { visible: !!rowBox.p.day; Layout.fillWidth: true; horizontalAlignment: Text.AlignRight
                                   text: rowBox.p.day ? DepotMetrics.percent(DepotMetrics.dayPercent(rowBox.p.day), true) : ""
                                   font.pixelSize: Theme.caption2; font.features: { "tnum": 1 }
                                   color: rowBox.p.day ? DepotMetrics.tint(rowBox.p.day.cents) : Theme.text
                                   HoverHandler { id: dayHover }
                                   ToolTip.visible: dayHover.hovered && (AppModel.effectiveRedaction & AppModel.redactAmounts) === 0; ToolTip.delay: 600
                                   ToolTip.text: rowBox.p.day ? table.dayText(rowBox.p.day) : ""
                                   Sensitive { amounts: true } } }
                        Text { Layout.preferredWidth: table.shareW; horizontalAlignment: Text.AlignRight
                               text: table.shareText(rowBox.p); font.pixelSize: Theme.callout; font.features: { "tnum": 1 }; color: Theme.secondary
                               Sensitive { amounts: true } }
                        GainBlock { p: rowBox.p; Layout.preferredWidth: table.gainW }
                        RowButtons { p: rowBox.p; Layout.preferredWidth: table.editW }
                    }
                    // narrow: name with its subline on the left, value with gain and share on the right
                    ColumnLayout {
                        visible: !table.wide
                        anchors.left: parent.left; anchors.right: parent.right; anchors.top: parent.top
                        anchors.leftMargin: 14; anchors.rightMargin: 14; anchors.topMargin: 5
                        spacing: 0
                        RowLayout {
                            id: narrowRow
                            Layout.fillWidth: true; Layout.minimumHeight: 44
                            spacing: 10
                            PositionLogo { p: rowBox.p; Layout.alignment: Qt.AlignTop; Layout.topMargin: 2 }
                            ColumnLayout { spacing: 2; Layout.fillWidth: true
                                Text { text: rowBox.p.displayName; textFormat: Text.PlainText; Layout.fillWidth: true; elide: Text.ElideRight; wrapMode: rowBox.open ? Text.WordWrap : Text.NoWrap
                                       maximumLineCount: rowBox.open ? 3 : 1; font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text
                                       Sensitive { labels: !rowBox.p.isOwnItem } }
                                // quantity and price are figures: protected like amounts
                                Text { text: table.narrowSubline(rowBox.p); Layout.fillWidth: true; elide: Text.ElideRight
                                       font.pixelSize: Theme.callout; font.features: { "tnum": 1 }; color: Theme.secondary
                                       Sensitive { amounts: true } }
                                Text { readonly property var label: table.depotLabel ? table.depotLabel(rowBox.p) : null
                                       visible: !!label; text: label || ""; Layout.fillWidth: true; elide: Text.ElideRight
                                       font.pixelSize: Theme.caption; color: Theme.tertiary; Sensitive {} } }
                            ColumnLayout { spacing: 2
                                Text { Layout.alignment: Qt.AlignRight; text: table.valueText(rowBox.p)
                                       font.pixelSize: Theme.body; font.weight: Font.Medium; font.features: { "tnum": 1 }
                                       color: rowBox.p.hidesValue ? Theme.tertiary : Theme.text; Sensitive { amounts: true } }
                                Text { Layout.alignment: Qt.AlignRight; visible: !!rowBox.p.hidesValue; text: qsTr("Keine historischen Daten")
                                       font.pixelSize: Theme.caption; color: Theme.warning }
                                Text { Layout.alignment: Qt.AlignRight; visible: !rowBox.p.hidesValue
                                       text: [table.gainText(rowBox.p), table.shareText(rowBox.p)].filter(x => x).join(" · ")
                                       font.pixelSize: Theme.caption; font.features: { "tnum": 1 }
                                       color: rowBox.p.gain ? DepotMetrics.tint(rowBox.p.gain.cents) : Theme.secondary; Sensitive { amounts: true } } }
                            // a narrow window keeps the pencil at hand
                            RowButtons { p: rowBox.p }
                            Item {
                                id: detailsButton
                                implicitWidth: 18; implicitHeight: 18
                                SFIcon { anchors.centerIn: parent; symbol: "chevron.right"; size: 10; color: Theme.secondary; rotation: rowBox.open ? 90 : 0
                                         Behavior on rotation { NumberAnimation { duration: 200 } } }
                                MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: table.toggle(rowBox.p.id) }
                                // a Button on the Mac: Tab reaches it, Space / Return opens the details
                                activeFocusOnTab: true
                                Keys.onSpacePressed: table.toggle(rowBox.p.id)
                                Keys.onReturnPressed: table.toggle(rowBox.p.id)
                                Keys.onEnterPressed: table.toggle(rowBox.p.id)
                                Rectangle { visible: detailsButton.activeFocus; anchors.fill: parent; anchors.margins: -2
                                            radius: 4; color: "transparent"; border.width: 2; border.color: Theme.accent }
                                Accessible.role: Accessible.Button
                                Accessible.name: rowBox.open ? qsTr("Details ausblenden") : qsTr("Details anzeigen")
                                Accessible.onPressAction: table.toggle(rowBox.p.id)
                            }
                        }
                        // everything the wide table shows in columns, as labelled lines
                        ColumnLayout {
                            id: details
                            visible: rowBox.open
                            Layout.fillWidth: true; Layout.topMargin: 6; Layout.bottomMargin: 8; Layout.leftMargin: 2
                            spacing: 6
                            DetailLine { visible: !rowBox.p.hidesQuantity; title: qsTr("Menge / Einheit"); value: table.quantityText(rowBox.p) + " " + table.unitText(rowBox.p) }
                            DetailLine { visible: !rowBox.p.hidesPrice; title: qsTr("Kurs"); value: table.priceText(rowBox.p) }
                            DetailLine { title: qsTr("Marktwert"); value: rowBox.p.hidesValue ? qsTr("Keine historischen Daten") : Fmt.money(rowBox.p.holding.value_cents, table.currency) }
                            DetailLine {
                                readonly property string tradeCurrency: DepotMetrics.nativeCurrency(rowBox.p.holding, table.currency) || ""
                                visible: tradeCurrency !== "" && DepotMetrics.has(rowBox.p.holding.native_value_cents)
                                title: qsTr("Marktwert (Handelswährung)")
                                value: visible ? Fmt.money(rowBox.p.holding.native_value_cents, tradeCurrency) : ""
                            }
                            DetailLine { visible: table.costText(rowBox.p) !== ""; title: qsTr("Einstandskurs"); value: table.costText(rowBox.p) }
                            DetailLine { visible: !!rowBox.p.day; title: qsTr("Veränderung zum Vortag"); value: rowBox.p.day ? table.dayText(rowBox.p.day) : ""
                                         tint: rowBox.p.day ? DepotMetrics.tint(rowBox.p.day.cents) : Theme.text }
                            DetailLine { title: qsTr("Anteil"); value: table.shareText(rowBox.p) }
                            DetailLine { visible: !!rowBox.p.gain; title: qsTr("GuV"); value: table.gainText(rowBox.p)
                                         tint: rowBox.p.gain ? DepotMetrics.tint(rowBox.p.gain.cents) : Theme.text }
                            // IdentifierDetailLine: the ISIN, else the WKN
                            DetailLine { visible: rowBox.p.identifier !== ""; title: rowBox.p.holding.isin !== "" ? qsTr("ISIN") : qsTr("WKN"); value: rowBox.p.identifier }
                            DetailLine { visible: value !== ""; title: qsTr("Tickersymbol"); value: SecuritySymbols.ticker(rowBox.p.holding.isin) }
                        }
                    }
                }
            }
        }
        Rectangle { id: footLine; Layout.fillWidth: true; implicitHeight: 1; color: Theme.border }

        // MARK: footer – totals under their columns
        ColumnLayout {
            id: footer
            readonly property real value: table.positions.reduce((t, p) => t + p.holding.value_cents, 0)
            readonly property real share: table.positions.reduce((t, p) => t + (p.share || 0), 0)
            // from the rows' own gains: merged positions and Sachwerte carry theirs
            readonly property var gain: DepotMetrics.unrealized(table.positions.map(p => p.gain))
            Layout.fillWidth: true; Layout.leftMargin: 14; Layout.rightMargin: 14; Layout.topMargin: 8; Layout.bottomMargin: 8
            spacing: 4
            RowLayout {
                Layout.fillWidth: true
                spacing: 10
                Text { Layout.fillWidth: true
                       text: table.positions.length === table.totalCount ? qsTr("%1 Positionen").arg(table.totalCount)
                                                                         : qsTr("%1 von %2 Positionen").arg(table.positions.length).arg(table.totalCount)
                       font.pixelSize: Theme.callout; font.weight: Font.DemiBold; color: Theme.secondary }
                Text { Layout.preferredWidth: table.wide ? table.valueW : -1; horizontalAlignment: Text.AlignRight
                       text: Fmt.money(footer.value, table.currency); font.pixelSize: Theme.callout; font.weight: Font.DemiBold; font.features: { "tnum": 1 }; color: Theme.text
                       Sensitive { amounts: true } }
                Text { visible: table.wide; Layout.preferredWidth: table.shareW; horizontalAlignment: Text.AlignRight
                       text: DepotMetrics.percent(footer.share * 100, false, 1); font.pixelSize: Theme.callout; font.weight: Font.DemiBold; font.features: { "tnum": 1 }; color: Theme.secondary
                       Sensitive { amounts: true } }
                // amount and percentage like the rows above; the percentage is the sum over the sum of costs
                ColumnLayout {
                    visible: table.wide
                    Layout.preferredWidth: table.gainW
                    spacing: 1
                    Text { Layout.alignment: Qt.AlignRight; text: footer.gain ? DepotMetrics.signedMoney(footer.gain.amountCents, table.currency) : "–"
                           font.pixelSize: Theme.callout; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                           color: footer.gain ? DepotMetrics.tint(footer.gain.amountCents) : Theme.tertiary; Sensitive { amounts: true } }
                    Text { visible: !!footer.gain && footer.gain.percent !== null; Layout.alignment: Qt.AlignRight
                           text: footer.gain && footer.gain.percent !== null ? DepotMetrics.percent(footer.gain.percent, true) : ""
                           font.pixelSize: Theme.callout; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                           color: footer.gain ? DepotMetrics.tint(footer.gain.amountCents) : Theme.tertiary; Sensitive { amounts: true } }
                }
                Item { visible: table.wide; Layout.preferredWidth: table.editW }
            }
            Text {
                visible: table.notesCalculatedGain && table.anyCalculatedGain
                Layout.fillWidth: true; wrapMode: Text.WordWrap
                text: qsTr("GuV teils aus dem Einstandskurs berechnet; Positionen ohne Einstandskurs sind nicht enthalten.")
                font.pixelSize: Theme.caption2; color: Theme.tertiary
            }
        }
    }

    // MARK: context menu – classification, the host's entries, copying
    Component { id: actionEntry; AppMenuItem { property var run; onTriggered: run() } }
    Component { id: actionDivider; AppMenuSeparator {} }
    AppMenu {
        id: rowMenu
        property var position: null
        property var entries: []
        function rebuild() {
            for (const o of entries) removeItem(o)
            const built = []
            const actions = table.rowActions && position ? table.rowActions(position) : []
            for (const a of actions) {
                if (a.separator) built.push(actionDivider.createObject(null))
                else built.push(actionEntry.createObject(null, { text: a.title, run: a.action }))
            }
            built.forEach((o, i) => insertItem(i + 3, o))
            entries = built
        }
        AppMenuItem { text: qsTr("Stammdaten bearbeiten"); icon.name: SF.icon("pencil")
                      visible: !!rowMenu.position && !!rowMenu.position.asset.classification.security_key; height: visible ? implicitHeight : 0
                      onTriggered: table.classify(rowMenu.position) }
        AppMenuItem { text: qsTr("Wertverlauf anzeigen"); icon.name: SF.icon("chart.xyaxis.line")
                      visible: table.hasHistory(rowMenu.position); height: visible ? implicitHeight : 0
                      onTriggered: table.historyRequested(rowMenu.position) }
        AppMenuItem { text: qsTr("Einstandskurs bearbeiten …"); icon.name: SF.icon("eurosign")
                      visible: table.editsPurchasePrice(rowMenu.position); height: visible ? implicitHeight : 0
                      onTriggered: table.purchasePriceEdit(rowMenu.position) }
        AppMenuItem { text: qsTr("Position bearbeiten …"); icon.name: SF.icon("pencil")
                      visible: table.ownPositionEdit !== null; height: visible ? implicitHeight : 0
                      onTriggered: table.ownPositionEdit.edit(rowMenu.position) }
        AppMenuItem { text: qsTr("Position löschen …"); icon.name: SF.icon("trash")
                      visible: table.ownPositionEdit !== null; height: visible ? implicitHeight : 0
                      onTriggered: table.ownPositionEdit.remove(rowMenu.position) }
        // IsinCopyMenuItem, IsinSearchButton (#3096)
        AppMenuItem { text: qsTr("ISIN kopieren"); icon.name: SF.icon("number"); enabled: AppModel.exportAllowed
                      visible: !!rowMenu.position && rowMenu.position.holding.isin !== ""; height: visible ? implicitHeight : 0
                      onTriggered: AppModel.copyHoldings(rowMenu.position.holding.isin) }
        // TickerCopyMenuItem (#3694)
        AppMenuItem { text: qsTr("Tickersymbol kopieren"); icon.name: SF.icon("chart.xyaxis.line"); enabled: AppModel.exportAllowed
                      visible: !!rowMenu.position && SecuritySymbols.ticker(rowMenu.position.holding.isin) !== ""; height: visible ? implicitHeight : 0
                      onTriggered: AppModel.copyHoldings(SecuritySymbols.ticker(rowMenu.position.holding.isin)) }
        AppMenuItem { text: qsTr("Aktivitäten anzeigen"); icon.name: SF.icon("list.bullet")
                      visible: table.showsActivities && !!rowMenu.position && rowMenu.position.identifier !== ""; height: visible ? implicitHeight : 0
                      onTriggered: table.activitiesRequested(rowMenu.position) }
        AppMenuItem { text: qsTr("ISIN bei DuckDuckGo suchen"); icon.name: SF.icon("magnifyingglass"); enabled: AppModel.exportAllowed
                      visible: !!rowMenu.position && DepotMetrics.isinSearchUrl(rowMenu.position.holding.isin) !== ""; height: visible ? implicitHeight : 0
                      onTriggered: DepotMetrics.searchIsin(rowMenu.position.holding.isin) }
        // figures leave the app only while privacy mode is off and the vault is open (AppModel.exportAllowed)
        AppMenuItem { text: qsTr("Position kopieren"); icon.name: SF.icon("doc.on.doc"); enabled: AppModel.exportAllowed
                      onTriggered: AppModel.copyHoldings(DepotMetrics.clipboardLine(rowMenu.position.holding, table.currency, rowMenu.position)) }
        AppMenuItem { text: qsTr("Alle Positionen kopieren"); icon.name: SF.icon("doc.on.doc"); enabled: AppModel.exportAllowed
                      onTriggered: if (AppModel.exportAllowed) table.copyAll() }
    }

    // MARK: parts
    component HeadLabel: Text {
        property string title
        text: title; horizontalAlignment: Text.AlignRight; elide: Text.ElideRight
        font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.secondary
    }
    component SortHeader: Item {
        id: sh
        property string title
        property string key
        property bool trailing: false
        readonly property bool active: table.sort.key === key
        implicitHeight: shRow.implicitHeight; implicitWidth: shRow.implicitWidth
        RowLayout {
            id: shRow
            anchors.right: sh.trailing ? parent.right : undefined
            anchors.left: sh.trailing ? undefined : parent.left
            spacing: 3
            Text { text: sh.title; font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: sh.active ? Theme.text : Theme.secondary }
            SFIcon { symbol: "chevron.down"; rotation: table.sort.ascending ? 180 : 0; size: 8; color: Theme.text; opacity: sh.active ? 1 : 0 }
        }
        MouseArea { id: shArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                    onClicked: table.sortRequested(DepotMetrics.toggledSort(table.sort, sh.key)) }
        ToolTip.visible: shArea.containsMouse; ToolTip.delay: 600; ToolTip.text: qsTr("Nach dieser Spalte sortieren")
        // a Button on the Mac: Tab reaches it, Space / Return sorts
        activeFocusOnTab: true
        Keys.onSpacePressed: table.sortRequested(DepotMetrics.toggledSort(table.sort, sh.key))
        Keys.onReturnPressed: table.sortRequested(DepotMetrics.toggledSort(table.sort, sh.key))
        Keys.onEnterPressed: table.sortRequested(DepotMetrics.toggledSort(table.sort, sh.key))
        Rectangle { visible: sh.activeFocus; anchors.fill: shRow; anchors.margins: -2
                    radius: 4; color: "transparent"; border.width: 2; border.color: Theme.accent }
        Accessible.onPressAction: table.sortRequested(DepotMetrics.toggledSort(table.sort, sh.key))
        Accessible.role: Accessible.ColumnHeader
        Accessible.name: title
        Accessible.description: active ? (table.sort.ascending ? qsTr("aufsteigend sortiert") : qsTr("absteigend sortiert")) : ""
    }
    /// PositionLogoIcon (#2231): the logo of the ETF issuer or company, else the symbol of the
    /// class, so the rows keep their grid while a logo loads. With logos off no tile at all.
    component PositionLogo: InstitutionLogo {
        property var p
        visible: MerchantLogos.positionLogos
        domain: visible ? (MerchantLogos.positionDomain(p) || "") : ""
        symbol: MerchantLogos.positionSymbol(p.asset.classification)
        // like the name next to it: hidden when labels are requested
        Sensitive { labels: true }
    }
    component NameBlock: ColumnLayout {
        id: nb
        property var p
        spacing: 2
        Text { text: nb.p.displayName; textFormat: Text.PlainText; Layout.fillWidth: true; elide: Text.ElideRight
               font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text
               Sensitive { labels: !nb.p.isOwnItem } }
        RowLayout {
            Layout.fillWidth: true
            spacing: 3
            Text { visible: nb.p.identifier !== ""; text: nb.p.identifier; font.pixelSize: Theme.callout; color: Theme.secondary; Sensitive {} }
            IsinCopyButton { visible: nb.p.holding.isin !== ""; isin: nb.p.holding.isin }
            Text { readonly property string ticker: SecuritySymbols.ticker(nb.p.holding.isin)
                   visible: ticker !== ""; text: "· " + ticker; font.pixelSize: Theme.callout; color: Theme.secondary; Sensitive {} }
            Text { visible: nb.p.identifier !== ""; text: "·"; font.pixelSize: Theme.callout; color: Theme.secondary }
            Text { text: AssetClassification.compactTitle(nb.p.asset.classification); font.pixelSize: Theme.callout; color: Theme.secondary
                   Layout.fillWidth: !depotText.visible; elide: Text.ElideRight
                   Sensitive { labels: true }
                   HoverHandler { id: classHover }
                   ToolTip.visible: classHover.hovered; ToolTip.delay: 600; ToolTip.text: AssetClassification.sourceDescription(nb.p.asset.classification) }
            Text { id: depotText; readonly property var label: table.depotLabel ? table.depotLabel(nb.p) : null
                   visible: !!label; text: "· " + (label || ""); Layout.fillWidth: true; elide: Text.ElideRight
                   font.pixelSize: Theme.callout; color: Theme.secondary; Sensitive {} }
        }
    }
    component GainBlock: ColumnLayout {
        id: gb
        property var p
        spacing: 1
        Text { visible: !!gb.p.gain; Layout.alignment: Qt.AlignRight; text: gb.p.gain ? DepotMetrics.signedMoney(gb.p.gain.cents, table.currency) : ""
               font.pixelSize: Theme.callout; font.features: { "tnum": 1 }; color: gb.p.gain ? DepotMetrics.tint(gb.p.gain.cents) : Theme.text
               Sensitive { amounts: true } }
        Text { visible: !!gb.p.gain && gb.p.gain.percent !== null; Layout.alignment: Qt.AlignRight
               text: gb.p.gain && gb.p.gain.percent !== null ? DepotMetrics.percent(gb.p.gain.percent, true) : ""
               font.pixelSize: Theme.callout; font.features: { "tnum": 1 }; color: gb.p.gain ? DepotMetrics.tint(gb.p.gain.cents) : Theme.text
               Sensitive { amounts: true } }
        Text { visible: !gb.p.gain; Layout.alignment: Qt.AlignRight; text: "–"; font.pixelSize: Theme.callout; color: Theme.tertiary }
        HoverHandler { id: gainHover }
        ToolTip.visible: gainHover.hovered; ToolTip.delay: 600
        ToolTip.text: !gb.p.gain ? qsTr("Kein Einstandskurs geliefert") : gb.p.gain.reported ? qsTr("Unrealisierte GuV laut Bank") : qsTr("Aus dem Einstandskurs berechnet")
    }
    /// The chart button (only with a value history) beside the pencil.
    component RowButtons: RowLayout {
        id: rb
        property var p
        spacing: 0
        IconButton {
            visible: DepotMetrics.isinSearchUrl(rb.p.holding.isin) !== ""
            enabled: AppModel.exportAllowed
            symbol: "magnifyingglass"; symbolSize: 12
            implicitWidth: 22; implicitHeight: 22
            onClicked: DepotMetrics.searchIsin(rb.p.holding.isin)
            ToolTip.visible: hovered; ToolTip.delay: 600; ToolTip.text: qsTr("ISIN bei DuckDuckGo suchen")
            Accessible.name: qsTr("ISIN bei DuckDuckGo suchen")
        }
        Item {
            visible: table.hasHistory(rb.p)
            implicitWidth: 22; implicitHeight: 22
            IconButton {
                anchors.centerIn: parent
                symbol: "chart.xyaxis.line"; symbolSize: 12
                onClicked: table.historyRequested(rb.p)
                ToolTip.visible: hovered; ToolTip.delay: 600; ToolTip.text: qsTr("Wertverlauf anzeigen")
                Accessible.name: qsTr("Wertverlauf anzeigen")
            }
        }
        EditButton { p: rb.p }
    }
    /// Edits asset class and instrument; only where the position has a stable classification key.
    /// Where the purchase price may be set too (#1987), the pencil is a menu with both.
    component EditButton: Item {
        id: eb
        property var p
        readonly property bool classifies: !!eb.p.asset.classification.security_key
        readonly property bool prices: table.editsPurchasePrice(eb.p)
        readonly property bool own: table.ownPositionEdit !== null
        readonly property bool menu: eb.prices || eb.own
        implicitWidth: 22; implicitHeight: 22
        IconButton {
            anchors.centerIn: parent
            visible: eb.classifies || eb.menu
            symbol: "pencil"; symbolSize: 12
            onClicked: eb.menu ? editMenu.popup(this, 0, height) : table.classify(eb.p)
            ToolTip.visible: hovered; ToolTip.delay: 600
            ToolTip.text: eb.menu ? qsTr("Position bearbeiten") : qsTr("Stammdaten bearbeiten")
            Accessible.name: eb.menu ? qsTr("Position bearbeiten") : qsTr("Stammdaten bearbeiten")
        }
        AppMenu {
            id: editMenu
            AppMenuItem { text: qsTr("Stammdaten bearbeiten"); icon.name: SF.icon("pencil")
                          visible: eb.classifies; height: visible ? implicitHeight : 0
                          onTriggered: table.classify(eb.p) }
            AppMenuItem { text: qsTr("Einstandskurs bearbeiten …"); icon.name: SF.icon("eurosign")
                          visible: eb.prices; height: visible ? implicitHeight : 0
                          onTriggered: table.purchasePriceEdit(eb.p) }
            AppMenuItem { text: qsTr("Position bearbeiten …"); icon.name: SF.icon("pencil")
                          visible: eb.own; height: visible ? implicitHeight : 0
                          onTriggered: table.ownPositionEdit.edit(eb.p) }
            AppMenuItem { text: qsTr("Position löschen …"); icon.name: SF.icon("trash")
                          visible: eb.own; height: visible ? implicitHeight : 0
                          onTriggered: table.ownPositionEdit.remove(eb.p) }
        }
    }
    component DetailLine: RowLayout {
        id: dl
        property string title
        property string value
        property color tint: Theme.text
        Layout.fillWidth: true
        Text { text: dl.title; font.pixelSize: Theme.callout; color: Theme.secondary }
        Item { Layout.fillWidth: true; Layout.minimumWidth: 12 }
        Text { text: dl.value; font.pixelSize: Theme.callout; font.features: { "tnum": 1 }; color: dl.tint; horizontalAlignment: Text.AlignRight
               Sensitive { amounts: true } }
    }
}
