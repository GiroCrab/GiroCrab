package de.girocrab.app.model

import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The offline account sheet draft lives in a rememberSaveableStateHolder (restored from the
 * Activity instance state), while AppUiState.vaultSession starts over at 0 in a new process.
 * The holder key must therefore be bound to the vault's identity, not to a process/session number:
 * the same vault keeps its draft after process death, a replacement vault never sees it.
 */
class OfflineAccountDraftScopeTest {

    private val vaultA = "/data/user/0/de.girocrab.app/vaults/a.girocrab"
    private val vaultB = "/data/user/0/de.girocrab.app/vaults/b.girocrab"
    private val keyA = OfflineAccountDraftScope.vaultKey(vaultA)
    private val keyB = OfflineAccountDraftScope.vaultKey(vaultB)

    /**
     * Mirrors the Activity's saved state: [savedVaultKey] and [showSheet] are rememberSaveable,
     * the holder is backed by the saved instance state, while the ViewModel's vaultSession and
     * currentVaultKey are in-memory (0 / null until a vault is adopted in this process).
     */
    private class ActivityState {
        val holder = mutableMapOf<String, String>()
        var savedVaultKey: String? = null
        var showSheet: Boolean = false

        fun openSheet(vaultKey: String, draft: String) {
            savedVaultKey = vaultKey
            showSheet = true
            holder[OfflineAccountDraftScope.key(vaultKey)] = draft
        }

        /** The LaunchedEffect in GiroCrabRoot on every vault adoption. */
        fun onVaultAdopted(vaultSession: Int, currentVaultKey: String?) {
            val dropped = OfflineAccountDraftScope.keysToDropOnAdoption(
                vaultSession, currentVaultKey, savedVaultKey,
            )
            dropped.forEach(holder::remove)
            if (dropped.isNotEmpty()) showSheet = false
            if (vaultSession > 0) savedVaultKey = currentVaultKey
        }

        /** The sheet guard and SaveableStateProvider key in GiroCrabRoot. */
        fun visibleSheetKey(currentVaultKey: String?): String? =
            if (showSheet && currentVaultKey != null && savedVaultKey == currentVaultKey) {
                OfflineAccountDraftScope.key(currentVaultKey)
            } else null

        fun visibleDraft(currentVaultKey: String?): String? =
            visibleSheetKey(currentVaultKey)?.let(holder::get)
    }

    @Test
    fun vaultKeyIsStableAcrossProcessesAndDistinctPerVault() {
        // The same canonical path in a new process must derive the exact same identity.
        assertEquals(keyA, OfflineAccountDraftScope.vaultKey(vaultA))
        assertNotEquals("different vaults must never share a draft key", keyA, keyB)
        assertNotEquals(OfflineAccountDraftScope.key(keyA), OfflineAccountDraftScope.key(keyB))
        assertFalse(
            "the saved key must not carry the file path",
            OfflineAccountDraftScope.key(keyA).contains(vaultA),
        )
        // AppViewModel canonicalizes the path before deriving the key, so non-canonical
        // spellings of the same file still resolve to the same draft.
        val dir = Files.createTempDirectory("gc-vault-key").toFile()
        try {
            val file = File(dir, "vault.girocrab")
            val canonical = file.canonicalPath
            val nonCanonical = File(dir, "sub/../vault.girocrab").path
            // AppViewModel runs canonicalVaultPath before deriving the key.
            assertEquals(canonical, File(nonCanonical).canonicalPath)
            assertEquals(
                OfflineAccountDraftScope.vaultKey(canonical),
                OfflineAccountDraftScope.vaultKey(File(nonCanonical).canonicalPath),
            )
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun processDeathWithSameVaultPreservesTheVisibleDraft() {
        val activity = ActivityState()
        // Process 1: vault A is open with session 1 and a saved draft in the sheet.
        activity.openSheet(keyA, "A: name, amounts, note")

        // Process death: holder and savedVaultKey come back; the ViewModel is recreated at 0/null.
        assertTrue(
            "cold start must not wipe the restored holder before unlock",
            OfflineAccountDraftScope.keysToDropOnAdoption(0, null, keyA).isEmpty(),
        )
        activity.onVaultAdopted(0, null)
        assertNull("sheet is hidden until the vault is unlocked", activity.visibleSheetKey(null))

        // Unlocking the SAME vault reaches session 1 again in the new process.
        val restoredKey = OfflineAccountDraftScope.vaultKey(vaultA)
        activity.onVaultAdopted(1, restoredKey)

        assertTrue(
            "same vault after process death must not drop its draft",
            OfflineAccountDraftScope.keysToDropOnAdoption(1, restoredKey, keyA).isEmpty(),
        )
        assertEquals(OfflineAccountDraftScope.key(keyA), activity.visibleSheetKey(restoredKey))
        assertEquals("A: name, amounts, note", activity.visibleDraft(restoredKey))
    }

    @Test
    fun processDeathWithReplacementVaultAtSessionOneNeverShowsOrSubmitsTheOldDraft() {
        val activity = ActivityState()
        activity.openSheet(keyA, "A: name, amounts, note")

        // Process death: same saved holder, fresh ViewModel (session 0).
        activity.onVaultAdopted(0, null)
        assertEquals("A: name, amounts, note", activity.holder[OfflineAccountDraftScope.key(keyA)])

        // A replacement vault is unlocked and reaches the same session number 1.
        val dropped = OfflineAccountDraftScope.keysToDropOnAdoption(1, keyB, keyA)
        assertEquals(listOf(OfflineAccountDraftScope.key(keyA), OfflineAccountDraftScope.key(keyB)), dropped)
        activity.onVaultAdopted(1, keyB)

        assertNull("A's draft must be removed from the holder", activity.holder[OfflineAccountDraftScope.key(keyA)])
        assertNull("B must not inherit any draft", activity.visibleDraft(keyB))
        assertNull("the sheet must stay closed for the replacement vault", activity.visibleSheetKey(keyB))
    }

    @Test
    fun inProcessVaultSwitchDropsThePreviousDraft() {
        val activity = ActivityState()
        activity.openSheet(keyA, "A: name, amounts, note")
        activity.onVaultAdopted(1, keyA)
        assertEquals("A: name, amounts, note", activity.visibleDraft(keyA))

        // Switching to vault B in the same process bumps vaultSession to 2.
        val dropped = OfflineAccountDraftScope.keysToDropOnAdoption(2, keyB, keyA)
        assertEquals(listOf(OfflineAccountDraftScope.key(keyA), OfflineAccountDraftScope.key(keyB)), dropped)
        activity.onVaultAdopted(2, keyB)

        assertNull(activity.holder[OfflineAccountDraftScope.key(keyA)])
        assertNull(activity.visibleDraft(keyB))
        assertFalse(activity.showSheet)
    }

    @Test
    fun lockAndUnlockADifferentVaultInTheSameProcessDropsTheOldDraft() {
        val activity = ActivityState()
        activity.openSheet(keyA, "A: name, amounts, note")
        activity.onVaultAdopted(1, keyA)

        // lock() resets AppUiState, including vaultSession = 0 and currentVaultKey = null.
        activity.onVaultAdopted(0, null)
        assertEquals("A: name, amounts, note", activity.visibleDraft(keyA))
        assertNull(activity.visibleSheetKey(null))

        // Unlocking a replacement vault starts a new own-vault session with a different identity.
        activity.onVaultAdopted(1, keyB)
        assertNull(activity.holder[OfflineAccountDraftScope.key(keyA)])
        assertNull(activity.visibleDraft(keyB))
    }

    @Test
    fun rotationInTheSameProcessKeepsTheDraft() {
        val activity = ActivityState()
        activity.openSheet(keyA, "A: name, amounts, note")
        activity.onVaultAdopted(1, keyA)

        // Activity recreation keeps the process, the savedVaultKey and the SaveableStateHolder;
        // no vault adoption happens, and the same vault key resolves to the same holder entry.
        assertEquals(keyA, OfflineAccountDraftScope.vaultKey(vaultA))
        assertTrue(OfflineAccountDraftScope.keysToDropOnAdoption(1, keyA, activity.savedVaultKey).isEmpty())
        assertEquals(OfflineAccountDraftScope.key(keyA), activity.visibleSheetKey(keyA))
        assertEquals("A: name, amounts, note", activity.visibleDraft(keyA))
    }
}
