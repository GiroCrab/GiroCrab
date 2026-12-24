package de.girocrab.app.ui.screens

import org.junit.Assert.assertEquals
import org.junit.Test

class BookingRowTapActionTest {
    @Test
    fun singleTapOpensDetailWhenSelectionIsInactive() {
        assertEquals(BookingRowTapAction.OpenDetail, bookingRowTapAction(selectionActive = false))
    }

    @Test
    fun singleTapTogglesSelectionWhenSelectionModeIsActive() {
        assertEquals(BookingRowTapAction.ToggleSelection, bookingRowTapAction(selectionActive = true))
    }
}
