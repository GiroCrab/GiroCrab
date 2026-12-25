package de.girocrab.app.model

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Vorschau-Verdichtung: die neunte Vorschau darf die älteste Datei nicht löschen, solange ein
 * Viewer sie noch nutzt; in Nutzung befindliche Dateien bleiben bis zur Freigabe liegen.
 */
class PreviewRetentionTest {

    private fun files(count: Int): List<File> =
        (1..count).map { File("/tmp/preview-$it") }

    @Test
    fun theNinthPreviewEvictsTheOldestFile() {
        val all = files(9)
        assertEquals(listOf(all.first()), previewEvictionVictims(all, inUse = emptySet(), maxRetained = 8))
    }

    @Test
    fun theOldestFileInUseIsNotDeleted() {
        val all = files(9)
        assertEquals(
            listOf(all[1]),
            previewEvictionVictims(all, inUse = setOf(all[0]), maxRetained = 8),
        )
    }

    @Test
    fun allFilesInUseStayUntilReleased() {
        val all = files(9)
        assertTrue(
            previewEvictionVictims(all, inUse = all.toSet(), maxRetained = 8).isEmpty(),
        )
        // Nach der Freigabe räumt die nächste Verdichtung die älteste Datei ab.
        assertEquals(listOf(all.first()), previewEvictionVictims(all, inUse = emptySet(), maxRetained = 8))
    }

    @Test
    fun noVictimBelowOrAtTheLimit() {
        val all = files(8)
        assertTrue(previewEvictionVictims(all, inUse = emptySet(), maxRetained = 8).isEmpty())
        assertEquals(
            all.take(2),
            previewEvictionVictims(files(10), inUse = emptySet(), maxRetained = 8),
        )
    }
}
