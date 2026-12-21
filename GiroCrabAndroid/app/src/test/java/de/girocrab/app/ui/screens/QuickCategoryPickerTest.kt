package de.girocrab.app.ui.screens

import de.girocrab.app.model.Category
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
}
