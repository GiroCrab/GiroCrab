package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Proves the vault_manager FFI path (#1472): the open handle lists, creates and deletes named
 * vaults in its own directory, the name rules stay in the core, and the open vault cannot be
 * deleted through the same list.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultVaultManagerTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-vault-manager")
    private val opener = NativeVaultOpener()

    @Before
    fun clean() {
        dir.deleteRecursively()
        dir.mkdirs()
    }

    @After
    fun tearDown() {
        dir.deleteRecursively()
    }

    @Test
    fun listsCreatesAndDeletesNamedVaults() {
        val activePath = File(dir, "Aktiv.girocrab").path
        val handle = handle(opener.open(activePath, randomKey()), "opener returned no handle")
        try {
            assertEquals(listOf("Aktiv"), handle.listVaults().map { it.id })
            assertEquals(activePath, handle.openVaultPath)

            val created = handle.createVault("Privat")
            assertEquals("Privat", created.id)
            assertEquals("Privat", created.name)
            assertEquals(File(dir, "Privat.girocrab").path, created.path)
            assertTrue("create_vault must write the file", File(created.path).isFile)

            assertThrows(IllegalStateException::class.java) { handle.createVault("privat") }
            assertThrows(IllegalStateException::class.java) { handle.createVault("../ausbruch") }
            assertThrows(IllegalStateException::class.java) { handle.createVault(" ") }
            assertEquals(setOf("Aktiv", "Privat"), handle.listVaults().map { it.name }.toSet())

            // The open vault is listed but never deletable through the handle.
            assertThrows(IllegalStateException::class.java) { handle.deleteVault("Aktiv") }
            assertTrue("the open vault file must survive", File(activePath).isFile)

            handle.deleteVault("Privat")
            assertFalse("delete_vault must remove the file", File(created.path).exists())
            assertEquals(listOf("Aktiv"), handle.listVaults().map { it.name })
        } finally {
            handle.close()
        }
    }

    @Test
    fun rejectsUnknownIdWithoutTouchingOtherFiles() {
        val activePath = File(dir, "Aktiv.girocrab").path
        val handle = handle(opener.open(activePath, randomKey()), "opener returned no handle")
        try {
            val keep = File(dir, "bleibt.txt").apply { writeText("x") }
            assertThrows(IllegalStateException::class.java) { handle.deleteVault("gibt-es-nicht") }
            assertTrue(keep.isFile)
            assertTrue(File(activePath).isFile)
        } finally {
            handle.close()
        }
    }

    private fun handle(vault: OwnVault?, message: String): OwnVault =
        vault ?: throw AssertionError(message)

    private fun randomKey(): ByteArray = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES).also {
        SecureRandom().nextBytes(it)
    }
}
