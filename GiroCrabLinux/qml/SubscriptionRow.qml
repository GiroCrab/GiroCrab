import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// SubscriptionRow.swift: one subscription of „Abos & Verträge“ (#1787): icon, name, contract status,
// amount. A click selects it (fields and bookings in the inspector). A coloured bar marks a deadline
// within 30 days (warning) and a cancelled contract that still runs (inflow); one that is over is struck through.
AbstractButton {
    id: row
    property var entry: null
    readonly property var item: entry ? entry.item : null
    readonly property bool selected: item !== null && Subscriptions.selectedID === item.id
    readonly property color attentionColor: !item ? "transparent" : item.attention === "deadlineSoon" ? Theme.warning
                                            : item.attention === "cancelledRunning" ? Theme.inflow : "transparent"
    readonly property bool hasAttention: item !== null && (item.attention === "deadlineSoon" || item.attention === "cancelledRunning")
    readonly property string basis: Subscriptions.prefs.basis
    readonly property var lastBooking: item ? (Subscriptions.bookings[item.id] || [])[0] || null : null

    implicitHeight: content.implicitHeight + 21
    focusPolicy: Qt.TabFocus
    onClicked: Subscriptions.selectedID = item.id
    Accessible.name: item ? AppModel.masking(item.name) : ""

    function day(d) { return Fmt.medium(Fmt.iso(d)) }

    background: Item {
        Rectangle {
            anchors.fill: parent; anchors.bottomMargin: 1
            radius: 8
            color: row.selected ? Theme.selection : row.hasAttention ? Qt.alpha(row.attentionColor, 0.10) : "transparent"
            border.color: row.activeFocus ? Theme.accent : "transparent"
        }
        Rectangle { visible: row.hasAttention; x: 2; y: 8; width: 3; height: parent.height - 17; radius: 1.5; color: row.attentionColor }
        Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.border }
    }
    contentItem: RowLayout {
        id: content
        spacing: 12
        // SubscriptionIcon: the merchant signet of the latest booking, else a symbol tile
        Item {
            Layout.alignment: Qt.AlignTop; Layout.leftMargin: 10; Layout.topMargin: 10
            implicitWidth: Theme.scaled(36); implicitHeight: Theme.scaled(36)
            opacity: row.item && row.item.isEnded ? 0.5 : 1
            MerchantSignet { visible: row.lastBooking !== null; anchors.fill: parent
                             merchant: row.lastBooking ? row.lastBooking.merchant : null
                             categorySymbol: row.lastBooking ? row.lastBooking.category_symbol : "" }
            Rectangle {
                visible: row.lastBooking === null
                anchors.fill: parent; radius: width * 0.28
                color: Theme.card; border.color: Theme.border
                SFIcon { anchors.centerIn: parent; size: parent.width * 0.45
                         symbol: row.item && row.item.categorySymbol ? row.item.categorySymbol : "repeat" }
            }
        }
        ColumnLayout {
            Layout.fillWidth: true; Layout.topMargin: 10
            spacing: 3
            RowLayout {
                spacing: 6
                Text { text: row.item ? row.item.name : ""; font.pixelSize: Theme.body; font.weight: Font.DemiBold; elide: Text.ElideRight
                       Layout.fillWidth: true
                       font.strikeout: !!row.item && row.item.isEnded; color: row.item && row.item.isEnded ? Theme.secondary : Theme.text
                       Sensitive {} }
                Label { visible: !!row.item && row.item.isManual; text: qsTr("Manuell"); font.pixelSize: Theme.caption2; color: Theme.secondary
                        leftPadding: 5; rightPadding: 5; topPadding: 1; bottomPadding: 1
                        background: Rectangle { radius: height / 2; color: Theme.card } }
            }
            SubscriptionLines { item: row.item }
            Text { visible: !!row.item && row.item.details.note !== ""; text: row.item ? row.item.details.note : ""
                   font.pixelSize: Theme.caption; color: Theme.secondary; elide: Text.ElideRight; Layout.fillWidth: true; maximumLineCount: 1
                   Sensitive {} }
        }
        // amounts: the chosen basis, then the year (the month next to a yearly amount), then the next payment
        ColumnLayout {
            Layout.alignment: Qt.AlignTop; Layout.topMargin: 10; Layout.rightMargin: 10
            spacing: 2
            readonly property string second: row.basis === "yearly" ? "monthly" : "yearly"
            Text {
                Layout.alignment: Qt.AlignRight
                text: row.item ? Fmt.money(Subscriptions.cents(row.item, row.basis), row.item.currency) + " / " + Subscriptions.period(row.item, row.basis) : ""
                font.pixelSize: Theme.body; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                color: !row.item || row.item.isEnded ? Theme.secondary : row.item.amountCents > 0 ? BookingPrefs.positiveColor : BookingPrefs.negativeColor
                Sensitive { amounts: true }
            }
            Text {
                Layout.alignment: Qt.AlignRight
                visible: !!row.item && (row.basis !== "original" || row.item.group !== "yearly")
                text: !row.item ? "" : row.basis === "original" ? Fmt.money(row.item.yearlyCents, row.item.currency) + " / " + qsTr("Jahr")
                      : Fmt.money(Subscriptions.cents(row.item, parent.second), row.item.currency) + " / " + Subscriptions.basisPeriod(parent.second)
                font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.secondary
                Sensitive { amounts: true }
            }
            Text {
                Layout.alignment: Qt.AlignRight
                visible: !!row.item && row.item.nextDue && row.item.isActive
                text: row.item && row.item.nextDue ? qsTr("nächste am %1").arg(Fmt.medium(row.item.nextDue)) : ""
                font.pixelSize: Theme.caption; color: Theme.tertiary
            }
        }
    }
}
