package de.girocrab.app.ui.screens

import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.Scope
import de.girocrab.app.model.VaultSnapshot
import org.junit.Assert.assertEquals
import org.junit.Test

class DepotHistoryCurrencyTest {
    private fun account(id: String, groupId: String, kind: AccountKind, currency: String) = Account(
        id = id,
        groupId = groupId,
        bankName = "Bank",
        name = id,
        iban = null,
        kind = kind,
        balanceCents = 0,
        currency = currency,
    )

    @Test
    fun `group with one usd depot and one eur cash account keeps usd`() {
        val d = VaultSnapshot(accounts = listOf(
            account("1", "g", AccountKind.Depot, "USD"),
            account("2", "g", AccountKind.Giro, "EUR"),
        ))
        assertEquals("USD", depotHistoryCurrency(d, Scope.Group("g")))
        assertEquals("USD", depotHistoryCurrency(d, Scope.OneAccount("1")))
        assertEquals("EUR", depotHistoryCurrency(d, Scope.All))
    }

    @Test
    fun `group with two depots falls back to eur`() {
        val d = VaultSnapshot(accounts = listOf(
            account("1", "g", AccountKind.Depot, "USD"),
            account("2", "g", AccountKind.Depot, "CHF"),
            account("3", "g", AccountKind.Giro, "EUR"),
        ))
        assertEquals("EUR", depotHistoryCurrency(d, Scope.Group("g")))
    }

    @Test
    fun `group with only a non depot account falls back to eur`() {
        val d = VaultSnapshot(accounts = listOf(account("2", "g", AccountKind.Giro, "USD")))
        assertEquals("EUR", depotHistoryCurrency(d, Scope.Group("g")))
    }
}
