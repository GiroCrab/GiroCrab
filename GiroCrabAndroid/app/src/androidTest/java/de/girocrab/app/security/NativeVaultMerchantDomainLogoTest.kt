package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.SecureRandom
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * 4.8b gegen den echten Kern: manuelle Händler-Domain (`set_merchant_domain`) über die
 * Reflection-Brücke, inklusive Normalisierung, Auflösung im Snapshot und Entfernen. `fetch_logo`
 * wird nur im ausgeschalteten Zustand geprüft — so antwortet der Kern ohne Netz und beweist, dass
 * die suspend-Methode über die Reflexion wirklich erreichbar ist.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultMerchantDomainLogoTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-merchant-domain-logo")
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
    fun merchantDomainOverrideIsStoredNormalizedAndClearedAgain() {
        val path = File(dir, "merchant-domain.sqlcipher").path
        val key = randomKey()
        var merchantKey = ""
        var originalDomain = ""

        val vault = handle(opener.open(path, key), "opener returned no handle (core not linked?)")
        try {
            vault.seedDemoData()
            val booking = vault.snapshot().bookings.firstOrNull { it.merchantKey.isNotBlank() }
                ?: throw AssertionError("die Demodaten enthalten keine erkannte Buchung")
            merchantKey = booking.merchantKey
            originalDomain = booking.merchantDomain

            val stored = vault.setMerchantDomain(merchantKey, "https://www.Example.com/pfad")
            assertEquals("der Kern normalisiert die Domain", "example.com", stored)
            val overridden = vault.snapshot().bookings.first { it.merchantKey == merchantKey }
            assertEquals("example.com", overridden.merchantDomain)
            assertEquals("override", overridden.merchantDomainSource)

            val cleared = vault.setMerchantDomain(merchantKey, null)
            assertNull("null entfernt die Zuordnung", cleared)
            val restored = vault.snapshot().bookings.first { it.merchantKey == merchantKey }
            assertNotEquals("override", restored.merchantDomainSource)
            assertEquals("danach gilt wieder die erkannte Domain", originalDomain, restored.merchantDomain)
        } finally {
            vault.close()
        }

        // Die Zuordnung liegt im Tresor, nicht im App-Speicher: nach dem Neuöffnen neu setzen.
        val reopened = handle(opener.open(path, key), "reopening returned no handle")
        try {
            assertEquals("example.com", reopened.setMerchantDomain(merchantKey, "example.com"))
            val persisted = reopened.snapshot().bookings.first { it.merchantKey == merchantKey }
            assertEquals("example.com", persisted.merchantDomain)
            assertEquals("override", persisted.merchantDomainSource)
        } finally {
            reopened.close()
        }
    }

    @Test
    fun fetchLogoReturnsNullWhileOnlineLogosAreOff() = runBlocking {
        val path = File(dir, "merchant-logo-off.sqlcipher").path
        val key = randomKey()
        val vault = handle(opener.open(path, key), "opener returned no handle (core not linked?)")
        try {
            vault.seedDemoData()
            vault.setSetting("merchants.online_logos", "0")
            assertNull("ohne Online-Logos wird kein Logo geladen", vault.fetchLogo("rewe.de"))
            assertNull("auch eine leere Domain bleibt leer", vault.fetchLogo(""))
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
