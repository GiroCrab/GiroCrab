import QtQuick

// RestoreConfirmation.swift: asks before a backup replaces data of the own vault, whatever kind it is,
// also while the demo is shown (#4049). The core says what goes (`restore_preview`) and whether to ask.
// An empty vault is restored at once. If the data changes while the question is open, nothing is
// replaced and it asks again with the new figures.
ConfirmDialog {
    id: question
    /// The backup in question until it is answered: { path, password, preview, done }.
    property var pending: null
    /// Counts the locks: a restore started before one ends there, even if the vault is open again.
    property int locks: 0
    /// Asks about the device-bound keys of an old backup, in the same window (LegacyKeyQuestion).
    property var legacyKeys: null
    heading: qsTr("Tresor ersetzen?")
    actionTitle: qsTr("Ersetzen")

    /// Restores the backup at `path` once confirmed. `done(ok, error)`; cancelled = (false, "").
    function restore(path, password, done) {
        const started = locks
        BackupModel.restorePreview((preview, error) => {
            if (preview) proceed({ path: path, password: password, preview: preview, done: done, locks: started, confirmLegacyRah10: null }, false)
            else done(false, error)
        })
    }
    function proceed(request, changed) {
        // locked meanwhile: the figures of a locked vault stay hidden
        if (request.locks !== locks || !AppModel.hasOwnVault) { request.done(false, ""); return }
        if (!request.preview.needs_confirmation) { replace(request); return }
        message = text(request.preview, changed)
        pending = request
        open()
    }
    function replace(request) {
        BackupModel.restoreBackup(request.path, request.password, request.preview.state, request.confirmLegacyRah10, (ok, error, changed) => {
            if (!changed) { request.done(ok, error); return }
            BackupModel.restorePreview((preview, error) => {
                if (preview) proceed(Object.assign({}, request, { preview: preview }), true)
                else request.done(false, error)
            })
        }, legacyKeys)
    }
    /// What the user loses, one line each ("Konten: 3"); kinds without entries are left out.
    function lines(p) {
        return [[qsTr("Konten"), p.accounts], [qsTr("Buchungen"), p.bookings], [qsTr("Kategorien"), p.categories],
                [qsTr("Regeln"), p.rules], [qsTr("Tags"), p.tags], [qsTr("Belege"), p.documents]]
            .filter(l => l[1] > 0).map(l => l[0] + ": " + Number(l[1]).toLocaleString(Qt.locale(), "f", 0))
            .concat(p.other ? [qsTr("Weitere eigene Daten, z. B. Bankzugänge oder Vorlagen")] : [])
    }
    function text(preview, changed) {
        return (changed ? qsTr("Die Daten in diesem Tresor haben sich gerade geändert. Bitte bestätigen Sie erneut.") + "\n\n" : "")
            + [qsTr("Diese Daten werden durch den Inhalt der Sicherung ersetzt:")].concat(lines(preview)).join("\n") + "\n\n"
            + qsTr("Bank-Adressen dieses Geräts bleiben erhalten, gespeicherte PINs nur für Bankzugänge, die auch in der Sicherung stehen. Vorhandene Abrufintervalle pro Bankzugang werden aus der Sicherung übernommen. Fehlt für einen Zugang ein Intervall, gilt der bisherige globale Wert dieses Geräts.")
    }
    /// The dialog closed over `request`: cancelled, unless „Ersetzen“ took it.
    function closedOver(request) {
        if (request === null || pending !== request) return
        pending = null
        request.done(false, "")
    }
    onConfirmed: {
        const request = pending
        pending = null
        if (request) replace(request)
    }
    onAboutToHide: { const request = pending; Qt.callLater(() => closedOver(request)) }   // „Ersetzen“ closes first, then confirms
    // locking the vault takes the password and the figures away
    readonly property Connections lock: Connections {
        target: AppModel
        function onIsUnlockedChanged() { if (!AppModel.isUnlocked) { question.locks++; question.close() } }
    }
}
