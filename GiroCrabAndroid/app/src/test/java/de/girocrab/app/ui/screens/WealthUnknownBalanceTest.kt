package de.girocrab.app.ui.screens

import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.Holding
import de.girocrab.app.model.Scope
import de.girocrab.app.model.TangibleAsset
import de.girocrab.app.model.VaultSnapshot
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class WealthUnknownBalanceTest {
    private fun account(id: String, kind: AccountKind = AccountKind.Giro, currency: String = "EUR", balanceCents: Long = 0, balanceUnknown: Boolean = false, archived: Boolean = false) = Account(
        id = id,
        groupId = "g",
        bankName = "Bank",
        name = id,
        iban = null,
        kind = kind,
        balanceCents = balanceCents,
        currency = currency,
        balanceUnknown = balanceUnknown,
        archived = archived,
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

    @Test
    fun `reported zero is known while an undated zero placeholder marks sums incomplete`() {
        val knownZero = account("zero", balanceCents = 0, balanceUnknown = false)
        val s = AppUiState(data = VaultSnapshot(accounts = listOf(knownZero)))
        assertFalse(wealthBreakdown(s).hasUnknownBalances)
        assertFalse(groupBalanceUnknown(listOf(knownZero)))

        val unknownZero = account("unknown", balanceCents = 0, balanceUnknown = true)
        assertTrue(wealthBreakdown(AppUiState(data = VaultSnapshot(accounts = listOf(unknownZero)))).hasUnknownBalances)
        assertTrue(groupBalanceUnknown(listOf(knownZero, unknownZero)))
        assertEquals(0L, groupBalanceCents(listOf(knownZero, unknownZero)))
    }

    @Test
    fun `booking header has no amount while a shown balance is unknown`() {
        val accounts = listOf(
            account("1", balanceCents = 100_000),
            account("savings", kind = AccountKind.Savings, balanceUnknown = true),
        )
        fun unknown(scope: Scope, liquidOnly: Boolean = false) =
            headerBalanceUnknown(headerBalanceAccounts(AppUiState(data = VaultSnapshot(accounts = accounts), scope = scope), liquidOnly))
        assertTrue(unknown(Scope.OneAccount("savings")))
        assertFalse(unknown(Scope.OneAccount("1")))
        assertTrue(unknown(Scope.All))
        // „Verfügbar“ zählt nur Girokonten, das Sparkonto gehört nicht dazu
        assertFalse(unknown(Scope.All, liquidOnly = true))
    }

    @Test
    fun `a depot without positions counts next to one with positions`() {
        fun state(unknown: Boolean) = AppUiState(data = VaultSnapshot(
            accounts = listOf(
                account("itemized", kind = AccountKind.Depot, balanceCents = 50_000),
                account("total", kind = AccountKind.Depot, balanceCents = if (unknown) 0 else 30_000, balanceUnknown = unknown),
            ),
            holdings = listOf(Holding("h", "itemized", "ETF", "DE0000000009", 1.0, 50_000, 40_000)),
        ))
        assertEquals(80_000L, wealthBreakdown(state(unknown = false)).depot)
        assertFalse(wealthBreakdown(state(unknown = false)).hasUnknownBalances)
        assertEquals(50_000L, wealthBreakdown(state(unknown = true)).depot)
        assertTrue(wealthBreakdown(state(unknown = true)).hasUnknownAssets)
    }

    @Test
    fun `an unread depot has a value only when every position has one`() {
        val unread = account("depot", kind = AccountKind.Depot, balanceUnknown = true)
        val priced = Holding("h1", "depot", "ETF", "DE0000000009", 1.0, 50_000, 40_000)
        val unpriced = Holding("h2", "depot", "Bond", "DE0000000017", 1.0, 0, 0)
        assertTrue(depotValueUnknown(unread, emptyList()))
        assertTrue(depotValueUnknown(unread, listOf(priced, unpriced)))
        assertFalse(depotValueUnknown(unread, listOf(priced)))
        assertFalse(depotValueUnknown(unread.copy(balanceUnknown = false), listOf(priced, unpriced)))
    }

    @Test
    fun `privacy mode hides an unknown balance like an amount`() {
        for (marker in listOf("—", "— (unvollständig)")) {
            assertEquals(
                balanceText(12_345, "EUR", masked = true, unknown = false, marker = marker),
                balanceText(0, "EUR", masked = true, unknown = true, marker = marker),
            )
            assertEquals(marker, balanceText(0, "EUR", masked = false, unknown = true, marker = marker))
        }
        assertEquals(formatMoney(0, "EUR"), balanceText(0, "EUR", masked = false, unknown = false))
    }

    @Test
    fun `negative holdings stay in the depot sum`() {
        val s = AppUiState(data = VaultSnapshot(
            accounts = listOf(account("depot", kind = AccountKind.Depot, balanceCents = 99_999)),
            holdings = listOf(
                Holding("h1", "depot", "ETF", "DE0000000009", 1.0, 12_254, 0),
                Holding("h2", "depot", "Short", "DE0000000017", 1.0, -1_250, 0),
            ),
        ))
        assertEquals(11_004L, wealthBreakdown(s).depot)
    }

    @Test
    fun `unvalued holding falls back to the reported depot balance`() {
        val s = AppUiState(data = VaultSnapshot(
            accounts = listOf(account("depot", kind = AccountKind.Depot, balanceCents = 50_000)),
            holdings = listOf(Holding("h", "depot", "Bond", "DE0000000017", 1.0, 0, 0)),
        ))
        assertEquals(50_000L, wealthBreakdown(s).depot)
        assertFalse(wealthBreakdown(s).hasUnknownAssets)
    }

    @Test
    fun `asset and liability incompleteness are tracked separately`() {
        val assetUnknown = AppUiState(data = VaultSnapshot(accounts = listOf(
            account("cash", balanceCents = 10_000, balanceUnknown = true),
            account("loan", kind = AccountKind.Loan, balanceCents = -5_000),
        )))
        assertTrue(wealthBreakdown(assetUnknown).hasUnknownAssets)
        assertFalse(wealthBreakdown(assetUnknown).hasUnknownLiabilities)

        val liabilityUnknown = AppUiState(data = VaultSnapshot(accounts = listOf(
            account("cash", balanceCents = 10_000),
            account("loan", kind = AccountKind.Loan, balanceCents = -5_000, balanceUnknown = true),
        )))
        assertFalse(wealthBreakdown(liabilityUnknown).hasUnknownAssets)
        assertTrue(wealthBreakdown(liabilityUnknown).hasUnknownLiabilities)
    }

    @Test
    fun `archived unknown balances do not mark an active group total incomplete`() {
        val active = account("1", balanceCents = 50_000)
        val archivedUnknown = account("old", balanceUnknown = true, archived = true)
        assertFalse(groupBalanceUnknown(listOf(active, archivedUnknown)))
        assertEquals(50_000L, groupBalanceCents(listOf(active, archivedUnknown)))
    }
}
