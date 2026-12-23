package de.girocrab.app.ui.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** #1937: the transfer amount field reads "12.50" and "12,50" alike. */
class ParseCentsTest {
    @Test
    fun dotAndCommaDecimalGiveSameCents() {
        assertEquals(1250L, parseCents("12.50"))
        assertEquals(1250L, parseCents("12,50"))
        assertEquals(1250L, parseCents(" 12.5 "))
        assertEquals(25L, parseCents("0.25"))
    }

    @Test
    fun germanAndEnglishGroupingStayValid() {
        assertEquals(125000L, parseCents("1.250,00"))
        assertEquals(125000L, parseCents("1,250.00"))
        assertEquals(125000L, parseCents("1.250"))
        assertEquals(123456700L, parseCents("1.234.567"))
        assertEquals(123456789L, parseCents("1.234.567,89"))
    }

    @Test
    fun leadingPlusPreservesGrouping() {
        assertEquals(125000L, parseCents("+1.250"))
        assertEquals(125000L, parseCents("+1.250,00"))
    }

    @Test
    fun loneCommaFollowsCoreGuess() {
        // Like the core's `parse_cents`: three digits after 1–3 digits without a leading zero are grouping.
        assertEquals(125000L, parseCents("1,250"))
        assertEquals(1234500L, parseCents("12,345"))
        // Otherwise the lone comma is the decimal separator.
        assertEquals(125L, parseCents("1,25"))
        assertEquals(50L, parseCents("0,500"))
        assertEquals(125000L, parseCents("1250,00"))
    }

    @Test
    fun malformedOrNonPositiveIsRejected() {
        assertNull(parseCents("1.23.4"))
        assertNull(parseCents("1234.567,89"))
        assertNull(parseCents("1,2,3.45,6"))
        assertNull(parseCents("abc"))
        assertNull(parseCents("0"))
        assertNull(parseCents("-12.50"))
        assertNull(parseCents("-1.250"))
        assertNull(parseCents("++12.50"))
        assertNull(parseCents("+-12.50"))
    }

    @Test
    fun signedParsingPreservesSeparatorsAndAllowsZeroAndNegative() {
        assertEquals(1250L, parseSignedCents("12.50"))
        assertEquals(1250L, parseSignedCents("12,50"))
        assertEquals(125000L, parseSignedCents("1.250,00"))
        assertEquals(125000L, parseSignedCents("-1.250,00"))
        assertEquals(-1250L, parseSignedCents("-12.50"))
        assertEquals(-1250L, parseSignedCents("-12,50"))
        assertEquals(0L, parseSignedCents("0"))
        assertEquals(0L, parseSignedCents("0,00"))
        assertNull(parseSignedCents("--12,50"))
        assertNull(parseSignedCents("+-12,50"))
        assertNull(parseSignedCents("-+12,50"))
        assertNull(parseSignedCents("++12,50"))
    }

    @Test
    fun epcFallbackKeepsDotDecimalAmount() {
        // Public example IBAN, no real account data.
        val payload = listOf("BCD", "002", "1", "SCT", "", "Beispiel GmbH", "DE89370400440532013000", "EUR12.50").joinToString("\n")
        assertEquals(1250L, parseEpcQr(payload)?.amountCents)
    }
}
