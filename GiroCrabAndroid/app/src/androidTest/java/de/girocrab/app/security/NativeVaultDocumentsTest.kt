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
import org.junit.Assert.assertNull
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

    @Test
    fun attachLinkAccountMatchAndDeleteSurviveCloseAndReopen() {
        val path = File(dir, "documents-write.sqlcipher").path
        val key = randomKey()
        val bytesBooking = "%PDF-1.4\nneu angehaengt\n".toByteArray()
        val bytesAccount = "%PDF-1.4\nam konto abgelegt\n".toByteArray()
        val bytesMatched = "%PDF-1.4\nzzz ohne treffer 98765\n".toByteArray()
        var bookingId = 0L
        var accountId = 0L
        var bookingDocId = 0L
        var accountDocId = 0L
        var matchedDocId = 0L

        val vault = handle(opener.open(path, key), "opener returned no handle (core not linked?)")
        try {
            vault.seedDemoData()
            val snap = vault.snapshot()
            bookingId = snap.bookings.mapNotNull { it.id.toLongOrNull() }.firstOrNull()
                ?: throw AssertionError("die Demodaten enthalten keine numerische Buchung")
            accountId = snap.accounts.mapNotNull { it.id.toLongOrNull() }.firstOrNull()
                ?: throw AssertionError("die Demodaten enthalten kein numerisches Konto")

            bookingDocId = vault.attachDocumentToBooking(bookingId, "neu-angehaengt.pdf", bytesBooking)
            assertTrue("das angehängte Dokument hat eine Id", bookingDocId > 0L)
            val bookingDoc = vault.listAllDocuments(DocumentFilter()).firstOrNull { it.id == bookingDocId }
                ?: throw AssertionError("das angehängte Dokument fehlt in der Liste")
            assertEquals("neu-angehaengt.pdf", bookingDoc.fileName)
            assertEquals(bookingId, bookingDoc.bookingId)
            assertArrayEquals("die Bytes kommen unverändert zurück", bytesBooking, vault.getDocumentBytes(bookingDocId))

            accountDocId = vault.attachDocumentToAccount(
                accountId,
                "Am Konto",
                "am-konto.pdf",
                bytesAccount,
                "beleg",
            )
            assertTrue("das Kontodokument hat eine Id", accountDocId > 0L)
            val accountDoc = vault.listAllDocuments(DocumentFilter()).firstOrNull { it.id == accountDocId }
                ?: throw AssertionError("das Kontodokument fehlt in der Liste")
            assertEquals("Am Konto", accountDoc.title)
            assertEquals("am-konto.pdf", accountDoc.fileName)
            assertEquals(accountId, accountDoc.accountId)
            assertNull("ohne Buchung angelegt", accountDoc.bookingId)
            assertArrayEquals(bytesAccount, vault.getDocumentBytes(accountDocId))

            vault.linkDocument(accountDocId, bookingId)
            assertEquals(
                "die Buchungszuordnung landet im Kern",
                bookingId,
                vault.listAllDocuments(DocumentFilter()).first { it.id == accountDocId }.bookingId,
            )
            vault.linkDocument(accountDocId, null)
            assertNull(
                "die Zuordnung lässt sich aufheben",
                vault.listAllDocuments(DocumentFilter()).first { it.id == accountDocId }.bookingId,
            )
            vault.setDocumentAccount(accountDocId, null)
            assertNull(
                "die Konto-Zuordnung lässt sich aufheben",
                vault.listAllDocuments(DocumentFilter()).first { it.id == accountDocId }.accountId,
            )
            vault.setDocumentAccount(accountDocId, accountId)
            assertEquals(
                "die Konto-Zuordnung lässt sich wieder setzen",
                accountId,
                vault.listAllDocuments(DocumentFilter()).first { it.id == accountDocId }.accountId,
            )

            val summary = vault.autoMatchDocumentForAccount(
                "zzz-ohne-treffer-98765.pdf",
                bytesMatched,
                null,
                accountId,
            )
            assertNull("ohne passenden Umsatz keine Zuordnung", summary)
            val matched = vault.listAllDocuments(DocumentFilter())
                .firstOrNull { it.fileName == "zzz-ohne-treffer-98765.pdf" }
                ?: throw AssertionError("die automatisch abgelegte Datei fehlt")
            matchedDocId = matched.id
            assertEquals("ein Treffer im gewählten Konto bleibt dort", accountId, matched.accountId)
            assertArrayEquals(bytesMatched, vault.getDocumentBytes(matchedDocId))

            vault.deleteDocument(bookingDocId)
            assertTrue(
                "das gelöschte Dokument ist aus der Liste",
                vault.listAllDocuments(DocumentFilter()).none { it.id == bookingDocId },
            )
            vault.linkDocument(accountDocId, bookingId)
        } finally {
            vault.close()
        }

        val reopened = handle(opener.open(path, key), "reopening returned no handle")
        try {
            val all = reopened.listAllDocuments(DocumentFilter())
            assertTrue("das gelöschte Dokument bleibt gelöscht", all.none { it.id == bookingDocId })
            val linked = all.firstOrNull { it.id == accountDocId }
                ?: throw AssertionError("das Kontodokument fehlt nach dem Neuöffnen")
            assertEquals("die Buchungszuordnung bleibt", bookingId, linked.bookingId)
            assertArrayEquals(bytesAccount, reopened.getDocumentBytes(accountDocId))
            val matched = all.firstOrNull { it.id == matchedDocId }
                ?: throw AssertionError("das automatisch abgelegte Dokument fehlt nach dem Neuöffnen")
            assertEquals("das Konto bleibt", accountId, matched.accountId)
            assertArrayEquals(bytesMatched, reopened.getDocumentBytes(matchedDocId))
        } finally {
            reopened.close()
        }
    }

    @Test
    fun documentExportWritesSelectedFilesWithSubfolderAndWorksAgainAfterReopen() {
        val path = File(dir, "documents-export.sqlcipher").path
        val key = randomKey()
        var selectedId = 0L
        var selectedBytes = ByteArray(0)
        var allCount = 0

        val vault = handle(opener.open(path, key), "opener returned no handle (core not linked?)")
        try {
            vault.seedDemoData()
            val stored = vault.listAllDocuments(DocumentFilter())
                .filter { it.id >= 0L && it.sizeBytes > 0L && it.mimeType == "application/pdf" }
            assertTrue("die Demodaten enthalten gespeicherte Belege", stored.isNotEmpty())
            val selected = stored.first()
            selectedId = selected.id
            selectedBytes = vault.getDocumentBytes(selectedId)
            assertTrue("der Beleg hat Bytes", selectedBytes.isNotEmpty())

            val oneDir = File(dir, "export-one")
            val oneCount = vault.exportDocuments(oneDir.path, listOf(selectedId), "Testkonto")
            assertEquals("nur der gewählte Beleg wird geschrieben", 1, oneCount)
            val exported = File(oneDir, "Testkonto").walkTopDown().filter { it.isFile }.toList()
            assertEquals("ein Unterordner und darunter die Jahresdatei", 1, exported.size)
            assertArrayEquals("die exportierten Bytes sind die des Belegs", selectedBytes, exported.single().readBytes())

            val singleDir = File(dir, "export-single").apply { mkdirs() }
            val singlePath = vault.exportDocument(selectedId, singleDir.path)
            assertTrue(
                "export_document schreibt in den gewählten Ordner",
                File(singlePath).canonicalFile.parentFile == singleDir.canonicalFile,
            )
            assertArrayEquals(selectedBytes, File(singlePath).readBytes())

            val allDir = File(dir, "export-all")
            allCount = vault.exportAllDocuments(allDir.path)
            assertTrue("alle gespeicherten Belege werden geschrieben", allCount > 0)
            assertEquals(
                "die Dateianzahl entspricht den Dateien im Baum",
                allCount,
                allDir.walkTopDown().count { it.isFile },
            )
        } finally {
            vault.close()
        }

        val reopened = handle(opener.open(path, key), "reopening returned no handle")
        try {
            val againDir = File(dir, "export-again")
            val again = reopened.exportDocuments(againDir.path, listOf(selectedId), "Testkonto")
            assertEquals("auch nach dem Neuöffnen wird genau ein Beleg exportiert", 1, again)
            val file = File(againDir, "Testkonto").walkTopDown().first { it.isFile }
            assertArrayEquals("die Bytes bleiben nach dem Neuöffnen gleich", selectedBytes, file.readBytes())
            assertEquals(
                "auch die Gesamtliste bleibt vollständig",
                allCount,
                reopened.exportAllDocuments(File(dir, "export-all-again").path),
            )
        } finally {
            reopened.close()
        }
    }

    private fun handle(vault: OwnVault?, message: String): OwnVault =
        vault ?: throw AssertionError(message)

    private fun randomKey(): ByteArray = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES).also {
        SecureRandom().nextBytes(it)
    }
}
