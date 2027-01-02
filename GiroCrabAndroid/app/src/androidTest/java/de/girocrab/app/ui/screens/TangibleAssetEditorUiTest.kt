package de.girocrab.app.ui.screens

import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasAnyDescendant
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.TangibleAsset
import de.girocrab.app.model.VaultSnapshot
import de.girocrab.app.model.VaultState
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Sachwert-Dialog im eigenen Tresor: Löschen fragt wie auf den anderen Plattformen erst nach. */
@RunWith(AndroidJUnit4::class)
class TangibleAssetEditorUiTest {

    @get:Rule
    val compose = createComposeRule()

    private val bike = TangibleAsset("7", "Fahrrad", 200_000, LocalDate.of(2025, 3, 1), accountId = "5")

    private fun openEditor(onUpsert: (TangibleAsset) -> Unit = {}, onDelete: (String) -> Unit = {}) {
        compose.setContent {
            MaterialTheme {
                PortfolioAndAssetsScreen(
                    state = AppUiState(
                        vaultState = VaultState.Own,
                        data = VaultSnapshot(assets = listOf(bike)),
                    ),
                    onUpsertLoan = { _, _ -> },
                    onDeleteLoan = {},
                    onUpsertAsset = { asset, done -> onUpsert(asset); done("Testfehler, Dialog bleibt offen") },
                    onDeleteAsset = onDelete,
                )
            }
        }
        compose.onNode(hasText("Sachwerte") and hasClickAction()).performClick()
        compose.onNodeWithText("Fahrrad").performClick()
        compose.onNodeWithText("Sachwert bearbeiten").assertExists()
    }

    @Test
    fun deletingAsksFirstAndThenRemovesTheAsset() {
        val deleted = mutableListOf<String>()
        openEditor(onDelete = { deleted += it })

        compose.onNodeWithContentDescription("Löschen").performClick()
        compose.onNodeWithText("„Fahrrad“ löschen?").assertExists()
        compose.onNodeWithText("Der Sachwert und sein Verlauf werden entfernt.").assertExists()
        assertEquals("nothing is deleted before the answer", emptyList<String>(), deleted)

        compose.onNode(hasText("Löschen") and hasClickAction()).performClick()
        compose.waitForIdle()
        assertEquals(listOf("7"), deleted)
        compose.onNodeWithText("Sachwert bearbeiten").assertDoesNotExist()
    }

    @Test
    fun cancelKeepsTheAssetAndTheEditor() {
        val deleted = mutableListOf<String>()
        openEditor(onDelete = { deleted += it })

        compose.onNodeWithContentDescription("Löschen").performClick()
        // Die Rückfrage liegt über dem Editor; beide haben einen Knopf „Abbrechen“.
        compose.onNode(
            hasText("Abbrechen") and hasClickAction() and hasAnyAncestor(isDialog() and hasAnyDescendant(hasText("„Fahrrad“ löschen?"))),
        ).performClick()
        compose.waitForIdle()
        assertEquals(emptyList<String>(), deleted)
        compose.onNodeWithText("„Fahrrad“ löschen?").assertDoesNotExist()
        compose.onNodeWithText("Sachwert bearbeiten").assertExists()
    }

    /** „12000.50“ stand früher als 1.200.050,00 € im Tresor: der Punkt galt immer als Tausenderpunkt. */
    @Test
    fun valueReadsDotAndCommaAsDecimalSeparator() {
        val saved = mutableListOf<TangibleAsset>()
        openEditor(onUpsert = { saved += it })
        listOf("12000.50", "12.000,50", "12000,50").forEach { input ->
            compose.onNode(hasText("Aktueller Wert (€)") and hasSetTextAction()).performTextReplacement(input)
            compose.onNodeWithText("Speichern").performClick()
            compose.waitForIdle()
            assertEquals(input, 1_200_050L, saved.last().valueCents)
        }
        assertEquals(3, saved.size)
    }

    /** Der erste Wert gilt ab dem Erwerbsdatum: Heißt das Feld „Aktueller Wert“, steht der heutige Wert im Verlauf bis dahin zurück. */
    @Test
    fun aNewAssetAsksForThePurchasePrice() {
        openEditor()
        compose.onNodeWithText("Aktueller Wert (€)").assertExists()
        compose.onNodeWithText("Abbrechen").performClick()
        compose.onNodeWithText("Sachwert anlegen").performClick()
        compose.onNodeWithText("Kaufpreis (€)").assertExists()
        compose.onNodeWithText("Aktueller Wert (€)").assertDoesNotExist()
    }
}
