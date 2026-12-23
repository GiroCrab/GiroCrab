package de.girocrab.app.model

import de.girocrab.app.security.CoreMergeStats
import org.junit.Assert.assertEquals
import org.junit.Test

class MergeStatsFormatTest {

    @Test
    fun emptyStatsSaysNothingChanged() {
        assertEquals("Zusammengeführt — keine Änderungen.", formatMergeStats(CoreMergeStats()))
    }

    @Test
    fun reportsUpdatedGroupsAndDocuments() {
        val text = formatMergeStats(CoreMergeStats(groupsUpdated = 2, documentsUpdated = 1))
        assertEquals(
            "Zusammengeführt: 2 Gruppen aktualisiert, 1 Dokument aktualisiert.",
            text,
        )
    }

    @Test
    fun statsUseSingularAndPluralAndReadableCounts() {
        val text = formatMergeStats(
            CoreMergeStats(
                accountsAdded = 1,
                categoriesAdded = 2,
                rulesAdded = 1,
                bookingsAdded = 3,
                bookingsUpdated = 1,
            ),
        )
        assertEquals(
            "Zusammengeführt: 1 Konto ergänzt, 2 Kategorien ergänzt, 1 Regel ergänzt, " +
                "3 Buchungen ergänzt, 1 Buchung aktualisiert.",
            text,
        )
    }
}
