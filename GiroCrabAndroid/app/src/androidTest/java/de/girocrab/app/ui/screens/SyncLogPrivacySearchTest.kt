package de.girocrab.app.ui.screens

import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.SyncLogEntry
import de.girocrab.app.model.SyncLogOutcome
import de.girocrab.app.model.SyncLogSource
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Im Privatmodus sind Zugangsname und Meldung verdeckt: die Suche darf nichts über sie verraten. */
@RunWith(AndroidJUnit4::class)
class SyncLogPrivacySearchTest {

    private val rows = listOf(
        SyncLogEntry(
            id = 1L, timestampMs = 1_000L, connectionName = "Musterbank Erika",
            source = SyncLogSource.MANUAL, outcome = SyncLogOutcome.PARTIAL,
            message = "neue Konten: Tagesgeld Beispiel", imported = 0,
        ),
    )

    @Test
    fun privacyModeSearchDoesNotMatchHiddenText() {
        assertTrue(filterSyncLog(rows, "Erika", false, privacyMode = true).isEmpty())
        assertTrue(filterSyncLog(rows, "Tagesgeld", false, privacyMode = true).isEmpty())
    }

    @Test
    fun privacyModeKeepsTheRowsWithoutASearch() {
        assertEquals(listOf(1L), filterSyncLog(rows, "", false, privacyMode = true).map { it.id })
        assertEquals(listOf(1L), filterSyncLog(rows, " ", true, privacyMode = true).map { it.id })
    }

    @Test
    fun withPrivacyModeOffTheSearchMatchesAsBefore() {
        assertEquals(listOf(1L), filterSyncLog(rows, "erika tagesgeld", false, privacyMode = false).map { it.id })
    }
}
