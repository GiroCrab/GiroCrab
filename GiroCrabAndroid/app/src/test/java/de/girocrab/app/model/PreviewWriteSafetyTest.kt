package de.girocrab.app.model

import java.io.File
import java.io.IOException
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Regressionsschutz für die Vorschau-Sicherheit: ein Teilschreibfehler darf keine halbe Datei
 * hinterlassen, ein Datenschutzwechsel während des Schreibens muss die Vorschau verwerfen, und
 * die Rückkehr in den Vordergrund darf eine frisch an einen externen Viewer übergebene Datei
 * nicht zur Verdichtung freigeben.
 */
class PreviewWriteSafetyTest {

    @Test
    fun partialWriteFailureDeletesTheStartedPreviewFile() {
        val dir = Files.createTempDirectory("girocrab-preview-write").toFile()
        try {
            val target = File(dir, "doc-1.pdf")
            var failed = false
            try {
                writePreviewFile(target) { file ->
                    file.outputStream().use { it.write(byteArrayOf(1, 2, 3)) }
                    throw IOException("Datenträger voll")
                }
            } catch (_: IOException) {
                failed = true
            }
            assertTrue(failed)
            assertFalse("Teilgeschriebene Vorschau muss gelöscht sein", target.exists())
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun successfulWriteKeepsThePreviewFile() {
        val dir = Files.createTempDirectory("girocrab-preview-write-ok").toFile()
        try {
            val target = File(dir, "doc-1.pdf")
            writePreviewFile(target) { it.writeBytes(byteArrayOf(1, 2, 3)) }
            assertTrue(target.isFile)
            assertEquals(3L, target.length())
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun privacyChangeDuringInFlightWriteRejectsThePreview() {
        // Unveränderter Zustand: die Vorschau darf übernommen werden.
        assertTrue(accepted(privacyMode = false, previewGenAtStart = 3, previewGen = 3))

        // Datenschutzmodus ist beim Fertigwerden aktiv.
        assertFalse(accepted(privacyMode = true, previewGenAtStart = 3, previewGen = 3))

        // Datenschutz wurde während des Schreibens an- und wieder ausgeschaltet: die Generation
        // unterscheidet sich, obwohl der aktuelle Zustand wieder aus ist.
        assertFalse(accepted(privacyMode = false, previewGenAtStart = 3, previewGen = 4))
    }

    @Test
    fun foregroundTransitionKeepsFreshlySharedPreviewInUse() {
        val shared = File("/tmp/preview-shared.pdf")
        val nowMs = 10_000_000L
        val sharedAt = nowMs - 1_000L
        val inUse = mapOf(shared to sharedAt)

        val retained = previewLeasesAfterForeground(inUse, nowMs, PREVIEW_LEASE_TTL_MS)
        assertEquals("Frische Freigabe muss die Rückkehr in den Vordergrund überleben", inUse, retained)

        // Die geschützte Datei ist auch bei Überschreitung des Limits kein Opfer.
        val files = listOf(shared) + (1..8).map { File("/tmp/preview-$it") }
        val victims = previewEvictionVictims(files, retained.keys, maxRetained = 8)
        assertFalse(shared in victims)
        assertEquals(1, victims.size)

        // Erst nach Ablauf der Frist wird die Freigabe gelöst.
        assertTrue(
            previewLeasesAfterForeground(
                inUse,
                nowMs + PREVIEW_LEASE_TTL_MS,
                PREVIEW_LEASE_TTL_MS,
            ).isEmpty(),
        )
    }

    @Test
    fun persistedLeasesRoundTripForProcessRestart() {
        val now = 1_700_000_000_000L
        val text = "doc-1.pdf\t$now\ndoc-2.pdf\t${now + 5}"
        assertEquals(
            mapOf("doc-1.pdf" to now, "doc-2.pdf" to now + 5),
            decodePreviewLeases(text),
        )
        assertTrue(decodePreviewLeases("kaputte-zeile\n\tnope").isEmpty())
    }

    @Test
    fun previewFileNameStaysWithinFilesystemComponentLimit() {
        val uuid = "123e4567-e89b-12d3-a456-426614174000"
        val longName = "a".repeat(220) + ".pdf"
        val bounded = previewDocumentFileName(1L, longName, "application/pdf", uuid)

        assertTrue(
            "Dateiname muss in ein 255-Byte-Segment passen (war ${bounded.toByteArray().size})",
            bounded.toByteArray().size <= 255,
        )
        assertTrue(bounded.startsWith("1-$uuid-"))
        assertTrue(bounded.endsWith(".pdf"))
        assertNotEquals(
            "parallele Vorschauen dürfen sich nicht überschreiben",
            bounded,
            previewDocumentFileName(1L, longName, "application/pdf", "123e4567-e89b-12d3-a456-426614174001"),
        )
        assertEquals(
            "kurze Namen bleiben unverändert",
            "42-$uuid-Kassenbeleg.pdf",
            previewDocumentFileName(42L, "Kassenbeleg.pdf", "application/pdf", uuid),
        )
        assertTrue(
            "auch ohne Endung im Namen bleibt das Ergebnis kurz und mit MIME-Endung",
            previewDocumentFileName(1L, "ä".repeat(300), "image/png", uuid).let {
                it.toByteArray().size <= 255 && it.endsWith(".png") && it.startsWith("1-$uuid-")
            },
        )
    }

    private fun accepted(
        privacyMode: Boolean,
        previewGenAtStart: Int,
        previewGen: Int,
    ): Boolean = previewWriteAccepted(
        cleared = false,
        ownVaultMatches = true,
        ownVaultOpen = true,
        privacyMode = privacyMode,
        backgroundLocked = false,
        previewGenAtStart = previewGenAtStart,
        previewGen = previewGen,
    )
}
