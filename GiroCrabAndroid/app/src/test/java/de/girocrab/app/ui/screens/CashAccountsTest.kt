package de.girocrab.app.ui.screens

import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import org.junit.Assert.assertEquals
import org.junit.Test

class CashAccountsTest {
    private fun account(id: String, kind: AccountKind = AccountKind.Giro, hidden: Boolean = false, archived: Boolean = false) =
        Account(id = id, groupId = "g", bankName = "Testbank", name = id, iban = "", kind = kind, balanceCents = 100, hidden = hidden, archived = archived)

    @Test
    fun `the cash page leaves out hidden and archived accounts`() {
        val accounts = listOf(
            account("giro"), account("hidden", hidden = true), account("archived", archived = true),
            account("savings", AccountKind.Savings), account("depot", AccountKind.Depot),
        )
        assertEquals(listOf("giro", "savings"), cashAccounts(accounts).map { it.id })
    }
}
