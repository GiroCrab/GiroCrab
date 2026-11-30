import QtQuick
import QtQuick.Layouts

// BookingInlineDetails.swift (#542): the labelled fields of an expanded booking row
// („Kompakt“: the active booking, „Großzügig“: every booking). Uses only the already loaded
// booking: selecting a row never fetches bank data. Equal-width columns keep the labels
// aligned across rows; fewer columns at narrow widths let every value wrap.
GridLayout {
    id: grid
    property var booking: null
    readonly property var fields: booking ? BookingDetails.fields(booking) : []
    readonly property real minimumColumnWidth: 240 * Theme.textScale
    columns: Math.max(1, Math.floor((width + columnSpacing) / (minimumColumnWidth + columnSpacing)))
    readonly property real columnWidth: Math.max(0, (width - (columns - 1) * columnSpacing) / columns)
    columnSpacing: 20 * Theme.textScale
    rowSpacing: 4 * Theme.textScale

    function escaped(s) { return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;") }
    /// The „Kategorie“ field, a button for the category picker (.bookingRowControl()): the row's
    /// MouseArea asks for it, keyboard and screen reader use it directly.
    property Item categoryField: null
    signal categoryActivated(Item field)

    Repeater {
        model: grid.fields
        Text {
            id: field
            required property var modelData
            readonly property bool isCategory: modelData.id === "category"
            Component.onCompleted: if (field.isCategory) grid.categoryField = field
            Component.onDestruction: if (grid.categoryField === field) grid.categoryField = null
            activeFocusOnTab: field.isCategory
            Keys.onReturnPressed: e => { if (field.isCategory) { grid.categoryActivated(field); e.accepted = true } }
            Keys.onEnterPressed: e => { if (field.isCategory) { grid.categoryActivated(field); e.accepted = true } }
            Keys.onSpacePressed: e => { if (field.isCategory) { grid.categoryActivated(field); e.accepted = true } }
            Accessible.role: field.isCategory ? Accessible.Button : Accessible.StaticText
            Accessible.onPressAction: if (field.isCategory) grid.categoryActivated(field)
            Rectangle { visible: field.isCategory && field.activeFocus; anchors.fill: parent; anchors.margins: -2; radius: 4
                        color: "transparent"; border.color: Theme.accent }
            Layout.preferredWidth: grid.columnWidth
            Layout.maximumWidth: grid.columnWidth
            Layout.alignment: Qt.AlignTop
            textFormat: Text.StyledText
            text: "<b>" + grid.escaped(modelData.title) + "</b>: " + grid.escaped(modelData.value).replace(/\n/g, "<br>")
            wrapMode: Text.Wrap
            font.pixelSize: Theme.callout + 1
            color: Theme.secondary
            Sensitive { when: modelData.redaction !== ""; labels: modelData.redaction === "labels" }
        }
    }
}
