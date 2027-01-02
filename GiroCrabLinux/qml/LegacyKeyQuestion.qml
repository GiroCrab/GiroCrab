import QtQuick

// GCI-FD-2: device-bound RAH-10 keys of an old backup are only adopted after an explicit choice
// (BackupModel.legacyRah10Pending). Each window that restores has one, and only the one of the window
// that asked opens (#4419). The one in Main.qml (`fallback`) asks when that window is closed by then.
ConfirmDialog {
    id: question
    property bool fallback: false
    readonly property var pending: BackupModel.legacyRah10Pending
    readonly property bool mine: pending !== null && (pending.run.closed ? fallback : pending.host === question)
    heading: qsTr("Gerätegebundene RAH-10-Schlüssel übernehmen?")
    message: mine ? pending.prompt : ""
    actionTitle: qsTr("Schlüssel übernehmen")
    destructive: false
    secondaryTitle: qsTr("Ohne Schlüssel wiederherstellen")
    onMineChanged: if (mine) open(); else close()   // answered, or the vault was locked
    onConfirmed: BackupModel.resolveLegacyRah10Pending(true)
    onSecondary: BackupModel.resolveLegacyRah10Pending(false)
    // Dismissal without a choice leaves the vault untouched; callLater lets
    // onConfirmed/onSecondary clear the pending restore first.
    onClosed: { const asked = pending; if (mine) Qt.callLater(() => BackupModel.dismissLegacyRah10Pending(asked)) }
    Component.onDestruction: BackupModel.windowClosed(question)
}
