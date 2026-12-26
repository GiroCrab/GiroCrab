package de.girocrab.app.model

/**
 * Reads the booking list leaf-wise to the end using the core's keyset cursor (#1429, 3.3).
 *
 * The core orders bookings by `booking_date DESC, id DESC` and hands back the position of the
 * last row of a page (`nextCursor`). Following that position instead of an ever-growing `OFFSET`
 * keeps every query bounded and removes the old 100-page / 100.000-booking cap: a vault with more
 * bookings now loads completely instead of leaving the list and analytics short.
 *
 * The loop stops on `null`, an empty page or a repeated cursor, so a counter or cursor that
 * disagrees with the data can never spin forever.
 */
object BookingsPaging {

    /** Rows per query. Same value the first page always used. */
    const val PAGE_SIZE = 1_000

    /** Keyset position in the core's `booking_date DESC, id DESC` order. */
    data class Cursor(val bookingDate: String, val id: Long)

    data class Page<T>(
        val rows: List<T>,
        val totalCount: Int,
        val nextCursor: Cursor? = null,
    )

    data class Coverage<T>(val rows: List<T>, val totalCount: Int) {
        /** True when the read ended before the core's own count was reached. */
        val truncated: Boolean get() = rows.size < totalCount
    }

    /**
     * Follows `nextCursor` from the first page until the core says there is nothing left, an empty
     * page arrives, or a cursor repeats. A core that reports fewer rows than it just returned must
     * not produce "0 of -3", so `totalCount` is at least the number of rows received.
     */
    fun <T> readAll(
        fetch: (cursor: Cursor?) -> Page<T>,
    ): Coverage<T> {
        val rows = ArrayList<T>()
        val seen = HashSet<Cursor>()
        var total = 0
        var cursor: Cursor? = null
        while (true) {
            val page = fetch(cursor)
            total = page.totalCount
            if (page.rows.isEmpty()) break
            rows += page.rows
            val next = page.nextCursor ?: break
            if (!seen.add(next)) break
            cursor = next
        }
        return Coverage(rows, maxOf(total, rows.size))
    }
}
