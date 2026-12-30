package de.girocrab.app.ui.screens

import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextReplacement
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.AppViewModel
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Das Monatslimit behält beim Bearbeiten seine Cent und liest Beträge wie die übrigen Felder. */
@RunWith(AndroidJUnit4::class)
class BudgetLimitDialogTest {

    @get:Rule
    val compose = createComposeRule()

    private val vm = AppViewModel()

    private fun budget(id: String) = vm.state.value.data.categories.first { it.id == id }.monthlyBudgetCents

    /** Demo-Kategorie mit 45,50 € Limit, deren Dialog offen ist. */
    private fun openDialog(): String {
        compose.waitUntil(10_000) { vm.state.value.data.categories.any { it.monthlyBudgetCents != null } }
        val category = vm.state.value.data.categories.first { it.monthlyBudgetCents != null }
        val id = category.id!!
        vm.setCategoryBudget(id, 4550L)
        compose.waitUntil(10_000) { budget(id) == 4550L }
        compose.setContent {
            val state by vm.state.collectAsState()
            MaterialTheme { AnalyticsScreen(state, vm) }
        }
        val row = hasText("/ 45,50 €", substring = true)
        compose.onAllNodes(hasScrollToNodeAction()).onFirst().performScrollToNode(row)
        compose.onNode(row).performClick()
        return id
    }

    @Test
    fun savingWithoutAChangeKeepsTheCents() {
        val id = openDialog()
        compose.onNode(hasSetTextAction() and hasText("45,50")).assertIsDisplayed()
        compose.onNodeWithText("Speichern").performClick()
        compose.waitForIdle()
        // Ein geschlossener Dialog heißt: „45,50“ wurde angenommen und nicht abgelehnt.
        compose.onNodeWithText("Speichern").assertDoesNotExist()
        assertEquals(4550L, budget(id))
    }

    @Test
    fun groupedAmountsAreReadLikeElsewhere() {
        val id = openDialog()
        compose.onNode(hasSetTextAction()).performTextReplacement("1.200")
        compose.onNodeWithText("Speichern").performClick()
        compose.waitUntil(10_000) { budget(id) != 4550L }
        assertEquals(120_000L, budget(id))
    }

    @Test
    fun anInvalidAmountIsExplainedAndChangesNothing() {
        val id = openDialog()
        compose.onNode(hasSetTextAction()).performTextReplacement("0")
        compose.onNodeWithText("Speichern").performClick()
        compose.onNodeWithText("Bitte einen Betrag über 0 eingeben, z. B. 45,50").assertIsDisplayed()
        assertEquals(4550L, budget(id))
    }
}
