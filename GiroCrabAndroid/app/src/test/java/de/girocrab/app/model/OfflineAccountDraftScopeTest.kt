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
        var pendingMarker: String? = null
        var pendingBaselineIds: Set<Long> = emptySet()
        var uncertainSubmission: Boolean = false

        fun openSheet(vaultKey: String, draft: String) {
            savedVaultKey = vaultKey
            showSheet = true
            holder[OfflineAccountDraftScope.key(vaultKey)] = draft
        }

        /** Mirrors the reconciliation effect for a restored pending marker. */
        fun reconcileRestoredSubmission(
            accounts: List<OfflineAccountDraftScope.PendingAccount>,
            liveSubmitting: Boolean = false,
        ) {
            val marker = pendingMarker ?: return
            if (liveSubmitting) return
            if (OfflineAccountDraftScope.committedSubmissionExists(accounts, marker, pendingBaselineIds)) {
                pendingMarker = null
                pendingBaselineIds = emptySet()
                uncertainSubmission = false
                showSheet = false
                holder.remove(OfflineAccountDraftScope.key(savedVaultKey))
            } else {
                uncertainSubmission = true
            }
        }

        /** Mirrors the sheet's `saving = state.saving || offlineSubmissionUncertain`. */
        fun canSubmit(): Boolean = showSheet && !uncertainSubmission

        /** The LaunchedEffect in GiroCrabRoot on every vault adoption. */
        fun onVaultAdopted(vaultSession: Int, currentVaultKey: String?) {
            val dropped = OfflineAccountDraftScope.keysToDropOnAdoption(
                vaultSession, currentVaultKey, savedVaultKey,
            )
            dropped.forEach(holder::remove)
            if (dropped.isNotEmpty()) {
                showSheet = false
                pendingMarker = null
                pendingBaselineIds = emptySet()
            }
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

    @Test
    fun instanceKeyPreservesCanonicalPathIdentityAndSeparatesReplacementVaults() {
        val first = "instance-1"
        val second = "instance-2"
        // The canonical path SHA-256 remains the stable base of the key.
        assertEquals(keyA, OfflineAccountDraftScope.vaultKey(vaultA))
        assertEquals(
            OfflineAccountDraftScope.instanceKey(vaultA, first),
            OfflineAccountDraftScope.instanceKey(vaultA, first),
        )
        assertNotEquals(
            "a replacement vault at the same canonical path must get a different key",
            OfflineAccountDraftScope.instanceKey(vaultA, first),
            OfflineAccountDraftScope.instanceKey(vaultA, second),
        )
        assertNotEquals(
            OfflineAccountDraftScope.instanceKey(vaultA, first),
            OfflineAccountDraftScope.instanceKey(vaultB, first),
        )
        assertEquals(keyA, OfflineAccountDraftScope.instanceKey(vaultA, ""))

        val activity = ActivityState()
        val saved = OfflineAccountDraftScope.instanceKey(vaultA, first)
        activity.openSheet(saved, "A: draft")
        activity.onVaultAdopted(0, null)
        // Process death followed by a replacement vault at the SAME path but a new instance id.
        val replacement = OfflineAccountDraftScope.instanceKey(vaultA, second)
        val dropped = OfflineAccountDraftScope.keysToDropOnAdoption(1, replacement, saved)
        assertEquals(
            listOf(OfflineAccountDraftScope.key(saved), OfflineAccountDraftScope.key(replacement)),
            dropped,
        )
        activity.onVaultAdopted(1, replacement)
        assertNull(activity.holder[OfflineAccountDraftScope.key(saved)])
        assertNull(activity.visibleDraft(replacement))
    }

    @Test
    fun pendingSubmissionMarkerReconcilesCommittedDraftAndBlocksUncertainOne() {
        val marker = OfflineAccountDraftScope.PendingSubmission(
            name = "  Bargeld ",
            coreKind = "CASH",
            currency = "eur",
            openingCents = 12_345,
            note = " Taschengeld ",
        ).marker()
        val committed = listOf(
            OfflineAccountDraftScope.PendingAccount(42, "Bargeld", "CASH", "EUR", 12_345),
        )
        assertTrue(OfflineAccountDraftScope.committedSubmissionExists(committed, marker, emptySet()))
        assertFalse(
            OfflineAccountDraftScope.committedSubmissionExists(emptyList(), marker, emptySet()),
        )
        assertFalse(
            OfflineAccountDraftScope.committedSubmissionExists(
                listOf(OfflineAccountDraftScope.PendingAccount(42, "Bargeld", "CASH", "EUR", 99)),
                marker,
                emptySet(),
            ),
        )
        assertFalse(OfflineAccountDraftScope.committedSubmissionExists(committed, "malformed", emptySet()))

        // Case 1: process died after the core committed the account. The restored sheet is
        // closed and its draft dropped, so a second "Anlegen" cannot insert a duplicate row.
        val committedActivity = ActivityState()
        committedActivity.openSheet(keyA, "A: name, amounts, note")
        committedActivity.pendingMarker = marker
        committedActivity.reconcileRestoredSubmission(committed)
        assertFalse(committedActivity.showSheet)
        assertFalse(committedActivity.canSubmit())
        assertNull(committedActivity.holder[OfflineAccountDraftScope.key(keyA)])

        // Case 2: no matching account in the loaded vault yet. The restored draft stays
        // visible but "Anlegen" is blocked until the user dismisses it.
        val uncertainActivity = ActivityState()
        uncertainActivity.openSheet(keyA, "A: name, amounts, note")
        uncertainActivity.pendingMarker = marker
        uncertainActivity.reconcileRestoredSubmission(emptyList())
        assertTrue(uncertainActivity.uncertainSubmission)
        assertFalse("an unconfirmed restored submission must not be submittable", uncertainActivity.canSubmit())
        assertEquals("A: name, amounts, note", uncertainActivity.visibleDraft(keyA))
    }

    @Test
    fun olderMatchingAccountIsNotProofOfCreation() {
        val marker = OfflineAccountDraftScope.PendingSubmission(
            name = "Bargeld", coreKind = "CASH", currency = "EUR", openingCents = 0,
            note = " neu ",
        ).marker()
        // The vault already had an identical account (core permits duplicates with fresh ids).
        val older = OfflineAccountDraftScope.PendingAccount(7, "Bargeld", "CASH", "EUR", 0)
        assertFalse(
            "an older account with identical attributes cannot confirm the submission",
            OfflineAccountDraftScope.committedSubmissionExists(listOf(older), marker, setOf(7L)),
        )
        // The new account created by this submission has an id outside the saved baseline.
        val created = OfflineAccountDraftScope.PendingAccount(8, "Bargeld", "CASH", "EUR", 0)
        assertTrue(
            OfflineAccountDraftScope.committedSubmissionExists(listOf(older, created), marker, setOf(7L)),
        )

        val activity = ActivityState()
        activity.openSheet(keyA, "A: draft")
        activity.pendingMarker = marker
        activity.pendingBaselineIds = setOf(7L)
        activity.reconcileRestoredSubmission(listOf(older))
        assertTrue("uncertainty must be preserved", activity.uncertainSubmission)
        assertTrue("sheet must stay open", activity.showSheet)
        assertFalse(activity.canSubmit())
    }

    @Test
    fun loanMarkerIsComparedAgainstNegativeCoreBalance() {
        val marker = OfflineAccountDraftScope.PendingSubmission(
            name = "Kredit", coreKind = "LOAN", currency = "EUR",
            openingCents = 10_000, loanOriginalCents = 15_000,
        ).marker()
        val storedLoan = OfflineAccountDraftScope.PendingAccount(9, "Kredit", "LOAN", "EUR", -10_000)
        assertTrue(
            "the core stores the negative remaining debt for loans",
            OfflineAccountDraftScope.committedSubmissionExists(listOf(storedLoan), marker, emptySet()),
        )
        assertFalse(
            "a positive balance must not confirm a loan submission",
            OfflineAccountDraftScope.committedSubmissionExists(
                listOf(OfflineAccountDraftScope.PendingAccount(9, "Kredit", "LOAN", "EUR", 10_000)),
                marker, emptySet(),
            ),
        )
        val zeroDebt = OfflineAccountDraftScope.PendingSubmission(
            name = "Kredit", coreKind = "LOAN", currency = "EUR",
            openingCents = 0, loanOriginalCents = 15_000,
        ).marker()
        assertTrue(
            OfflineAccountDraftScope.committedSubmissionExists(
                listOf(OfflineAccountDraftScope.PendingAccount(9, "Kredit", "LOAN", "EUR", 0)),
                zeroDebt, emptySet(),
            ),
        )
    }

    @Test
    fun liveSubmissionInTheViewModelSuppressesReconciliationAfterRotation() {
        val activity = ActivityState()
        activity.openSheet(keyA, "A: draft")
        activity.pendingMarker = OfflineAccountDraftScope.PendingSubmission(
            name = "Bargeld", coreKind = "CASH", currency = "EUR", openingCents = 100,
        ).marker()
        activity.pendingBaselineIds = setOf(1L)

        // Activity recreation: the ViewModel still owns the live operation, the snapshot has no
        // matching account yet. No restart warning may appear while creation is in flight.
        activity.reconcileRestoredSubmission(emptyList(), liveSubmitting = true)
        assertFalse(activity.uncertainSubmission)
        assertTrue(activity.canSubmit())

        // New process: the ViewModel starts at false with the restored marker, so reconciliation
        // runs against the loaded snapshot and blocks a second submission when unconfirmed.
        activity.reconcileRestoredSubmission(emptyList(), liveSubmitting = false)
        assertTrue(activity.uncertainSubmission)
        assertFalse(activity.canSubmit())
    }
}
