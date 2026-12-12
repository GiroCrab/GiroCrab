package de.girocrab.app.ui.screens

import de.girocrab.app.model.KnownRecipient
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * #2401: a hit in the user's own history is not a check by the bank. The banner has to say where
 * the statement comes from, must never read like a confirmation from the bank, and says nothing at
 * all while the form is still incomplete.
 */
class RecipientCheckTest {

    private val iban = "DE89370400440532013000"
    private val known = listOf(KnownRecipient("Testfirma GmbH", "DE89 3704 0044 0532 0130 00"))

    @Test
    fun aHistoryHitNamesItsSourceAndNeverTheBank() {
        val check = localRecipientCheck("Testfirma GmbH", iban, known)
        assertNotNull("a known IBAN gives a statement", check)

        assertEquals(CheckSource.LocalHistory, check!!.source)
        assertEquals(CheckResult.Match, check.result)
        val text = recipientCheckText(check)
        assertTrue(text, text.startsWith("Bekannter Empfänger aus deinem Verlauf"))
        assertFalse("no bank wording for a local hit", text.contains("Empfängerprüfung"))
        assertFalse("no confirmation wording", text.contains("stimmt überein"))
        assertTrue("the bank still checks at release", text.contains("Freigabe"))
    }

    @Test
    fun aCloseNameKeepsTheHistoryLabel() {
        val check = localRecipientCheck("Testfirma", iban, known)

        assertEquals(CheckSource.LocalHistory, check?.source)
        assertEquals(CheckResult.CloseMatch, check?.result)
        assertFalse(recipientCheckText(check!!).contains("Empfängerprüfung"))
    }

    @Test
    fun aDifferentNameAtAKnownIbanIsWarnedAbout() {
        val check = localRecipientCheck("Jemand anders", iban, known)

        assertEquals(CheckSource.LocalHistory, check?.source)
        assertEquals(CheckResult.NoMatch, check?.result)
        val text = recipientCheckText(check!!)
        assertTrue(text, text.contains("unter einem anderen Namen"))
        assertFalse(text.contains("Empfängerprüfung"))
    }

    /** The history stores what the bank sent; the form may write the IBAN in lower case. */
    @Test
    fun theIbanComparisonIgnoresCaseAndSpaces() {
        val check = localRecipientCheck("Testfirma GmbH", "de89 3704 0044 0532 0130 00", known)

        assertEquals(CheckSource.LocalHistory, check?.source)
        assertEquals(CheckResult.Match, check?.result)
    }

    @Test
    fun withoutAHistoryHitOnlyTheBankNoticeRemains() {
        val check = localRecipientCheck("Unbekannt", "DE02120300000000202051", known)

        assertEquals(CheckSource.None, check?.source)
        assertEquals(CheckResult.Unavailable, check?.result)
        val text = recipientCheckText(check!!)
        assertTrue(text, text.contains("erst bei der Freigabe"))
        assertFalse("no local claim without a hit", text.contains("Verlauf"))
    }

    @Test
    fun anEmptyOrInvalidFormSaysNothingAtAll() {
        assertNull(localRecipientCheck("", iban, known))
        assertNull(localRecipientCheck("Testfirma GmbH", "", known))
        assertNull(localRecipientCheck("Testfirma GmbH", "DE00", known))
    }
}
