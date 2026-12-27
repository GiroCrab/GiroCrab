package de.girocrab.app.ui.screens

import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.Holding
import de.girocrab.app.model.TangibleAsset
import de.girocrab.app.model.VaultSnapshot
import java.time.LocalDate
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WealthUnknownBalanceTest {
    private fun account(id: String, kind: AccountKind = AccountKind.Giro, currency: String = "EUR", balanceCents: Long = 0, balanceUnknown: Boolean = false) = Account(
        id = id,
        groupId = "g",
        bankName = "Bank",
        name = id,
        iban = null,
        kind = kind,
        balanceCents = balanceCents,
        currency = currency,
        balanceUnknown = balanceUnknown,
    )

    @Test
    fun `unknown balance of a summed account marks wealth incomplete`() {
        val s = AppUiState(data = VaultSnapshot(accounts = listOf(
            account("1", balanceCents = 100_000),
            account("2", balanceUnknown = true),
        )))
        assertTrue(wealthBreakdown(s).hasUnknownBalances)
    }

    @Test
    fun `unknown balances outside the sums do not mark wealth incomplete`() {
        val s = AppUiState(data = VaultSnapshot(
            accounts = listOf(
                account("1", balanceCents = 100_000),
                account("usd", currency = "USD", balanceUnknown = true),
                account("depot", kind = AccountKind.Depot, balanceUnknown = true),
                account("tangible", balanceUnknown = true),
            ),
            holdings = listOf(Holding("h", "depot", "ETF", "DE0000000009", 1.0, 50_000, 40_000)),
            assets = listOf(TangibleAsset("a", "Car", 10_000, LocalDate.of(2026, 1, 1), accountId = "tangible")),
        ))
        assertFalse(wealthBreakdown(s).hasUnknownBalances)
    }

    @Test
    fun `unknown depot without holdings marks wealth incomplete`() {
        val s = AppUiState(data = VaultSnapshot(accounts = listOf(
            account("1", balanceCents = 100_000),
            account("depot", kind = AccountKind.Depot, balanceUnknown = true),
        )))
        assertTrue(wealthBreakdown(s).hasUnknownBalances)
    }
}
