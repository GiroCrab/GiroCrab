package de.girocrab.app.model

import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class BatchCategoryTest {

    private fun booking(
        id: String,
        categoryId: String? = null,
        splits: List<SplitPart> = emptyList(),
    ) = Booking(
        id = id,
        accountId = "acc-1",
        bookingDate = LocalDate.of(2026, 12, 1),
        valueDate = LocalDate.of(2026, 12, 1),
        amountCents = -1000,
        counterparty = "Laden",
        purpose = "",
        categoryId = categoryId,
        splits = splits,
    )

    @Test
    fun snapshotUpdateSkipsSplitsAndReportsOnlyWrittenIds() {
        val snapshot = VaultSnapshot(
            bookings = listOf(
                booking("1", categoryId = null),
                booking("2", categoryId = null, splits = listOf(SplitPart("cat-a", -1000))),
                booking("3", categoryId = "old"),
            ),
        )
        val (updated, writtenIds) = applyBatchCategoryToSnapshot(
            snapshot,
            targetIds = setOf("1", "2"),
            categoryId = "cat-b",
        )
        assertEquals(setOf("1"), writtenIds)
        assertEquals("cat-b", updated.bookings[0].categoryId)
        assertEquals(null, updated.bookings[1].categoryId)
        assertEquals("old", updated.bookings[2].categoryId)
    }

    @Test
    fun writeBatchRecordsOnlySucceededNonSplitIdsOnPartialFailure() {
        val written = LinkedHashSet<String>()
        val failed = runCatching {
            writeBatchCategoriesCollecting(
                uniqueIds = listOf("1", "2", "3", "4"),
                writtenIds = written,
                isSplit = { it == "2" },
                writeOne = { id ->
                    if (id == "3") error("core write failed")
                },
            )
        }
        assertTrue(failed.isFailure)
        // One stale ID fails, but the remaining eligible ID is still written before the
        // first failure is rethrown so runWrite surfaces it and reloads.
        assertEquals(setOf("1", "4"), written)

        val suggestions = mapOf(
            "1" to BookingCategorySuggestion("1", "cat-a", CategorySuggestionBasis.Merchant, 2, 2),
            "2" to BookingCategorySuggestion("2", "cat-a", CategorySuggestionBasis.Merchant, 2, 2),
            "3" to BookingCategorySuggestion("3", "cat-a", CategorySuggestionBasis.Merchant, 2, 2),
        )
        val (remainingSelected, remainingSuggestions) = applyBatchCategoryOutcome(
            selectedBookingIds = setOf("1", "2", "3", "4"),
            categorySuggestions = suggestions,
            writtenIds = written,
            categoryId = "cat-a",
        )
        // Split booking "2" and failed "3" stay selected for retry; "1" and "4" were written.
        assertEquals(setOf("2", "3"), remainingSelected)
        assertEquals(setOf("2", "3"), remainingSuggestions.keys)
    }

    @Test
    fun failedFirstWriteLeavesSelectionIntact() {
        val written = LinkedHashSet<String>()
        val failed = runCatching {
            writeBatchCategoriesCollecting(
                uniqueIds = listOf("1", "2"),
                writtenIds = written,
                isSplit = { false },
                writeOne = { error("db locked") },
            )
        }
        assertTrue(failed.isFailure)
        assertTrue(written.isEmpty())

        val (remainingSelected, _) = applyBatchCategoryOutcome(
            selectedBookingIds = setOf("1", "2"),
            categorySuggestions = emptyMap(),
            writtenIds = written,
            categoryId = "cat-a",
        )
        assertEquals(setOf("1", "2"), remainingSelected)
    }
}
