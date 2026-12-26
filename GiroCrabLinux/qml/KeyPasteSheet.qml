import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// SettingsView.swift › KeyPasteSheet: paste the vault key (Base64 or Hex). Linux: rekeys the
// open vault to it, or – while the vault is locked because the key is missing from the
// keyring – checks it against the vault file and stores it in the Secret Service.
Sheet {
    id: sheet
    sheetWidth: 440
    // in AppModel, so a running import and its warning survive closing the sheet
    readonly property string error: AppModel.keyImportError
    readonly property bool busy: AppModel.keyImportBusy
    readonly property bool valid: {
        const t = field.text.trim()
        return /^[0-9a-fA-F]{64}$/.test(t) || (/^[A-Za-z0-9+/]{43}=$/.test(t))
    }
    // after a warning the key it is about is offered again, hidden like any pasted key
    onAboutToShow: { field.text = AppModel.keyImportPending; field.forceActiveFocus(); AppModel.keyPasteOpen = true }
    // not in onClosed: that comes only after the exit transition, a failure meanwhile needs the alert
    onAboutToHide: AppModel.keyPasteOpen = false
    onClosed: field.text = ""
    // an import that fails after the sheet was reopened: the warning gets its key into the field
    Connections { target: AppModel; function onKeyImportPendingChanged() { field.text = AppModel.keyImportPending } }
    // the settings window may go away with the sheet open
    Component.onDestruction: AppModel.keyPasteOpen = false
    function apply() {
        if (!valid || busy) return
        AppModel.importVaultKey(field.text, () => sheet.close())
    }
    ColumnLayout {
        width: sheet.availableWidth
        spacing: 12
        Text { text: qsTr("Tresor-Schlüssel einfügen"); font.pixelSize: Theme.body + 2; font.weight: Font.Bold; color: Theme.text }
        Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.callout + 1; color: Theme.secondary
               text: qsTr("Fügen Sie den gesicherten Schlüssel ein (Einstellungen › Sicherheit › „Tresor-Schlüssel anzeigen …“ auf dem anderen Rechner). Er wird im Schlüsselbund gespeichert, nie neben der Tresordatei.") }
        // read-only while importing: a warning about "the pasted key" must mean the key shown
        TextField { id: field; Layout.fillWidth: true; readOnly: sheet.busy; echoMode: TextInput.Password; placeholderText: qsTr("Schlüssel (Base64 oder Hex)"); onAccepted: sheet.apply() }
        Text { visible: sheet.error !== ""; text: sheet.error; Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.negative }
        RowLayout {
            Layout.fillWidth: true
            Button { text: qsTr("Abbrechen"); onClicked: sheet.close() }
            // the kept key cannot be copied from the hidden field, nor exported while the keyring lacks it
            Button { visible: AppModel.keyImportPending !== ""; text: qsTr("Tresor-Schlüssel kopieren"); onClicked: AppModel.copySecret(AppModel.keyImportPending) }
            Item { Layout.fillWidth: true }
            BusyIndicator { visible: sheet.busy; running: sheet.busy; implicitWidth: 20; implicitHeight: 20 }
            Button { text: qsTr("Übernehmen"); highlighted: true; enabled: sheet.valid && !sheet.busy; onClicked: sheet.apply() }
        }
    }
}
