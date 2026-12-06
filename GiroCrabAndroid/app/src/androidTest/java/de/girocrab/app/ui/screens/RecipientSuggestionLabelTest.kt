package de.girocrab.app.ui.screens

import de.girocrab.app.model.KnownRecipient
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

/**
 * #2499: the suggestion list under the recipient field lists past payees. Privacy mode must hide
 * their names and IBANs there like in the booking list and the standing orders.
 */
class RecipientSuggestionLabelTest {

    private val known = KnownRecipient("Testfirma GmbH", "DE89 3704 0044 0532 0130 00")

    @Test
    fun showsNameAndGroupedIbanOutsidePrivacyMode() {
        assertEquals("Testfirma GmbH · DE89 3704 0044 0532 0130 00", recipientSuggestionLabel(known, masked = false))
    }

    @Test
    fun privacyModeHidesNameAndIban() {
        val label = recipientSuggestionLabel(known, masked = true)
        assertFalse(label, label.contains("Testfirma"))
        assertFalse(label, label.contains("DE89"))
        assertFalse(label, label.filter { !it.isWhitespace() }.contains("37040044"))
        assertEquals("•••••• · •••• •••• 3000", label)
    }

    @Test
    fun privacyModeKeepsOnlyLastFourOfAnUnspacedIban() {
        val label = recipientSuggestionLabel(KnownRecipient("Jemand", "DE02120300000000202051"), masked = true)
        assertEquals("•••••• · •••• •••• 2051", label)
    }
}
