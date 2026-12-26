package de.girocrab.app.ui.screens

import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import org.junit.Assert.assertTrue
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.CoverageSpan
import de.girocrab.app.model.DepotCoverage
import de.girocrab.app.model.DepotHolding
import de.girocrab.app.model.DepotReadState
import de.girocrab.app.model.DepotValuePoint
import de.girocrab.app.model.InvestmentDashboard
import de.girocrab.app.model.PlanExecution
import de.girocrab.app.model.PlanMerchant
import de.girocrab.app.model.PositionHistoryState
import de.girocrab.app.model.SavingsPlan
import de.girocrab.app.model.Scope
import de.girocrab.app.model.SecurityDirection
import de.girocrab.app.model.SecurityTransaction
import de.girocrab.app.model.ValuePosition
import de.girocrab.app.model.VaultSnapshot
import de.girocrab.app.model.VaultState
import de.girocrab.app.model.depotMoney
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * 4.7a: Die Depotansicht zeigt Tabs (Positionen/Aktivitäten/Verlauf, Sparpläne nur mit Daten),
 * die vier Kennzahlen, den Verlaufschart mit Abdeckungshinweis und öffnet die Positionshistorie.
 */
@RunWith(AndroidJUnit4::class)
class DepotUiTest {

    @get:Rule
    val compose = createComposeRule()

    private fun account() = Account(
        id = "7",
        groupId = "g1",
        bankName = "Bank",
        name = "Wertpapierdepot",
        iban = null,
        kind = AccountKind.Depot,
        balanceCents = 100_000L,
        currency = "EUR",
    )

    private fun holding() = DepotHolding(
        isin = "DE0000000009",
        wkn = "MUSTER",
        name = "Muster ETF",
        quantity = 10.0,
        currentPriceCents = 10_000L,
        purchasePriceCents = 8_000L,
        valueCents = 100_000L,
        profitLossPurchaseCents = 20_000L,
        prevDayValueCents = 98_000L,
    )

    private fun transaction(
        id: Long,
        date: String,
        direction: SecurityDirection,
        valueCents: Long,
    ) = SecurityTransaction(
        id = id,
        accountId = 7L,
        bookingDate = date,
        isin = "DE0000000009",
        name = "Muster ETF",
        direction = direction,
        quantity = 1.0,
        priceCents = valueCents,
        currency = "EUR",
        valueCents = valueCents,
    )

    private fun read(withPlans: Boolean = false) = DepotReadState(
        accountId = 7L,
        holdings = listOf(holding()),
        transactions = listOf(
            transaction(1L, "2026-12-01", SecurityDirection.Buy, 50_000L),
            transaction(2L, "2026-12-05", SecurityDirection.Dividend, 1_200L),
        ),
        valuePoints = listOf(
            DepotValuePoint("2026-12-01", 98_000L, 1, 2),
            DepotValuePoint("2026-12-02", 99_000L, 1, 2),
            DepotValuePoint("2026-12-03", 100_000L, 2, 2),
        ),
        valuePositions = listOf(
            ValuePosition(
                position = "DE0000000009",
                name = "Muster ETF",
                currency = "EUR",
                firstDate = "2026-12-01",
                lastDate = "2026-12-03",
                lastValueCents = 100_000L,
                held = true,
            ),
        ),
        coverage = listOf(
            DepotCoverage(
                accountId = 7L,
                name = "Wertpapierdepot",
                currency = "EUR",
                today = "2026-12-21",
                firstDate = "2026-12-01",
                lastDate = "2026-12-03",
                spans = listOf(CoverageSpan("2026-12-01", "2026-12-03", 3)),
            ),
        ),
        plans = if (withPlans) {
            InvestmentDashboard(
                months = listOf("2026-11", "2026-12"),
                plans = listOf(
                    SavingsPlan(
                        merchant = PlanMerchant(key = "muster", name = "Muster Sparplan"),
                        monthlyCents = 10_000L,
                        dayOfMonth = 1,
                        lastDate = "2026-12-01",
                        active = true,
                        totalInvestedCents = 20_000L,
                        executions = listOf(
                            PlanExecution("2026-11", 10_000L),
                            PlanExecution("2026-12", 10_000L),
                        ),
                    ),
                ),
                totalMonthlyCents = 10_000L,
            )
        } else {
            InvestmentDashboard()
        },
    )

    private fun render(
        state: AppUiState,
        onLoadDepot: (String?) -> Unit = {},
        onOpenPositionHistory: (Long, ValuePosition) -> Unit = { _, _ -> },
        onClosePositionHistory: () -> Unit = {},
    ) {
        compose.setContent {
            MaterialTheme {
                PortfolioAndAssetsScreen(
                    state = state,
                    onUpsertLoan = {},
                    onDeleteLoan = {},
                    onUpsertAsset = {},
                    onDeleteAsset = {},
                    onLoadDepot = onLoadDepot,
                    onOpenPositionHistory = onOpenPositionHistory,
                    onClosePositionHistory = onClosePositionHistory,
                )
            }
        }
    }

    @Test
    fun tabsFiguresChartAndCoverageAreShown() {
        val loaded = mutableListOf<String?>()
        val state = AppUiState(
            vaultState = VaultState.Own,
            data = VaultSnapshot(accounts = listOf(account())),
            scope = Scope.OneAccount("7"),
            depotRead = read(),
        )
        render(state, onLoadDepot = { loaded += it })

        compose.waitForIdle()
        compose.onNodeWithText("Positionen").assertExists()
        compose.onNodeWithText("Aktivitäten").assertExists()
        compose.onNodeWithText("Verlauf").assertExists()
        compose.onAllNodesWithText("Sparpläne").assertCountEquals(0)

        compose.onNodeWithText("Unrealisierte GuV").assertExists()
        compose.onNodeWithText("Tagesveränderung").assertExists()
        compose.onNodeWithText("Ausschüttungen").assertExists()
        compose.onNodeWithText("Gebühren & Steuern").assertExists()
        compose.onNodeWithText("Depotwert: ${depotMoney(100_000L, "EUR")}").assertExists()
        compose.onNodeWithText("1 Positionen").assertExists()

        compose.onNodeWithTag("depot-positions").performScrollToNode(hasText("Muster ETF"))
        compose.onNodeWithText("Muster ETF").assertExists()
        compose.onNodeWithText("Wertverlauf anzeigen").assertExists()

        // Aktivitäten-Tab: gefilterte Kern-Aktivitäten (Kauf und Ausschüttung) statt Positionen.
        compose.onNodeWithText("Aktivitäten").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Kauf · 2026-12-01 · 1 Stk.").assertExists()
        compose.onNodeWithText("Ausschüttung · 2026-12-05 · 1 Stk.").assertExists()

        // Verlauf-Tab: Chart, Abdeckungshinweis und Datenlage.
        compose.onNodeWithText("Verlauf").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Wertverlauf").assertExists()
        compose.onNodeWithText("Teilsumme · 1 von 2 Depots").assertExists()
        compose.onNodeWithText(
            "Wertänderung, keine Rendite: Käufe, Verkäufe und Übertragungen verändern den Wert.",
        ).assertExists()
        compose.onNodeWithTag("depot-history").performScrollToNode(hasText("Datenlage"))
        compose.onNodeWithText("Datenlage").assertExists()
        compose.onNodeWithTag("depot-history")
            .performScrollToNode(hasText("3 Tage · 2026-12-01 – 2026-12-03 · lückenlos"))
    }

    @Test
    fun plansTabAppearsOnlyWithPlansAndShowsTheSummary() {
        val state = AppUiState(
            vaultState = VaultState.Own,
            data = VaultSnapshot(accounts = listOf(account())),
            scope = Scope.OneAccount("7"),
            depotRead = read(withPlans = true),
        )
        render(state)

        compose.waitForIdle()
        compose.onAllNodesWithText("Sparpläne").assertCountEquals(1)
        compose.onNodeWithText("Sparpläne").performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("depot-plans").performScrollToNode(hasText("Muster Sparplan"))
        compose.onNodeWithText("Muster Sparplan").assertExists()
        compose.onNodeWithText("Sparpläne").assertExists()
    }

    @Test
    fun tappingAPositionOpensItsHistory() {
        val opened = mutableListOf<Pair<Long, ValuePosition>>()
        val state = AppUiState(
            vaultState = VaultState.Own,
            data = VaultSnapshot(accounts = listOf(account())),
            scope = Scope.OneAccount("7"),
            depotRead = read(),
        )
        render(state, onOpenPositionHistory = { id, p -> opened += id to p })

        compose.waitForIdle()
        compose.onNodeWithTag("depot-positions").performScrollToNode(hasText("Wertverlauf anzeigen"))
        compose.onNodeWithText("Wertverlauf anzeigen").performClick()
        compose.waitForIdle()

        assertEquals(1, opened.size)
        assertEquals(7L, opened.single().first)
        assertEquals("DE0000000009", opened.single().second.position)
    }

    @Test
    fun positionHistoryDialogShowsChartAndCloses() {
        var closed = 0
        val state = AppUiState(
            vaultState = VaultState.Own,
            data = VaultSnapshot(accounts = listOf(account())),
            scope = Scope.OneAccount("7"),
            depotRead = read(),
            positionHistory = PositionHistoryState(
                accountId = 7L,
                position = "DE0000000009",
                name = "Muster ETF",
                currency = "EUR",
                points = listOf(
                    DepotValuePoint("2026-12-01", 98_000L, 1, 1),
                    DepotValuePoint("2026-12-03", 100_000L, 1, 1),
                ),
            ),
        )
        render(state, onClosePositionHistory = { closed++ })

        compose.waitForIdle()
        compose.onNodeWithText("Verlauf ab 2026-12-01").assertExists()
        compose.onNodeWithText("Letzter Wert: ${depotMoney(100_000L, "EUR")}").assertExists()
        compose.onNodeWithText(
            "Wert der Position (Menge × Kurs). Käufe und Verkäufe verändern ihn – er ist kein Kursverlauf.",
        ).assertExists()
        compose.onNodeWithText("Fertig").performClick()
        assertEquals(1, closed)
    }

    @Test
    fun privacyModeMasksNamesIdentifiersAndDates() {
        val state = AppUiState(
            vaultState = VaultState.Own,
            data = VaultSnapshot(accounts = listOf(account())),
            scope = Scope.OneAccount("7"),
            privacyMode = true,
            depotRead = read(),
        )
        render(state)

        compose.waitForIdle()
        // Scroll to the lazy holding row before asserting that no identifier leaks there.
        compose.onNodeWithTag("depot-positions").performScrollToNode(hasText("Wertverlauf anzeigen"))
        assertTrue(compose.onAllNodesWithText("•••••").fetchSemanticsNodes().isNotEmpty())
        compose.onAllNodesWithText("Muster ETF", substring = true).assertCountEquals(0)
        compose.onAllNodesWithText("DE0000000009", substring = true).assertCountEquals(0)
        compose.onAllNodesWithText("MUSTER", substring = true).assertCountEquals(0)
        compose.onAllNodesWithText("2026-12-01", substring = true).assertCountEquals(0)

        // Aktivitäten: security name, note and date must stay masked.
        compose.onNodeWithText("Aktivitäten").performClick()
        compose.waitForIdle()
        compose.onAllNodesWithText("Muster ETF", substring = true).assertCountEquals(0)
        compose.onAllNodesWithText("2026-12-01", substring = true).assertCountEquals(0)

        // Verlauf: first and last value dates and the chart trajectory must not leak.
        compose.onNodeWithText("Verlauf").performClick()
        compose.waitForIdle()
        compose.onAllNodesWithText("2026-12-01", substring = true).assertCountEquals(0)
        compose.onAllNodesWithText("2026-12-03", substring = true).assertCountEquals(0)
        assertTrue(compose.onAllNodesWithText("•••••").fetchSemanticsNodes().isNotEmpty())
    }

    /** Unmasked control: the same fixture must show identifiers and Verlauf dates when privacy is off. */
    @Test
    fun unmaskedControlShowsIdentifiersAndVerlaufDates() {
        val state = AppUiState(
            vaultState = VaultState.Own,
            data = VaultSnapshot(accounts = listOf(account())),
            scope = Scope.OneAccount("7"),
            privacyMode = false,
            depotRead = read(),
        )
        render(state)
        compose.waitForIdle()
        compose.onNodeWithTag("depot-positions").performScrollToNode(hasText("Wertverlauf anzeigen"))
        assertTrue(compose.onAllNodesWithText("DE0000000009", substring = true).fetchSemanticsNodes().isNotEmpty())
        assertTrue(compose.onAllNodesWithText("MUSTER", substring = true).fetchSemanticsNodes().isNotEmpty())
        compose.onNodeWithText("Verlauf").performClick()
        compose.waitForIdle()
        assertTrue(compose.onAllNodesWithText("2026-12-01", substring = true).fetchSemanticsNodes().isNotEmpty())
        assertTrue(compose.onAllNodesWithText("2026-12-03", substring = true).fetchSemanticsNodes().isNotEmpty())
    }
}
