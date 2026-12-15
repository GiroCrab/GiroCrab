package de.girocrab.app.ui.screens

import android.view.View
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Proof for `excludeWindowFromAutofill` (#3031): the helper walks to the window root
 * (the AndroidComposeView itself overrides `getImportantForAutofill()` to always return
 * YES, so setting the property there would be ineffective) and marks the whole window
 * as not autofillable. After the composable leaves the composition the previous value
 * is restored.
 */
@RunWith(AndroidJUnit4::class)
class AutofillExclusionTest {

    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun windowRoot(): View {
        var v = rule.activity.window.decorView
        while (v.parent is View) v = v.parent as View
        return v
    }

    @Test
    fun helperMarksWindowRootAsExcluded() {
        rule.setContent { excludeWindowFromAutofill() }
        rule.waitForIdle()
        assertEquals(View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS, windowRoot().importantForAutofill)
    }

    @Test
    fun previousValueIsRestoredAfterDispose() {
        val before = windowRoot().importantForAutofill
        var present by mutableStateOf(true)
        rule.setContent { if (present) excludeWindowFromAutofill() }
        rule.waitForIdle()
        rule.runOnUiThread { present = false } // helper leaves the composition
        rule.waitForIdle()
        assertEquals(before, windowRoot().importantForAutofill)
    }

    @Test
    fun excludedRootDiffersFromUnexcludedState() {
        val before = windowRoot().importantForAutofill
        assertNotEquals(View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS, before)
    }
}
