package de.girocrab.app.ui.screens

import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.MatchKind
import de.girocrab.app.model.Rule
import de.girocrab.app.model.RuleField
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule as TestRule
import org.junit.Test
import org.junit.runner.RunWith

/** Betragsgrenzen einer Regel: genau übernommen, und Unlesbares gilt nicht als „keine Grenze“. */
@RunWith(AndroidJUnit4::class)
class RuleEditorBoundsTest {
    @get:TestRule
    val compose = createComposeRule()

    private var saved: Rule? = null

    private fun open(minCents: Long?) {
        val rule = Rule(
            id = "1", name = "Einkauf", field = RuleField.Counterparty, matchKind = MatchKind.Keyword,
            pattern = "Markt", categoryId = "3", minCents = minCents,
        )
        compose.setContent {
            RuleEditorDialog(
                state = AppUiState(), initial = rule, onDismiss = {}, onSave = { saved = it },
                onApplyUncategorized = {}, onPreview = {},
            )
        }
    }

    @Test
    fun anUnreadableBoundCannotBeSavedAsNoBound() {
        open(-10_000L)
        compose.onNodeWithText("-100,00").performTextReplacement("1e2")
        compose.onNodeWithText("Speichern").assertIsNotEnabled()
        compose.onNodeWithText("Bitte einen gültigen Betrag", substring = true).assertExists()
    }

    @Test
    fun aThousandsPointIsReadAsThousands() {
        open(-10_000L)
        compose.onNodeWithText("-100,00").performTextReplacement("-1.200")
        compose.onNodeWithText("Speichern").performClick()
        compose.runOnIdle { assertEquals(-120_000L, saved!!.minCents) }
    }

    @Test
    fun theLargestStoredBoundSurvivesAnUnchangedSave() {
        open(Long.MAX_VALUE)
        compose.onNodeWithText("Speichern").performClick()
        compose.runOnIdle { assertEquals(Long.MAX_VALUE, saved!!.minCents) }
    }

    @Test
    fun anEmptyFieldStillMeansNoBound() {
        open(-10_000L)
        compose.onNodeWithText("-100,00").performTextReplacement("")
        compose.onNodeWithText("Speichern").assertIsEnabled().performClick()
        compose.runOnIdle { assertNull(saved!!.minCents) }
    }
}
