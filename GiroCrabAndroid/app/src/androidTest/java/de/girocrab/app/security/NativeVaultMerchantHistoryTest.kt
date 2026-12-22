package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * 4.8a gegen den echten Kern: die Händler-Historie (`merchant_history`) über die
 * Reflection-Brücke, mit Schlüssel und Konto-Id der Buchung. Die Werte müssen nach Schließen und
 * Neuöffnen gleich bleiben — sie hängen an den Buchungen im Tresor, nicht an App-Speicher.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultMerchantHistoryTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-merchant-history")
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
    fun merchantHistorySurvivesCloseAndReopen() {
        val path = File(dir, "merchant-history.sqlcipher").path
        val key = randomKey()
        var merchantKey = ""
        var accountId = 0L
        var allCount = 0
        var allTotal = 0L
        var accountCount = 0

        val vault = handle(opener.open(path, key), "opener returned no handle (core not linked?)")
        try {
            vault.seedDemoData()
            val booking = vault.snapshot().bookings.firstOrNull { it.merchantKey.isNotBlank() }
                ?: throw AssertionError("die Demodaten enthalten keine erkannte Buchung")
            merchantKey = booking.merchantKey
            accountId = booking.accountId.toLongOrNull()
                ?: throw AssertionError("Demobuchung ohne numerische Konto-Id: ${booking.accountId}")

            val history = vault.merchantHistory(merchantKey, accountId)
            assertEquals("der Schlüssel kommt aus dem Kern", merchantKey, history.all.key)
            assertNotEquals("die Historie ist nicht leer", 0, history.all.count)
            assertNotNull("die letzte Buchung trägt ein Datum", history.all.lastDate.ifBlank { null })
            assertEquals("das eigene Konto ist Teil der Historie", history.all.key, history.account.key)
            assertEquals("das eigene Konto hat Buchungen", true, history.account.count > 0)
            assertEquals(
                "das eigene Konto hat höchstens so viele Buchungen wie alle Konten",
                true,
                history.account.count <= history.all.count,
            )
            allCount = history.all.count
            allTotal = history.all.totalCents
            accountCount = history.account.count
        } finally {
            vault.close()
        }

        val reopened = handle(opener.open(path, key), "reopening returned no handle")
        try {
            val history = reopened.merchantHistory(merchantKey, accountId)
            assertEquals("Anzahl nach dem Neuöffnen", allCount, history.all.count)
            assertEquals("Summe nach dem Neuöffnen", allTotal, history.all.totalCents)
            assertEquals("Kontozahl nach dem Neuöffnen", accountCount, history.account.count)
            assertEquals(merchantKey, history.all.key)
        } finally {
            reopened.close()
        }
    }

    @Test
    fun anUnknownMerchantHasAnEmptyHistory() {
        val path = File(dir, "merchant-history-empty.sqlcipher").path
        val key = randomKey()
        val vault = handle(opener.open(path, key), "opener returned no handle (core not linked?)")
        try {
            vault.seedDemoData()
            val accountId = vault.snapshot().accounts.first().id.toLong()
            val history = vault.merchantHistory("x:gibt-es-nicht", accountId)
            assertEquals(0, history.all.count)
            assertEquals(0L, history.all.totalCents)
            assertEquals(0, history.account.count)
            assertEquals("x:gibt-es-nicht", history.all.key)
        } finally {
            vault.close()
        }
    }

    private fun handle(vault: OwnVault?, message: String): OwnVault =
        vault ?: throw AssertionError(message)

    private fun randomKey(): ByteArray = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES).also {
        SecureRandom().nextBytes(it)
    }
}
