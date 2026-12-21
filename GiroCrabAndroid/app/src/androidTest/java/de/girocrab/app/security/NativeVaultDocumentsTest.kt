package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.girocrab.app.model.DocumentFilter
import java.io.File
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * 4.1a gegen den echten Kern: Dokumentliste, Filter, Bytes und Gelesen-Markierung über die
 * Reflection-Brücke. Die Werte müssen nach Schließen und Neuöffnen gleich bleiben.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultDocumentsTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-documents")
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
    fun documentListFiltersMarkSeenAndBytesSurviveCloseAndReopen() {
        val path = File(dir, "documents.sqlcipher").path
        val key = randomKey()
        var seenId = 0L
        var unseenAfterMark = 0
        var bytesBefore = ByteArray(0)
        var totalBefore = 0

        val vault = handle(opener.open(path, key), "opener returned no handle (core not linked?)")
        try {
            vault.seedDemoData()
            val all = vault.listAllDocuments(DocumentFilter())
            assertTrue("die Demodaten enthalten Dokumente", all.isNotEmpty())
            assertTrue("es gibt eigene Belege", all.any { !it.isBankDocument })
            assertTrue("es gibt Bankdokumente", all.any { it.isBankDocument })
            totalBefore = all.size

            val search = vault.listAllDocuments(DocumentFilter(search = "REWE"))
            assertTrue("die Suche findet den REWE-Beleg", search.any { it.title.contains("REWE") })
            assertTrue("die Suche grenzt ein", search.size < all.size)

            val unlinked = vault.listAllDocuments(DocumentFilter(unlinkedOnly = true))
            assertTrue("es gibt Dokumente ohne Buchung", unlinked.isNotEmpty())
            assertTrue("ungekoppelte Dokumente haben keine Buchungs-Id", unlinked.all { it.bookingId == null })

            val accountIds = vault.documentAccountIds()
            assertTrue("die Konto-Ids sind nicht leer", accountIds.isNotEmpty())
            val docAccounts = all.mapNotNull { it.accountId }.toSet()
            assertTrue("die Konto-Ids stammen aus den Dokumenten", accountIds.all { it in docAccounts })
            assertTrue(
                "ein unbekannter Zugang zählt keine Konten",
                vault.documentConnectionAccountIds(999_999L).isEmpty(),
            )

            val stored = all.first {
                it.id >= 0L && it.sizeBytes > 0L && it.mimeType == "application/pdf"
            }
            val bytes = vault.getDocumentBytes(stored.id)
            assertTrue("der Beleg hat Bytes", bytes.isNotEmpty())
            assertEquals("%PDF", String(bytes.copyOfRange(0, 4), Charsets.US_ASCII))
            bytesBefore = bytes
            seenId = stored.id

            vault.markDocumentsSeen(listOf(seenId), true)
            val after = vault.listAllDocuments(DocumentFilter()).first { it.id == seenId }
            assertTrue("die Markierung landet im Dokument", after.seen)
            unseenAfterMark = vault.unseenDocumentCount()
        } finally {
            vault.close()
        }

        val reopened = handle(opener.open(path, key), "reopening returned no handle")
        try {
            val all = reopened.listAllDocuments(DocumentFilter())
            assertEquals("die Dokumentzahl bleibt", totalBefore, all.size)
            val doc = all.firstOrNull { it.id == seenId } ?: throw AssertionError("Dokument fehlt nach dem Neuöffnen")
            assertTrue("die Gelesen-Markierung bleibt", doc.seen)
            assertEquals("der Ungelesen-Zähler bleibt", unseenAfterMark, reopened.unseenDocumentCount())
            val bytes = reopened.getDocumentBytes(seenId)
            assertArrayEquals("die Bytes bleiben", bytesBefore, bytes)

            reopened.markAllDocumentsSeen(null)
            assertEquals("Alle als gelesen senkt den Zähler auf 0", 0, reopened.unseenDocumentCount())
            assertTrue(
                "danach ist jedes Dokument gelesen",
                reopened.listAllDocuments(DocumentFilter()).none { !it.seen && !it.isLinkReceipt },
            )
        } finally {
            reopened.close()
        }

        val twice = handle(opener.open(path, key), "second reopen returned no handle")
        try {
            assertEquals("auch nach dem zweiten Öffnen ist nichts ungelesen", 0, twice.unseenDocumentCount())
            assertNotNull("das Dokument ist weiter da", twice.listAllDocuments(DocumentFilter()).firstOrNull { it.id == seenId })
            assertFalse("ein unbekannter Filter liefert eine leere Liste", twice.listAllDocuments(DocumentFilter(search = "gibt-es-nicht")).isNotEmpty())
        } finally {
            twice.close()
        }
    }

    private fun handle(vault: OwnVault?, message: String): OwnVault =
        vault ?: throw AssertionError(message)

    private fun randomKey(): ByteArray = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES).also {
        SecureRandom().nextBytes(it)
    }
}
