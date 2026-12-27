pragma Singleton
import QtQuick

// VaultBackupUI.swift › VaultBackup + AppModel+Backup.swift: „Tresor sichern …“ /
// „Tresor wiederherstellen …“ (Einstellungen › Sicherheit, and „Vorhandene Daten importieren“
// › Datenbank › GiroCrab). Always the own vault (core `write_backup` / `restore_backup` in
// src/dispatch.rs), also while the demo is shown.
QtObject {
    id: backup
    /// VaultBackup.minPasswordLength
    readonly property int minPasswordLength: 8
    /// A backup is being written or restored (one at a time).
    property bool busy: false
    /// Backup waiting for an explicit RAH-10 adoption decision (GCI-FD-2):
    /// { path, password, prompt, done }. Shown by a ConfirmDialog in each caller.
    property var legacyRah10Pending: null

    /// VaultBackup.acceptable: long enough and typed the same twice.
    function acceptable(password, repeated) {
        return password.length >= minPasswordLength && password === repeated
    }
    /// VaultBackup.suggestedPassword: "kawxe7-hupdyq-bomtiz" from the kernel's CSPRNG
    /// (QML has none; src/dispatch.rs › suggested_backup_password).
    function suggestedPassword() { return AppModel.run(() => AppModel.core("suggested_backup_password")) || "" }
    /// VaultBackup.fileName: "GiroCrab-Sicherung 2026-11-15.girocrab-backup".
    function fileName(date) {
        const d = date || new Date()
        const pad = n => (n < 10 ? "0" : "") + n
        return "GiroCrab-Sicherung " + d.getFullYear() + "-" + pad(d.getMonth() + 1) + "-" + pad(d.getDate()) + ".girocrab-backup"
    }

    /// AppModel.makeBackup + the file exporter: Linux writes straight to the chosen path
    /// (off the GUI thread). `done(ok)`.
    function writeBackup(path, password, done) {
        if (busy) { if (done) done(false, qsTr("Eine Sicherung läuft gerade. Bitte warten Sie, bis sie fertig ist.")); return }
        busy = true
        AppModel.coreAsync("write_backup", { dest_path: path, password: password }, () => {
            busy = false
            AppModel.toast = qsTr("Sicherung gespeichert")
            if (done) done(true)
        }, err => {
            busy = false
            AppModel.toast = AppModel.parseCoreError(err).message
            if (done) done(false)
        })
    }

    /// AppModel.restoreBackup: replaces the own vault's contents with the backup and shows
    /// it. Asks the core whether device-bound RAH-10 keys need explicit confirmation first
    /// (GCI-FD-2); `done(ok, error)`. When a prompt is shown, `legacyRah10Pending` holds the
    /// staged restore until `resolveLegacyRah10Pending` or `cancelLegacyRah10Pending`.
    function restoreBackup(path, password, done) {
        if (busy) { if (done) done(false, qsTr("Eine Sicherung läuft gerade. Bitte warten Sie, bis sie fertig ist.")); return }
        if (!AppModel.hasOwnVault) {
            const msg = qsTr("Bitte zuerst Ihren eigenen Tresor öffnen, dann die Sicherung wiederherstellen.")
            if (done) done(false, msg)
            return
        }
        busy = true
        AppModel.coreAsync("legacy_rah10_confirmation_message", { backup_path: path, password: password }, prompt => {
            if (prompt && prompt.length > 0) {
                // Keep busy until resolveLegacyRah10Pending or cancelLegacyRah10Pending:
                // clearing it here would let another restore race this staged decision.
                legacyRah10Pending = { path: path, password: password, prompt: prompt, done: done }
            } else {
                performRestore(path, password, false, done)
            }
        }, err => {
            busy = false
            if (done) done(false, AppModel.parseCoreError(err).message)
        })
    }

    /// Called by the ConfirmDialog when the user explicitly adopts or rejects legacy keys.
    function resolveLegacyRah10Pending(confirm) {
        const p = legacyRah10Pending
        if (!p) return
        legacyRah10Pending = null
        performRestore(p.path, p.password, confirm, p.done)
    }

    /// Called when the confirmation dialog is dismissed without a choice: nothing is restored.
    function cancelLegacyRah10Pending() {
        const p = legacyRah10Pending
        if (!p) return
        legacyRah10Pending = null
        busy = false
        if (p.done) p.done(false, "")
    }

    function performRestore(path, password, confirm, done) {
        busy = true
        AppModel.coreAsync("restore_backup_with_legacy_rah10_confirmation",
            { backup_path: path, password: password, confirm_legacy_rah10: confirm },
            notice => {
                busy = false
                // also from the demo an empty vault shows on a new device. The Mac then calls
                // syncNow() (iCloud merge); Linux has no folder sync yet, so nothing follows.
                if (AppModel.hasOwnVault) AppModel.useVault(false)
                const text = qsTr("Tresor aus der Sicherung wiederhergestellt")
                AppModel.toast = notice ? (text + "\n" + notice) : text
                if (done) done(true, "")
            }, err => {
                busy = false
                // the core released the refund pin (the restore may have replaced data before it
                // failed): an open refund sheet must not act on its booking ids any more
                AppModel.refundBookingID = null
                AppModel.refundGroupIDs = null
                // the refund card reloads too: its rows may predate data the failed restore replaced
                AppModel.refundLinksRevision++
                if (done) done(false, AppModel.parseCoreError(err).message)
            })
    }
}
