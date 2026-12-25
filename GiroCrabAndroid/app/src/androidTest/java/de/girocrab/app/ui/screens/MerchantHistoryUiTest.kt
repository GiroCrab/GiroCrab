package de.girocrab.app.ui.screens

import androidx.compose.foundation.layout.Column
import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.Booking
import de.girocrab.app.model.Category
import de.girocrab.app.model.MerchantHistory
import de.girocrab.app.model.MerchantTally
import de.girocrab.app.model.VaultSnapshot
import de.girocrab.app.model.VaultState
import java.time.LocalDate
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * 4.8a: Die Buchungsdetails zeigen die Händler-Historie des Kerns (`MerchantHistoryCard`) und
 * nicht mehr die lokale Zählung „Wie N frühere Buchungen dieses Händlers“.
 */
@RunWith(AndroidJUnit4::class)
class MerchantHistoryUiTest {

    @get:Rule
    val compose = createComposeRule()

    private fun booking(
        id: String = "b1",
        counterparty: String = "REWE Markt",
        purpose: String = "Wocheneinkauf",
        categoryId: String? = null,
    ) = Booking(
        id = id,
        accountId = "7",
        bookingDate = LocalDate.parse("2026-12-18"),
        amountCents = -2_500,
        counterparty = counterparty,
        purpose = purpose,
        merchantName = "REWE Markt",
        merchantKey = "rewe",
        merchantDomain = "rewe.de",
        categoryId = categoryId,
    )

    private fun history(): MerchantHistory = MerchantHistory(
        all = MerchantTally(
            key = "rewe",
            name = "REWE Markt",
            count = 5,
            totalCents = -12_500,
            averageCents = -2_500,
            firstDate = "2026-11-02",
            lastDate = "2026-12-17",
        ),
        account = MerchantTally(
            key = "rewe",
            name = "REWE Markt",
            count = 2,
            totalCents = -5_000,
            averageCents = -2_500,
            firstDate = "2026-11-02",
            lastDate = "2026-12-10",
        ),
    )

    @Test
    fun theCoreCardReplacesTheLocalMerchantHeuristic() {
        val open = booking()
        // Dieselbe Gegenpartei mit bereits gesetzter Kategorie: die alte lokale Heuristik hätte
        // daraus „Wie 1 frühere Buchungen dieses Händlers" gemacht.
        val earlier = booking(
            id = "b2",
            purpose = "Tankstellenquittung",
            categoryId = "food",
        )
        val state = AppUiState(
            vaultState = VaultState.Own,
            data = VaultSnapshot(
                bookings = listOf(open, earlier),
                categories = listOf(Category(id = "food", name = "Lebensmittel")),
            ),
        )
        compose.setContent {
            MaterialTheme {
                Column {
                    MerchantHistoryCard(
                        history = history(),
                        masked = false,
                        accountCurrency = "EUR",
                        merchantDomain = "rewe.de",
                    )
                    CategorySuggestion(open, state, onApply = {})
                }
            }
        }

        compose.onNodeWithText("Händler-Historie").assertExists()
        compose.onNodeWithText("REWE Markt").assertExists()
        compose.onNodeWithText("rewe.de").assertExists()
        compose.onNodeWithText("Alle Konten").assertExists()
        compose.onAllNodesWithText("Buchungen").assertCountEquals(2)
        compose.onNodeWithText("5×").assertExists()
        compose.onNodeWithText(formatMoney(-12_500, "EUR", false)).assertExists()
        compose.onNodeWithText("Seit 2. November 2026 · zuletzt 17. Dezember 2026").assertExists()
        // Das eigene Konto steht nur, weil es weniger Buchungen hat als alle Konten.
        compose.onNodeWithText("Dieses Konto").assertExists()
        compose.onNodeWithText("2×").assertExists()
        compose.onNodeWithText("frühere Buchungen dieses Händlers", substring = true).assertDoesNotExist()
    }

    @Test
    fun privacyModeMasksTheHistoryAmounts() {
        compose.setContent {
            MaterialTheme {
                MerchantHistoryCard(
                    history = history(),
                    masked = true,
                    accountCurrency = "EUR",
                    merchantDomain = "rewe.de",
                )
            }
        }

        compose.onAllNodesWithText("••••").assertCountEquals(4)
        compose.onNodeWithText(formatMoney(-12_500, "EUR", false)).assertDoesNotExist()
        compose.onNodeWithText("rewe.de").assertDoesNotExist()
        compose.onNodeWithText("5×").assertExists()
    }
}
