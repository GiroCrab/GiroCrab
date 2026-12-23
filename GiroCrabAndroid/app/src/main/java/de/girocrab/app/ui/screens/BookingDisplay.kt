package de.girocrab.app.ui.screens

import de.girocrab.app.model.Booking
import de.girocrab.app.model.MerchantTally
import java.time.LocalDate
import java.time.format.DateTimeFormatter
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
private val REFERENCE_MARKERS = listOf("EREF+", "MREF+", "CRED+", "KREF+", "COAM+", "OAMT+")

/**
 * Der Kern kann aus einer reinen Referenz einen Händlernamen ableiten; das ist keiner (#3581 review).
 * Referenz-EC-Namen bestehen nur aus `EC` und Ziffernblöcken (`EC 60161381 4711`). Ein echter
 * Händlername wie `EC 123 Bistro` enthält Buchstaben und bleibt deshalb erhalten.
 */
private val EC_REFERENCE = Regex("^EC\\s+\\d+(?:\\s+\\d+)*$")

private fun isReferenceDerived(name: String): Boolean {
    val upper = name.trim().uppercase(Locale.ROOT)
    return REFERENCE_MARKERS.any(upper::contains) || EC_REFERENCE.matches(upper)
}

fun bookingListTitle(booking: Booking): String {
    val merchant = booking.merchantName
    return if (merchant.isBlank() || isReferenceDerived(merchant)) booking.bookingText else merchant
}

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

// ---- 4.8a: Händler-Historie (iOS `MerchantHistoryCard.statsRows`) ----

private val HistoryDate: DateTimeFormatter =
    DateTimeFormatter.ofPattern("d. MMMM yyyy", Locale.GERMANY)

/** Datum der Händler-Historie im langen deutschen Format; ein unlesbares Datum bleibt stehen. */
fun merchantHistoryDate(iso: String): String =
    runCatching { LocalDate.parse(iso).format(HistoryDate) }.getOrDefault(iso)

/** Zeitraum der Händler-Historie: „Seit … · zuletzt …“ wie in iOS; leer heißt „–“. */
fun merchantHistoryPeriod(stats: MerchantTally): String {
    val first = stats.firstDate.takeIf { it.isNotBlank() }?.let(::merchantHistoryDate)
    val last = stats.lastDate.takeIf { it.isNotBlank() }?.let(::merchantHistoryDate)
    return when {
        first != null && last != null -> "Seit $first · zuletzt $last"
        first != null -> "Seit $first"
        last != null -> "Zuletzt $last"
        else -> "–"
    }
}
