package de.girocrab.app.ui.screens

import de.girocrab.app.model.StandingOrder
import de.girocrab.app.model.StandingOrderRun
import de.girocrab.app.security.CoreRecurringSeries
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * 3.2b: the planned tab lists the core's standing-order runs, cut to the chosen horizon. A run that
 * already happened must not show up as planned — a snapshot loaded before midnight still carries
 * yesterday's row.
 */
class StandingOrderHorizonTest {

    private val today = LocalDate.parse("2026-11-26")

    private fun order() = StandingOrder(
        id = "so1",
        accountId = "a1",
        recipient = "Hausverwaltung",
        iban = "DE44500105175407324931",
        amountCents = -98_000,
        purpose = "Miete",
        unit = "M",
        every = 1,
        execDay = 1,
        firstDate = LocalDate.parse("2024-01-01"),
        lastDate = null,
    )

    private fun series(
        amountCents: Long = -98_000,
        interval: String = "MONTHLY",
    ) = CoreRecurringSeries(
        seriesKey = "s1",
        name = "Hausverwaltung",
        categoryName = "Wohnen",
        categorySymbol = "home",
        accountId = 1L,
        interval = interval,
        amountCents = amountCents,
        lastDate = "2026-11-01",
        nextDue = "2026-12-01",
        occurrences = 6,
        source = "DETECTED",
    )

    private fun dates(vararg runs: String) = expandStandingOrders(
        orders = listOf(order()),
        runs = runs.map { StandingOrderRun("so1", LocalDate.parse(it)) },
        today = today,
        horizon = PlannedHorizon.D30,
    ).map { it.date.toString() }

    @Test
    fun runsBeforeTodayAreNotPlanned() {
        assertEquals(listOf("2026-12-01"), dates("2026-11-25", "2026-12-01"))
    }

    @Test
    fun runsBeyondTheHorizonAreDropped() {
        assertEquals(listOf("2026-11-30", "2026-12-24"), dates("2026-11-30", "2026-12-24", "2027-02-01"))
    }

    @Test
    fun anOrderThatIsNotInTheSnapshotContributesNothing() {
        val foreign = expandStandingOrders(
            orders = emptyList(),
            runs = listOf(StandingOrderRun("so1", today)),
            today = today,
            horizon = PlannedHorizon.D30,
        )
        assertEquals(0, foreign.size)
    }

    @Test
    fun aMatchingExpenseSeriesIsCoveredByTheStandingOrder() {
        assertTrue(coveredByStandingOrder(series(), listOf(order().copy(accountId = "1"))))
    }

    @Test
    fun incomeSeriesIsNeverHiddenByAStandingOrder() {
        assertFalse(coveredByStandingOrder(series(amountCents = 98_000), listOf(order().copy(accountId = "1"))))
    }

    @Test
    fun aDifferentRhythmIsNotTheSamePayment() {
        assertFalse(coveredByStandingOrder(series(interval = "QUARTERLY"), listOf(order().copy(accountId = "1"))))
    }

    /** The card follows the tab: a run that passed since the snapshot is not the next one. */
    @Test
    fun theCardSkipsARunThatPassedSinceTheSnapshot() {
        val runs = listOf(
            StandingOrderRun("so1", LocalDate.parse("2026-11-25")),
            StandingOrderRun("so1", LocalDate.parse("2026-12-01")),
            StandingOrderRun("so2", LocalDate.parse("2026-11-20")),
        )
        // so2 has no run left: it gets no date, so the card shows its note instead.
        assertEquals(mapOf("so1" to LocalDate.parse("2026-12-01")), nextStandingOrderRuns(runs, today))
    }

    @Test
    fun aRunTodayIsStillTheNextOne() {
        val runs = listOf(StandingOrderRun("so1", LocalDate.parse("2026-12-01")), StandingOrderRun("so1", today))
        assertEquals(today, nextStandingOrderRuns(runs, today)["so1"])
    }
}
