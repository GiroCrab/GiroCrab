package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** #4049: a restore names what it replaces and only replaces what the user confirmed. */
class RestoreQuestionTest {
    private var preview = RestorePreview(needsConfirmation = true, tags = 2, state = "a")
    private val restored = mutableListOf<String>()

    private fun run(confirmed: String?) = restoreOrAsk(confirmed, { preview }) { state ->
        (state == preview.state).also { if (it) restored += state }
    }

    @Test
    fun aVaultWithoutOwnDataIsRestoredAtOnce() {
        preview = RestorePreview(state = "leer")
        assertNull(run(null))
        assertEquals(listOf("leer"), restored)
    }

    @Test
    fun ownDataIsReplacedOnlyAfterTheAnswer() {
        assertEquals(RestoreQuestion(preview), run(null))
        assertTrue(restored.isEmpty())
        assertNull(run("a"))
        assertEquals(listOf("a"), restored)
    }

    @Test
    fun anOutdatedAnswerReplacesNothingAndAsksAgain() {
        preview = preview.copy(tags = 3, state = "b")
        assertEquals(RestoreQuestion(preview, changed = true), run("a"))
        assertTrue(restored.isEmpty())
    }

    @Test
    fun theQuestionNamesOnlyWhatIsThere() {
        val lines = RestoreQuestion(preview.copy(bookings = 12_345, other = true)).text.lines()
        assertEquals("Diese Daten werden durch den Inhalt der Sicherung ersetzt:", lines[0])
        assertEquals(listOf("Buchungen: 12.345", "Tags: 2", "Weitere eigene Daten, z. B. Bankzugänge oder Vorlagen"), lines.subList(1, 4))
        assertFalse(lines.any { it.startsWith("Konten") })
        assertTrue(RestoreQuestion(preview, changed = true).text.startsWith("Die Daten in diesem Tresor haben sich"))
    }
}
