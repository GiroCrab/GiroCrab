pragma Singleton
import QtQuick

// AppModel+Crypto.swift › CryptoStore (#1836): crypto holdings, a depot without a bank whose
// positions (ticker, quantity, purchase price per unit) the user keeps by hand. The depot view
// shows them like any depot (DepotDetailView adds the bar and the row actions); the dialogs are
// in CryptoSheets.qml. Prices come from the core over the network, only on request.
QtObject {
    id: store

    /// CryptoStore.accountIDs: re-read with the accounts (a small query).
    readonly property var ids: {
        if (!AppModel.isUnlocked || !AppModel.groups.length) return []
        try { return AppModel.core("list_crypto_account_ids") } catch (e) { return [] }
    }
    function isCrypto(accountId) { return ids.indexOf(accountId) >= 0 }

    /// "Neuer Crypto-Bestand …".
    property bool showNewAccount: false
    /// The position sheet: { accountId, previousSymbol (null = new), quantity } or null.
    property var editor: null
    /// The position whose removal is being asked (same shape), or null.
    property var deleting: null
    property bool refreshing: false
    /// The account a backfill runs for, or null: here and not in the sheet, so closing and
    /// reopening it never starts a second backfill of the same gaps.
    property var backfilling: null
    /// Counts the changes, so the depot view reloads even when its value stays the same
    /// (a position without a price is worth 0).
    property int revision: 0

    function openNewAccount() { OfflineAccounts.runInOwnVault(() => { store.showNewAccount = true }) }
    function addPosition(accountId) { editor = { accountId: accountId, previousSymbol: null, quantity: 0 } }
    /// CryptoPositionRequest.edit: the depot row holds the ticker as its WKN.
    function request(accountId, p) { return { accountId: accountId, previousSymbol: p.holding.wkn, quantity: p.holding.quantity } }

    /// AppModel.cryptoAccountCreated: show and select the new, empty holding on its positions,
    /// where "Position hinzufügen …" is.
    function created(id) {
        DepotState.depotTab = "positions"
        AppModel.reloadAccounts(() => { AppModel.sidebarSelection = "account:" + id })
    }

    /// AppModel.cryptoChanged: the depot view and every total that shows it reload.
    function changed() {
        revision++
        AppModel.reloadAccounts(); AppModel.reloadHistory()
    }

    /// A price fetch wrote to the Abrufprotokoll (the core logs it): an open protocol reloads.
    function pricesLogged() { AppModel.syncLogVersion++ }

    /// "Kurse aktualisieren": the EUR prices of every ticker held; the outcome shows as a toast.
    function refreshPrices() {
        if (refreshing || !AppModel.isUnlocked) return
        refreshing = true
        const gen = AppModel.vaultGeneration
        AppModel.coreAsync("refresh_crypto_prices", {}, r => {
            pricesLogged()
            if (gen !== AppModel.vaultGeneration) return
            refreshing = false
            changed()
            AppModel.toast = refreshOutcome(r)
        }, err => {
            if (gen !== AppModel.vaultGeneration) return
            refreshing = false
            AppModel.toast = AppModel.parseCoreError(err).message
        })
    }
    /// "Fehlende Kurse nachladen" (#2888, AppModel+Crypto.swift › backfillCryptoHistory): loads the
    /// daily prices of the gaps of a crypto depot; the outcome shows as a toast. `done` runs in any
    /// case (also locked or swapped meanwhile).
    function backfill(accountId, done) {
        if (backfilling !== null) return
        backfilling = accountId
        const gen = AppModel.vaultGeneration
        AppModel.coreAsync("backfill_crypto_history", { account_id: accountId }, r => {
            backfilling = null
            pricesLogged()
            if (gen === AppModel.vaultGeneration) {
                changed()
                const parts = [qsTr("Kurse für %1 Tage nachgeladen").arg(r.filled_days)]
                if (r.remaining_days > 0) parts.push(qsTr("%1 Tage noch offen").arg(r.remaining_days))
                if (r.unknown && r.unknown.length) parts.push(qsTr("Kein Euro-Kurs für %1").arg(r.unknown.join(", ")))
                if (r.error) parts.push(qsTr("Kurse konnten nicht geladen werden: %1").arg(r.error))
                AppModel.toast = parts.join(" · ")
            }
            if (done) done()
        }, err => {
            backfilling = null
            pricesLogged()
            if (gen === AppModel.vaultGeneration) AppModel.toast = AppModel.parseCoreError(err).message
            if (done) done()
        })
    }
    /// An unknown ticker and a failed fetch can come together: both are named.
    function refreshOutcome(r) {
        const problems = []
        if (r.unknown && r.unknown.length) problems.push(qsTr("Kein Euro-Kurs für %1").arg(r.unknown.join(", ")))
        if (r.error) problems.push(qsTr("Kurse konnten nicht geladen werden: %1").arg(r.error))
        return problems.length ? problems.join(" · ") : qsTr("Kurse aktualisiert")
    }

    function deletePosition(r) {
        if (!r || r.previousSymbol === null) return
        if (AppModel.run(() => { AppModel.core("delete_crypto_position", { account_id: r.accountId, symbol: r.previousSymbol }); return true }) === undefined) return
        changed()
    }

    // MARK: input of the position sheet (CryptoPositionSheet)
    /// The ticker as the core stores it.
    function ticker(text) { return String(text || "").trim().toUpperCase() }
    /// The quantity typed, or the stored (unrounded) one while the prefilled text is unchanged;
    /// null unless greater than 0.
    function quantity(text, prefilled, stored) {
        if (stored > 0 && text === prefilled) return stored
        const v = NumberText.parseNumber(text)
        return v !== null && v > 0 ? v : null
    }
    /// { ok, price }: an empty field is no purchase price (price null); the stored price while its
    /// prefilled text is unchanged; ok false for anything that is not an amount of 0 or more.
    function purchase(text, storedText, storedPrice) {
        const t = String(text || "").trim()
        if (t === "") return { ok: true, price: null }
        if (storedText !== null && t === storedText) return { ok: true, price: storedPrice }
        const v = NumberText.price(t)
        return v !== null && v >= 0 ? { ok: true, price: v } : { ok: false, price: null }
    }

    property Connections vaultWatch: Connections {
        target: AppModel
        // the requests name accounts of this vault: another vault (demo / own) or the lock closes
        // them, the new-holding sheet too (runInOwnVault switches the vault first, then opens it)
        function onVaultGenerationChanged() {
            store.showNewAccount = false
            store.editor = null
            store.deleting = null
            store.refreshing = false
        }
    }
}
