package de.girocrab.app.ui.screens

import de.girocrab.app.model.Booking
import java.util.Locale

/**
 * Anzeigeregeln aus dem Referenzclient (iOS) — unverändert, damit eine Buchung auf Android
 * denselben Namen und dieselbe zweite Zeile zeigt wie auf dem iPhone.
 *
 * - `BookingListView.swift`: `merchant.name.isEmpty ? booking.bookingText : merchant.name`
 * - `ListPurpose.text` / `BookingDensity.purpose`: `cleanPurpose` bevorzugen, Whitespace
 *   normalisieren, Wiederholungen von Titel/Gegenpartei/Zahlungsart/Buchungstext ausblenden.
 * - `RootView.swift`: iPhone-Detailtitel mit „Buchung“ als letzter Fassung.
 *
 * Eine Referenz (EREF/MREF/CRED/EC…) wird bewusst **nicht** zum Namen gemacht.
 */

/** Der Titel, den iOS in der Buchungszeile zeigt. */
fun bookingListTitle(booking: Booking): String =
    if (booking.merchantName.isEmpty()) booking.bookingText else booking.merchantName

/** Der Titel des Detailblatts auf dem Telefon (iOS `bookingSheetTitle`). */
fun bookingDetailTitle(booking: Booking): String =
    bookingListTitle(booking).ifEmpty { "Buchung" }

/** Der Initialbuchstabe im Detailkopf, aus demselben Namen wie der Titel. */
fun bookingInitial(booking: Booking): String =
    bookingListTitle(booking).trim().take(1).uppercase(Locale.ROOT).ifEmpty { "?" }

/** Die zweite Zeile der Buchungszeile, oder leer wenn sie den Titel nur wiederholt. */
fun bookingPurposeLine(booking: Booking): String {
    val raw = if (booking.cleanPurpose.isEmpty()) booking.purpose else booking.cleanPurpose
    val line = raw.split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
    val key = normalized(line)
    if (key.isEmpty()) return ""
    for (shown in listOf(bookingListTitle(booking), booking.counterparty, booking.paymentMethod, booking.bookingText)) {
        val other = normalized(shown)
        if (other.isNotEmpty() && key in other) return ""
    }
    return line
}

private fun normalized(value: String): String =
    value.lowercase(Locale.ROOT).filter { it.isLetterOrDigit() }
