import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// SubscriptionAddSheet.swift › SubscriptionSymbolPicker (#1787): the tile symbol of a manual
// subscription; "repeat" is the standard one and stored as none.
AbstractButton {
    id: picker
    property string symbol: ""
    signal picked(string symbol)
    readonly property var symbols: [
        "repeat", "play.tv", "music.note", "film", "gamecontroller", "newspaper", "book", "cloud", "lock.shield",
        "shield", "car", "bolt", "flame", "drop", "wifi", "phone", "house", "cart", "dumbbell", "figure.run",
        "heart", "cross.case", "graduationcap", "creditcard", "banknote", "gift", "fork.knife", "pawprint",
        "airplane", "tram"]
    implicitWidth: 36; implicitHeight: 26
    focusPolicy: Qt.TabFocus
    Accessible.name: qsTr("Symbol wählen")
    background: Rectangle { radius: 6; color: Theme.card; border.color: picker.activeFocus ? Theme.accent : Theme.border }
    contentItem: Item { SFIcon { anchors.centerIn: parent; symbol: picker.symbol || "repeat"; size: 16; color: Theme.text } }
    onClicked: popup.open()
    Popup {
        id: popup
        y: picker.height + 4
        padding: 8
        // takes the focus, so Tab reaches the tiles (Space or Return picks one)
        focus: true
        onOpened: { ReportDialogs.track(popup); tiles.itemAt(Math.max(0, picker.symbols.indexOf(picker.symbol || "repeat"))).forceActiveFocus() }
        onClosed: ReportDialogs.untrack(popup)
        Component.onDestruction: ReportDialogs.untrack(popup)
        GridLayout {
            columns: 6; rowSpacing: 6; columnSpacing: 6
            Repeater {
                id: tiles
                model: picker.symbols
                AbstractButton {
                    required property string modelData
                    implicitWidth: 30; implicitHeight: 28
                    focusPolicy: Qt.TabFocus
                    Accessible.name: modelData
                    Keys.onReturnPressed: clicked()
                    Keys.onEnterPressed: clicked()
                    background: Rectangle { radius: 6; color: (picker.symbol || "repeat") === parent.modelData ? Theme.selection : "transparent"
                                            border.color: parent.activeFocus ? Theme.accent : "transparent" }
                    contentItem: Item { SFIcon { anchors.centerIn: parent; symbol: parent.parent.modelData; size: 16; color: Theme.text } }
                    onClicked: { picker.picked(modelData === "repeat" ? "" : modelData); popup.close() }
                }
            }
        }
    }
}
