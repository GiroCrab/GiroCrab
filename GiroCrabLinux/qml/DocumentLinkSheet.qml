import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// DocumentsUI.swift › DocumentLinkSheet: „Link hinzufügen …“ in the inspector (#590). A receipt that
// stays in the user's own archive is only linked: GiroCrab stores its address and title and never
// loads the address.
Sheet {
    id: sheet
    property var booking: null
    sheetWidth: 460
    property string error: ""
    readonly property bool valid: AppModel.isWebLink(addressField.text.trim())
    function show(b) { booking = b; addressField.text = ""; titleField.text = ""; error = ""; open(); addressField.forceActiveFocus() }
    function save() {
        if (!valid || !AppModel.isUnlocked || !booking) return
        error = AppModel.attachLink(addressField.text, titleField.text, booking)
        if (error === "") close()
    }
    // another booking, or the vault locked: the address must not land somewhere else
    Connections {
        target: AppModel
        function onSelectedBookingIDChanged() { sheet.close() }
        function onIsUnlockedChanged() { sheet.close() }
    }
    ColumnLayout {
        width: sheet.availableWidth
        spacing: 14
        Text { text: qsTr("Link hinzufügen"); font.pixelSize: Theme.title3; font.weight: Font.Bold; color: Theme.text; Accessible.role: Accessible.Heading }
        GridLayout {
            Layout.fillWidth: true
            columns: 2; columnSpacing: 12; rowSpacing: 8
            Text { text: qsTr("Adresse"); font.pixelSize: Theme.body; color: Theme.text; Layout.alignment: Qt.AlignRight }
            TextField { id: addressField; Layout.fillWidth: true; placeholderText: "https://"; Accessible.name: qsTr("Adresse")
                        inputMethodHints: Qt.ImhUrlCharactersOnly | Qt.ImhNoAutoUppercase
                        onTextEdited: sheet.error = ""; onAccepted: sheet.save(); Sensitive { when: addressField.text !== "" } }
            Text { text: qsTr("Titel (optional)"); font.pixelSize: Theme.body; color: Theme.text; Layout.alignment: Qt.AlignRight }
            TextField { id: titleField; Layout.fillWidth: true; Accessible.name: qsTr("Titel (optional)")
                        onAccepted: sheet.save(); Sensitive { when: titleField.text !== "" } }
        }
        Text { visible: sheet.error !== ""; text: sheet.error; color: Theme.negative; font.pixelSize: Theme.callout
               wrapMode: Text.WordWrap; Layout.fillWidth: true }
        Text { text: qsTr("GiroCrab speichert nur die Adresse und den Titel, nicht das Dokument, und ruft die Adresse nie selbst ab. Sie öffnet sich im Browser.")
               font.pixelSize: Theme.caption; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true }
        RowLayout {
            Item { Layout.fillWidth: true }
            Button { text: qsTr("Abbrechen"); onClicked: sheet.close() }
            Button { text: qsTr("Hinzufügen"); highlighted: true; enabled: sheet.valid && AppModel.isUnlocked; onClicked: sheet.save() }
        }
    }
}
