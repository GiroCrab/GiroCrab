import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// BookingDetailView.swift › ReceiptCard.purposeText: an Amazon order, one item per line instead of
// the ";" purpose run; an item with a stored ASIN opens its product page (#354).
ColumnLayout {
    id: list
    /// AmazonOrderRef.parse(booking), or null
    property var ref: null
    readonly property var items: ref !== null ? ref.itemList : []
    visible: items.length > 0
    spacing: 2
    Repeater {
        model: list.items
        TextEdit {
            id: amazonItem
            required property int index
            required property string modelData
            readonly property string url: AmazonOrderRef.productURL(list.ref, index)
            text: modelData; readOnly: true; selectByMouse: url === ""
            wrapMode: Text.Wrap; font.pixelSize: Theme.callout + 1; Layout.fillWidth: true
            color: url !== "" ? Theme.accent : Theme.text
            HoverHandler { id: itemHover; enabled: amazonItem.url !== ""; cursorShape: Qt.PointingHandCursor }
            TapHandler { enabled: amazonItem.url !== ""; onTapped: Qt.openUrlExternally(amazonItem.url) }
            ToolTip.visible: itemHover.hovered; ToolTip.delay: 500
            ToolTip.text: qsTr("Produkt auf %1 öffnen").arg(list.ref.domain)
            Sensitive {}
        }
    }
}
