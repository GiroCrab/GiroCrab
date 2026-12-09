import QtQuick

// DepotPositionsTable.swift / DepotActivitiesView.swift: the row tints of a table card, drawn
// behind its rows (the rows lie in a layout at the card's top left and keep their own background
// free for the selection).
// Odd rows take the alternate tint, like the booking list; 1 px in from the card's border.
Repeater {
    id: stripes
    /// the Repeater that builds the rows
    required property Repeater rows
    model: rows.count
    /// itemAt() notifies nothing: re-read the rows whenever the Repeater builds or drops one (a new sort)
    property int revision: 0
    property Connections watch: Connections {
        target: stripes.rows
        function onItemAdded() { stripes.revision++ }
        function onItemRemoved() { stripes.revision++ }
    }
    Rectangle {
        required property int index
        readonly property Item row: stripes.revision >= 0 ? stripes.rows.itemAt(index) : null
        visible: row !== null && row.visible
        x: 1; y: row ? row.y : 0
        width: parent.width - 2; height: row ? row.height : 0
        color: index % 2 === 1 ? Theme.rowAlternate : Theme.row
    }
}
