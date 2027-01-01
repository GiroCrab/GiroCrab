package de.girocrab.app.ui.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RuleOriginBadgeTest {
    @Test
    fun keepsTheRuleOriginLabel() {
        assertEquals("per Regel", ruleBadgeLabel())
    }

    @Test
    fun showsBadgeOnlyWhenCategoryWasDerivedByRuleAndIsSelected() {
        assertTrue(showRuleBadge(byRule = true, hasSelectedCategory = true))
        assertFalse(showRuleBadge(byRule = false, hasSelectedCategory = true))
        assertFalse(showRuleBadge(byRule = true, hasSelectedCategory = false))
    }
}
