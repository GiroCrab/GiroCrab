import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// Picker(…).pickerStyle(.segmented) in the macOS look.
Rectangle {
    id: seg
    property var options: []          // [{id, title, help}]; `help`: tooltip and accessible name
    property string current
    property int fontSize: Theme.body
    /// on the header band: its colours (HeaderBand.qml) instead of the app's
    property bool onBand: false
    readonly property QtObject ink: onBand ? HeaderBand : Theme
    signal activated(string id)
    implicitHeight: 24
    implicitWidth: row.implicitWidth + 4
    radius: 6
    color: Theme.withAlpha(ink.secondary, 0.12)
    // Picker("Zeitraum", …) (#571, ff91866): the picker's hidden label goes into Accessible.name
    // at the call site; each segment is a tab that says whether it is chosen and can be pressed.
    Accessible.role: Accessible.PageTabList
    RowLayout {
        id: row
        anchors.fill: parent; anchors.margins: 2
        spacing: 0
        Repeater {
            model: seg.options
            Rectangle {
                required property var modelData
                Layout.fillWidth: true; Layout.fillHeight: true
                implicitWidth: label.implicitWidth + 24
                radius: 5
                color: seg.current === modelData.id ? seg.ink.card : "transparent"
                border.color: seg.current === modelData.id ? seg.ink.border : "transparent"
                Text { id: label; anchors.centerIn: parent; text: modelData.title; font.pixelSize: seg.fontSize; color: seg.ink.text }
                // Tab reaches every segment, Space/Return chooses it (like a native segmented control).
                activeFocusOnTab: true
                Keys.onSpacePressed: seg.activated(modelData.id)
                Keys.onReturnPressed: seg.activated(modelData.id)
                Keys.onEnterPressed: seg.activated(modelData.id)
                Rectangle { visible: parent.activeFocus; anchors.fill: parent; radius: 5
                            color: "transparent"; border.color: Theme.accent; border.width: 2 }
                MouseArea { id: segArea; anchors.fill: parent; hoverEnabled: !!modelData.help; onClicked: seg.activated(modelData.id) }
                ToolTip.visible: !!modelData.help && segArea.containsMouse; ToolTip.delay: 600; ToolTip.text: modelData.help || ""
                Accessible.role: Accessible.PageTab
                Accessible.name: modelData.help || modelData.title
                Accessible.selected: seg.current === modelData.id
                Accessible.onPressAction: seg.activated(modelData.id)
            }
        }
    }
}
