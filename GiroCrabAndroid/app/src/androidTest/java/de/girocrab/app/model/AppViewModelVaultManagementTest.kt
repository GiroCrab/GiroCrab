package de.girocrab.app.model

import android.net.Uri
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.girocrab.app.security.NativeVaultOpener
import de.girocrab.app.security.OwnVault
import java.io.File
import java.security.SecureRandom
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * ViewModel wiring for #1472, driven through a real core vault in a temp directory: list,
 * create, delete (with active-vault guard) and export to a SAF-style URI.
 */
@RunWith(AndroidJUnit4::class)
class AppViewModelVaultManagementTest {

    private val app = InstrumentationRegistry.getInstrumentation().targetContext
    private lateinit var dir: File
    private lateinit var handle: OwnVault
    private lateinit var vm: AppViewModel

    @Before
    fun setUp() {
        dir = File(app.cacheDir, "test-vault-management-${System.nanoTime()}").apply { mkdirs() }
        val key = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES).also { SecureRandom().nextBytes(it) }
        handle = requireNotNull(NativeVaultOpener().open(File(dir, "Aktiv.girocrab").path, key)) {
            "native core not linked"
        }
        vm = AppViewModel()
        runOnMain { vm.adoptOwnVault(handle.snapshot(), handle); null }
    }

    @After
    fun tearDown() {
        runOnMain { vm.lock(); null }
        dir.deleteRecursively()
    }

    @Test
    fun listsCreatesDeletesAndProtectsTheActiveVault() {
        runOnMain { vm.loadVaults() }
        assertEquals(listOf("Aktiv"), vm.vaults.value.vaults.map { it.name })
        assertEquals(File(dir, "Aktiv.girocrab").canonicalPath, vm.vaults.value.activePath?.let { File(it).canonicalPath })
        assertNull(vm.vaults.value.error)

        runOnMain { vm.createVault("Privat") }
        assertNull(vm.vaults.value.error)
        assertEquals(setOf("Aktiv", "Privat"), vm.vaults.value.vaults.map { it.name }.toSet())
        assertTrue(File(dir, "Privat.girocrab").isFile)

        // Core name validation and duplicate detection surface as a visible error.
        runOnMain { vm.createVault("privat") }
        assertNotNull("a duplicate must not disappear silently", vm.vaults.value.error)
        assertEquals(2, vm.vaults.value.vaults.size)

        // The vault the open handle came from is never deleted, even if it shows up in the list.
        val active = vm.vaults.value.vaults.first { it.name == "Aktiv" }
        runOnMain { vm.deleteVault(active) }
        assertNotNull(vm.vaults.value.error)
        assertTrue(File(dir, "Aktiv.girocrab").isFile)
        assertEquals(2, vm.vaults.value.vaults.size)

        val privat = vm.vaults.value.vaults.first { it.name == "Privat" }
        runOnMain { vm.deleteVault(privat) }
        assertNull(vm.vaults.value.error)
        assertFalse(File(privat.path).exists())
        assertEquals(listOf("Aktiv"), vm.vaults.value.vaults.map { it.name })
    }

    @Test
    fun exportsChosenVaultToPickedDocument() {
        runOnMain { vm.loadVaults() }
        runOnMain { vm.createVault("Export") }
        val vault = vm.vaults.value.vaults.first { it.name == "Export" }
        val content = "inhalt-der-tresordatei"
        File(vault.path).writeText(content)

        val target = File(dir, "gewaehlt.girocrab")
        var job: Job? = null
        runBlocking {
            job = withContext(Dispatchers.Main) {
                assertEquals("Export.girocrab", vm.prepareVaultExport(vault))
                vm.finishVaultExport(Uri.fromFile(target), app)
            }
            job?.join()
        }
        assertEquals(content, target.readText())
        assertNull(vm.vaults.value.error)
        assertTrue(vm.state.value.notice?.contains("Export") == true)
    }

    @Test
    fun cancelledExportLeavesTheVaultUntouched() {
        runOnMain { vm.loadVaults() }
        runOnMain { vm.createVault("Abbruch") }
        val vault = vm.vaults.value.vaults.first { it.name == "Abbruch" }
        runOnMain {
            assertNotNull(vm.prepareVaultExport(vault))
            assertNull(vm.finishVaultExport(null, app))
            null
        }
        assertFalse(vm.vaults.value.busy)
        assertNull(vm.vaults.value.error)
        assertTrue(File(vault.path).isFile)
    }

    /** Runs [block] on Main and waits for the Job it returns (if any) to finish. */
    private fun runOnMain(block: () -> Job?) {
        runBlocking {
            val job = withContext(Dispatchers.Main) { block() }
            job?.join()
        }
    }
}
