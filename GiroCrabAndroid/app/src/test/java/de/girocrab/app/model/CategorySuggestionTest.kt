package de.girocrab.app.model

import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CategorySuggestionTest {

    private fun booking(
        id: String,
        counterparty: String,
        purpose: String = "",
        amountCents: Long = -1500,
        categoryId: String? = null,
        splits: List<SplitPart> = emptyList(),
    ) = Booking(
        id = id,
        accountId = "acc-1",
        bookingDate = LocalDate.of(2026, 12, 1),
        valueDate = LocalDate.of(2026, 12, 1),
        amountCents = amountCents,
        counterparty = counterparty,
        purpose = purpose,
        categoryId = categoryId,
        splits = splits,
    )

    @Test
    fun demoSuggestionsMatchSameMerchantAndDirection() {
        val bookings = listOf(
            booking("1", "REWE Markt", amountCents = -2500, categoryId = "groceries"),
            booking("2", "REWE Markt", amountCents = -3100, categoryId = "groceries"),
            booking("3", "REWE Markt", amountCents = -1800, categoryId = null),
            // Opposite direction (refund) must not inherit expense category
            booking("4", "REWE Markt", amountCents = 1200, categoryId = null),
        )
        val suggestions = computeDemoCategorySuggestions(bookings)
        val s3 = suggestions["3"]!!
        assertEquals("groceries", s3.categoryId)
        assertEquals(CategorySuggestionBasis.Merchant, s3.basis)
        assertEquals(2, s3.support)
        assertNull(suggestions["4"])
    }

    @Test
    fun demoSuggestionsSkipCategorizedAndSplitBookings() {
        val bookings = listOf(
            booking("1", "Bäckerei", amountCents = -500, categoryId = "food"),
            booking("2", "Bäckerei", amountCents = -600, categoryId = null, splits = listOf(SplitPart("food", -600))),
        )
        val suggestions = computeDemoCategorySuggestions(bookings)
        assertNull(suggestions["1"])
        assertNull(suggestions["2"])
    }

    @Test
    fun reasonTextFormatsSingularAndPlural() {
        assertEquals(
            "Wie 1 frühere Buchung an diese IBAN",
            BookingCategorySuggestion("1", "c", CategorySuggestionBasis.Iban, 1, 1).reasonText(),
        )
        assertEquals(
            "Wie 3 frühere Buchungen dieses Händlers",
            BookingCategorySuggestion("1", "c", CategorySuggestionBasis.Merchant, 3, 4).reasonText(),
        )
        assertEquals(
            "Wie 2 ähnliche Buchungen",
            BookingCategorySuggestion("1", "c", CategorySuggestionBasis.Similar, 2, 2).reasonText(),
        )
    }
}
