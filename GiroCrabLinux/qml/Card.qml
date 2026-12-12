import QtQuick

// Formatting.swift › CardBackground: card with a 1px hairline border.
// `verticalPadding` overrides the top/bottom inset only (collapsed header cards, GitHub #603).
Rectangle {
    default property alias content: inner.data
    property int padding: 16
    property int verticalPadding: padding
    /// on the header band: no card of its own, the content lies on the band (BookingListView.swift › .headerBand())
    property bool flat: false
    color: flat ? "transparent" : Theme.card
    radius: flat ? 0 : 12
    border.color: Theme.border
    border.width: flat ? 0 : 1
    implicitHeight: inner.childrenRect.height + 2 * verticalPadding
    Item {
        id: inner
        anchors.fill: parent
        anchors.leftMargin: parent.padding; anchors.rightMargin: parent.padding
        anchors.topMargin: parent.verticalPadding; anchors.bottomMargin: parent.verticalPadding
    }
}
