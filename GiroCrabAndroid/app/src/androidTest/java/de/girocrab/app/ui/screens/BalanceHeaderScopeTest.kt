package de.girocrab.app.ui.screens

import androidx.activity.ComponentActivity
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountGroup
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.ConnectorKind
import de.girocrab.app.model.Scope
import de.girocrab.app.model.VaultSnapshot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class BalanceHeaderScopeTest {

    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val group = AccountGroup(
        id = "g1",
        name = "Sparkasse",
        connector = ConnectorKind.Manual,
    )

    private val account = Account(
        id = "a1",
        groupId = "g1",
        bankName = "Sparkasse",
        name = "Girokonto",
        iban = "DE89370400440532013000",
        kind = AccountKind.Giro,
        balanceCents = 123_456,
    )

    private val snapshot = VaultSnapshot(
        groups = listOf(group),
        accounts = listOf(account),
    )

    @Test
    fun allScopeHidesBackArrowAndResetPill() {
        val state = AppUiState(data = snapshot, scope = Scope.All)
        rule.setContent {
            MaterialTheme {
                BalanceHeaderCard(
                    state = state,
                    masked = false,
                    onFetch = {},
                    onNewTransfer = {},
                    onClearScope = {},
                    onBackToAccounts = {},
                )
            }
        }

        rule.onNodeWithContentDescription("Zurück zu Konten").assertDoesNotExist()
        rule.onNodeWithContentDescription("Kontofilter aufheben").assertDoesNotExist()
        rule.onNodeWithText("Gesamtvermögen ▾").assertIsDisplayed()
    }

    @Test
    fun oneAccountScopeShowsBackArrowAndResetPillAndClearsScopeAndSelection() {
        var state by mutableStateOf(
            AppUiState(
                data = snapshot,
                scope = Scope.OneAccount("a1"),
                selectedBookingIds = setOf("b1", "b2"),
            ),
        )
        var backClicked = false

        rule.setContent {
            MaterialTheme {
                BalanceHeaderCard(
                    state = state,
                    masked = false,
                    onFetch = {},
                    onNewTransfer = {},
                    onClearScope = {
                        state = state.copy(scope = Scope.All, selectedBookingIds = emptySet())
                    },
                    onBackToAccounts = { backClicked = true },
                )
            }
        }

        rule.onNodeWithContentDescription("Zurück zu Konten").assertIsDisplayed().performClick()
        assertTrue(backClicked)

        rule.onNodeWithText("Gesamtvermögen ▾").assertDoesNotExist()
        rule.onNodeWithText("Alle Konten").assertIsDisplayed()
        rule.onNodeWithContentDescription("Kontofilter aufheben").assertIsDisplayed()

        rule.onNodeWithText("Alle Konten").performClick()
        rule.waitForIdle()

        assertEquals(Scope.All, state.scope)
        assertTrue(state.selectedBookingIds.isEmpty())
        rule.onNodeWithContentDescription("Zurück zu Konten").assertDoesNotExist()
        rule.onNodeWithContentDescription("Kontofilter aufheben").assertDoesNotExist()
        rule.onNodeWithText("Gesamtvermögen ▾").assertIsDisplayed()
    }

    @Test
    fun groupScopeShowsBackArrowAndResetPill() {
        val state = AppUiState(data = snapshot, scope = Scope.Group("g1"))
        rule.setContent {
            MaterialTheme {
                BalanceHeaderCard(
                    state = state,
                    masked = false,
                    onFetch = {},
                    onNewTransfer = {},
                    onClearScope = {},
                    onBackToAccounts = {},
                )
            }
        }

        rule.onNodeWithContentDescription("Zurück zu Konten").assertIsDisplayed()
        rule.onNodeWithText("Alle Konten").assertIsDisplayed()
        rule.onNodeWithContentDescription("Kontofilter aufheben").assertIsDisplayed()
        rule.onNodeWithText("Gesamtvermögen ▾").assertDoesNotExist()
    }
}
