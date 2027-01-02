import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// BookingDetailView.swift › BookingTextEditButton: corrects counterparty and purpose of a booking.
IconButton {
    id: button
    property var booking: null
    /// only the pencil (SimpleInspector.qml, beside the merchant name)
    property bool iconOnly: false
    text: iconOnly ? "" : qsTr("Text bearbeiten …")
    symbol: "pencil"; symbolSize: 12
    display: AbstractButton.TextBesideIcon; font.pixelSize: Theme.caption
    ToolTip.text: qsTr("Gegenpartei und Verwendungszweck korrigieren"); ToolTip.visible: hovered
    Accessible.name: qsTr("Text bearbeiten …")
    onClicked: { editPopup.target = booking; nameField.text = booking.counterparty; purposeField.text = booking.purpose; editPopup.open() }
    // another booking is selected meanwhile (a search from the toolbar): its text is not the one in the fields
    onBookingChanged: if (editPopup.target !== null && (booking === null || booking.id !== editPopup.target.id)) editPopup.close()
    Popup {
        id: editPopup
        /// The booking whose text is edited: the selection can move on while the popup is open.
        property var target: null
        // ReportDialogs.swift › capturablePopover (#384): drawn into the bug report picture
        onOpened: ReportDialogs.track(editPopup)
        onClosed: { ReportDialogs.untrack(editPopup); target = null }
        Component.onDestruction: ReportDialogs.untrack(editPopup)
        y: parent.height; x: parent.width - width
        margins: 8
        width: 340; padding: 14
        ColumnLayout {
            anchors.fill: parent; spacing: 8
            Text { text: qsTr("Gegenpartei"); font.pixelSize: Theme.caption; color: Theme.secondary }
            TextField { id: nameField; Layout.fillWidth: true; Sensitive {} }
            Text { text: qsTr("Verwendungszweck"); font.pixelSize: Theme.caption; color: Theme.secondary }
            TextArea { id: purposeField; Layout.fillWidth: true; Layout.preferredHeight: 90; wrapMode: TextEdit.Wrap; Sensitive {} }
            RowLayout {
                Item { Layout.fillWidth: true }
                Button { text: qsTr("Abbrechen"); onClicked: editPopup.close() }
                Button { text: qsTr("Speichern"); highlighted: true
                         onClicked: { if (editPopup.target !== null) AppModel.updateText(editPopup.target, nameField.text, purposeField.text); editPopup.close() } }
            }
        }
    }
}
