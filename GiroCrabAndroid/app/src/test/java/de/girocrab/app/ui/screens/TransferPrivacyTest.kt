package de.girocrab.app.ui.screens

import java.time.LocalDate
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The single-transfer sheet must refuse composition and submission in privacy mode. */
class TransferPrivacyTest {
    private val tomorrow = LocalDate.of(2026, 12, 26)

    @Test
    fun completeDraftCanBeSentOutsidePrivacyMode() {
        assertTrue(
            canSendTransfer(
                masked = false, accountValid = true, recipient = "Beispiel GmbH",
                ibanOk = true, cents = 1250L, instant = false, date = null,
            ),
        )
    }

    @Test
    fun privacyModeRefusesEvenACompleteDraft() {
        assertFalse(
            canSendTransfer(
                masked = true, accountValid = true, recipient = "Beispiel GmbH",
                ibanOk = true, cents = 1250L, instant = false, date = null,
            ),
        )
    }

    @Test
    fun incompleteOrConflictingDraftsRemainRefused() {
        assertFalse(
            canSendTransfer(
                masked = false, accountValid = false, recipient = "Beispiel GmbH",
                ibanOk = true, cents = 1250L, instant = false, date = null,
            ),
        )
        assertFalse(
            canSendTransfer(
                masked = false, accountValid = true, recipient = " ",
                ibanOk = true, cents = 1250L, instant = false, date = null,
            ),
        )
        assertFalse(
            canSendTransfer(
                masked = false, accountValid = true, recipient = "Beispiel GmbH",
                ibanOk = false, cents = 1250L, instant = false, date = null,
            ),
        )
        assertFalse(
            canSendTransfer(
                masked = false, accountValid = true, recipient = "Beispiel GmbH",
                ibanOk = true, cents = null, instant = false, date = null,
            ),
        )
        assertFalse(
            canSendTransfer(
                masked = false, accountValid = true, recipient = "Beispiel GmbH",
                ibanOk = true, cents = 1250L, instant = true, date = tomorrow,
            ),
        )
    }
}
