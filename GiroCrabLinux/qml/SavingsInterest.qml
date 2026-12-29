pragma Singleton
import QtQuick

// SavingsInterestUI.swift › SavingsStore + `extension AppModel` (GitHub #1785): automatic interest
// of offline savings accounts. The core accrues it day by day and books a "Zinsgutschrift" at every
// period end (`savings.rs`); the card and the sheet only configure it and show its state.
QtObject {
    id: store

    /// Terms and state per account (`SavingsAccountInfo`); re-read with the accounts
    /// (`AppModel.rebuildAccountIndex`).
    property var accounts: []
    /// Whether `accounts` is the open vault's answer (also when no account has terms).
    property bool loaded: false
    /// The "Zinsen" sheet on screen: { accountId } or null.
    property var editor: null
    /// "Jetzt buchen" is running.
    property bool booking: false

    function reload() {
        // always off the GUI thread: `demoActive` still holds while the own vault loads (useVault)
        AppModel.loadOffMain("savings", () => [["list_savings_accounts"]], r => { accounts = r[0]; loaded = true }, null, true)
    }
    function info(accountId) { return accounts.find(i => i.account_id === accountId) || null }

    /// An offline savings account: the only kind that takes automatic interest.
    function canConfigure(a) { return !!a && a.kind === "Savings" && a.archived_unix === null && OfflineAccounts.isOffline(a.id) }

    function openEditor(accountId) {
        if (!loaded) reload()
        editor = { accountId: accountId }
    }

    readonly property var intervals: [
        { id: "Monthly", title: qsTr("Monatlich"), term: qsTr("monatlich") },
        { id: "Quarterly", title: qsTr("Vierteljährlich"), term: qsTr("vierteljährlich") },
        { id: "Yearly", title: qsTr("Jährlich"), term: qsTr("jährlich") }
    ]
    /// "3,5" / "3.5" / "3,5 %" -> 35000; null while no usable rate (0 to 100 %) is typed.
    function rate(text) { const p = Fmt.percentPpm(text); return p !== null && p >= 0 && p <= 1000000 ? p : null }
    /// "2,75 % p. a. · monatlich"
    function terms(setup) {
        return qsTr("%1 % p. a. · %2").arg(Fmt.percentText(setup.rate_ppm)).arg(intervals.find(i => i.id === setup.interval).term)
    }

    /// The stored rate for the editor: all four digits where `terms` shows three.
    function rateText(ppm) {
        const s = Fmt.percentText(ppm)
        return Fmt.percentPpm(s) === ppm ? s : Number(ppm / 10000).toLocaleString(Fmt.locale, "f", 4)
    }

    /// A write in the vault on screen (`vault_identity`): one that reaches the core after a lock or
    /// switch fails there, and its answer is dropped here.
    function write(method, args, done, failed) {
        const generation = AppModel.vaultGeneration
        try {
            const bound = Object.assign({ vault_identity: AppModel.core("refund_vault_identity") }, args)
            AppModel.coreAsync(method, bound, r => { if (generation === AppModel.vaultGeneration) done(r) },
                               err => { if (generation === AppModel.vaultGeneration) failed(AppModel.parseCoreError(err).message) })
        } catch (e) { failed(AppModel.parseCoreError(e.message).message) }
    }

    /// Changes the terms; credits that are already booked stay.
    function save(accountId, setup, done, failed) {
        write("update_savings_setup", { account_id: accountId, setup: setup }, () => {
            // an editor opened again waits for the new terms
            loaded = false
            reload()
            OfflineAccounts.reloadAfterManualChange()
            done()
        }, failed)
    }

    /// Books every credit whose period has ended, now (the card's button).
    function bookNow(accountId) {
        if (booking) return
        booking = true
        write("book_savings_interest", { account_id: accountId }, n => {
            booking = false
            if (n === 0) AppModel.toast = qsTr("Keine Zinsen fällig")
            booked(n)
        }, message => { booking = false; AppModel.errorMessage = message })
    }

    /// Due credits of every savings account, after a vault opened. Idempotent.
    function bookDue() {
        write("book_savings_interest", { account_id: null }, n => booked(n), message => { AppModel.errorMessage = message })
    }

    function booked(n) {
        if (n === 0) return
        AppModel.toast = qsTr("%1 Zinsgutschrift(en) gebucht").arg(n)
        OfflineAccounts.reloadAfterManualChange()
    }

    /// Account ids belong to one vault: nothing of the previous one stays.
    property Connections vaultWatch: Connections {
        target: AppModel
        function onVaultGenerationChanged() {
            store.accounts = []; store.loaded = false; store.editor = null; store.booking = false
        }
    }
}
