pragma Singleton
import QtQuick

// VaultBackupUI.swift › VaultBackup + AppModel+Backup.swift: „Tresor sichern …“ /
// „Tresor wiederherstellen …“ (Einstellungen › Sicherheit, and „Vorhandene Daten importieren“
// › Datenbank › GiroCrab). Always the own vault (core `write_backup` / `restore_confirmed_backup` in
// src/dispatch.rs), also while the demo is shown.
QtObject {
    id: backup
    /// VaultBackup.minPasswordLength
    readonly property int minPasswordLength: 8
    /// A backup is being written or restored (one at a time).
    property bool busy: false
    /// Backup waiting for an explicit RAH-10 adoption decision (GCI-FD-2):
    /// { path, password, state, prompt, done, host }. Shown by LegacyKeyQuestion.qml: `host` is the one in the
    /// window that asked, `run.closed` says that this window is gone.
    property var legacyRah10Pending: null
    /// The restore that runs: { host, closed }, as above.
    property var running: null
    /// A window with a LegacyKeyQuestion goes away. Its open question is dismissed with it; a question or an
    /// answer that comes later goes to the main window, so `busy` always ends (#4419).
    function windowClosed(host) {
        if (running === null || running.host !== host) return
        running.closed = true
        cancelLegacyRah10Pending()
    }
    /// Tells the window that asked how its restore ended; the main window when it is closed by now.
    function finish(run, done, ok, error, changed) {
        if (running === run) running = null
        if (!run.closed) { if (done) done(ok, error, changed); return }
        if (changed) AppModel.toast = qsTr("Die Daten in diesem Tresor haben sich gerade geändert. Bitte bestätigen Sie erneut.")
        else if (error) AppModel.toast = error
    }
    /// Counts the locks: what was prepared before one ends there, even if the vault is open again.
    property int locks: 0
    readonly property Connections lock: Connections {
        target: AppModel
        function onIsUnlockedChanged() { if (!AppModel.isUnlocked) { backup.locks++; backup.cancelLegacyRah10Pending() } }
    }
    /// What a restore had to say that ended while its vault was locked. There is only the one own
    /// vault file (src/dispatch.rs › vault_path); the app reset starts a new process.
    property string noticeAfterUnlock: ""
    /// The own vault is shown again (AppModel.useVault).
    function showNoticeAfterUnlock() {
        if (noticeAfterUnlock === "" || !AppModel.isUnlocked || AppModel.demoActive) return
        AppModel.toast = noticeAfterUnlock
        noticeAfterUnlock = ""
    }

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

    /// AppModel.restorePreview: what a restore would replace in the own vault, or null and why not.
    function restorePreview(done) {
        if (busy) { done(null, qsTr("Eine Sicherung läuft gerade. Bitte warten Sie, bis sie fertig ist.")); return }
        if (!AppModel.hasOwnVault) { done(null, qsTr("Bitte zuerst Ihren eigenen Tresor öffnen, dann die Sicherung wiederherstellen.")); return }
        busy = true
        AppModel.coreAsync("restore_preview", {}, preview => { busy = false; done(preview, "") },
                           err => { busy = false; done(null, AppModel.parseCoreError(err).message) })
    }

    /// AppModel.restoreBackup: replaces the own vault's contents with the backup and shows
    /// it; call it through RestoreQuestion.qml. `state`: of the preview the user confirmed, the core
    /// replaces nothing else (#4049). `confirmLegacyRah10`: the user's explicit decision about
    /// device-bound RAH-10 keys (GCI-FD-2). `done(ok, error, changed)`; on failure `error` says why
    /// (the Mac shows it as a toast, the import assistant below its form). `changed`: the vault
    /// holds other data by now, nothing was replaced, ask again.
    function restoreBackup(path, password, state, confirmLegacyRah10, done, host) {
        if (busy) { if (done) done(false, qsTr("Eine Sicherung läuft gerade. Bitte warten Sie, bis sie fertig ist.")); return }
        if (!AppModel.hasOwnVault) {
            const msg = qsTr("Bitte zuerst Ihren eigenen Tresor öffnen, dann die Sicherung wiederherstellen.")
            if (done) done(false, msg)
            return
        }
        busy = true
        const run = { host: host || null, closed: false }
        running = run
        const started = locks
        // A legacy backup's device-bound RAH-10 keys need the user's explicit decision
        // (GCI-FD-2) before anything may be replaced. Ask before the preview/restore attempt;
        // `legacyRah10Pending` stays busy until resolveLegacyRah10Pending or
        // cancelLegacyRah10Pending answers, so no other restore can race the decision.
        AppModel.coreAsync("legacy_rah10_confirmation_message", { backup_path: path, password: password }, prompt => {
            if (started !== locks) { busy = false; finish(run, done, false, ""); return }
            if (prompt && prompt.length > 0) {
                legacyRah10Pending = { path: path, password: password, state: state, prompt: prompt, done: done, run: run, host: run.host }
            } else {
                restoreConfirmed(path, password, state, false, done, run)
            }
        }, err => {
            busy = false
            finish(run, done, false, started !== locks ? "" : AppModel.parseCoreError(err).message)
        })
    }

    /// Called by the ConfirmDialog when the user explicitly adopts or rejects legacy keys.
    function resolveLegacyRah10Pending(confirm) {
        const p = legacyRah10Pending
        if (!p) return
        legacyRah10Pending = null
        restoreConfirmed(p.path, p.password, p.state, confirm, p.done, p.run)
    }

    /// The dialog was dismissed without a choice, or the vault was locked: nothing is restored.
    function cancelLegacyRah10Pending() {
        const p = legacyRah10Pending
        if (!p) return
        legacyRah10Pending = null
        busy = false
        finish(p.run, p.done, false, "")
    }
    /// The dialog over `asked` closed; nothing to do when it was answered.
    function dismissLegacyRah10Pending(asked) { if (legacyRah10Pending === asked) cancelLegacyRah10Pending() }

    function restoreConfirmed(path, password, state, confirmLegacyRah10, done, run) {
        busy = true
        AppModel.coreAsync("restore_confirmed_backup_with_legacy_rah10_confirmation",
            { backup_path: path, password: password, expected_state: state, confirm_legacy_rah10: confirmLegacyRah10 },
            outcome => {
                busy = false
                if (!outcome.replaced) { finish(run, done, false, "", true); return }
                // also from the demo an empty vault shows on a new device. The Mac then calls
                // syncNow() (iCloud merge); Linux has no folder sync yet, so nothing follows.
                const text = qsTr("Tresor aus der Sicherung wiederhergestellt")
                // also why the old app log is still there: the restore stands all the same (ADR 0007)
                const all = outcome.notice ? (text + "\n" + outcome.notice) : text
                const shown = AppModel.hasOwnVault && AppModel.isUnlocked
                if (outcome.notice && !shown) noticeAfterUnlock = all
                if (AppModel.hasOwnVault) AppModel.useVault(false)
                AppModel.toast = shown ? all : text
                finish(run, done, true, "")
            }, err => {
                busy = false
                // the core released the refund pin (the restore may have replaced data before it
                // failed): an open refund sheet must not act on its booking ids any more
                AppModel.refundBookingID = null
                AppModel.refundGroupIDs = null
                // the refund card reloads too: its rows may predate data the failed restore replaced
                AppModel.refundLinksRevision++
                finish(run, done, false, AppModel.parseCoreError(err).message)
            })
    }
}
