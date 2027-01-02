import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Dialogs
import QtCore

// VaultBackupUI.swift › VaultBackupSection: Einstellungen › Sicherheit › „Sicherung“ – save
// the own vault with a password, or replace it with such a backup. Linux: the password
// comes first, then the file dialog writes the backup straight to the chosen file
// (the Mac builds it in memory for `.fileExporter`).
SettingsFormSection {
    id: section
    title: qsTr("Sicherung")
    /// The password of „Tresor sichern …“ until the save dialog is answered.
    property string pendingPassword: ""
    property string restorePath: ""

    RowLayout {
        spacing: 8
        IconButton {
            symbol: "externaldrive.badge.plus"; text: qsTr("Tresor sichern …"); tint: Theme.accent
            enabled: !BackupModel.busy
            onClicked: { passwordSheet.restoring = false; passwordSheet.open() }
        }
        IconButton {
            symbol: "clock.arrow.circlepath"; text: qsTr("Tresor wiederherstellen …"); tint: Theme.accent
            enabled: !BackupModel.busy
            onClicked: { openLoader.active = true; openLoader.item.open() }
        }
        BusyIndicator { visible: BackupModel.busy; running: visible; implicitWidth: 18; implicitHeight: 18 }
    }
    Text {
        Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.callout + 1; color: Theme.secondary
        text: qsTr("Die Sicherung enthält alle Konten, Buchungen, Kategorien, Regeln und Einstellungen des Tresors, verschlüsselt mit einem Passwort Ihrer Wahl. Sie lässt sich auf jedem Gerät wiederherstellen, auch ohne diesen Schlüsselbund – aber nicht ohne das Passwort.")
    }

    BackupPasswordSheet {
        id: passwordSheet
        confirm: p => {
            if (passwordSheet.restoring) {
                restoreQuestion.restore(section.restorePath, p, (ok, err) => { if (!ok && err !== "") AppModel.toast = err })
            } else {
                section.pendingPassword = p
                saveLoader.active = true
                const d = saveLoader.item
                d.selectedFile = d.currentFolder + "/" + BackupModel.fileName()
                d.open()
            }
        }
    }
    RestoreQuestion { id: restoreQuestion }
    // The file dialogs are made on first use: the desktop's native dialog behind a FileDialog
    // can take a while to set up, which held up the Sicherheit pane every time it opened.
    Loader { id: saveLoader; active: false; sourceComponent: Component { FileDialog {
        title: qsTr("Tresor sichern")
        acceptLabel: qsTr("Sichern")
        fileMode: FileDialog.SaveFile
        defaultSuffix: "girocrab-backup"
        nameFilters: [qsTr("GiroCrab-Sicherung (*.girocrab-backup)")]
        currentFolder: StandardPaths.writableLocation(StandardPaths.DocumentsLocation)
        onAccepted: {
            const p = section.pendingPassword
            section.pendingPassword = ""
            BackupModel.writeBackup(AppModel.localPath(selectedFile), p)
        }
        onRejected: section.pendingPassword = ""
    } } }
    Loader { id: openLoader; active: false; sourceComponent: Component { FileDialog {
        title: qsTr("Tresor wiederherstellen")
        fileMode: FileDialog.OpenFile
        nameFilters: [qsTr("GiroCrab-Sicherung (*.girocrab-backup)"), qsTr("Alle Dateien (*)")]
        currentFolder: StandardPaths.writableLocation(StandardPaths.DocumentsLocation)
        onAccepted: {
            section.restorePath = AppModel.localPath(selectedFile)
            passwordSheet.restoring = true
            passwordSheet.open()
        }
    } } }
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
