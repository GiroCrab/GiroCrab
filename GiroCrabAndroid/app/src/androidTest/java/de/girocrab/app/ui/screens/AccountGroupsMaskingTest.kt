package de.girocrab.app.ui.screens

import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.UserGroup
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * #3669: Der Gruppen-Editor zeigt Kontoname, Bank und IBAN im Normalmodus, aber im
 * Datenschutzmodus ausschließlich Masken — auch im „Konto hinzufügen“-Menü.
 */
@RunWith(AndroidJUnit4::class)
class AccountGroupsMaskingTest {

    @get:Rule
    val compose = createComposeRule()

    private fun account(
        id: String,
        name: String,
        groupUuid: String,
        bankName: String = "Sparkasse",
        iban: String = "DE89370400440532013000",
    ) = Account(
        id = id,
        groupId = "g1",
        bankName = bankName,
        name = name,
        iban = iban,
        kind = AccountKind.Giro,
        balanceCents = 0,
        userGroupUuid = groupUuid,
    )

    private val groups = listOf(
        UserGroup(uuid = "g1", name = "Privat", accountIds = listOf("a1")),
        UserGroup(uuid = "g2", name = "Geschäft", accountIds = listOf("a2")),
    )
    private val accounts = listOf(
        account("a1", "Girokonto", "g1"),
        account("a2", "Tagesgeld", "g2", bankName = "Volksbank", iban = "DE02100100109307118603"),
    )

    private fun render(
        masked: Boolean,
        onMoveAccount: (String, String?) -> Unit = { _, _ -> },
    ) {
        compose.setContent {
            MaterialTheme {
                GroupAccountsEditor(
                    group = groups[0],
                    groups = groups,
                    accounts = accounts,
                    masked = masked,
                    onMoveAccount = onMoveAccount,
                    onReorderAccounts = { _, _ -> },
                )
            }
        }
    }

    @Test
    fun normalModeShowsAccountDetailsAndMenuLabels() {
        render(masked = false)
        compose.onAllNodesWithText("Girokonto").assertCountEquals(1)
        compose.onAllNodesWithText("Sparkasse · DE89370400440532013000").assertCountEquals(1)
        compose.onAllNodesWithText("••••••").assertCountEquals(0)
        compose.onNodeWithText("Konto hinzufügen").performClick()
        compose.onAllNodesWithText("Tagesgeld").assertCountEquals(1)
    }

    @Test
    fun privacyModeMasksRowDetailsAndMenuLabels() {
        render(masked = true)
        compose.onAllNodesWithText("Girokonto").assertCountEquals(0)
        compose.onAllNodesWithText("Sparkasse · DE89370400440532013000").assertCountEquals(0)
        // Zeile: Kontoname und Bank/IBAN-Detailzeile.
        compose.onAllNodesWithText("••••••").assertCountEquals(2)
        compose.onNodeWithText("Konto hinzufügen").performClick()
        compose.onAllNodesWithText("Tagesgeld").assertCountEquals(0)
        compose.onAllNodesWithText("Volksbank · DE02100100109307118603").assertCountEquals(0)
        // Zusätzlich der Eintrag im Hinzufügen-Menü.
        compose.onAllNodesWithText("••••••").assertCountEquals(3)
    }

    @Test
    fun maskedMenuIsDisabledAndUnmaskedMenuInvokesMoveAccount() {
        val moves = mutableListOf<Pair<String, String?>>()
        render(masked = true, onMoveAccount = { id, target -> moves += id to target })
        compose.onNodeWithText("Konto hinzufügen").performClick()
        compose.onAllNodesWithText("••••••")[2].assertIsNotEnabled()
        assertEquals(emptyList<Pair<String, String?>>(), moves)

        render(masked = false, onMoveAccount = { id, target -> moves += id to target })
        compose.onNodeWithText("Konto hinzufügen").performClick()
        compose.onNodeWithText("Tagesgeld").performClick()
        assertEquals(listOf("a2" to "g1"), moves)
    }
}
