package de.girocrab.app.ui.screens

import de.girocrab.app.model.BookingFilter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The filter dialog must not turn a search-derived category into an explicit choice (#4529). */
class BookingFilterDialogTest {

    @Test
    fun searchDerivedCategoryIsNotCarriedIntoTheDialog() {
        val filter = BookingFilter(categoryId = "1")
        assertNull(dialogBaseFilter(filter, searchAppliedCategoryId = "1").categoryId)
    }

    @Test
    fun explicitCategoryStaysInTheDialog() {
        val filter = BookingFilter(categoryId = "2")
        assertEquals("2", dialogBaseFilter(filter, searchAppliedCategoryId = "1").categoryId)
        assertEquals("2", dialogBaseFilter(filter, searchAppliedCategoryId = null).categoryId)
    }
}
