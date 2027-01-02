import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// InspectorSimple.swift › SimpleInspector (#3484): Detailgrad „Einfach“ of the booking inspector –
// head, the split and rule actions, then one-line label/value rows that open their section in
// place, and the note. Refunds, salary, adding documents and „Anpassen“ stay in „Erweitert“.
ColumnLayout {
    id: simple
    property var booking: null
    /// section → Component of its card (InspectorView.cardComponent)
    property var cardComponent: null
    spacing: 14

    /// { row: true }: the rows opened for `openFor`; another booking starts with closed rows,
    /// a reload of the same one keeps them.
    property var openRows: ({})
    property var openFor: null
    function toggle(row) { const next = Object.assign({}, openRows); if (next[row]) delete next[row]; else next[row] = true; openRows = next }
    /// „Tags bearbeiten“ / „Neuer Tag …“ in the list: the row opens, its field then takes the focus (TagsSection).
    function openForTagFocus() { if (booking && TagsModel.pendingTagFocus === booking.id && !openRows.tags) toggle("tags") }
    onBookingChanged: {
        const id = booking ? booking.id : null
        if (id !== openFor) { openFor = id; openRows = {} }
        openForTagFocus()
    }
    Component.onCompleted: openForTagFocus()
    Connections { target: TagsModel; function onPendingTagFocusChanged() { simple.openForTagFocus() } }

    readonly property var stats: AppModel.merchantStats && booking && AppModel.merchantStats.key === booking.merchant.key ? AppModel.merchantStats : null
    readonly property var amazonRef: booking ? AmazonOrderRef.parse(booking) : null

    /// One line: label left, value right with a chevron; a click opens the section below the line.
    component Row: ColumnLayout {
        id: row
        property string name
        property string label
        property string value: ""
        property bool personalLabel: false
        /// what `value` shows: "category", "tags", "amount" or "" (nothing personal)
        property string kind: ""
        property Component content: null
        readonly property bool open: !!simple.openRows[name]
        spacing: 0
        Layout.fillWidth: true
        Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.border }
        AbstractButton {
            id: line
            Layout.fillWidth: true
            implicitHeight: lineRow.implicitHeight + 14
            onClicked: simple.toggle(row.name)
            Accessible.name: (row.personalLabel ? AppModel.masking(row.label) : row.label) + ", " + (row.open ? qsTr("Aufgeklappt") : qsTr("Zugeklappt"))
            HoverHandler { cursorShape: Qt.PointingHandCursor }
            background: Rectangle { radius: 4; color: "transparent"; border.width: line.visualFocus ? 1 : 0; border.color: Theme.accent }
            contentItem: Item {
                RowLayout {
                    id: lineRow
                    anchors.left: parent.left; anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
                    spacing: 8
                    Text { text: row.label; font.pixelSize: Theme.callout + 1; color: Theme.secondary
                           elide: Text.ElideRight; Layout.fillWidth: true; Layout.minimumWidth: 60
                           Sensitive { when: row.personalLabel } }
                    Text { visible: row.value !== ""; text: row.value; font.pixelSize: Theme.callout + 1; font.features: { "tnum": 1 }; color: Theme.text
                           elide: Text.ElideRight; horizontalAlignment: Text.AlignRight; Layout.maximumWidth: line.width * 0.6
                           Sensitive { when: row.kind !== ""; categoryName: row.kind === "category"; tagName: row.kind === "tags"; amounts: row.kind === "amount" } }
                    SFIcon { symbol: "chevron.right"; size: 10; color: Theme.tertiary; rotation: row.open ? 90 : 0 }
                }
            }
        }
        Loader {
            Layout.fillWidth: true; Layout.topMargin: 2; Layout.bottomMargin: active ? 10 : 0
            active: row.open && row.content !== null
            visible: active
            sourceComponent: row.content
            // the section lies in this card, not in one of its own
            onLoaded: {
                if (item.flat !== undefined) { item.flat = true; item.padding = 0 }
                if (row.name === "bankData") item.expanded = true
            }
        }
    }

    Card {
        Layout.fillWidth: true
        ColumnLayout {
            width: parent.width; spacing: 10
            RowLayout {
                spacing: 10
                MerchantSignet { merchant: simple.booking.merchant; categorySymbol: simple.booking.category_symbol; size: 40 }
                ColumnLayout {
                    spacing: 1; Layout.fillWidth: true; Layout.minimumWidth: 0
                    RowLayout {
                        spacing: 4
                        TextEdit { text: simple.booking.merchant.name; readOnly: true; selectByMouse: true; wrapMode: Text.Wrap
                                   font.pixelSize: Theme.title3; font.weight: Font.DemiBold; color: Theme.text
                                   Layout.fillWidth: true; Layout.maximumWidth: Math.ceil(implicitWidth) + 1
                                   Sensitive {} }
                        BookingTextEditButton { booking: simple.booking; iconOnly: true; implicitWidth: 24; implicitHeight: 22 }
                        Item { Layout.fillWidth: true }
                    }
                    Text { text: simple.booking.payment_method; font.pixelSize: Theme.caption; color: Theme.secondary
                           wrapMode: Text.Wrap; Layout.fillWidth: true; Sensitive {} }
                }
            }
            Text { text: Fmt.signed(simple.booking.amount_cents)
                   font.pixelSize: Theme.largeTitle; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                   color: simple.booking.amount_cents > 0 ? Theme.inflow : Theme.outflow
                   Sensitive { amounts: true } }
            Text { text: Fmt.longDate(simple.booking.booking_date) + " · " + simple.booking.account_name
                   font.pixelSize: Theme.caption; color: Theme.secondary; wrapMode: Text.Wrap; Layout.fillWidth: true
                   Sensitive {} }
            TextEdit { visible: simple.booking.clean_purpose !== ""; text: simple.booking.clean_purpose; readOnly: true; selectByMouse: true
                       wrapMode: Text.Wrap; font.pixelSize: Theme.callout + 1; color: Theme.text; Layout.fillWidth: true
                       Sensitive {} }
            // ReceiptActionButtons: side by side while both labels fit, else stacked
            GridLayout {
                id: actions
                readonly property string blocked: AppModel.splitBlockReason(simple.booking)
                Layout.fillWidth: true
                columns: splitButton.implicitWidth + ruleButton.implicitWidth + columnSpacing <= parent.width ? 2 : 1
                columnSpacing: 8; rowSpacing: 6
                Item {   // sees the hover of the disabled button
                    implicitWidth: splitButton.implicitWidth; implicitHeight: splitButton.implicitHeight
                    Layout.fillWidth: true
                    HoverHandler { id: splitHover }
                    Button { id: splitButton; anchors.fill: parent
                             text: simple.booking.split_count > 0 ? qsTr("Aufteilung bearbeiten …") : qsTr("Aufteilen …")
                             icon.name: SF.icon("arrow.triangle.branch")
                             // pending bookings and loan payments linked by hand can't be split (#1662)
                             enabled: actions.blocked === ""
                             ToolTip.visible: splitHover.hovered && actions.blocked !== ""; ToolTip.delay: 600; ToolTip.text: actions.blocked
                             onClicked: AppModel.openSplit(simple.booking) }
                }
                Button { id: ruleButton; Layout.fillWidth: true
                         text: qsTr("Regel erstellen"); icon.name: SF.icon("wand.and.stars")
                         ToolTip.visible: hovered; ToolTip.delay: 600; ToolTip.text: qsTr("Regel für diesen Händler erstellen …")
                         onClicked: AppModel.openRuleEditor(simple.booking) }
            }
        }
    }

    Card {
        Layout.fillWidth: true
        verticalPadding: 8
        ColumnLayout {
            width: parent.width; spacing: 0
            RowLayout {
                Layout.fillWidth: true
                Text { text: qsTr("Geprüft"); font.pixelSize: Theme.callout + 1; color: Theme.secondary; Layout.fillWidth: true }
                Switch { id: checkedSwitch
                         checked: simple.booking.checked; scale: 0.8; transformOrigin: Item.Right
                         Accessible.name: qsTr("Geprüft")
                         onToggled: { AppModel.setChecked(checked, simple.booking); checked = Qt.binding(() => simple.booking.checked) } }
            }
            Row { name: "category"; label: qsTr("Kategorie"); kind: "category"
                  value: simple.booking.category_name || SidebarModel.uncategorizedLabel; content: simple.cardComponent("categories") }
            Row { name: "tags"; label: qsTr("Tags"); kind: "tags"
                  value: (simple.booking.tags || []).map(t => t.name).join(", "); content: simple.cardComponent("tags") }
            Row { name: "recurring"; label: qsTr("Wiederkehrend")
                  value: AppModel.recurringSeries(simple.booking) === null ? qsTr("Nein") : qsTr("Ja"); content: simple.cardComponent("recurring") }
            // documents as links; adding and deleting stay in „Erweitert“. At most three show, the rest is counted.
            Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.border }
            RowLayout {
                id: documentsRow
                readonly property var docs: AppModel.documents(simple.booking)
                Layout.fillWidth: true; Layout.topMargin: 7; Layout.bottomMargin: 7
                spacing: 8
                Text { text: qsTr("Belege"); font.pixelSize: Theme.callout + 1; color: Theme.secondary; Layout.alignment: Qt.AlignTop; Layout.fillWidth: true }
                Text { visible: documentsRow.docs.length === 0; text: "–"; font.pixelSize: Theme.callout + 1; color: Theme.text }
                ColumnLayout {
                    visible: documentsRow.docs.length > 0
                    spacing: 2
                    Repeater {
                        model: documentsRow.docs.slice(0, 3)
                        Text {
                            id: docLink
                            required property var modelData
                            text: modelData.title
                            font.pixelSize: Theme.callout + 1; color: Theme.accent; elide: Text.ElideMiddle
                            horizontalAlignment: Text.AlignRight
                            Layout.alignment: Qt.AlignRight; Layout.maximumWidth: simple.width * 0.55
                            activeFocusOnTab: true
                            font.underline: activeFocus
                            Keys.onReturnPressed: AppModel.quickLook(modelData)
                            Accessible.role: Accessible.Link
                            Accessible.name: AppModel.masking(modelData.title)
                            Accessible.onPressAction: AppModel.quickLook(modelData)
                            HoverHandler { id: docHover; cursorShape: Qt.PointingHandCursor }
                            TapHandler { onTapped: AppModel.quickLook(docLink.modelData) }
                            ToolTip.visible: docHover.hovered; ToolTip.delay: 600; ToolTip.text: qsTr("Beleg öffnen")
                            Sensitive {}
                        }
                    }
                    Text { visible: documentsRow.docs.length > 3; text: qsTr("+ %1 weitere").arg(documentsRow.docs.length - 3)
                           font.pixelSize: Theme.callout + 1; color: Theme.secondary; Layout.alignment: Qt.AlignRight }
                }
            }
            Row { name: "history"; label: qsTr("Bei %1 bisher").arg(simple.booking.merchant.name); personalLabel: true; kind: "amount"
                  value: simple.stats ? simple.stats.count + "× · " + Fmt.money(simple.stats.total_cents) : "–"; content: simple.cardComponent("merchantHistory") }
            Row { name: "parts"; visible: simple.booking.split_count > 0; label: qsTr("Aufgeteilt in %1 Teile").arg(simple.booking.split_count)
                  content: Component { SplitPartList { booking: simple.booking } } }
            Row { name: "items"; visible: simple.amazonRef !== null && simple.amazonRef.itemList.length > 0; label: qsTr("Artikel")
                  content: Component { AmazonItemList { ref: simple.amazonRef } } }
            Row { name: "bankData"; label: qsTr("Bankdaten"); content: simple.cardComponent("rawData") }
        }
    }

    Loader { Layout.fillWidth: true; sourceComponent: simple.cardComponent("note") }
}
