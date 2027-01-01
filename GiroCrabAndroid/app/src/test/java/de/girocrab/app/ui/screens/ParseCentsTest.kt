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
    fun balanceParserAcceptsZeroAndNegativeCents() {
        assertEquals(0L, parseBalanceCents("0"))
        assertEquals(0L, parseBalanceCents("0,00"))
        assertEquals(-1250L, parseBalanceCents("-12,50"))
        assertEquals(-125000L, parseBalanceCents("-1.250,00"))
        assertEquals(-1234500L, parseBalanceCents("-12.345"))
        assertEquals(1250L, parseBalanceCents("12,50"))
        assertNull(parseBalanceCents(""))
        assertNull(parseBalanceCents("abc"))
    }

    @Test
    fun bookingFilterAmountsParseGroupedGermanAndEnglishValues() {
        // parseFilterAmountCents (Umsatzfilter) liest über parseBalanceCents; ohne die
        // Kern-Regeln scheiterte "1.234.567" und "1,234.56" bedeutete das Falsche.
        assertEquals(123456700L, parseFilterAmountCents("1.234.567"))
        assertEquals(123456700L, parseFilterAmountCents("1.234.567,00"))
        assertEquals(123456L, parseFilterAmountCents("1,234.56"))
        // Der Filter ist nicht-negativ: negative Salden-Eingaben bleiben unzulässig, 0 gilt.
        assertEquals(0L, parseFilterAmountCents("0,00"))
        assertNull(parseFilterAmountCents("-12,50"))
        assertNull(parseFilterAmountCents(""))
    }

    @Test
    fun oversizedAmountsAndExponentsReturnNullInsteadOfWrappingOrThrowing() {
        // `BigDecimal.toLong()` wrapped this to 1 cent and passed the SEPA maximum check.
        assertNull(parseCents("184467440737095516,17"))
        assertNull(parseCents("184467440737095516.17"))
        assertNull(parseCents("92233720368547758.08"))
        assertEquals(Long.MAX_VALUE, parseCents("92233720368547758.07"))
        // `movePointRight(2)` threw ArithmeticException while the sheet's getter rendered.
        assertNull(parseCents("1e2147483647"))
        assertNull(parseCents("1e2"))
    }

    @Test
    fun epcFallbackKeepsDotDecimalAmount() {
        // Public example IBAN, no real account data.
        val payload = listOf("BCD", "002", "1", "SCT", "", "Beispiel GmbH", "DE89370400440532013000", "EUR12.50").joinToString("\n")
        assertEquals(1250L, parseEpcQr(payload)?.amountCents)
    }

    @Test
    fun openingBalanceDraftFormatsExactCentsWithoutDoubleLoss() {
        // Oberhalb von 2^53 Cent verliert `cents / 100.0` einzelne Cent.
        val exact = listOf(
            0L to "0,00",
            -1250L to "-12,50",
            1250L to "12,50",
            -9007199254740993L to "-90071992547409,93",
            9007199254740993L to "90071992547409,93",
            Long.MIN_VALUE to "-92233720368547758,08",
        )
        exact.forEach { (cents, text) ->
            assertEquals(text, centsInput(cents))
            assertEquals(cents, parseBalanceCents(centsInput(cents)))
        }
    }
}
