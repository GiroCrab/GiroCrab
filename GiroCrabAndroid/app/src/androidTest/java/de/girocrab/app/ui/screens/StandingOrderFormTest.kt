package de.girocrab.app.ui.screens

import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.ConnectorKind
import de.girocrab.app.model.VaultSnapshot
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Pure pieces of the standing-order form, testable without Compose. */
class StandingOrderFormTest {

    private fun account(
        id: String,
        connector: ConnectorKind? = ConnectorKind.FinTS,
        iban: String? = "DE89370400440532013000",
        archived: Boolean = false,
    ) = Account(
        id = id,
        groupId = "g1",
        bankName = "Musterbank",
        name = "Konto $id",
        iban = iban,
        kind = AccountKind.Giro,
        balanceCents = 0,
        connector = connector,
        archived = archived,
    )

    @Test
    fun standingOrderAccountsKeepsOnlyActiveFinTsAccountsWithIban() {
        val state = AppUiState(
            data = VaultSnapshot(
                accounts = listOf(
                    account("1"),
                    account("2", connector = ConnectorKind.PayPal),
                    account("3", iban = null),
                    account("4", archived = true),
                    account("5", connector = null),
                ),
            ),
        )

        assertEquals(listOf("1"), standingOrderAccounts(state).map { it.id })
    }

    @Test
    fun execDayFollowsFirstDateAndRhythm() {
        // Monthly: day of month; a 31st keeps the core's "last day of month" meaning.
        assertEquals(31, execDayFor(LocalDate.of(2026, 1, 31), "M"))
        assertEquals(15, execDayFor(LocalDate.of(2027, 2, 15), "M"))
        // Weekly: Monday = 1 ... Sunday = 7, as the core's `first_date_fits` expects.
        assertEquals(1, execDayFor(LocalDate.of(2026, 12, 21), "W"))
        assertEquals(7, execDayFor(LocalDate.of(2026, 12, 27), "W"))
    }

    @Test
    fun everyDerivedExecutionDayFitsItsFirstDate() {
        val start = LocalDate.of(2026, 12, 1)
        for (i in 0..60) {
            val date = start.plusDays(i.toLong())
            for (unit in listOf("M", "W")) {
                val day = execDayFor(date, unit)
                val fits = if (unit == "W") {
                    date.dayOfWeek.value == day
                } else {
                    day >= 1 && day <= 31 &&
                        (date.dayOfMonth == day || (day >= 31 && date.dayOfMonth == date.lengthOfMonth()))
                }
                assertTrue("$date $unit -> $day must fit", fits)
            }
        }
    }
}
