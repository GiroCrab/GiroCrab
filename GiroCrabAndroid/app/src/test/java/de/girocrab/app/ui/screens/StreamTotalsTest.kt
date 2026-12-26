package de.girocrab.app.ui.screens

import de.girocrab.app.model.Booking
import de.girocrab.app.model.FlowTotals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.time.LocalDate

class StreamTotalsTest {
    private fun booking(account: String, amount: Long, name: String, purpose: String) = Booking(
        id = "$account$amount", accountId = account, bookingDate = LocalDate.of(2026, 1, 1),
        amountCents = amount, counterparty = name, purpose = purpose,
    )

    private val transfer = listOf(
        booking("a0", 5000L, "Eigenkonto", "Umbuchung"),
        booking("a1", -5000L, "Eigenkonto", "Umbuchung"),
    )

    @Test fun ownVaultNeverSubstitutesRawSums() {
        assertNull(streamTotals(transfer, demo = false, core = null))
        val zero = FlowTotals(0L, 0L)
        assertEquals(zero, streamTotals(transfer, demo = false, core = zero))
    }

    @Test fun demoUsesLocalAmounts() {
        val bookings = listOf(
            booking("a0", 5000L, "Arbeitgeber", "Gehalt"),
            booking("a0", -2000L, "Supermarkt", "Einkauf"),
        )
        assertEquals(FlowTotals(5000L, 2000L), streamTotals(bookings, demo = true, core = null))
    }
}
