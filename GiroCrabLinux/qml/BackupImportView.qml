import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import QtCore

// BackupImportView.swift: „Vorhandene Daten importieren“ › Datenbank › GiroCrab restores
// a backup from „Tresor sichern …“, like Einstellungen › Sicherheit › „Tresor
// wiederherstellen …“. Unlike the other sources it replaces the vault.
ColumnLayout {
    id: v
    /// The MoneyMoneyImportSheet: close(), source, importRunning.
    property var host
    spacing: 16
    property string filePath: ""
    property bool restoring: false
    property string error: ""

    onRestoringChanged: if (host) host.importRunning = restoring
    function reset() { filePath = ""; password.text = ""; restoring = false; error = "" }
    function forget() { password.text = "" }
    function restore() {
        if (filePath === "" || restoring) return
        restoring = true; error = ""
        question.restore(filePath, password.text, (ok, err) => {
            restoring = false
            if (ok) { password.text = ""; v.host.close() } else error = err
        })
    }

    ImportAssistantHeader {
        title: qsTr("Vorhandene Daten importieren")
        subtitle: qsTr("Wählen Sie, woher die Daten kommen. Die Originaldaten bleiben unverändert.")
    }
    ColumnLayout {
        Layout.fillWidth: true
        Layout.preferredHeight: 470
        spacing: 18
        ImportSourceSection {
            source: v.host ? v.host.source : "backup"
            enabled: !v.restoring
            onChosen: s => v.host.source = s
        }
        FormSection {
            title: qsTr("Datei")
            // Linux: no iCloud Sync, so the Mac's second sentence is left out
            footer: qsTr("Ersetzt alle Daten dieses Tresors durch die Sicherung.")
            ImportFileRow {
                label: qsTr("Sicherung")
                path: v.filePath
                name: v.filePath.split("/").pop()
                onChoose: picker.open()
            }
            FormRow {
                label: qsTr("Passwort")
                TextField {
                    id: password
                    Layout.preferredWidth: 280
                    echoMode: TextInput.Password
                    onAccepted: footerRow.next()
                }
            }
        }
        Item { Layout.fillHeight: true }
    }
    RowLayout {
        visible: v.error !== ""
        Layout.fillWidth: true
        spacing: 6
        SFIcon { symbol: "exclamationmark.triangle"; size: 14; color: Theme.warning; Layout.alignment: Qt.AlignTop }
        Text { text: v.error; Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.callout + 1; color: Theme.warning }
    }
    AssistantFooter {
        id: footerRow
        cancelDisabled: v.restoring
        nextTitle: qsTr("Wiederherstellen")
        nextDisabled: v.filePath === "" || password.text === "" || v.restoring
        busy: v.restoring
        onCancel: { v.forget(); v.host.close() }
        onNext: { if (!nextDisabled) v.restore() }
    }

    FileDialog {
        id: picker
        title: qsTr("Sicherung")
        fileMode: FileDialog.OpenFile
        nameFilters: [qsTr("GiroCrab-Sicherung (*.girocrab-backup)"), qsTr("Alle Dateien (*)")]
        currentFolder: StandardPaths.writableLocation(StandardPaths.DocumentsLocation)
        onAccepted: { v.filePath = AppModel.localPath(selectedFile); v.error = "" }
    }
    RestoreQuestion { id: question }
    // GCI-FD-2: legacy RAH-10 keys are only adopted after an explicit choice.
    ConfirmDialog {
        id: confirmLegacyRah10
        heading: qsTr("Gerätegebundene RAH-10-Schlüssel übernehmen?")
        message: BackupModel.legacyRah10Pending ? BackupModel.legacyRah10Pending.prompt : ""
        actionTitle: qsTr("Schlüssel übernehmen")
        destructive: false
        secondaryTitle: qsTr("Ohne Schlüssel wiederherstellen")
        onConfirmed: BackupModel.resolveLegacyRah10Pending(true)
        onSecondary: BackupModel.resolveLegacyRah10Pending(false)
        // Dismissal without a choice leaves the vault untouched; callLater lets
        // onConfirmed/onSecondary clear the pending restore first.
        onClosed: Qt.callLater(BackupModel.cancelLegacyRah10Pending)
    }
    Connections {
        target: BackupModel
        function onLegacyRah10PendingChanged() {
            if (BackupModel.legacyRah10Pending) confirmLegacyRah10.open()
            else confirmLegacyRah10.close()   // answered, or the vault was locked
        }
    }
}
