import QtQuick

// A booking row while it loads (BookingStreamView): grey bars in the card, a shimmer running
// across. `shimmer` (0 → 1) is shared by all rows, so they move together.
Rectangle {
    id: sk
    property real shimmer: 0
    color: Theme.card; border.color: Theme.border
    Rectangle { x: 14; y: (parent.height - 36) / 2; width: 36; height: 36; radius: 18; color: Theme.neutralTile }
    Rectangle { x: 62; y: parent.height / 2 - 12; width: parent.width * 0.32; height: 10; radius: 5; color: Theme.neutralTile }
    Rectangle { x: 62; y: parent.height / 2 + 4; width: parent.width * 0.2; height: 8; radius: 4; color: Theme.neutralTile }
    Rectangle { anchors.right: parent.right; anchors.rightMargin: 14; y: parent.height / 2 - 5; width: 70; height: 10; radius: 5; color: Theme.neutralTile }
    Rectangle {
        width: Math.min(parent.width * 0.3, 260); height: parent.height - 2; y: 1
        x: 1 + (parent.width - width - 2) * sk.shimmer
        opacity: Math.sin(Math.PI * sk.shimmer)
        gradient: Gradient {
            orientation: Gradient.Horizontal
            GradientStop { position: 0; color: "transparent" }
            GradientStop { position: 0.5; color: Qt.rgba(1, 1, 1, Theme.dark ? 0.06 : 0.5) }
            GradientStop { position: 1; color: "transparent" }
        }
    }
}
