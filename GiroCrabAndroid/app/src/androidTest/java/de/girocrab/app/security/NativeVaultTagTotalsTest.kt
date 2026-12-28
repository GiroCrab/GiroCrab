package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * #3148: Die Tag-Auswertung muss `tag_totals` des Kerns nehmen. Dieser Test beweist die
 * Android-Bindung (Filter mit Uhrzeitfenster, typisierte `TagTotal`-Zeilen, u32-Zähler als int);
 * die inhaltlichen Split-/Rollenregeln prüft der Kern selbst in `tags/tests.rs`.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultTagTotalsTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-native-tag-totals")
    private val opener = NativeVaultOpener()
    private val path get() = File(dir, "tags.sqlcipher").path
    private lateinit var key: ByteArray

    @Before
    fun clean() {
        dir.deleteRecursively()
        dir.mkdirs()
        key = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES).also { SecureRandom().nextBytes(it) }
    }

    @After
    fun tearDown() {
        dir.deleteRecursively()
    }

    @Test
    fun tagTotalsAreReadFromTheCoreAsTypedNetSums() {
        open { core ->
            core.seedDemoData()
            val totals = core.tagTotals("2000-01-01", "2099-12-31", emptyList())
            assertTrue("the core has to return tag rows for the demo vault", totals.isNotEmpty())
            assertTrue("every row carries a booking count", totals.all { it.count > 0 })
            assertTrue(
                "net sums must come through the typed record, not a Kotlin recomputation",
                totals.any { it.netCents != 0L },
            )
        }
    }

    private fun <T> open(block: (OwnVault) -> T): T {
        val vault = opener.open(path, key)
            ?: throw AssertionError("opener returned no handle (core not linked?)")
        return vault.use(block)
    }
}
