package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.SecureRandom
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Bankabruf gegen das echte Kern-Bibliothekobjekt (Stufe 3, Schritt 2).
 *
 * Der Zugang heißt `demo` — der magische Login des Kerns. `begin_sync_inner` erkennt ihn an genau
 * diesem Anmeldenamen (`let demo = demo || magic`, `connectors/persist.rs`) und simuliert die Bank:
 * keine Zugangsdaten, kein Netz, keine FinTS-Produktregistrierung. Die Zustandsmaschine läuft also
 * echt, nur die Gegenseite ist erfunden. `demo = false` ist dabei Absicht — die App schaltet nichts
 * scharf, was der Kern schon selbst erkennt.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultSyncTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-native-sync")
    private val opener = NativeVaultOpener()
    private val path get() = File(dir, "sync.sqlcipher").path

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

    /** Der ganze Abruf läuft bis `Finished` durch: Freigabe in der Bank-App wird gepollt, nicht gefragt. */
    @Test
    fun aDemoConnectionIsFetchedToTheEndWithoutABank() = open { vault ->
        val id = vault.addBankConnection("FinTS", "Testbank", "demo")
        val run = vault.beginSync(id, "12345", demo = false)
        val finished = try {
            var step = run.start()
            var polls = 0
            // Der Demo-Connector gibt erst nach zwei Abfragen frei; gedeckelt, damit ein Fehler im
            // Kern als Fehlschlag endet statt als hängender Test.
            while (step !is SyncStep.Finished && polls < 12) {
                step = run.poll()
                polls++
            }
            step as? SyncStep.Finished
                ?: throw AssertionError("kein Abschluss nach $polls Abfragen, zuletzt: $step")
        } finally {
            run.close()
        }

        assertTrue("die Meldung nennt Zahlen des Kerns", finished.summary.notice().isNotBlank())
        assertTrue(
            "der Abruf hat Konten in den Tresor geschrieben",
            vault.snapshot().accounts.isNotEmpty(),
        )
        val row = vault.listBankConnections().single { it.id == id }
        assertNotNull("der Kern merkt sich den letzten Abruf", row.lastSyncUnix)
    }

    /**
     * Ein Zugang, dessen Anmeldung im Browser läuft, endet als Fehler — nicht als hängender Abruf.
     *
     * Trade Republic verlangt eine Browser-Anmeldung (AWS WAF), bevor überhaupt ein Schritt läuft; die
     * Demo-Sitzung greift dort nicht. Der Fehler muss beim Aufruf ankommen, damit die Oberfläche ihn
     * zeigen kann. Eine Code-Frage im echten Kern gibt es mit den heute anlegbaren Zugängen nicht —
     * deshalb deckt der ViewModel-Test die Code-Antwort ab.
     */
    @Test
    fun aConnectorThatNeedsItsBrowserLoginIsReportedInsteadOfHanging() = open { vault ->
        val id = vault.addBankConnection("TradeRepublic", "Depot", "demo")
        val error = runCatching {
            val run = vault.beginSync(id, "", demo = false)
            try {
                run.start()
            } finally {
                run.close()
            }
        }.exceptionOrNull()

        assertNotNull("ohne Browser-Anmeldung kein Abruf", error)
        val text = error.toString()
        assertTrue("die Meldung sagt, was fehlt: $text", text.contains("Browser"))
    }

    /**
     * Ein Zugang, den es nicht gibt, liefert den Fehler des Kerns — keine still leere Sitzung.
     * Geprüft wird die Meldung, nicht nur „es hat geworfen": ein Adapterfehler an anderer Stelle
     * hätte den Test sonst auch bestanden (#2660 review).
     *
     * Der Kern antwortet mit `CoreError::NotFound { what: "Bankverbindung 4242" }`
     * (`connectors/persist.rs`, `begin_sync_inner`).
     */
    @Test
    fun anUnknownConnectionIsRefused() = open { vault ->
        val error = runCatching { vault.beginSync(4242, "12345", demo = false) }.exceptionOrNull()
        assertNotNull("ohne Zugang kein Abruf", error)
        val text = error.toString()
        assertTrue("die Meldung nennt den fehlenden Zugang: $text", text.contains("Bankverbindung"))
        assertTrue("und zwar den angefragten: $text", text.contains("4242"))
    }

    private fun <T> open(block: suspend (OwnVault) -> T): T = runBlocking {
        val vault = opener.open(path, key)
            ?: throw AssertionError("opener returned no handle (core not linked?)")
        try {
            block(vault)
        } finally {
            runCatching { vault.close() }
        }
    }
}
