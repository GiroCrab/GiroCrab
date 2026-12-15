package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Die Einstellungen des Kerns (#1430) gegen das echte Kern-Bibliothekobjekt: sie liegen im
 * verschlüsselten Tresor, ein Geheimnis kommt nie über die Liste, und die FinTS-Wahl ist ein
 * Kern-Schlüssel statt eines App-Feldes.
 *
 * Wie `NativeVaultWriteTest` braucht der Test keine Sicherungsdatei: `seed_demo_data` legt den
 * Tresor an, und jeder Aufruf wird auf der generierten Bindung über Namen und Argumentzahl
 * aufgelöst — ein umbenannter Parameter fällt hier auf, nicht erst in der Oberfläche.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultSettingsTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-native-settings")
    private val opener = NativeVaultOpener()
    private val path get() = File(dir, "settings.sqlcipher").path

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

    /** Was einmal im Tresor steht, steht nach dem Schließen und Öffnen immer noch da. */
    @Test
    fun aSettingWrittenThroughTheHandleIsThereAfterReopen() {
        open { vault ->
            vault.seedDemoData()
            vault.setSetting("comdirect.client_id", "kunden-id")
            assertEquals("kunden-id", vault.getSetting("comdirect.client_id"))
        }

        open { vault ->
            assertEquals(
                "die Einstellung liegt im Tresor, nicht im Speicher der App",
                "kunden-id",
                vault.getSetting("comdirect.client_id"),
            )
            val entry = vault.listSettings().single { it.key == "comdirect.client_id" }
            assertTrue("der Katalog nennt sie als gesetzt", entry.hasValue)
            assertFalse("kein Geheimnis", entry.isSecret)
            assertEquals("der Wert steht in der Liste", "kunden-id", entry.value)
        }
    }

    /** Ein Geheimnis trägt in der Liste keinen Wert — sonst stünde es auf dem Bildschirm. */
    @Test
    fun aSecretIsNotInTheListButInGetSetting() {
        open { vault ->
            vault.seedDemoData()
            vault.setSetting("fints.product_id", "GEOHEIM")

            val entry = vault.listSettings().single { it.key == "fints.product_id" }
            assertTrue("als Geheimnis gekennzeichnet", entry.isSecret)
            assertTrue("gesetzt", entry.hasValue)
            assertEquals("die Liste trägt den Wert nicht", "", entry.value)
            assertEquals(
                "der Wert ist da, aber nur über getSetting",
                "GEOHEIM",
                vault.getSetting("fints.product_id"),
            )
        }
    }

    /**
     * `set_setting` mit leerem Wert löscht den gespeicherten Wert. Danach gilt wieder der Standard
     * des Kerns — `get_setting` liefert die *wirksame* Einstellung, nicht die gespeicherte Zeile.
     */
    @Test
    fun anEmptyValueFallsBackToTheDefault() {
        open { vault ->
            vault.seedDemoData()
            val before = vault.listSettings().single { it.key == "paypal.environment" }
            assertEquals("der Standard steht schon in der Liste", "live", before.value)

            vault.setSetting("paypal.environment", "sandbox")
            assertEquals("sandbox", vault.getSetting("paypal.environment"))

            vault.setSetting("paypal.environment", "")
            assertEquals(
                "ein leerer Wert löscht die Zeile; danach gilt wieder der Standard",
                "live",
                vault.getSetting("paypal.environment"),
            )
        }
    }

    /** Ohne Standard fällt nichts zurück: dort ist ein leerer Wert wirklich „nicht gesetzt". */
    @Test
    fun deletingASettingWithoutDefaultLeavesItUnset() {
        open { vault ->
            vault.seedDemoData()
            vault.setSetting("fints.product_id", "MEINE-ID")
            assertEquals("MEINE-ID", vault.getSetting("fints.product_id"))

            vault.setSetting("fints.product_id", "")
            assertNull("kein Standard, also nichts mehr gesetzt", vault.getSetting("fints.product_id"))
            assertFalse(vault.listSettings().single { it.key == "fints.product_id" }.hasValue)
        }
    }

    /** Die FinTS-Wahl ist ein Schlüssel des Kerns; die eigene ID bleibt dabei erhalten. */
    @Test
    fun theFintsModeRoundTripsAndKeepsTheOwnId() {
        open { vault ->
            vault.seedDemoData()
            vault.setSetting("fints.product_id", "MEINE-ID")

            vault.setFintsProductIdMode("own")
            assertEquals("own", vault.fintsProductIdMode())
            assertEquals(
                "mit eigener ID sendet der Kern die eigene Registrierung",
                "own",
                vault.fintsProductIdSource(),
            )

            vault.setFintsProductIdMode("builtin")
            assertEquals("builtin", vault.fintsProductIdMode())
            assertEquals(
                "die eigene ID bleibt gespeichert, auch wenn sie nicht gesendet wird",
                "MEINE-ID",
                vault.getSetting("fints.product_id"),
            )
        }
    }

    private fun <T> open(block: (OwnVault) -> T): T {
        val vault = opener.open(path, key)
            ?: throw AssertionError("opener returned no handle (core not linked?)")
        return vault.use(block)
    }
}
