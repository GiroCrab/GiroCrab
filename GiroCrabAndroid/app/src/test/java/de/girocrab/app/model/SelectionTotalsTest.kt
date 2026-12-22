package de.girocrab.app.model

import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SelectionTotalsTest {
    private fun booking(id: String, cents: Long, currency: String = "EUR") = Booking(
        id = id,
        accountId = "1",
        bookingDate = LocalDate.parse("2026-11-02"),
        amountCents = cents,
        counterparty = "Kiosk",
        purpose = "",
        currency = currency,
    )

    @Test
    fun sumsEachCurrencySeparately() {
        val bookings = listOf(
            booking("1", -1_00, "EUR"),
            booking("2", 2_500, "EUR"),
            booking("3", -4_00, "USD"),
        )
        val kpi = SelectionKpi(
            shares = mapOf(
                1L to CoreKpiShare(1L, "EUR", incomeCents = 0L, expenseCents = 1_00L),
                2L to CoreKpiShare(2L, "EUR", incomeCents = 2_500L, expenseCents = 0L),
                3L to CoreKpiShare(3L, "USD", incomeCents = 0L, expenseCents = 4_00L),
            ),
            complete = true,
        )

        val totals = selectionTotals(bookings, kpi, complete = true)

        assertEquals(2, totals.size)
        assertEquals(SelectionTotal("EUR", 2_400L, 2_500L, 1_00L), totals[0])
        assertEquals(SelectionTotal("USD", -4_00L, 0L, 4_00L), totals[1])
    }

    @Test
    fun blankCurrencyCountsAsEurAndIsTrimmed() {
        val bookings = listOf(
            booking("1", -1_00, "  "),
            booking("2", -2_00, " usd "),
        )
        val kpi = SelectionKpi(
            shares = mapOf(
                1L to CoreKpiShare(1L, "eur", incomeCents = 0L, expenseCents = 1_00L),
                2L to CoreKpiShare(2L, "USD", incomeCents = 0L, expenseCents = 2_00L),
            ),
            complete = true,
        )

        val totals = selectionTotals(bookings, kpi, complete = true)

        assertEquals(listOf("EUR", "USD"), totals.map { it.currency })
        assertEquals(-1_00L, totals[0].amountCents)
        assertEquals(1_00L, totals[0].expenseCents)
        assertEquals(2_00L, totals[1].expenseCents)
    }

    @Test
    fun missingShareLeavesFlowNull() {
        val bookings = listOf(booking("1", -1_00), booking("2", -2_00))
        val kpi = SelectionKpi(
            shares = mapOf(1L to CoreKpiShare(1L, "EUR", incomeCents = 0L, expenseCents = 1_00L)),
            complete = true,
        )

        val total = selectionTotals(bookings, kpi, complete = true).single()

        assertEquals(-3_00L, total.amountCents)
        assertNull(total.incomeCents)
        assertNull(total.expenseCents)
    }

    @Test
    fun wrongShareCurrencyLeavesFlowNullEvenWhenComplete() {
        val bookings = listOf(booking("1", -1_00, "EUR"))
        val kpi = SelectionKpi(
            shares = mapOf(1L to CoreKpiShare(1L, "USD", incomeCents = 0L, expenseCents = 1_00L)),
            complete = true,
        )

        val total = selectionTotals(bookings, kpi, complete = true).single()

        assertNull(total.incomeCents)
        assertNull(total.expenseCents)
    }

    @Test
    fun incompleteFlagSuppressesFlow() {
        val bookings = listOf(booking("1", -1_00))
        val kpi = SelectionKpi(
            shares = mapOf(1L to CoreKpiShare(1L, "EUR", incomeCents = 0L, expenseCents = 1_00L)),
            complete = true,
        )

        val total = selectionTotals(bookings, kpi, complete = false).single()

        assertEquals(-1_00L, total.amountCents)
        assertNull(total.incomeCents)
        assertNull(total.expenseCents)
    }
}
