package de.girocrab.app.ui.screens

import de.girocrab.app.model.Booking
import de.girocrab.app.model.Category
import de.girocrab.app.model.SplitPart
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Test

class QuickCategoryPickerTest {

    private val categories = listOf(
        Category(id = "1", name = "Wohnen", parentId = null, path = "Wohnen"),
        Category(id = "2", name = "Miete", parentId = "1", path = "Wohnen › Miete"),
        Category(id = "3", name = "Strom", parentId = "1", path = "Wohnen › Strom"),
        Category(id = "4", name = "Reisen", parentId = null, path = "Reisen"),
        Category(id = "5", name = "Essen", parentId = "4", path = "Reisen › Essen"),
    )

    private fun booking(
        id: String,
        categoryId: String? = null,
        splits: List<SplitPart> = emptyList(),
    ) = Booking(
        id = id,
        accountId = "acc-1",
        bookingDate = LocalDate.of(2026, 12, 1),
        valueDate = LocalDate.of(2026, 12, 1),
        amountCents = -1500,
        counterparty = "REWE",
        purpose = "",
        categoryId = categoryId,
        splits = splits,
    )

    @Test
    fun ordersRootsAndIndentedChildren() {
        val rows = categoryPickerRows(categories, "")
        assertEquals(
            listOf("Wohnen" to 0, "Miete" to 1, "Strom" to 1, "Reisen" to 0, "Essen" to 1),
            rows.map { it.category.name to it.depth },
        )
    }

    @Test
    fun searchKeepsAncestorsForMatchingSubcategory() {
        val rows = categoryPickerRows(categories, "mie")
        assertEquals(
            listOf("Wohnen" to 0, "Miete" to 1),
            rows.map { it.category.name to it.depth },
        )
    }

    @Test
    fun searchMatchesCaseInsensitivelyAndReturnsEmptyOnNoHit() {
        val rows = categoryPickerRows(categories, "ESSEN")
        assertEquals(listOf("Reisen", "Essen"), rows.map { it.category.name })
        assertEquals(emptyList<CategoryPickerRow>(), categoryPickerRows(categories, "unbekannt"))
    }

    @Test
    fun resolveTargetsKeepsSheetOpenDuringTransientEmptyReload() {
        val resolution = resolveCategoryPickerTargets(listOf("1", "2"), emptyList(), loading = true)
        assertEquals(CategoryPickerResolution.Loading, resolution)
    }

    @Test
    fun resolveTargetsReturnsEmptyForCompletedEmptySnapshot() {
        val resolution = resolveCategoryPickerTargets(listOf("1", "2"), emptyList(), loading = false)
        assertEquals(CategoryPickerResolution.Empty, resolution)
    }

    @Test
    fun resolveTargetsExcludesNewlySplitBookingsInMultiSelect() {
        val b1 = booking("1")
        val b2Split = booking("2", splits = listOf(SplitPart("1", -1500)))
        val resolution = resolveCategoryPickerTargets(listOf("1", "2"), listOf(b1, b2Split), loading = false)
        assertEquals(CategoryPickerResolution.Ready(listOf(b1)), resolution)
    }

    @Test
    fun resolveTargetsRoutesSingleNewlySplitBookingToDetailConfirmation() {
        val b1Split = booking("1", splits = listOf(SplitPart("1", -1500)))
        val resolution = resolveCategoryPickerTargets(listOf("1"), listOf(b1Split), loading = false)
        assertEquals(CategoryPickerResolution.RedirectToSplitDetail(b1Split), resolution)
    }

    @Test
    fun resolveTargetsReturnsEmptyWhenMultiTargetsAllBecomeSplitOrDisappear() {
        // Ursprüngliche Mehrfachauswahl (z. B. ["1", "2"], wovon nur "1" ungesplittet war):
        // wird auch "1" gesplittet, schließt das Sheet, statt zur Detailansicht zu springen.
        val b1Split = booking("1", splits = listOf(SplitPart("1", -1500)))
        val b2Split = booking("2", splits = listOf(SplitPart("2", -1500)))
        assertEquals(
            CategoryPickerResolution.Empty,
            resolveCategoryPickerTargets(listOf("1", "2"), listOf(b1Split, b2Split), loading = false),
        )
        assertEquals(
            CategoryPickerResolution.Empty,
            resolveCategoryPickerTargets(listOf("99"), listOf(b1Split), loading = false),
        )
    }

    @Test
    fun selectionCategorizeButtonLabelSurfacesExcludedSplitCount() {
        assertEquals("Kategorie", selectionCategorizeButtonLabel(3, 3))
        assertEquals("Kategorie (2/3)", selectionCategorizeButtonLabel(2, 3))
    }
}
