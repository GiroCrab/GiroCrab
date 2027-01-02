package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.girocrab_core.WealthHistoryPoint as CoreWealthHistoryPoint

/** Die Prozentzahl im Gesamtverlauf: ein neu erfasstes Depot ist kein Gewinn. */
class WealthChangePercentTest {

    private fun day(
        date: String,
        cents: Long,
        covered: Int = 1,
        total: Int = 1,
        changed: Boolean = false,
    ) = VaultSnapshotMapper.wealthHistoryPoint(
        CoreWealthHistoryPoint(
            date = date,
            cashCents = cents,
            securitiesCents = 0,
            tangiblesCents = 0,
            cardCreditCents = 0,
            liabilitiesCents = 0,
            grossCents = cents,
            netCents = cents,
            coveredDepots = covered.toUInt(),
            totalDepots = total.toUInt(),
            coverageChanged = changed,
        ),
    )

    @Test
    fun sameCoverageGivesThePercentage() {
        val points = listOf(day("2026-12-01", 500_000), day("2026-12-02", 480_000), day("2026-12-03", 550_000))
        assertEquals(10.0, wealthChangePercent(points)!!, 1e-9)
    }

    @Test
    fun withoutDepotsThePercentageStays() {
        val points = listOf(day("2026-12-01", 500_000, 0, 0), day("2026-12-02", 400_000, 0, 0))
        assertEquals(-20.0, wealthChangePercent(points)!!, 1e-9)
    }

    @Test
    fun newlyTrackedDepotIsNoGain() {
        // 5.000 € Konto, ab dem dritten Tag ist auch der Wert eines Depots mit 50.000 € bekannt.
        val points = listOf(
            day("2026-12-01", 500_000, 0, 0),
            day("2026-12-02", 500_000, 0, 0),
            day("2026-12-03", 5_500_000, 1, 1),
        )
        assertNull(wealthChangePercent(points))
    }

    @Test
    fun partlyCoveredStretchInBetweenHidesThePercentage() {
        val points = listOf(
            day("2026-12-01", 500_000, 2, 2),
            day("2026-12-02", 300_000, 1, 2),
            day("2026-12-03", 520_000, 2, 2),
        )
        assertNull(wealthChangePercent(points))
    }

    @Test
    fun replacedDepotWithTheSameCountHidesThePercentage() {
        val points = listOf(day("2026-12-01", 500_000), day("2026-12-02", 900_000, changed = true))
        assertNull(wealthChangePercent(points))
    }

    @Test
    fun noPercentageWithoutAPositiveStart() {
        assertNull(wealthChangePercent(emptyList()))
        assertNull(wealthChangePercent(listOf(day("2026-12-01", 0), day("2026-12-02", 100))))
        assertNull(wealthChangePercent(listOf(day("2026-12-01", -100), day("2026-12-02", 100))))
    }
}
