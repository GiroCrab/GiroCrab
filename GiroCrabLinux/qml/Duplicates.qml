pragma Singleton
import QtQuick

// Konten › „Mögliche Duplikate …“ (#1497, #2576): AppModel+Duplicates.swift. Pairs of a bank booking
// and an imported MoneyMoney row, or the same booking fetched twice under two bank ids, that the
// user merges or dismisses one by one (DuplicatesSheet.qml); nothing is merged automatically.
QtObject {
    id: dups

    property bool showSheet: false
    /// [PossibleDuplicate] of the vault `identity` names.
    property var pairs: []
    /// `refund_vault_identity` when the pairs were loaded (`duplicatesPin`): a merge or dismiss
    /// carries it, so booking ids of a vault locked or switched meanwhile never reach the core.
    property var identity: null
    property bool loading: false
    property int request: 0

    /// closeDuplicates: nothing of the previous vault stays (demo ↔ own vault, lock).
    property Connections vaultWatch: Connections {
        target: AppModel
        function onVaultGenerationChanged() { dups.close() }
    }

    function open() {
        pairs = []
        identity = null
        showSheet = true
        refresh()
    }

    /// Loads the pairs on a worker thread (the query reads every booking with the same amount);
    /// an answer for another vault or an older request is dropped.
    function refresh() {
        const id = AppModel.coreOrNull("refund_vault_identity")
        if (id === null || !AppModel.isUnlocked) { close(); return }
        const number = ++request, gen = AppModel.vaultGeneration
        loading = true
        AppModel.coreAsync("possible_duplicates", {}, r => {
            if (number !== request || gen !== AppModel.vaultGeneration) return
            loading = false
            pairs = r
            identity = id
        }, err => {
            if (number !== request || gen !== AppModel.vaultGeneration) return
            loading = false
            AppModel.errorMessage = AppModel.parseCoreError(err).message
        })
    }

    function close() {
        request++
        loading = false
        pairs = []
        identity = null
        showSheet = false
    }

    /// One booking under the bank's id; `keepBank`: with the bank entry's texts, category and
    /// note, else the imported entry's (the other fills the gaps).
    function merge(pair, keepBank) {
        act("merge_possible_duplicate", pair, { keep_bank: keepBank }, true)
    }

    /// „Kein Duplikat“: the pair is not offered again.
    function dismiss(pair) {
        act("dismiss_possible_duplicate", pair, {}, false)
    }

    function act(method, pair, extra, reloads) {
        if (identity === null) return
        const gen = AppModel.vaultGeneration
        const args = Object.assign({ bank_booking_id: pair.bank.booking_id, imported_booking_id: pair.imported.booking_id,
                                     vault_identity: identity }, extra)
        const after = () => {
            if (gen !== AppModel.vaultGeneration) return
            refresh()
            if (reloads) AppModel.reloadAll()
        }
        AppModel.coreAsync(method, args, after, err => {
            if (gen !== AppModel.vaultGeneration) return
            AppModel.errorMessage = AppModel.parseCoreError(err).message
            after()
        })
    }

    function key(pair) { return pair.bank.booking_id + "-" + pair.imported.booking_id }

    function rank(s) { return s.category_name === "" ? 0 : (s.category_by_hand ? 2 : 1) }

    /// What happens to an entry's category, note and tags on merge (the core's rules): the kept
    /// entry's category is replaced by one by hand on the other side; from the removed entry, a
    /// winning category, a different note and tags the kept one lacks are carried over.
    function marks(s, kept, partner) {
        const m = { categoryCarried: false, categoryReplaced: false, noteCarried: false, tagsCarried: false }
        if (kept) {
            // "Ohne Kategorie" is not replaced, it is filled: the partner's line says so
            m.categoryReplaced = s.category_name !== "" && rank(partner) > rank(s)
        } else {
            m.categoryCarried = rank(s) > rank(partner)
            const note = s.note.trim()
            m.noteCarried = note !== "" && note !== partner.note.trim()
            m.tagsCarried = s.tags.some(t => partner.tags.indexOf(t) < 0)
        }
        return m
    }
}
