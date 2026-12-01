package de.girocrab.app.model

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import de.girocrab.app.security.OwnVault
import de.girocrab.app.ui.screens.SepaTransferDraft
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.girocrab_core.Rule as CoreRule

enum class VaultState { Locked, Demo, Own }

data class AppUiState(
    val vaultState: VaultState = VaultState.Locked,
    /** True once the own vault may contain real data; demo must then never overwrite it. */
    val vaultMayHoldRealData: Boolean = false,
    val loading: Boolean = false,
    val privacyMode: Boolean = false,
    /**
     * #1428 (2.5): the app left the foreground. The vault stays open and the data stays loaded —
     * only the window has to be unlocked again. Distinct from [VaultState.Locked], which means
     * there is no vault content at all.
     */
    val backgroundLocked: Boolean = false,
    val data: VaultSnapshot = VaultSnapshot(),
    val scope: Scope = Scope.All,
    val search: String = "",
    val filter: BookingFilter = BookingFilter(),
    val error: String? = null,
    val language: String = "de",
    /** #789: false = GiroCrab's built-in FinTS registration (no product ID asked). */
    val useOwnFintsId: Boolean = false,
    val fintsProductId: String = "",
) {
    val demoActive get() = vaultState == VaultState.Demo
    val isUnlocked get() = vaultState != VaultState.Locked

    val selectedAccountId get() = (scope as? Scope.OneAccount)?.accountId

    val scopedAccountIds: Set<String>
        get() = when (val s = scope) {
            Scope.All -> data.accounts.map { it.id }.toSet()
            is Scope.Group -> data.accounts.filter { it.groupId == s.groupId }.map { it.id }.toSet()
            is Scope.OneAccount -> setOf(s.accountId)
        }

    val totalBalanceCents get() = data.accounts.filter { it.id in scopedAccountIds }.sumOf { it.balanceCents }
}

class AppViewModel(private val core: CoreBridge = DefaultCoreBridge()) : ViewModel() {
    private val _state = MutableStateFlow(AppUiState())
    val state: StateFlow<AppUiState> = _state.asStateFlow()

    /** The demo load in flight; tests wait for it instead of guessing at timing. */
    var demoLoad: Job? = null
        private set

    /** Bookings after scope, search and filter, newest first. */
    val visibleBookings: StateFlow<List<Booking>> = _state
        .map { filterBookings(it) }
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    // Own vault snapshot is kept while demo is shown so switching back loses nothing.
    private var ownSnapshot: VaultSnapshot? = null
    /**
     * The open handle behind [ownSnapshot], kept for the unlocked session (#1880). The Apple
     * client does the same (`AppModel.swift`, `ownVault`), and it is what makes the core's own
     * rule application and paged reads reachable after the snapshot was taken. Dropped only by
     * [lock] — a background lock keeps it, because the vault stays unlocked there (#1428, 2.5).
     */
    private var ownVault: OwnVault? = null
    /** A background lock that arrived before the vault did (import still running). */
    private var pendingBackgroundLock = false
    /** Set in [onCleared]; a late import result must never resurrect a dead owner. */
    private var cleared = false

    init { bootstrap() }

    // ---- Vault lifecycle ----

    fun bootstrap() {
        demoLoad = viewModelScope.launch {
            _state.update { it.copy(loading = true) }
            // No vault is opened here anymore: the own vault needs the device key, and that only
            // comes back from the biometric gate (#1428, 2.2/2.4). Until then the app starts in
            // demo mode, which is exactly what it did while `openOwnVault()` returned null.
            loadDemo(onlyWhileNoRealData = true)
        }
    }

    private fun adoptOwn(snapshot: VaultSnapshot, vault: OwnVault?) {
        if (cleared) {
            // The import finished after the activity was gone (review on #2213): the result belongs
            // to nobody, and storing the handle would keep the master key reachable until GC. Close
            // it here — `onCleared` already closed the previous one, so this is the only owner left.
            if (vault != null) closeQuietly(vault)
            return
        }
        // A second adoption (import after an unlock) must not leak the handle it replaces.
        if (ownVault !== vault) closeOwnVault()
        ownVault = vault
        ownSnapshot = snapshot
        // Two ways a lock arrives here: it was waiting for the vault (import in the background) or
        // it is already set (`showOwnVault` hands back the cached snapshot). Both have to survive —
        // only a successful prompt clears it.
        val locked = pendingBackgroundLock
        pendingBackgroundLock = false
        _state.update {
            it.copy(
                vaultState = VaultState.Own, vaultMayHoldRealData = true, loading = false,
                data = snapshot, scope = Scope.All, filter = BookingFilter(), search = "", error = null,
                backgroundLocked = locked || it.backgroundLocked,
            )
        }
    }

    fun showDemo() {
        demoLoad = viewModelScope.launch { loadDemo(onlyWhileNoRealData = false) }
    }

    /**
     * Loads the demo snapshot. The cold start passes [onlyWhileNoRealData]: that load was started
     * before the user could reach the vault, so finishing late must not replace a snapshot that may
     * hold real data (`vaultMayHoldRealData`, #1985 review). An explicit "show demo" does replace it.
     */
    private suspend fun loadDemo(onlyWhileNoRealData: Boolean) {
        val demo = withContext(Dispatchers.Default) { core.demoSnapshot() }
        _state.update {
            if (onlyWhileNoRealData && it.vaultMayHoldRealData) it.copy(loading = false)
            else it.copy(
                vaultState = VaultState.Demo, loading = false, data = demo,
                scope = Scope.All, filter = BookingFilter(), search = "", error = null,
            )
        }
    }

    /**
     * Adopts the snapshot read from the own vault (#1429, 3.1) together with the handle it came
     * from (#1880). The ViewModel owns the handle from here on and closes it on [lock]; [vault] is
     * null only for callers that have no native handle (tests, demo-only paths).
     */
    fun adoptOwnVault(snapshot: VaultSnapshot, vault: OwnVault? = null) = adoptOwn(snapshot, vault)

    fun showOwnVault() {
        val own = ownSnapshot
        if (own != null) {
            adoptOwn(own, ownVault)
        } else {
            // Nothing read yet: back to the unlock screen. Falling into the demo here looked like
            // the own vault had been opened, only to reload demo data (#1429).
            _state.update { it.copy(vaultState = VaultState.Locked, loading = false, error = null) }
        }
    }

    /**
     * #1428 (2.5): leaving the foreground locks the window, not the vault. Dropping the snapshot
     * here would mean reading the whole vault again on every app switch for nothing.
     */
    fun lockForBackground() {
        if (_state.value.vaultState != VaultState.Own) {
            // A running import: the vault arrives after the app is gone. Remember the lock, or the
            // imported data would be readable on return without a new prompt.
            pendingBackgroundLock = true
            return
        }
        _state.update { it.copy(backgroundLocked = true) }
    }

    fun clearBackgroundLock() {
        pendingBackgroundLock = false
        _state.update { it.copy(backgroundLocked = false) }
    }

    fun lock() {
        // Order matters: the handle has to go before the state, because closing fails when the
        // core no longer answers and the lock must not depend on it. The vault file is replaced by
        // "Wiederherstellen" right after this call — an open handle would still hold it.
        closeOwnVault()
        ownSnapshot = null
        pendingBackgroundLock = false
        _state.update { AppUiState(privacyMode = it.privacyMode, vaultMayHoldRealData = it.vaultMayHoldRealData) }
    }

    /**
     * Flushes the core's WAL into the vault file. Required before the file is copied as a backup:
     * with the handle open ([ownVault]) committed frames can still sit in `-wal`, and a plain file
     * copy would silently miss them. Returns null on success, else the message to show.
     */
    fun checkpointVault(): String? {
        val vault = ownVault ?: return "Kein Tresor geöffnet — Sicherung nicht erstellt."
        return try {
            vault.checkpoint()
            null
        } catch (e: Exception) {
            "Sicherung nicht erstellt: der Tresor konnte nicht auf die Platte geschrieben werden " +
                "(${e.javaClass.simpleName}: ${e.message})."
        }
    }

    /**
     * Closes the handle without touching the state: a close that fails cannot be shown anywhere
     * (the screen it belonged to is already gone) and must not keep the lock from happening.
     */
    private fun closeOwnVault() {
        val vault = ownVault
        ownVault = null
        if (vault != null) closeQuietly(vault)
    }

    private fun closeQuietly(vault: OwnVault) {
        try {
            vault.close()
        } catch (_: Exception) {
            // Deliberately dropped: see above.
        }
    }

    /** The activity is gone for good; the session handle must not outlive it. */
    override fun onCleared() {
        cleared = true
        closeOwnVault()
        super.onCleared()
    }

    fun clearError() = _state.update { it.copy(error = null) }

    // ---- Selection / search / filters ----

    fun togglePrivacy() = _state.update { it.copy(privacyMode = !it.privacyMode) }
    fun selectAll() = _state.update { it.copy(scope = Scope.All) }
    fun selectGroup(groupId: String) = _state.update { it.copy(scope = Scope.Group(groupId)) }
    fun selectAccount(accountId: String) = _state.update { it.copy(scope = Scope.OneAccount(accountId)) }
    fun setSearch(text: String) = _state.update { it.copy(search = text) }
    fun setFilter(filter: BookingFilter) = _state.update { it.copy(filter = filter) }
    fun resetFilter() = _state.update { it.copy(filter = BookingFilter(), search = "") }

    // ---- Editing (categories, tags, notes, rules) ----

    private fun editData(f: (VaultSnapshot) -> VaultSnapshot) {
        _state.update { s ->
            val next = f(s.data)
            if (s.vaultState == VaultState.Own) ownSnapshot = next
            s.copy(data = next)
        }
    }

    private fun editBooking(id: String, f: (Booking) -> Booking) =
        editData { d -> d.copy(bookings = d.bookings.map { if (it.id == id) f(it) else it }) }

    fun setCategory(bookingId: String, categoryId: String?) =
        editBooking(bookingId) { it.copy(categoryId = categoryId, categoryByRule = false) }

    fun toggleTag(bookingId: String, tagId: String) =
        editBooking(bookingId) { it.copy(tagIds = if (tagId in it.tagIds) it.tagIds - tagId else it.tagIds + tagId) }

    fun toggleBookingChecked(id: String) = editBooking(id) { it.copy(checked = !it.checked) }

    /** Books a SEPA transfer as an outgoing booking and reduces the account balance (Demo/Own). */
    fun submitTransfer(draft: SepaTransferDraft) {
        val date = draft.executionDate ?: java.time.LocalDate.now()
        val amount = -kotlin.math.abs(draft.amountCents)
        editData { d ->
            val booking = Booking(
                id = "b_tr_${System.nanoTime()}", accountId = draft.accountId, bookingDate = date,
                amountCents = amount, counterparty = draft.recipient, purpose = draft.purpose,
                isTransfer = true, transferReason = draft.purpose, counterpartyIban = draft.iban,
            )
            d.copy(
                bookings = (d.bookings + booking).sortedByDescending { it.bookingDate },
                accounts = d.accounts.map { if (it.id == draft.accountId) it.copy(balanceCents = it.balanceCents + amount) else it },
            )
        }
    }

    fun setNote(bookingId: String, note: String) = editBooking(bookingId) { it.copy(note = note) }

    fun setSplits(bookingId: String, splits: List<SplitPart>) = editBooking(bookingId) { it.copy(splits = splits) }

    fun addTag(name: String, colorHex: Long = 0xFF1976D2) {
        if (name.isBlank()) return
        editData { it.copy(tags = it.tags + Tag("t_${System.nanoTime()}", name.trim(), colorHex)) }
    }

    fun deleteTag(tagId: String) = editData { d ->
        d.copy(
            tags = d.tags.filterNot { it.id == tagId },
            bookings = d.bookings.map { it.copy(tagIds = it.tagIds - tagId) },
            rules = d.rules.map { r ->
                val id = tagId.toLongOrNull() ?: return@map r
                r.copy(tagIds = r.tagIds - id)
            },
        )
    }

    fun addCategory(name: String, colorHex: Long = 0xFF607D8B, parentId: String? = null) {
        if (name.isBlank()) return
        editData { it.copy(categories = it.categories + Category("c_${System.nanoTime()}", name.trim(), parentId, colorHex)) }
    }

    fun deleteCategory(categoryId: String) = editData { d ->
        d.copy(
            categories = d.categories.filterNot { it.id == categoryId }.map { if (it.parentId == categoryId) it.copy(parentId = null) else it },
            bookings = d.bookings.map { if (it.categoryId == categoryId) it.copy(categoryId = null) else it },
            rules = d.rules.filterNot { it.categoryId != 0L && it.categoryId.toString() == categoryId },
        )
    }

    // ---- Rules (#1880, Teil 3) ----
    //
    // A rule is the core's record and the core evaluates it: `save_rule`/`delete_rule` write it,
    // `apply_rules`/`apply_rule` write through the bookings, `preview_rule` counts. Only the demo
    // has no handle — there the snapshot stays the truth and [applyRulesTo] stands in.

    /** Demo only: a real loan is written through the core (Stufe 2, #1430). */
    fun upsertLoan(loan: ManualLoan) = editData { d ->
        val others = d.loans.filterNot { it.accountId == loan.accountId }
        d.copy(loans = others + loan)
    }

    fun deleteLoan(accountId: String) = editData { d -> d.copy(loans = d.loans.filterNot { it.accountId == accountId }) }

    fun upsertAsset(asset: TangibleAsset) = editData { d ->
        d.copy(assets = if (d.assets.any { it.id == asset.id }) d.assets.map { if (it.id == asset.id) asset else it } else d.assets + asset)
    }

    fun deleteAsset(id: String) = editData { d -> d.copy(assets = d.assets.filterNot { it.id == id }) }

    /**
     * Saves a rule and returns its id. With an open handle the core writes it; afterwards the
     * snapshot is read again, because a rule's write can change bookings as well (and the core
     * hands back ids the app cannot invent).
     */
    suspend fun saveRule(rule: CoreRule): Long {
        val vault = openVault()
        if (vault == null) {
            editData { d ->
                val exists = d.rules.any { it.id == rule.id }
                d.copy(rules = if (exists) d.rules.map { if (it.id == rule.id) rule else it } else d.rules + rule)
            }
            return rule.id
        }
        val id = ruleWrite("Regel speichern") { vault.saveRule(rule) } ?: return rule.id
        reloadOwn(vault)
        return id
    }

    /** Deletes a rule. The core clears the categories it had set, so the bookings are read again. */
    suspend fun deleteRule(ruleId: Long) {
        val vault = openVault()
        if (vault == null) {
            editData { d -> d.copy(rules = d.rules.filterNot { it.id == ruleId }) }
            return
        }
        if (ruleWrite("Regel löschen") { vault.deleteRule(ruleId) } == null) return
        reloadOwn(vault)
    }

    /**
     * Applies every enabled rule: a category only to uncategorized bookings (never overrides a
     * manual category), tags from every matching rule. Returns how many bookings changed.
     */
    suspend fun applyRules(): Int {
        val vault = openVault()
        if (vault == null) {
            var changed = 0
            val rules = _state.value.data.rules
            editData { d ->
                d.copy(bookings = d.bookings.map { b -> applyRulesTo(rules, b).also { if (it !== b) changed++ } })
            }
            return changed
        }
        val changed = ruleWrite("Regeln anwenden") { vault.applyRules(onlyUncategorized = false) } ?: return 0
        reloadOwn(vault)
        return changed
    }

    /**
     * Scoped apply (#759): only this rule, only uncategorized bookings in the current scope. The
     * core's `apply_rule` works on the whole vault, so the scope lives in the rule's account list
     * there; `only_uncategorized` is the same in both.
     */
    suspend fun applyRuleToUncategorized(rule: CoreRule): Int {
        val vault = openVault()
        if (vault == null) {
            var changed = 0
            val scoped = _state.value.scopedAccountIds
            editData { d ->
                d.copy(bookings = d.bookings.map { b ->
                    if (b.categoryId != null || b.accountId !in scoped) return@map b
                    applyRulesTo(listOf(rule), b).also { if (it !== b) changed++ }
                })
            }
            return changed
        }
        // A rule that is not saved yet has no id the core could apply.
        if (rule.id == 0L) return 0
        val changed = ruleWrite("Regel anwenden") { vault.applyRule(rule.id, onlyUncategorized = true) } ?: return 0
        reloadOwn(vault)
        return changed
    }

    /**
     * What the rule would do right now. The core answers with the matches of `preview_rule`
     * (capped at [RULE_PREVIEW_LIMIT]); the demo counts locally.
     */
    suspend fun previewRule(rule: CoreRule, limit: Int = RULE_PREVIEW_LIMIT): RulePreview {
        val vault = openVault()
        if (vault == null) {
            val scoped = _state.value.scopedAccountIds
            return RulePreview(
                count = _state.value.data.bookings.count { it.accountId in scoped && rule.matches(it) },
                local = true,
            )
        }
        val hits = ruleWrite("Vorschau") { vault.previewRule(rule, limit) } ?: return RulePreview(0)
        return RulePreview(count = hits.size, capped = hits.size >= limit)
    }

    /** The open handle, or null in demo mode and in a build without the native library. */
    private fun openVault(): OwnVault? = ownVault?.takeIf { _state.value.vaultState == VaultState.Own }

    /**
     * Runs a rule write on the core off the main thread. A refusal (a broken pattern, a category
     * that does not exist) lands in [AppUiState.error] instead of leaving the UI looking saved.
     */
    private suspend fun <T> ruleWrite(action: String, block: suspend () -> T): T? = try {
        withContext(Dispatchers.IO) { block() }
    } catch (e: Exception) {
        if (!cleared) {
            val reason = e.message?.takeIf { it.isNotBlank() } ?: e::class.simpleName ?: "unbekannter Fehler"
            _state.update { it.copy(error = "$action fehlgeschlagen: $reason") }
        }
        null
    }

    /**
     * Reads the vault again after a write that reached the core. Rule writes change bookings too —
     * a deleted rule clears the categories it set, an applied one writes to them — so refreshing
     * only the rule list would leave the list showing what the vault no longer has. Scope, filter
     * and search stay as the user left them; the snapshot itself is replaced, including the app's
     * unsaved edits of other things (categories, tags, notes) — writing those is #1430.
     */
    private suspend fun reloadOwn(vault: OwnVault) {
        val snapshot = withContext(Dispatchers.IO) { vault.snapshot() }
        if (cleared) return
        ownSnapshot = snapshot
        _state.update { it.copy(data = snapshot) }
    }

    // ---- Settings ----

    fun setLanguage(lang: String) = _state.update { it.copy(language = lang) }
    fun setOwnFintsId(own: Boolean) = _state.update { it.copy(useOwnFintsId = own) }
    fun setFintsProductId(id: String) = _state.update { it.copy(fintsProductId = id.trim()) }

    // ---- Derived values ----

    fun category(id: String?): Category? = id?.let { i -> _state.value.data.categories.firstOrNull { it.id == i } }
    fun account(id: String): Account? = _state.value.data.accounts.firstOrNull { it.id == id }

    /** Sum of expenses per category (cents, positive) for the current scope + filter. */
    fun spendingByCategory(): Map<String?, Long> =
        filterBookings(_state.value).filter { it.amountCents < 0 }
            .groupBy { it.categoryId }
            .mapValues { (_, v) -> -v.sumOf { it.amountCents } }

    /**
     * Net worth in [currency] — only that currency, because balances of different currencies are
     * not converted anywhere in the vault. Adding them would produce a number without a unit.
     */
    fun netWorthCents(currency: String = _state.value.data.primaryCurrency()): Long {
        val d = _state.value.data
        val counted = d.accounts.filter {
            !it.hidden && it.includeInTotal && it.currency.ifBlank { "EUR" } == currency
        }
        val countedIds = counted.map { it.id }.toSet()
        // A tangible asset whose account is counted is already inside that account's balance; only
        // assets of **uncounted** accounts (excluded, hidden or absent) never were, and only those
        // without any account at all are added on top (#1429).
        val allIds = d.accounts.map { it.id }.toSet()
        val looseAssets = d.assets.filter { it.accountId.isBlank() || it.accountId !in allIds }
        // A manual loan is an account whose balance already is the outstanding debt. Its record is
        // the progress behind that figure, so it counts only when that account is missing from the
        // snapshot (`allIds`, not `countedIds`): a loan account the user excluded — hidden,
        // includeInTotal = false, another currency — keeps its debt out of the total too, instead of
        // sneaking it back in through the record. Same predicate as the Kredite bucket.
        val looseLoans = d.loans.filter { it.accountId !in allIds }
        return counted.sumOf { it.balanceCents } + looseAssets.sumOf { it.valueCents } -
            looseLoans.sumOf { it.remainingCents }
    }

    companion object {
        /** Upper bound for `preview_rule`: the editor shows a count, not a booking list. */
        const val RULE_PREVIEW_LIMIT = 200

        fun filterBookings(s: AppUiState): List<Booking> {
            val ids = s.scopedAccountIds
            val f = s.filter
            val q = s.search.trim()
            return s.data.bookings.asSequence()
                .filter { it.accountId in ids }
                .filter { b ->
                    when (f.direction) {
                        Direction.Any -> true
                        Direction.Income -> b.amountCents > 0
                        Direction.Expense -> b.amountCents < 0
                    }
                }
                .filter { f.minCents == null || kotlin.math.abs(it.amountCents) >= f.minCents }
                .filter { f.maxCents == null || kotlin.math.abs(it.amountCents) <= f.maxCents }
                .filter { f.categoryId == null || it.categoryId == f.categoryId }
                .filter { f.tagId == null || f.tagId in it.tagIds }
                .filter { !f.uncategorizedOnly || it.categoryId == null }
                .filter { f.from == null || !it.bookingDate.isBefore(f.from) }
                .filter { f.to == null || !it.bookingDate.isAfter(f.to) }
                .filter { b ->
                    q.isEmpty() || listOf(b.counterparty, b.purpose, b.note, b.reference.orEmpty())
                        .any { it.contains(q, ignoreCase = true) }
                }
                .sortedByDescending { it.bookingDate }
                .toList()
        }
    }
}
