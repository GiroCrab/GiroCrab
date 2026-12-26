package de.girocrab.app.security

import de.girocrab.app.model.OfflineAccountDraftScope
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertFalse
import org.junit.Test

/**
 * A replacement vault must rotate its draft identity before the wrapped key is committed:
 * a process death after the commit must never expose the new vault under the old identity,
 * and a persistence failure in the rotation must abort the import cleanly.
 */
class VaultImporterCommitOrderTest {

    @Test
    fun rotatesIdentityBeforeCommittingTheWrappedKey() {
        val steps = mutableListOf<String>()
        commitReplacementVault(
            beforeCommit = { steps += "rotate" },
            storeWrapped = { steps += "storeWrapped" },
        )
        assertEquals(listOf("rotate", "storeWrapped"), steps)
    }

    @Test
    fun identityPersistenceFailureAbortsBeforeTheWrappedKeyIsStored() {
        val steps = mutableListOf<String>()
        val thrown = runCatching {
            commitReplacementVault(
                beforeCommit = {
                    steps += "rotate"
                    error("vault instance id not persisted")
                },
                storeWrapped = { steps += "storeWrapped" },
            )
        }.exceptionOrNull()

        assertEquals(listOf("rotate"), steps)
        assertFalse("the wrapped key must not be published", steps.contains("storeWrapped"))
        assertEquals("vault instance id not persisted", thrown?.message)
    }

    @Test
    fun processDeathRightAfterStoringTheWrappedKeyNeverReusesTheOldDraftScope() {
        val canonicalPath = "/data/user/0/de.girocrab.app/files/vault.db"
        var persistedIdentity = "old-instance"
        val draftKey = OfflineAccountDraftScope.instanceKey(canonicalPath, persistedIdentity)

        // The process dies right after the wrapped key is stored, before the caller adopts the vault.
        runCatching {
            commitReplacementVault(
                beforeCommit = { persistedIdentity = "replacement-instance" },
                storeWrapped = { throw IllegalStateException("process death") },
            )
        }

        // The restarted process derives the scope from the persisted identity at the same path.
        assertNotEquals(draftKey, OfflineAccountDraftScope.instanceKey(canonicalPath, persistedIdentity))
    }
}
