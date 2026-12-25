package de.girocrab.app.security

import org.junit.Assert.assertEquals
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
}
