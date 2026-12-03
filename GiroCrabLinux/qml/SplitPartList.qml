import QtQuick
import QtQuick.Layouts

// BookingListView.swift › SplitPartList (#1662): the parts of a split booking, each with its
// category and amount, in an opened row and in the inspector.
ColumnLayout {
    id: list
    property var booking: null
    readonly property var parts: booking && booking.parts ? booking.parts : []
    visible: parts.length > 0
    spacing: 3
    Repeater {
        model: list.parts
        RowLayout {
            id: partRow
            required property var modelData
            readonly property bool named: partRow.modelData.category_id !== null && partRow.modelData.category_id !== undefined
            Layout.fillWidth: true
            spacing: 6
            SFIcon {
                symbol: partRow.named ? (partRow.modelData.category_symbol || "tag.fill") : "questionmark.folder"
                size: 11
                color: partRow.named ? Theme.readable(partRow.modelData.category_color_hex) : Theme.tertiary
            }
            Text {
                text: partRow.named ? partRow.modelData.category_name : SidebarModel.uncategorizedLabel
                font.pixelSize: Theme.callout + 1; color: Theme.text
                elide: Text.ElideRight
                Sensitive { labels: true; when: partRow.named }
            }
            Text {
                visible: partRow.modelData.note !== ""
                text: partRow.modelData.note
                font.pixelSize: Theme.callout + 1; color: Theme.secondary
                elide: Text.ElideRight; Layout.fillWidth: true
                Sensitive {}
            }
            Item { visible: partRow.modelData.note === ""; Layout.fillWidth: true }
            Text {
                text: list.booking ? Fmt.money(partRow.modelData.amount_cents, list.booking.currency) : ""
                font.pixelSize: Theme.callout + 1; font.features: { "tnum": 1 }; color: Theme.secondary
                Sensitive { amounts: true }
            }
        }
    }
}
