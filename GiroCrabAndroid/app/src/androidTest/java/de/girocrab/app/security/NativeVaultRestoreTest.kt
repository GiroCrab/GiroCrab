package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** #4049 against the real core: the bridge to `restore_preview` and `restore_confirmed_backup`. */
@RunWith(AndroidJUnit4::class)
class NativeVaultRestoreTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-restore")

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
    fun onlyTheConfirmedStateIsReplaced() {
        val key = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES).also { SecureRandom().nextBytes(it) }
        val vault = NativeVaultOpener().open(File(dir, "vault.sqlcipher").path, key)
            ?: throw AssertionError("opener returned no handle (core not linked?)")
        try {
            val backup = File(dir, "backup.girocrab-backup").path
            vault.writeBackup(backup, "geheim1234")
            assertFalse(vault.restorePreview().needsConfirmation)

            vault.createTag("Urlaub", "#2563EB")
            val shown = vault.restorePreview()
            assertTrue(shown.needsConfirmation)
            assertEquals(1L, shown.tags)

            vault.createTag("Steuer", "#D32F2F")
            assertFalse(vault.restoreConfirmedBackup(backup, "geheim1234", shown.state))
            assertEquals(2L, vault.restorePreview().tags)

            assertTrue(vault.restoreConfirmedBackup(backup, "geheim1234", vault.restorePreview().state))
            assertEquals(0L, vault.restorePreview().tags)
        } finally {
            vault.close()
        }
    }
}
