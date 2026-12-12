import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// BookingHeaderCustomizeWindow.swift (#2876): Darstellung › Kopfleiste anpassen … – which account
// details the header shows, which controls the filter row of the booking list shows, in which
// order, and where separators stand (BookingHeaderLayout.qml). Window("Kopfleiste anpassen"), 400 × 680.
ApplicationWindow {
    id: win
    Binding on palette { when: Theme.forced !== ""; value: Theme.forcedPalette }
    font.pointSize: Theme.controlPointSize   // appTextSize (#343)
    title: qsTr("Kopfleiste anpassen")
    width: 400; height: 680
    minimumWidth: 340; minimumHeight: 360
    color: Theme.canvas
    visible: true
    onClosing: BookingHeaderLayout.showCustomizer = false
    // `.onChange(of: model.isUnlocked)`: closes with the vault
    Connections { target: AppModel; function onIsUnlockedChanged() { if (!AppModel.isUnlocked) BookingHeaderLayout.showCustomizer = false } }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0
        ListView {
            id: list
            Layout.fillWidth: true; Layout.fillHeight: true
            clip: true
            topMargin: 12; bottomMargin: 8
            model: BookingHeaderLayout.rows
            ScrollBar.vertical: AppScrollBar {}
            header: ColumnLayout {
                width: list.width
                spacing: 6
                Text { Layout.leftMargin: 16; text: qsTr("Kontoinformationen"); font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.secondary }
                Repeater {
                    model: BookingHeaderLayout.infoToggles
                    CheckBox {
                        required property var modelData
                        Layout.leftMargin: 12; implicitHeight: 30
                        text: modelData.title
                        checked: BookingHeaderLayout.infoShown(modelData.key)
                        onToggled: { BookingHeaderLayout.setInfo(modelData.key, checked); checked = Qt.binding(() => BookingHeaderLayout.infoShown(modelData.key)) }
                        ToolTip.visible: hovered && !!modelData.help; ToolTip.delay: 600; ToolTip.text: modelData.help || ""
                    }
                }
                Text { Layout.leftMargin: 16; Layout.topMargin: 10; text: qsTr("Schaltflächen"); font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.secondary }
                IconButton {
                    Layout.leftMargin: 10; Layout.bottomMargin: 4
                    symbol: "plus"; symbolSize: 12; text: qsTr("Trennbalken hinzufügen")
                    onClicked: BookingHeaderLayout.addSeparator()
                }
            }
            delegate: Item {
                id: row
                required property string modelData
                readonly property bool separator: BookingHeaderLayout.isSeparator(modelData)
                width: list.width; height: 30
            RowLayout {
                anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 14
                spacing: 4
                CheckBox {
                    visible: !row.separator
                    Layout.fillWidth: true
                    text: BookingHeaderLayout.title(row.modelData)
                    checked: BookingHeaderLayout.isShown(row.modelData)
                    // the click flipped `checked`: store it, then back to the binding
                    onToggled: { BookingHeaderLayout.setShown(row.modelData, checked); checked = Qt.binding(() => BookingHeaderLayout.isShown(row.modelData)) }
                }
                RowLayout {
                    visible: row.separator
                    Layout.fillWidth: true
                    spacing: 6
                    Layout.leftMargin: 6
                    SFIcon { symbol: "line.vertical"; size: 14; color: Theme.secondary }
                    Text { text: qsTr("Trennbalken"); font.pixelSize: Theme.body; color: Theme.secondary }
                    IconButton {
                        symbol: "trash"; symbolSize: 13
                        ToolTip.text: qsTr("Trennbalken entfernen")
                        onClicked: BookingHeaderLayout.removeSeparator(row.modelData)
                    }
                    Item { Layout.fillWidth: true }
                }
                IconButton {
                    symbol: "chevron.up"; symbolSize: 12
                    enabled: BookingHeaderLayout.canMove(row.modelData, -1)
                    ToolTip.text: qsTr("Nach oben")
                    onClicked: BookingHeaderLayout.move(row.modelData, -1)
                }
                IconButton {
                    symbol: "chevron.down"; symbolSize: 12
                    enabled: BookingHeaderLayout.canMove(row.modelData, 1)
                    ToolTip.text: qsTr("Nach unten")
                    onClicked: BookingHeaderLayout.move(row.modelData, 1)
                }
            }
            }
        }
        Text {
            Layout.fillWidth: true; Layout.margins: 16
            text: qsTr("Das erste eingeblendete Element steht ganz links.")
            wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
        }
        Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.border }
        RowLayout {
            Layout.fillWidth: true; Layout.margins: 16
            Button { text: qsTr("Standard wiederherstellen"); enabled: !BookingHeaderLayout.allStandard; onClicked: BookingHeaderLayout.restoreDefaults() }
            Item { Layout.fillWidth: true }
            Button { text: qsTr("Fertig"); highlighted: true; onClicked: BookingHeaderLayout.showCustomizer = false }
        }
    }
    Shortcut { sequences: ["Return", "Enter"]; onActivated: BookingHeaderLayout.showCustomizer = false }
    Shortcut { sequence: "Escape"; onActivated: BookingHeaderLayout.showCustomizer = false }
}
