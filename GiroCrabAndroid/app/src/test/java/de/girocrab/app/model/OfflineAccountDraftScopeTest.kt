package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * The offline account sheet draft lives in a rememberSaveableStateHolder (restored from the
 * Activity instance state), while AppUiState.vaultSession starts over at 0 in a new process.
 * The holder key must therefore be namespaced by a process-scoped token.
 */
class OfflineAccountDraftScopeTest {

    @Test
    fun processDeathCannotRestoreADraftWhenVaultSessionReachesTheSameNumber() {
        // Process 1: a draft was saved while vault session 1 was open.
        val oldProcessToken = "process-1"
        val restoredHolder = mutableMapOf(
            OfflineAccountDraftScope.keyFor(oldProcessToken, 1) to "previous vault draft",
        )

        // Process death: the saved holder comes back, the ViewModel starts at session 0 and
        // climbs back to session 1 after unlocking a different vault.
        val newProcessToken = "process-2"
        assertNotEquals(
            "a restarted process must not reuse the previous process's holder key",
            OfflineAccountDraftScope.keyFor(oldProcessToken, 1),
            OfflineAccountDraftScope.keyFor(newProcessToken, 1),
        )
        assertNull(restoredHolder[OfflineAccountDraftScope.keyFor(newProcessToken, 0)])
        assertNull(
            "the previous vault's draft must not be reachable in the new process",
            restoredHolder[OfflineAccountDraftScope.keyFor(newProcessToken, 1)],
        )
    }

    @Test
    fun activityRecreationInTheSameProcessKeepsTheDraftKeyStable() {
        val token = OfflineAccountDraftScope.processToken
        val holder = mutableMapOf(OfflineAccountDraftScope.keyFor(token, 1) to "visible draft")

        // Rotation recreates the Activity and composition, not the process: same token, same
        // vaultSession, therefore the visible sheet restores its draft.
        assertEquals(OfflineAccountDraftScope.key(1), OfflineAccountDraftScope.keyFor(token, 1))
        assertEquals("visible draft", holder[OfflineAccountDraftScope.key(1)])
    }

    @Test
    fun eachVaultSessionInAProcessHasItsOwnHolderKey() {
        val token = OfflineAccountDraftScope.processToken
        val keys = (0..3).map { OfflineAccountDraftScope.keyFor(token, it) }
        assertEquals(keys.size, keys.toSet().size)
    }
}
