package de.girocrab.app.ui.screens

import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.Booking
import de.girocrab.app.model.KnownRecipient
import de.girocrab.app.model.VaultSnapshot
import de.girocrab.app.model.VaultState
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * #2401: the transfer form takes its suggestions from the core's own list — bookings and standing
 * orders, ordered and filtered there. The app must not compute a second list next to it; only the
 * demo, which has no own vault, keeps building one from the demo data.
 */
class RecipientSuggestionsTest {

    private fun outgoing(name: String, iban: String) = Booking(
        id = "b1",
        accountId = "a1",
        bookingDate = LocalDate.of(2026, 12, 1),
        amountCents = -1_000,
        counterparty = name,
        purpose = "Miete",
        counterpartyIban = iban,
    )

    @Test
    fun theOwnVaultShowsTheCoreListAndNotTheBookings() {
        val state = AppUiState(
            vaultState = VaultState.Own,
            // Der Kern kennt einen Dauerauftrag, den die Buchungen der Momentaufnahme nicht hergeben:
            // stünde der Vermieter unten in der Liste, wäre sie in der App gerechnet worden.
            knownRecipients = listOf(KnownRecipient("Stadtwerke Spandau", "DE44500105175407324931")),
            data = VaultSnapshot(bookings = listOf(outgoing("Vermieter", "DE89370400440532013000"))),
        )

        assertEquals(listOf("Stadtwerke Spandau"), knownRecipients(state).map { it.name })
    }

    @Test
    fun theDemoStillBuildsItsSuggestionsFromTheDemoData() {
        val state = AppUiState(
            vaultState = VaultState.Demo,
            data = VaultSnapshot(bookings = listOf(outgoing("Vermieter", "DE89370400440532013000"))),
        )

        assertEquals(listOf("Vermieter"), knownRecipients(state).map { it.name })
    }
}
