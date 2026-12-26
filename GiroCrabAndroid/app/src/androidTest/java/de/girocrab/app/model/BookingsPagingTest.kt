package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Proof for #1429 (3.3): the booking list is read leaf-wise to the end over the core's keyset
 * cursor, with no page cap, and a cursor or counter that disagrees with the data cannot produce an
 * endless loop.
 *
 * Pure logic on purpose — no vault, no core: the helper decides where the next page starts, and
 * that decision is what the vault-facing test cannot check cheaply.
 */
@RunWith(AndroidJUnit4::class)
class BookingsPagingTest {

    private fun cursor(id: Int) = BookingsPaging.Cursor("2026-01-${(id / 10 + 1).toString().padStart(2, '0')}", id.toLong())

    private fun page(from: Int, count: Int, total: Int, pageId: Int = from / 10): BookingsPaging.Page<Int> {
        val next = if (from + count < total) cursor((pageId + 1) * 10) else null
        // The core counts only the rows after the cursor (bookings.rs, list_page).
        return BookingsPaging.Page((from until from + count).toList(), total - from, next)
    }

    @Test
    fun readsEveryPageUntilTheCoreEndsTheCursorWalk() {
        val cursors = mutableListOf<String?>()
        val coverage = BookingsPaging.readAll<Int> { cursor ->
            cursors += cursor?.id?.toString()
            when (cursor?.id) {
                null -> page(0, 10, 25, 0)
                10L -> page(10, 10, 25, 1)
                else -> page(20, 5, 25, 2)
            }
        }
        assertEquals("every row of the list has to arrive", (0 until 25).toList(), coverage.rows)
        assertEquals(25, coverage.totalCount)
        assertFalse("25 of 25 is not truncated", coverage.truncated)
        assertEquals("pages are asked for back to back", listOf(null, "10", "20"), cursors)
    }

    @Test
    fun readsBeyondTheOldHundredPageCap() {
        var calls = 0
        val coverage = BookingsPaging.readAll<Int> { cursor ->
            calls++
            val from = (cursor?.id ?: 0L).toInt()
            page(from, 10, 1_500, from / 10)
        }
        assertEquals(150, calls)
        assertEquals((0 until 1_500).toList(), coverage.rows)
        assertFalse(coverage.truncated)
    }

    @Test
    fun anEmptyPageEndsTheReadEvenWhenTheCounterClaimsMore() {
        var calls = 0
        val coverage = BookingsPaging.readAll<Int> { cursor ->
            calls++
            if (cursor == null) page(0, 10, 500, 0)
            else BookingsPaging.Page(emptyList(), 500)
        }
        assertEquals("an empty page stops the loop", 2, calls)
        assertEquals(10, coverage.rows.size)
        assertTrue(coverage.truncated)
    }

    @Test
    fun oneHeadIsEnoughWhenTheCoreReturnsNoNextCursor() {
        var calls = 0
        val coverage = BookingsPaging.readAll<Int> { _ ->
            calls++
            BookingsPaging.Page(listOf(1, 2, 3), 3)
        }
        assertEquals(1, calls)
        assertEquals(3, coverage.rows.size)
        assertFalse(coverage.truncated)
    }

    @Test
    fun aRepeatedCursorEndsTheRead() {
        var calls = 0
        val coverage = BookingsPaging.readAll<Int> { _ ->
            calls++
            BookingsPaging.Page(listOf(calls), 500, cursor(7))
        }
        assertEquals(2, calls)
        assertTrue(coverage.truncated)
    }

    @Test
    fun aCounterBelowTheRowsCannotProduceANegativeGap() {
        val coverage = BookingsPaging.readAll<Int> { _ ->
            BookingsPaging.Page(listOf(1, 2, 3, 4, 5), 2)
        }
        assertEquals("what arrived is the lower bound", 5, coverage.totalCount)
        assertFalse(coverage.truncated)
    }
}
