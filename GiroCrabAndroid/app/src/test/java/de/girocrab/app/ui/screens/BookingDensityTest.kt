package de.girocrab.app.ui.screens

import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class BookingDensityTest {
    @Test
    fun compactHasTighterVerticalPaddingThanStandard() {
        assertEquals(2.dp, bookingRowVerticalPadding(compact = true))
        assertEquals(4.dp, bookingRowVerticalPadding(compact = false))
        assertNotEquals(bookingRowVerticalPadding(true), bookingRowVerticalPadding(false))
    }

    @Test
    fun compactHasSmallerAvatarThanStandard() {
        assertEquals(28.dp, bookingRowAvatarSize(compact = true))
        assertEquals(32.dp, bookingRowAvatarSize(compact = false))
        assertNotEquals(bookingRowAvatarSize(true), bookingRowAvatarSize(false))
    }

    @Test
    fun compactHidesPurposeWhileStandardShowsIt() {
        val purpose = "Miete November 2026"
        assertFalse(bookingRowShowsPurpose(compact = true, purposeLine = purpose))
        assertTrue(bookingRowShowsPurpose(compact = false, purposeLine = purpose))
    }

    @Test
    fun emptyOrBlankPurposeIsNeverShown() {
        assertFalse(bookingRowShowsPurpose(compact = false, purposeLine = ""))
        assertFalse(bookingRowShowsPurpose(compact = false, purposeLine = "   "))
        assertFalse(bookingRowShowsPurpose(compact = false, purposeLine = null))
        assertFalse(bookingRowShowsPurpose(compact = true, purposeLine = ""))
    }

    @Test
    fun bookingCountUsesSingularOnlyForOne() {
        assertEquals("0 Buchungen", bookingCountLabel(0))
        assertEquals("1 Buchung", bookingCountLabel(1))
        assertEquals("2 Buchungen", bookingCountLabel(2))
        assertEquals("137 Buchungen", bookingCountLabel(137))
    }

    @Test
    fun tappingSelectedDensitySegmentIsIgnored() {
        assertFalse(shouldChangeBookingDensity(current = false, requested = false))
        assertFalse(shouldChangeBookingDensity(current = true, requested = true))
        assertTrue(shouldChangeBookingDensity(current = false, requested = true))
        assertTrue(shouldChangeBookingDensity(current = true, requested = false))
    }
}
