package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.ConnectorKind
import de.girocrab.app.model.TanChoice
import de.girocrab.app.model.TanMethod
import de.girocrab.app.model.VaultSnapshotMapper
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Bankzugänge gegen das echte Kern-Bibliothekobjekt (Stufe 3, Schritt 1): anlegen, lesen, löschen.
 *
 * Der Zugang heißt `demo` — das ist der magische Login des Kerns (`demo.rs:357`), für den
 * `add_bank_connection` das `banking_gate` überspringt und den ein späterer Abruf ohne Netz
 * simuliert. Der Test braucht also weder Bankdaten noch eine Verbindung.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultBankTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-native-banks")
    private val opener = NativeVaultOpener()
    private val path get() = File(dir, "banks.sqlcipher").path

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

    /** Ein angelegter Zugang steht nach dem Schließen und Öffnen immer noch im Tresor. */
    @Test
    fun anAddedConnectionIsThereAfterReopen() {
        val created = open { vault ->
            vault.seedDemoData()
            val id = vault.addBankConnection("FinTS", "Testbank", "demo")
            assertTrue("die Id ist echt", id > 0)
            val row = vault.listBankConnections().single { it.id == id }
            // Der Kern liefert sein eigenes Enum; der App-Name entsteht erst im Mapper.
            assertEquals(uniffi.girocrab_core.ConnectorKind.FIN_TS_GENERIC, row.connector)
            assertEquals("Testbank", row.displayName)
            assertEquals("demo", row.loginName)
            id
        }

        open { vault ->
            val row = vault.listBankConnections().singleOrNull { it.id == created }
            assertNotNull("der Zugang liegt im Tresor, nicht im Speicher", row)
            assertEquals("demo", row?.loginName)
        }
    }

    /** Derselbe Anbieter mit demselben Login legt keinen zweiten Zugang an, sondern benennt um. */
    @Test
    fun theSameLoginIsUpdatedInsteadOfDuplicated() {
        open { vault ->
            vault.seedDemoData()
            val first = vault.addBankConnection("FinTS", "Alter Name", "demo")
            val second = vault.addBankConnection("FinTS", "Neuer Name", "demo")

            assertEquals("kein zweiter Zugang", first, second)
            val rows = vault.listBankConnections().filter { it.loginName == "demo" }
            assertEquals("genau einer", 1, rows.size)
            assertEquals("der Name folgt", "Neuer Name", rows.single().displayName)
        }
    }

    /** Löschen entfernt den Zugang; er taucht in der Liste nicht mehr auf. */
    @Test
    fun deletingRemovesTheConnection() {
        open { vault ->
            vault.seedDemoData()
            val id = vault.addBankConnection("FinTS", "Testbank", "demo")
            vault.deleteBankConnection(id)
            assertTrue(
                "nach dem Löschen ist der Zugang weg",
                vault.listBankConnections().none { it.id == id },
            )
        }
    }

    /** Der Mapper macht aus dem Kern-Enum den Namen, der in der Liste steht. */
    @Test
    fun theMapperNamesTheConnectorLikeTheListShowsIt() {
        open { vault ->
            vault.seedDemoData()
            val id = vault.addBankConnection("FinTS", "Testbank", "demo")
            val row = VaultSnapshotMapper.bankConnection(
                vault.listBankConnections().single { it.id == id },
            )
            assertEquals("FinTS", row.connectorLabel)
            assertEquals(ConnectorKind.FinTS, row.connector)
            assertEquals("Testbank", row.displayName)
        }
    }

    /**
     * „TAN-Verfahren" (#2047) über den echten Kern: vor dem ersten Abruf kennt der Zugang keine
     * Verfahren, er meldet sich nicht mit Schlüsseldatei an, und die Wahl liegt als Einstellung
     * `fints.tan_function.<id>` im Tresor.
     */
    @Test
    fun theTanChoiceOfALoginIsASetting() {
        open { vault ->
            vault.seedDemoData()
            val id = vault.addBankConnection("FinTS", "Testbank", "demo")

            assertEquals("vor dem ersten Abruf", emptyList<TanMethod>(), vault.fintsTanFunctions(id))
            assertFalse(vault.connectionKey(id).endsWith(":rah10"))

            vault.setSetting(TanChoice.key(id), "921")
            assertEquals("921", vault.getSetting(TanChoice.key(id)))
            vault.setSetting(TanChoice.key(id), "")
            assertEquals("automatisch", "", vault.getSetting(TanChoice.key(id)).orEmpty())

            assertNotNull(
                "ein unbekannter Zugang ist ein Fehler, keine leere Liste",
                runCatching { vault.fintsTanFunctions(id + 1000) }.exceptionOrNull(),
            )
        }
    }

    /** Was kein Bankzugang ist, lässt sich auch nicht als einer anlegen. */
    @Test
    fun anUnsupportedConnectorIsRejected() {
        open { vault ->
            vault.seedDemoData()
            val error = runCatching { vault.addBankConnection("Manual", "Von Hand", "x") }.exceptionOrNull()
            assertNotNull("ohne gültigen Connector kein stiller Ersatz", error)
            assertTrue(
                "die Meldung nennt den Grund: $error",
                error?.message.orEmpty().contains("Manual"),
            )
        }
    }

    private fun <T> open(block: (OwnVault) -> T): T {
        val vault = opener.open(path, key)
            ?: throw AssertionError("opener returned no handle (core not linked?)")
        return vault.use(block)
    }
}
