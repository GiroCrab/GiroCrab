import QtQuick

// DepotPositionsTable.swift / DepotActivitiesView.swift: the row tints of a table card, drawn
// behind its rows (the rows lie in a layout at the card's top left and keep their own background
// free for the selection).
// Odd rows take the alternate tint, like the booking list; 1 px in from the card's border.
Repeater {
    id: stripes
    /// the Repeater that builds the rows
    required property Repeater rows
    /// the card has no band above the first or below the last row: round those with the card (Item.clip is square)
    property bool roundTop: false
    property bool roundBottom: false
    model: rows.count
    /// itemAt() notifies nothing: re-read the rows whenever the Repeater builds or drops one (a new sort)
    property int revision: 0
    property Connections watch: Connections {
        target: stripes.rows
        function onItemAdded() { stripes.revision++ }
        function onItemRemoved() { stripes.revision++ }
    }
    Item {
        id: stripe
        required property int index
        readonly property Item row: stripes.revision >= 0 ? stripes.rows.itemAt(index) : null
        /// the first or last row at the card's edge (no header or totals band there): rounded with the card
        readonly property bool roundsTop: index === 0 && stripes.roundTop
        readonly property bool roundsBottom: index === stripes.count - 1 && stripes.roundBottom
        readonly property color tint: index % 2 === 1 ? Theme.rowAlternate : Theme.row
        visible: row !== null && row.visible
        x: 1; y: row ? row.y : 0
        width: parent.width - 2; height: row ? row.height : 0
        Rectangle { anchors.fill: parent; radius: stripe.roundsTop || stripe.roundsBottom ? 11 : 0; color: stripe.tint }
        // square on the edges that are not rounded
        Rectangle { visible: stripe.roundsBottom && !stripe.roundsTop; width: parent.width; height: Math.min(11, parent.height); color: stripe.tint }
        Rectangle { visible: stripe.roundsTop && !stripe.roundsBottom; width: parent.width; height: Math.min(11, parent.height)
                    y: parent.height - height; color: stripe.tint }
    }
}
