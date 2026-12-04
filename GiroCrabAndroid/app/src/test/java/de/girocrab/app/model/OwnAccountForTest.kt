package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * #2211: the detail sheet names the target account from the counterparty IBAN, and the demo
 * transfer takes its cause from the same comparison. Both must read a stored IBAN with spaces as
 * the same account as the form's whitespace-free one.
 */
class OwnAccountForTest {

    private fun account(id: String, iban: String?) = Account(
        id = id,
        groupId = "g",
        bankName = "Bank",
        name = "Konto $id",
        iban = iban,
        kind = AccountKind.Giro,
        balanceCents = 0,
    )

    @Test
    fun spacesInTheStoredIbanDoNotHideTheAccount() {
        val accounts = listOf(account("a1", "DE89 3704 0044 0532 0130 00"))

        assertEquals("a1", ownAccountFor("DE89370400440532013000", accounts)?.id)
        assertEquals("a1", ownAccountFor("DE89 3704 0044 0532 0130 00", accounts)?.id)
    }

    @Test
    fun theBookingsOwnAccountIsNeverItsTarget() {
        val accounts = listOf(account("a1", "DE89370400440532013000"))

        assertNull(ownAccountFor("DE89370400440532013000", accounts, excludeAccountId = "a1"))
    }

    @Test
    fun unknownOrBlankIbansMatchNothing() {
        val accounts = listOf(account("a1", "DE89370400440532013000"), account("a2", null))

        assertNull(ownAccountFor("DE02120300000000202051", accounts))
        assertNull(ownAccountFor("  ", accounts))
        assertNull(ownAccountFor("", accounts))
    }
}
