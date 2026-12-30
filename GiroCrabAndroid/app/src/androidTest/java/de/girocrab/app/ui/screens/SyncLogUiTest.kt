package de.girocrab.app.ui.screens

import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.SyncLogEntry
import de.girocrab.app.model.SyncLogOutcome
import de.girocrab.app.model.SyncLogSource
import de.girocrab.app.model.VaultSnapshotMapper
import de.girocrab.app.security.SyncSummary
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.girocrab_core.SyncLogEntry as CoreSyncLogEntry
import uniffi.girocrab_core.SyncLogOutcome as CoreSyncLogOutcome
import uniffi.girocrab_core.SyncLogSource as CoreSyncLogSource

/** Die Ansicht zeigt dieselben Wörter und dieselbe bereinigte Meldung wie der Desktopclient. */
@RunWith(AndroidJUnit4::class)
class SyncLogUiTest {

    private fun entry(
        id: Long = 1L,
        name: String = "Sparkasse",
        message: String = "3 neue Buchungen",
        outcome: SyncLogOutcome = SyncLogOutcome.OK,
        stamp: Long = 1_000L,
    ) = SyncLogEntry(
        id = id, timestampMs = stamp, connectionName = name,
        source = SyncLogSource.MANUAL, outcome = outcome, message = message, imported = 3,
    )

    @Test
    fun allSearchTermsMayOccurAcrossConnectionAndMessage() {
        val rows = listOf(
            entry(id = 1L, name = "Sparkasse", message = "3 neue Buchungen"),
            entry(id = 2L, name = "DKB", message = "TAN fehlt"),
        )
        assertEquals(listOf(1L), filterSyncLog(rows, "sparkasse buchungen", false).map { it.id })
        assertTrue(filterSyncLog(rows, "sparkasse dkb", false).isEmpty())
    }

    @Test
    fun onlyErrorsKeepsErrorAndPartial() {
        val rows = listOf(
            entry(id = 1L, outcome = SyncLogOutcome.OK, stamp = 1_000L),
            entry(id = 2L, outcome = SyncLogOutcome.PARTIAL, stamp = 2_000L),
            entry(id = 3L, outcome = SyncLogOutcome.ERROR, stamp = 3_000L),
            entry(id = 4L, outcome = SyncLogOutcome.CANCELLED, stamp = 4_000L),
        )
        assertEquals(listOf(3L, 2L), filterSyncLog(rows, "", true).map { it.id })
    }

    @Test
    fun privacyModeHidesNamesAndMessagesButKeepsTheStoredText() {
        val e = entry(name = "Sparkasse", message = "3 neue Buchungen")
        assertEquals("••••••", syncLogConnectionLabel(e, true))
        assertEquals("••••••••••••", syncLogMessageLabel(e, true))
        assertEquals("Sparkasse", syncLogConnectionLabel(e, false))
        assertEquals("3 neue Buchungen", syncLogMessageLabel(e, false))
    }

    @Test
    fun theLabelsAreTheDesktopWords() {
        assertEquals("Manuell", syncLogSourceLabel(SyncLogSource.MANUAL))
        assertEquals("Automatisch", syncLogSourceLabel(SyncLogSource.AUTOMATIC))
        assertEquals("Kontoauszüge", syncLogSourceLabel(SyncLogSource.STATEMENTS))
        assertEquals("Teilweise", syncLogOutcomeLabel(SyncLogOutcome.PARTIAL))
        assertEquals("Abgebrochen", syncLogOutcomeLabel(SyncLogOutcome.CANCELLED))
        assertEquals("Übersprungen", syncLogOutcomeLabel(SyncLogOutcome.SKIPPED))
    }

    @Test
    fun theMapperKeepsTheCoreScrubbedMessageVerbatim() {
        val scrubbed = "[PIN] entfernt · Login [REDACTED] · 3 neue Buchungen"
        val row = CoreSyncLogEntry(
            id = 7L,
            timestampMs = 1_700_000_000_000L,
            connectionId = null,
            connectionName = "Bank",
            source = CoreSyncLogSource.MANUAL,
            outcome = CoreSyncLogOutcome.ERROR,
            message = scrubbed,
            imported = 3u,
        )
        val mapped = VaultSnapshotMapper.syncLogEntry(row)
        assertEquals(scrubbed, mapped.message)
        assertEquals(3, mapped.imported)
        assertEquals(SyncLogOutcome.ERROR, mapped.outcome)
        assertEquals(SyncLogSource.MANUAL, mapped.source)
    }

    @Test
    fun aPartialSyncLogsItsReasonAndTheAdvice() {
        val summary = SyncSummary(
            transactionsImported = 2,
            warnings = listOf("Konten ohne Zugriff, nicht abgerufen: 1"),
            hints = listOf("Zugang neu verbinden"),
        )
        assertEquals(
            "2 neue Buchungen · Konten ohne Zugriff, nicht abgerufen: 1 · Zugang neu verbinden",
            summary.logMessage(),
        )
        assertEquals("2 neue Buchungen", SyncSummary(transactionsImported = 2).logMessage())
    }
}
