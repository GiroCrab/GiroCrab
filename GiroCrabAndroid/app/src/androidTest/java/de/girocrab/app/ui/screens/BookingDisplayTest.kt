package de.girocrab.app.ui.screens

import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.Booking
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * iOS ist der Referenzclient: Titel = Händlername, sonst Buchungstext; zweite Zeile =
 * bereinigter Zweck ohne Wiederholung; Detailtitel mit „Buchung“ als letzter Fassung.
 * Eine Referenz wird nie zum Namen gemacht.
 */
@RunWith(AndroidJUnit4::class)
class BookingDisplayTest {

    private fun booking(
        counterparty: String = "",
        purpose: String = "",
        cleanPurpose: String = "",
        merchantName: String = "",
        bookingText: String = "",
        paymentMethod: String = "",
    ) = Booking(
        id = "b1",
        accountId = "a1",
        bookingDate = LocalDate.parse("2026-12-18"),
        amountCents = -5_950,
        counterparty = counterparty,
        purpose = purpose,
        cleanPurpose = cleanPurpose,
        merchantName = merchantName,
        bookingText = bookingText,
        paymentMethod = paymentMethod,
    )

    @Test
    fun aRecognisedMerchantNamesTheRow() {
        val b = booking(merchantName = "REWE Markt", bookingText = "Kartenzahlung")
        assertEquals("REWE Markt", bookingListTitle(b))
    }

    @Test
    fun bookingTextIsTheFallbackWhenNoMerchantWasRecognised() {
        val b = booking(merchantName = "", bookingText = "EC 60161381 4711")
        assertEquals("EC 60161381 4711", bookingListTitle(b))
    }

    @Test
    fun aReferenceOnlyBookingHasNoDashTitle() {
        val b = booking(
            counterparty = "",
            purpose = "EREF+01A28 MREF+M1 CRED+DE98 EC 60161381 4711",
            cleanPurpose = "EC 60161381 4711",
        )
        assertTrue("iOS zeigt keinen Strich als Namen", bookingListTitle(b).isEmpty())
        assertEquals("Buchung", bookingDetailTitle(b))
        assertEquals("?", bookingInitial(b))
    }

    @Test
    fun aReferenceDerivedMerchantNameIsNotShownAsTitle() {
        val b = booking(
            purpose = "EREF+01A28 MREF+M1 CRED+DE98 EC 60161381 4711",
            merchantName = "EREF+01A28 MREF+M1 CRED+DE98",
            bookingText = "EC 60161381 4711",
        )
        assertEquals("EC 60161381 4711", bookingListTitle(b))
        assertEquals("EC 60161381 4711", bookingDetailTitle(b))
    }

    @Test
    fun aLongEcReferenceMerchantNameIsNotATitle() {
        // Der Kern leitet aus einer reinen Referenz auch laengere EC-Namen ab; Prefix genuegt.
        val b = booking(merchantName = "EC 60161381 4711", bookingText = "")
        assertTrue("lange EC-Referenz bleibt Referenz", bookingListTitle(b).isEmpty())
        assertEquals("Buchung", bookingDetailTitle(b))
        assertEquals("?", bookingInitial(b))
    }

    @Test
    fun aRealMerchantStartingWithEcAndDigitKeepsItsName() {
        // Ein eigener Händlername „EC 123 Bistro“ ist keine abgeleitete Referenz.
        val b = booking(merchantName = "EC 123 Bistro", bookingText = "")
        assertEquals("EC 123 Bistro", bookingListTitle(b))
        assertEquals("EC 123 Bistro", bookingDetailTitle(b))
        assertEquals("E", bookingInitial(b))
    }

    @Test
    fun thePurposeLinePrefersTheCleanedText() {
        val b = booking(
            purpose = "EREF+123 MREF+M1 SVWZ+Beitrag November 2026",
            cleanPurpose = "Beitrag November 2026",
            merchantName = "Verein",
        )
        assertEquals("Beitrag November 2026", bookingPurposeLine(b))
    }

    @Test
    fun thePurposeLineFallsBackToTheRawTextWhenCleanIsEmpty() {
        val b = booking(purpose = "  Beitrag\nNovember   2026  ", merchantName = "Verein")
        assertEquals("Beitrag November 2026", bookingPurposeLine(b))
    }

    @Test
    fun thePurposeLineHidesARepeatedTitle() {
        val b = booking(merchantName = "REWE Markt", cleanPurpose = "REWE Markt")
        assertEquals("", bookingPurposeLine(b))
    }

    @Test
    fun thePurposeLineHidesARepeatedCounterpartyIgnoringCaseAndPunctuation() {
        val b = booking(counterparty = "Vattenfall Strom", cleanPurpose = "vattenfall-strom")
        assertEquals("", bookingPurposeLine(b))
    }

    @Test
    fun thePurposeLineHidesARepeatedPaymentMethod() {
        val b = booking(paymentMethod = "Kartenzahlung", cleanPurpose = "Kartenzahlung")
        assertEquals("", bookingPurposeLine(b))
    }

    @Test
    fun theDetailTitleUsesTheSameFallbackAsTheRow() {
        assertEquals("EC 60161381", bookingDetailTitle(booking(bookingText = "EC 60161381")))
        assertEquals("Buchung", bookingDetailTitle(booking()))
    }
}
