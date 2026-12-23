package de.girocrab.app.ui.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.AppViewModel
import de.girocrab.app.model.Booking
import de.girocrab.app.model.VaultSnapshot
import de.girocrab.app.model.VaultState
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.time.LocalDate

/**
 * # CodeRabbit #3607: das Detail-Sheet liest Entwürfe und SEPA-Zweck aus dem aktuellen
 * Buchungs-Snapshot, nicht aus dem beim Öffnen übergebenen Ursprungsobjekt. Aktive
 * Texteingaben bleiben beim Nachladen erhalten, und der Datenschutzmodus maskiert alles.
 */
@RunWith(AndroidJUnit4::class)
class BookingDetailSheetDraftTest {

    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val account = Account(
        id = "1", groupId = "g", bankName = "Testbank", name = "Giro",
        iban = "DE89370400440532013000", kind = AccountKind.Giro, balanceCents = 10_000,
    )

    private fun booking(counterparty: String, purpose: String) = Booking(
        id = "7", accountId = "1", bookingDate = LocalDate.parse("2026-11-02"),
        amountCents = -12_34, counterparty = counterparty, purpose = purpose,
        bookingText = "Bäckerei",
    )

    private val oldBooking = booking("Alt-Gegner", "SVWZ+Alt-Zweck")
    private val newBooking = booking("Neu-Gegner", "SVWZ+Neu-Zweck")

    private fun state(book: Booking, privacyMode: Boolean = false) = AppUiState(
        vaultState = VaultState.Own,
        privacyMode = privacyMode,
        data = VaultSnapshot(accounts = listOf(account), bookings = listOf(book)),
    )

    /** Setzt das Sheet mit einem veränderlichen State; gibt einen Updater für den Snapshot zurück. */
    private fun showSheet(
        initialBooking: Booking = oldBooking,
        initialState: AppUiState = state(oldBooking),
    ): (AppUiState) -> Unit {
        var currentState by mutableStateOf(initialState)
        var currentBooking by mutableStateOf(initialBooking)
        val vm = AppViewModel()
        rule.setContent {
            BookingDetailSheet(
                booking = currentBooking,
                state = currentState,
                vm = vm,
                onDismiss = {},
            )
        }
        rule.waitForIdle()
        return { updated -> rule.runOnUiThread { currentState = updated } }
    }

    private fun openTextEditor() {
        rule.onNodeWithContentDescription("Text bearbeiten", useUnmergedTree = true).performClick()
        rule.waitForIdle()
    }

    private fun editable(text: String) = hasSetTextAction() and hasText(text)

    @Test
    fun aSameIdSnapshotUpdateUpdatesThePurposeAndTheEditor() {
        val updateState = showSheet()

        rule.onNodeWithText("Alt-Zweck").assertIsDisplayed()

        updateState(state(newBooking))
        rule.waitForIdle()

        rule.onNodeWithText("Neu-Zweck").assertIsDisplayed()
        rule.onNodeWithText("Alt-Zweck").assertDoesNotExist()

        openTextEditor()
        rule.onNode(editable("Neu-Gegner")).assertIsDisplayed()
        rule.onNode(editable("Neu-Zweck")).assertIsDisplayed()
    }

    @Test
    fun anActiveTextEditSurvivesASameIdSnapshotUpdate() {
        val updateState = showSheet()
        openTextEditor()
        rule.onNode(editable("Alt-Gegner")).performTextReplacement("Mein Entwurf")
        rule.waitForIdle()

        updateState(state(newBooking))
        rule.waitForIdle()

        rule.onNode(editable("Mein Entwurf")).assertIsDisplayed()
        rule.onNode(editable("Alt-Zweck")).assertIsDisplayed()
    }

    @Test
    fun reopeningTheEditorUsesTheLatestSnapshotValues() {
        // MainActivity hält `detail` fest, während `state.data.bookings` nach einem Write neu geladen wird.
        showSheet(initialBooking = oldBooking, initialState = state(newBooking))

        openTextEditor()
        rule.onNode(editable("Neu-Gegner")).assertIsDisplayed()
        rule.onNode(editable("Neu-Zweck")).assertIsDisplayed()
        rule.onNodeWithText("Abbrechen").performClick()
        rule.waitForIdle()

        openTextEditor()
        rule.onNode(editable("Neu-Gegner")).assertIsDisplayed()
        rule.onNode(editable("Neu-Zweck")).assertIsDisplayed()
    }

    @Test
    fun privacyModeMasksTheSheetAndTheEditor() {
        showSheet(
            initialBooking = oldBooking,
            initialState = state(oldBooking, privacyMode = true),
        )

        assertTrue(rule.onAllNodesWithText("••••••").fetchSemanticsNodes().isNotEmpty())
        assertTrue(rule.onAllNodesWithText("••••••••••••").fetchSemanticsNodes().isNotEmpty())
        assertTrue(rule.onAllNodesWithText("•••• •••• ••••").fetchSemanticsNodes().isNotEmpty())
        rule.onNodeWithText("Alt-Gegner").assertDoesNotExist()
        rule.onNodeWithText("Alt-Zweck").assertDoesNotExist()
        rule.onNodeWithText("DE89 3704 0044 0532 0130 00").assertDoesNotExist()
        rule.onNodeWithContentDescription("IBAN kopieren", useUnmergedTree = true).assertDoesNotExist()

        openTextEditor()
        assertTrue(rule.onAllNodesWithText("••••••").fetchSemanticsNodes().isNotEmpty())
        rule.onNodeWithText("Alt-Gegner").assertDoesNotExist()
        rule.onNodeWithText("Alt-Zweck").assertDoesNotExist()
    }
}
