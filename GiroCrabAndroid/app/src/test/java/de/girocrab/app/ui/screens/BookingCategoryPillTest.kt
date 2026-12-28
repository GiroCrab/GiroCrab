package de.girocrab.app.ui.screens

import de.girocrab.app.model.Booking
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Synthetic booking data only. */
class BookingCategoryPillTest {
    @Test
    fun normalTapOpensSingleBookingCategoryPicker() {
        assertEquals(
            BookingCategoryPillTapAction.PickCategory,
            bookingCategoryPillTapAction(selectionActive = false),
        )
    }

    @Test
    fun tapInMultiSelectionModeTogglesRowSelectionInsteadOfOpeningPicker() {
        assertEquals(
            BookingCategoryPillTapAction.ToggleSelection,
            bookingCategoryPillTapAction(selectionActive = true),
        )
    }

    @Test
    fun pillHasDescriptiveAccessibilityLabel() {
        val label = categoryPillContentDescription("Lebensmittel")
        assertTrue(label.contains("Lebensmittel"))
        assertTrue(label.contains("Kategorie"))
    }

    @Test
    fun singlePickerTargetResolvesReadyForQuickCategoryPickerSheet() {
        val booking = Booking(
            id = "b-synthetic",
            accountId = "a-synthetic",
            bookingDate = LocalDate.of(2026, 12, 1),
            valueDate = LocalDate.of(2026, 12, 1),
            amountCents = -1250,
            counterparty = "Beispielhaendler",
            purpose = "",
            categoryId = "c-1",
        )
        assertEquals(
            CategoryPickerResolution.Ready(listOf(booking)),
            resolveCategoryPickerTargets(listOf(booking.id), listOf(booking), loading = false),
        )
    }
}
