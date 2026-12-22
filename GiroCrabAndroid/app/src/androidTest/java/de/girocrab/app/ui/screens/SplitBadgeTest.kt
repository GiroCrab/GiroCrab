package de.girocrab.app.ui.screens

import de.girocrab.app.model.Booking
import de.girocrab.app.model.SplitPart
import org.junit.Assert.assertEquals
import org.junit.Test

/** #3148: the split badge must use the core's `shown_cents`, not a locally rebuilt sign sum. */
class SplitBadgeTest {
    private fun booking(shown: Long?, parts: Int) = Booking(
        id = "b1",
        accountId = "a1",
        bookingDate = java.time.LocalDate.of(2026, 12, 1),
        amountCents = -15_000,
        counterparty = "Händler",
        purpose = "Einkauf",
        shownCents = shown,
        splits = List(parts) { SplitPart(categoryId = null, amountCents = -5_000L * (it + 1)) },
    )

    @Test
    fun coreShownCentsIsShownWithTheWholeAmount() {
        assertEquals(
            "${formatMoney(-5_000, "EUR", false)} von ${formatMoney(-15_000, "EUR", false)}",
            splitBadgeText(booking(-5_000, 3), masked = false),
        )
    }

    @Test
    fun withoutCoreValueTheOldCountStays() {
        assertEquals("3 Teile", splitBadgeText(booking(null, 3), masked = false))
    }
}
