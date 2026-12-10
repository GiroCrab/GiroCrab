import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Dialogs

// HeaderBand.swift › HeaderBandColorButton + HeaderBandColorPicker: the palette button at the end
// of the chart row opens the band colour picker. The popover keeps the app's colours, not the band's.
IconButton {
    id: button
    onBand: true
    symbol: "paintpalette"
    symbolSize: 14
    ToolTip.text: qsTr("Farbe des Kopfbereichs"); ToolTip.visible: hovered; ToolTip.delay: 600
    Accessible.name: qsTr("Farbe des Kopfbereichs")
    onClicked: picker.open()

    Popup {
        id: picker
        y: button.height + 6
        x: Math.min(0, button.width - width)
        padding: 14
        width: 260 * Theme.textScale
        // focused on open, so Escape closes it right away (CloseOnEscape needs the active focus)
        focus: true
        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent
        background: Rectangle { radius: 9; color: Theme.card; border.color: Theme.border }
        contentItem: ColumnLayout {
            spacing: 10
            Text { text: qsTr("Farbe des Kopfbereichs"); font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text }
            Flow {
                Layout.fillWidth: true
                spacing: 8
                Repeater {
                    model: HeaderBand.presets
                    Rectangle {
                        id: dot
                        required property var modelData
                        readonly property bool chosen: modelData.hex === HeaderBand.hex
                        width: 22; height: 22; radius: 11
                        color: HeaderBand.fill(modelData.hex, Theme.dark)
                        border.color: Theme.border
                        // a check mark in the colour that reads on the dot
                        Text { visible: dot.chosen; anchors.centerIn: parent; text: "✓"; font.pixelSize: Theme.caption; font.weight: Font.Bold
                               color: HeaderBand.isDark(dot.modelData.hex, Theme.dark) ? "#FFFFFF" : Theme.shade("text", false) }
                        HoverHandler { id: dotHover; cursorShape: Qt.PointingHandCursor }
                        ToolTip.visible: dotHover.hovered; ToolTip.delay: 600; ToolTip.text: modelData.name
                        TapHandler { onTapped: HeaderBand.choose(dot.modelData.hex) }
                        // a button for the keyboard too: Tab reaches it, Space / Return picks it
                        activeFocusOnTab: true
                        Keys.onSpacePressed: HeaderBand.choose(dot.modelData.hex)
                        Keys.onReturnPressed: HeaderBand.choose(dot.modelData.hex)
                        Keys.onEnterPressed: HeaderBand.choose(dot.modelData.hex)
                        Rectangle { visible: dot.activeFocus; anchors.fill: parent; anchors.margins: -3; radius: width / 2
                                    color: "transparent"; border.width: 2; border.color: Theme.accent }
                        Accessible.role: Accessible.Button
                        Accessible.name: modelData.name
                        Accessible.checked: chosen
                        Accessible.onPressAction: HeaderBand.choose(dot.modelData.hex)
                    }
                }
            }
            Button {
                text: qsTr("Eigene Farbe")
                // created on first use: an eager dialog stalls the view on some desktops
                onClicked: { dialogLoader.active = true; dialogLoader.item.selectedColor = HeaderBand.color; dialogLoader.item.open() }
            }
            Text { text: qsTr("Bei hellen Farben wird die Schrift dunkel."); font.pixelSize: Theme.caption; color: Theme.secondary
                   wrapMode: Text.WordWrap; Layout.fillWidth: true }
        }
    }
    Loader {
        id: dialogLoader
        active: false
        sourceComponent: ColorDialog {
            title: qsTr("Eigene Farbe")
            onAccepted: {
                const c = selectedColor
                HeaderBand.choose(HeaderBand.hexString([c.r, c.g, c.b]))
            }
        }
    }
}
