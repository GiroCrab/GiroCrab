package de.girocrab.app.ui.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.Booking
import de.girocrab.app.model.Category
import de.girocrab.app.model.SplitPart
import de.girocrab.app.ui.theme.GiroCrabTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.time.LocalDate

@RunWith(AndroidJUnit4::class)
class BookingRowTapTest {

    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun sampleBooking() = Booking(
        id = "b1",
        accountId = "a1",
        bookingDate = LocalDate.of(2026, 12, 1),
        amountCents = -4_250,
        counterparty = "REWE Markt",
        purpose = "Wocheneinkauf",
        splits = listOf(SplitPart(categoryId = null, amountCents = -2_000)),
    )

    @Test
    fun tappingRowAvatarSuggestionOrSplitTriggersRowClickInNormalMode() {
        var clicks = 0
        val suggestion = Category(id = "cat-1", name = "Lebensmittel", colorHex = 0xFF2E7D32)
        rule.setContent {
            GiroCrabTheme {
                BookingRow(
                    booking = sampleBooking(),
                    category = null,
                    suggestedCategory = suggestion,
                    unchecked = true,
                    hasDocument = false,
                    masked = false,
                    compact = false,
                    selected = false,
                    selectionActive = false,
                    onClick = { clicks++ },
                    onLongClick = {},
                )
            }
        }

        // Row itself, avatar initials, suggested-category badge, and split badge all dispatch to row onClick.
        rule.onNodeWithText("REWE Markt", useUnmergedTree = true).performClick()
        rule.onNodeWithText("RM", useUnmergedTree = true).performClick()
        rule.onNodeWithText("⟲ Lebensmittel", useUnmergedTree = true).performClick()
        rule.onNodeWithText("⑂ 1 Teile", useUnmergedTree = true).performClick()
        assertEquals(4, clicks)
    }

    @Test
    fun rowExposesButtonRoleClickLabelAndSelectedSemantics() {
        rule.setContent {
            GiroCrabTheme {
                BookingRow(
                    booking = sampleBooking(),
                    category = null,
                    suggestedCategory = null,
                    unchecked = false,
                    hasDocument = false,
                    masked = false,
                    compact = false,
                    selected = true,
                    selectionActive = true,
                    onClick = {},
                    onLongClick = {},
                )
            }
        }

        val rowNode = rule.onNode(
            SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Button)
                .and(SemanticsMatcher.expectValue(SemanticsProperties.Selected, true)),
        )
        rowNode.assert(
            SemanticsMatcher("onClick label is Auswahl aufheben") { node ->
                node.config.getOrNull(SemanticsActions.OnClick)?.label == "Auswahl aufheben"
            },
        )
    }
}
