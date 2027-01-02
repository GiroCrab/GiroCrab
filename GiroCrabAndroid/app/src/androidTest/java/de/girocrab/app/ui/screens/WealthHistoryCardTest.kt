package de.girocrab.app.ui.screens

import androidx.activity.ComponentActivity
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.WealthHistoryPointRow
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class WealthHistoryCardTest {

    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    /** Only the foreign currencies failed: the EUR history that was loaded stays next to the message. */
    @Test
    fun aPartialErrorLeavesTheLoadedHistoryVisible() {
        val loaded = listOf(WealthHistoryPointRow("2026-12-31", 90_000, 90_000), WealthHistoryPointRow("2027-01-01", 90_000, 90_000))
        var points by mutableStateOf(loaded)
        rule.setContent {
            MaterialTheme {
                WealthHistoryCard(
                    points = points, other = emptyList(), loading = false, error = "Fremdwährungen nicht geladen",
                    masked = false, range = 0, onRange = {},
                )
            }
        }
        rule.onNodeWithText("Fremdwährungen nicht geladen").assertIsDisplayed()
        rule.onNodeWithText("900,00", substring = true).assertIsDisplayed()

        // nothing loaded: the message alone, not also "none available"
        rule.runOnIdle { points = emptyList() }
        rule.onNodeWithText("Fremdwährungen nicht geladen").assertIsDisplayed()
        rule.onNodeWithText("Kein Gesamtverlauf verfügbar.").assertDoesNotExist()
    }
}
