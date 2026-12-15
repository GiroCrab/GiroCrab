import QtQuick

// The column header or total row of a table card in the day band's colour (DepotPositionsTable.swift
// › `.background(Theme.dayBand)`), rounded with the card at its top or bottom, 1 px in from its border.
Item {
    id: band
    /// at the card's top (header) or bottom (totals)
    property bool atTop: true
    x: 1
    width: parent.width - 2
    Rectangle { anchors.fill: parent; radius: 11; color: Theme.dayBand }
    // square on the side away from the card's edge
    Rectangle { width: parent.width; height: Math.min(11, parent.height); color: Theme.dayBand
                y: band.atTop ? parent.height - height : 0 }
}
