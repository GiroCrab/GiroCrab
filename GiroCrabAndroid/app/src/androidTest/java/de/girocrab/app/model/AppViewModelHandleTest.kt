package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.security.OwnVault
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import kotlinx.coroutines.runBlocking
import uniffi.girocrab_core.MatchKind as CoreMatchKind
import uniffi.girocrab_core.Rule as CoreRule
import uniffi.girocrab_core.RuleField as CoreRuleField

/**
 * The vault handle now lives for the unlocked session (#1880), the way the Apple client keeps it.
 * What has to hold: exactly one handle is open at a time, the lock closes it, the background lock
 * does not (the vault stays unlocked there), and a copy of the vault file is only taken after the
 * WAL was flushed — otherwise the copy misses committed frames.
 */
@RunWith(AndroidJUnit4::class)
class AppViewModelHandleTest {

    /** Stands in for a native handle; records what the ViewModel did to it. */
    private class FakeVault(
        private val failOn: Set<String> = emptySet(),
        private val rules: List<CoreRule> = emptyList(),
    ) : OwnVault {
        var closed = false
        var checkpoints = 0

        override val accountCount: Int get() = 0
        override val accountNames: List<String> get() = emptyList()
        override fun writeBackup(destPath: String, password: String) = Unit
        override fun restoreBackup(backupPath: String, password: String) = Unit
        override fun createOfflineAccount(name: String, kind: String, currency: String, openingCents: Long): Long = 0L
        override fun snapshot(): VaultSnapshot {
            snapshotReads += 1
            return VaultSnapshot(rules = rulesNow.toList())
        }

        override fun checkpoint() {
            checkpoints++
            if ("checkpoint" in failOn) throw IllegalStateException("wal_checkpoint: database busy")
        }

        override fun close() {
            closed = true
            if ("close" in failOn) throw IllegalStateException("handle already gone")
        }

        // ---- Rules (#1880, Teil 3) ----
        //
        // The fake keeps them like a vault does: a save gets an id back and shows up in the next
        // snapshot, a delete removes it. Tests that check the handle wiring need exactly that;
        // a fake that "saves" without changing anything would make broken wiring look fine.

        val savedRules = mutableListOf<CoreRule>()
        val deletedRuleIds = mutableListOf<Long>()
        var appliedAll = 0
        val appliedRuleIds = mutableListOf<Long>()
        var snapshotReads = 0

        private val rulesNow = rules.toMutableList()
        private var nextRuleId = 100L

        override fun saveRule(rule: CoreRule): Long {
            if ("saveRule" in failOn) throw IllegalStateException("Suchmuster ist leer")
            val id = if (rule.id != 0L) rule.id else nextRuleId++
            rulesNow.removeAll { it.id == id }
            rulesNow += rule.copy(id = id)
            savedRules += rule
            return id
        }

        override fun deleteRule(ruleId: Long) {
            if ("deleteRule" in failOn) throw IllegalStateException("Regel nicht gefunden")
            deletedRuleIds += ruleId
            rulesNow.removeAll { it.id == ruleId }
        }

        override fun applyRules(onlyUncategorized: Boolean): Int {
            if ("applyRules" in failOn) throw IllegalStateException("Tresor gesperrt")
            appliedAll++
            return 3
        }

        override fun applyRule(ruleId: Long, onlyUncategorized: Boolean): Int {
            appliedRuleIds += ruleId
            return 2
        }

        /**
         * The ViewModel only reads the size of what `preview_rule` returns, so this fake answers
         * with an empty list and counts the call: building a core booking by hand is not this
         * test's subject (the demo side of the preview is covered by RuleMatchingTest).
         */
        var previewCalls = 0

        override fun previewRule(rule: CoreRule, limit: Int): List<uniffi.girocrab_core.Booking> {
            if ("previewRule" in failOn) throw IllegalStateException("Suchmuster ist kein gültiger Ausdruck")
            previewCalls += 1
            return emptyList()
        }
    }

    @Test
    fun lockClosesTheSessionHandle() {
        val vm = AppViewModel()
        val vault = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.lock()

        assertTrue("the locked screen must not leave a native handle behind", vault.closed)
        assertEquals(VaultState.Locked, vm.state.value.vaultState)
    }

    /** #1428 (2.5): the background lock locks the window, not the vault — so the handle stays. */
    @Test
    fun backgroundLockKeepsTheHandle() {
        val vm = AppViewModel()
        val vault = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.lockForBackground()

        assertFalse("a background lock must not close the vault", vault.closed)
        assertTrue(vm.state.value.backgroundLocked)
    }

    /** Import after an unlock adopts a second handle; the first one must not leak. */
    @Test
    fun secondAdoptionClosesThePreviousHandle() {
        val vm = AppViewModel()
        val first = FakeVault()
        val second = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), first)

        vm.adoptOwnVault(VaultSnapshot(), second)

        assertTrue("the replaced handle has to be closed", first.closed)
        assertFalse("the adopted one stays open", second.closed)
    }

    @Test
    fun checkpointRunsOnTheOpenHandle() {
        val vm = AppViewModel()
        val vault = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        assertNull("a clean checkpoint reports nothing", vm.checkpointVault())
        assertEquals(1, vault.checkpoints)
    }

    /** A busy checkpoint means the copy would be incomplete: the caller must get a message. */
    @Test
    fun busyCheckpointIsReported() {
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), FakeVault(failOn = setOf("checkpoint")))

        val problem = vm.checkpointVault()

        assertNotNull("a failed checkpoint has to reach the caller", problem)
        assertTrue("unexpected message: $problem", problem!!.contains("Sicherung nicht erstellt"))
    }

    /** Without a handle there is nothing to flush, and no copy may be presented as a backup. */
    @Test
    fun checkpointWithoutHandleIsReported() {
        val vm = AppViewModel()

        assertNotNull("no vault open means no backup", vm.checkpointVault())
    }

    /** A close that fails must not keep the data on screen. */
    @Test
    fun failingCloseStillLocks() {
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), FakeVault(failOn = setOf("close")))

        vm.lock()

        assertEquals("the state has to be locked even if closing the handle fails", VaultState.Locked, vm.state.value.vaultState)
        assertTrue("and no snapshot may stay behind", vm.state.value.data.bookings.isEmpty())
    }

    /**
     * The import runs on an executor and posts its result later, with no lifecycle check. If the
     * activity is gone by then, `onCleared` already closed the previous handle — the incoming one
     * must not be stored, or it would hold the master key with nobody left to close it (review on
     * #2213).
     */
    @Test
    fun anImportThatArrivesAfterTeardownIsClosedInsteadOfStored() {
        val store = androidx.lifecycle.ViewModelStore()
        val vm = androidx.lifecycle.ViewModelProvider(
            store,
            androidx.lifecycle.ViewModelProvider.NewInstanceFactory(),
        )[AppViewModel::class.java]
        store.clear() // what the activity does on finish: onCleared()

        val late = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), late)

        assertTrue("the handle of a dead owner has to be closed", late.closed)
        assertTrue("nothing may be adopted anymore", vm.state.value.data.bookings.isEmpty())
        assertEquals(
            "and the state must not claim an open vault",
            VaultState.Locked,
            vm.state.value.vaultState,
        )
    }

    // ---- Rules (#1880, Teil 3): the app writes and applies them through the core ----

    private fun rule(pattern: String = "REWE", id: Long = 0L) = CoreRule(
        id = id, name = "REWE", categoryId = 3L, field = CoreRuleField.COUNTERPARTY,
        matchKind = CoreMatchKind.KEYWORD, pattern = pattern, caseSensitive = false,
        minAmountCents = null, maxAmountCents = null, accountIds = emptyList(),
        priority = 10, enabled = true, matchCount = 0u, tagIds = emptyList(),
    )

    /** A saved rule must be the vault's, not a copy the app keeps next to it. */
    @Test
    fun savingARuleGoesThroughTheHandleAndReadsTheSnapshotAgain() = runBlocking {
        val vm = AppViewModel()
        val vault = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        val id = vm.saveRule(rule())

        assertEquals("the id has to come from the vault, the app cannot invent one", 100L, id)
        assertEquals(1, vault.savedRules.size)
        assertEquals("REWE", vault.savedRules.single().pattern)
        assertEquals("the list has to show what the vault kept", listOf(100L), vm.state.value.data.rules.map { it.id })
        assertTrue("the snapshot must be read again after the write", vault.snapshotReads >= 1)
        assertNull("a successful save reports no error", vm.state.value.error)
    }

    /** `delete_rule` clears the categories it had set, so the whole snapshot has to be read again. */
    @Test
    fun deletingARuleGoesThroughTheHandle() = runBlocking {
        val vm = AppViewModel()
        val vault = FakeVault(rules = listOf(rule(id = 7L)))
        vm.adoptOwnVault(VaultSnapshot(rules = listOf(rule(id = 7L))), vault)

        vm.deleteRule(7L)

        assertEquals(listOf(7L), vault.deletedRuleIds)
        assertTrue("the vault changed bookings too, so the snapshot has to be read again", vault.snapshotReads >= 1)
        assertTrue("the deleted rule must be gone from the list", vm.state.value.data.rules.isEmpty())
    }

    @Test
    fun applyingAllRulesGoesThroughTheHandle() = runBlocking {
        val vm = AppViewModel()
        val vault = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        assertEquals("the count has to be the vault's", 3, vm.applyRules())
        assertEquals(1, vault.appliedAll)
    }

    @Test
    fun applyingASingleRuleUsesItsId() = runBlocking {
        val vm = AppViewModel()
        val vault = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        assertEquals(2, vm.applyRuleToUncategorized(rule(id = 7L)))
        assertEquals(listOf(7L), vault.appliedRuleIds)
    }

    /** The core applies by id; an unsaved rule has none, so nothing may be sent. */
    @Test
    fun anUnsavedRuleCannotBeApplied() = runBlocking {
        val vm = AppViewModel()
        val vault = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        assertEquals(0, vm.applyRuleToUncategorized(rule()))

        assertTrue("a rule with id 0 must not reach the handle", vault.appliedRuleIds.isEmpty())
    }

    @Test
    fun thePreviewIsTheCoresCount() = runBlocking {
        val vm = AppViewModel()
        val vault = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        val preview = vm.previewRule(rule(id = 7L))

        assertEquals(1, vault.previewCalls)
        assertFalse("the answer has to come from the core, not from the app's matcher", preview.local)
    }

    /** A broken pattern must reach the user instead of leaving the rule looking saved. */
    @Test
    fun aRefusalByTheCoreLandsInTheError() = runBlocking {
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), FakeVault(failOn = setOf("saveRule")))

        val id = vm.saveRule(rule(pattern = "("))

        assertEquals("nothing was saved, so the id stays as it was", 0L, id)
        val error = vm.state.value.error
        assertNotNull("a refused rule must not look saved", error)
        assertTrue("unexpected message: $error", error!!.contains("Suchmuster"))
    }
}
