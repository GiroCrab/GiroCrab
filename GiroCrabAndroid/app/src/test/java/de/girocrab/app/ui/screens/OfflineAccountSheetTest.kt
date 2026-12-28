package de.girocrab.app.ui.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class OfflineAccountSheetTest {

    @Test
    fun parsesGermanAndEnglishGroupedAmounts() {
        assertEquals(0L, parseSignedAmountCents(""))
        assertEquals(0L, parseSignedAmountCents("   "))
        assertEquals(0L, parseSignedAmountCents("0,00"))
        assertEquals(12550L, parseSignedAmountCents("125,50"))
        assertEquals(1250L, parseSignedAmountCents("12,5"))
        assertEquals(-5000L, parseSignedAmountCents("-50,00"))
        assertEquals(-1250L, parseSignedAmountCents("-12,50"))
        assertEquals(-1250L, parseSignedAmountCents("−12,50"))
        assertEquals(123456L, parseSignedAmountCents("1.234,56"))
        assertEquals(123456L, parseSignedAmountCents("1.234,56 €"))
        assertEquals(123456L, parseSignedAmountCents("€ 1.234,56"))
        assertEquals(123456L, parseSignedAmountCents("1,234.56"))
        assertEquals(-123456L, parseSignedAmountCents("-1,234.56"))
        assertEquals(1234L, parseSignedAmountCents("12.34"))
        assertEquals(-99L, parseSignedAmountCents("-0.99"))
        assertEquals(123400L, parseSignedAmountCents("1.234"))
        assertEquals(123456700L, parseSignedAmountCents("1.234.567"))
        assertEquals(123456700L, parseSignedAmountCents("1,234,567"))
        assertEquals(123456789L, parseSignedAmountCents("1.234.567,89"))
        assertEquals(9999999999999999L, parseSignedAmountCents("99999999999999.99"))
    }

    @Test
    fun rejectsAmbiguousMalformedAndOverflowAmounts() {
        assertNull(parseSignedAmountCents("abc"))
        assertNull(parseSignedAmountCents("12€34"))
        assertNull(parseSignedAmountCents("€12,34€"))
        assertNull(parseSignedAmountCents("12 34"))
        assertNull(parseSignedAmountCents("12,34,56"))
        assertNull(parseSignedAmountCents("1.23,45"))
        assertNull(parseSignedAmountCents("1,23.45"))
        assertNull(parseSignedAmountCents("0.123"))
        assertNull(parseSignedAmountCents("1234.567"))
        assertNull(parseSignedAmountCents("1.234,567"))
        assertNull(parseSignedAmountCents("100000000000000000000"))
        assertNull(parseSignedAmountCents("-"))
        assertNull(parseSignedAmountCents("€"))
    }

    @Test
    fun resolvesSignedOpeningBalanceWithExplicitSignToggle() {
        assertEquals(5000L, resolveSignedOpeningCents("50,00", negative = false))
        assertEquals(-5000L, resolveSignedOpeningCents("50,00", negative = true))
        assertEquals(-5000L, resolveSignedOpeningCents("-50,00", negative = false))
        assertEquals(-5000L, resolveSignedOpeningCents("-50,00", negative = true))
        assertEquals(0L, resolveSignedOpeningCents("0,00", negative = true))
        assertEquals(0L, resolveSignedOpeningCents("", negative = true))
        assertNull(resolveSignedOpeningCents("12€34", negative = true))
    }

    @Test
    fun stripsSignAcrossAcceptedCurrencyArrangementsWithoutParsing() {
        assertEquals("€ 50,00", stripLeadingAmountSign("€ -50,00", '-', '\u2212'))
        assertEquals("€ 50,00", stripLeadingAmountSign("€ −50,00", '-', '\u2212'))
        assertEquals("€ 50,00", stripLeadingAmountSign("€ - 50,00", '-', '\u2212'))
        assertEquals("€ 50,00", stripLeadingAmountSign("€ +50,00", '+'))
        assertEquals("50,00 €", stripLeadingAmountSign("-50,00 €", '-', '\u2212'))
        assertEquals("€50,00", stripLeadingAmountSign("-€50,00", '-', '\u2212'))
        assertNull(parseSignedAmountCents(stripLeadingAmountSign("€ -100000000000000000000", '-', '\u2212')))
    }

    @Test
    fun validatesIosCurrenciesAndCustomIsoCode() {
        assertEquals(
            listOf("EUR", "USD", "CHF", "GBP", "SEK", "DKK", "NOK", "PLN", "CZK"),
            OfflineCurrencies,
        )
        assertEquals("EUR", resolveOfflineCurrency("EUR", ""))
        assertEquals("JPY", resolveOfflineCurrency(OFFLINE_CURRENCY_OTHER, "jpy"))
        assertEquals("CAD", resolveOfflineCurrency(OFFLINE_CURRENCY_OTHER, " cad "))
        assertNull(resolveOfflineCurrency(OFFLINE_CURRENCY_OTHER, ""))
        assertNull(resolveOfflineCurrency(OFFLINE_CURRENCY_OTHER, "EU"))
        assertNull(resolveOfflineCurrency(OFFLINE_CURRENCY_OTHER, "EURO"))
        assertNull(resolveOfflineCurrency(OFFLINE_CURRENCY_OTHER, "123"))
        assertNull(resolveOfflineCurrency(OFFLINE_CURRENCY_OTHER, "ÄÖÜ"))
    }

    @Test
    fun alignsKindsWithIosOfflineAccountOptions() {
        assertEquals(
            listOf(
                OfflineAccountKindOption.Cash,
                OfflineAccountKindOption.Savings,
                OfflineAccountKindOption.TimeDeposit,
                OfflineAccountKindOption.Loan,
            ),
            OfflineAccountKindOption.entries,
        )
    }

    @Test
    fun buildsSubmissionForNegativeOpeningBalanceAndLoanAndBlocksPrivacyMode() {
        val negativeCash = buildOfflineAccountSubmission(
            masked = false,
            saving = false,
            name = "  Kasse ",
            kind = OfflineAccountKindOption.Cash,
            currencySelection = "EUR",
            customCurrency = "",
            openingText = "50,00",
            openingNegative = true,
            loanOriginalText = "",
            loanRemainingText = "",
            note = "  Start ",
        )
        assertNotNull(negativeCash)
        assertEquals("Kasse", negativeCash!!.name)
        assertEquals(-5000L, negativeCash.openingCents)
        assertNull(negativeCash.loanOriginalCents)
        assertEquals("Start", negativeCash.note)

        val loan = buildOfflineAccountSubmission(
            masked = false,
            saving = false,
            name = "Autokredit",
            kind = OfflineAccountKindOption.Loan,
            currencySelection = OFFLINE_CURRENCY_OTHER,
            customCurrency = "jpy",
            openingText = "",
            openingNegative = false,
            loanOriginalText = "10.000,00",
            loanRemainingText = "4.500,00",
            note = "",
        )
        assertNotNull(loan)
        assertEquals("JPY", loan!!.currency)
        assertEquals(1_000_000L, loan.loanOriginalCents)
        assertEquals(450_000L, loan.openingCents)

        // Loan rejects zero original principal or negative remaining debt
        assertNull(
            buildOfflineAccountSubmission(
                masked = false,
                saving = false,
                name = "Kredit",
                kind = OfflineAccountKindOption.Loan,
                currencySelection = "EUR",
                customCurrency = "",
                openingText = "",
                openingNegative = false,
                loanOriginalText = "0,00",
                loanRemainingText = "100,00",
                note = "",
            ),
        )
        assertNull(
            buildOfflineAccountSubmission(
                masked = false,
                saving = false,
                name = "Kredit",
                kind = OfflineAccountKindOption.Loan,
                currencySelection = "EUR",
                customCurrency = "",
                openingText = "",
                openingNegative = false,
                loanOriginalText = "100,00",
                loanRemainingText = "-1,00",
                note = "",
            ),
        )

        // Privacy mode blocks submission
        assertNull(
            buildOfflineAccountSubmission(
                masked = true,
                saving = false,
                name = "Kasse",
                kind = OfflineAccountKindOption.Cash,
                currencySelection = "EUR",
                customCurrency = "",
                openingText = "10,00",
                openingNegative = false,
                loanOriginalText = "",
                loanRemainingText = "",
                note = "",
            ),
        )
    }
}
