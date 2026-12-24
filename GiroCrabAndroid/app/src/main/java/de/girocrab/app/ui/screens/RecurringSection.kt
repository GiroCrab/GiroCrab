package de.girocrab.app.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Repeat
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.Booking
import de.girocrab.app.model.RecurrenceInterval
import de.girocrab.app.security.CoreRecurringSeries
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.abs

// ---------------------------------------------------------------------------
// Pure helpers (testable without Compose)
// ---------------------------------------------------------------------------

/** Result of parsing the custom-dates field ("15.03., 15.08." / "03-15, 08-15"). */
data class ParsedCustomDates(
    /** Valid MM-DD keys, deduplicated and sorted, as the core stores them. */
    val valid: List<String>,
    /** Tokens that could not be read; shown next to the field so nothing is dropped silently. */
    val invalid: List<String>,
)

/**
 * Same grammar as the Apple client (`CustomDates.parse`): comma, semicolon or whitespace separates
 * tokens; "15.03." / "15.3" is day.month, "03-15" is month-day. A leap year accepts 29.02.
 */
fun parseCustomDates(text: String): ParsedCustomDates {
    val valid = mutableListOf<String>()
    val invalid = mutableListOf<String>()
    val tokens = text.split(Regex("[,;\\s]+")).filter { it.isNotEmpty() }
    for (raw in tokens) {
        val token = raw.removeSuffix(".")
        val md: Pair<Int, Int>? = if ("-" in token) {
            val parts = token.split("-")
            if (parts.size == 2) {
                val month = parts[0].toIntOrNull()
                val day = parts[1].toIntOrNull()
                if (month != null && day != null) month to day else null
            } else null
        } else {
            val parts = token.split(".")
            if (parts.size == 2) {
                val day = parts[0].toIntOrNull()
                val month = parts[1].toIntOrNull()
                if (month != null && day != null) month to day else null
            } else null
        }
        val dateValid = md?.let { m ->
            runCatching { LocalDate.of(2024, m.first, m.second) }.isSuccess
        } == true
        if (dateValid && md != null) {
            val key = String.format(Locale.ROOT, "%02d-%02d", md.first, md.second)
            if (key !in valid) valid += key
        } else {
            invalid += raw
        }
    }
    return ParsedCustomDates(valid.sorted(), invalid)
}

/** "15.03." for "03-15"; an unreadable key stays as it is. */
fun customDateShort(mmdd: String): String {
    val parts = mmdd.split("-")
    return if (parts.size == 2) "${parts[1]}.${parts[0]}." else mmdd
}

private val CustomDateLong: DateTimeFormatter =
    DateTimeFormatter.ofPattern("d. MMMM", Locale.GERMANY)

/** "15. März" for "03-15"; an unreadable key stays as it is. */
fun customDateLong(mmdd: String): String {
    val parts = mmdd.split("-").mapNotNull { it.toIntOrNull() }
    if (parts.size != 2) return mmdd
    return runCatching { LocalDate.of(2024, parts[0], parts[1]).format(CustomDateLong) }
        .getOrDefault(mmdd)
}

/**
 * The series a booking belongs to, with the Apple client's rule (`AppModel+Recurring.swift`):
 * same `recurrence_key`/`base_key`, and for amount-specific series a similar amount. If several
 * contracts overlap, the core assigns the booking to the closest amount (`recurring.rs`); the
 * same ownership rule applies here so ignoring one contract never hits its sibling.
 */
fun recurringSeriesFor(
    booking: Booking,
    series: List<CoreRecurringSeries>,
): CoreRecurringSeries? {
    if (booking.recurrenceKey.isEmpty()) return null
    return series
        .filter { s ->
            s.baseKey == booking.recurrenceKey &&
                (!s.amountSpecific || abs(booking.amountCents - s.amountCents) * 100 <= abs(s.amountCents) * 15)
        }
        .minByOrNull { s -> abs(booking.amountCents - s.amountCents) }
}

/** "Monatlich" or "Individuell (15.03., 15.08.)", like `RecurringSeries.intervalText` on iOS. */
fun recurringIntervalText(series: CoreRecurringSeries): String {
    val label = RecurrenceInterval.fromCoreName(series.interval)?.label
        ?: series.interval.lowercase(Locale.ROOT).replaceFirstChar { it.uppercase() }
    if (series.interval != RecurrenceInterval.Custom.coreName || series.customDates.isEmpty()) return label
    return "$label (${series.customDates.joinToString(", ") { customDateShort(it) }})"
}

// ---------------------------------------------------------------------------
// UI
// ---------------------------------------------------------------------------

/**
 * 4.5: recurring card in the booking detail sheet (Apple `RecurringCard`). Shows the interval and
 * source of the booking's series, lets the user mark it or change the interval, open custom dates
 * and hide ("Nicht wiederkehrend") or return to automatic detection. Amounts respect [masked].
 */
@Composable
fun RecurringCard(
    booking: Booking,
    series: CoreRecurringSeries?,
    masked: Boolean,
    onSetInterval: (RecurrenceInterval) -> Unit,
    onSaveCustomDates: (List<String>) -> Unit,
    onReset: (String) -> Unit,
    onIgnore: (String) -> Unit,
    modifier: Modifier = Modifier,
    /** 4.5: ein Turnuswechsel läuft noch (Write + Serienliste); die Auswahl bleibt gesperrt. */
    pending: Boolean = false,
    /** Fehler des Serienlesens: nicht als bestätigte Nicht-Erkennung darstellen. */
    recurringError: String? = null,
) {
    var menuOpen by remember(booking.id) { mutableStateOf(false) }
    var customOpen by remember(booking.id) { mutableStateOf(false) }

    Card(
        modifier = modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.4f),
        ),
    ) {
        Column(
            Modifier.padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Icon(
                    Icons.Filled.Repeat,
                    contentDescription = null,
                    modifier = Modifier.size(20.dp),
                    tint = if (series == null) {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    } else {
                        MaterialTheme.colorScheme.primary
                    },
                )
                Text(
                    "Wiederkehrend",
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.weight(1f),
                )
                Box {
                    TextButton(onClick = { menuOpen = true }, enabled = !pending) {
                        Text(if (series == null) "Markieren" else "Ändern")
                    }
                    DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                        RecurrenceInterval.fixed.forEach { interval ->
                            val selected = series?.interval == interval.coreName
                            DropdownMenuItem(
                                text = { Text(interval.label) },
                                enabled = !pending,
                                leadingIcon = if (selected) {
                                    { Icon(Icons.Filled.Check, contentDescription = "Aktuell") }
                                } else null,
                                onClick = {
                                    menuOpen = false
                                    if (!pending && series?.interval != interval.coreName) onSetInterval(interval)
                                },
                            )
                        }
                        val customSelected = series?.interval == RecurrenceInterval.Custom.coreName
                        DropdownMenuItem(
                            text = { Text("Individuell …") },
                            enabled = !pending,
                            leadingIcon = if (customSelected) {
                                { Icon(Icons.Filled.Check, contentDescription = "Aktuell") }
                            } else null,
                            onClick = {
                                menuOpen = false
                                if (!pending) customOpen = true
                            },
                        )
                        HorizontalDivider()
                        DropdownMenuItem(
                            text = { Text("Automatisch erkennen") },
                            enabled = series?.source == "MANUAL" && !pending,
                            onClick = {
                                menuOpen = false
                                series?.let { onReset(it.seriesKey) }
                            },
                        )
                        DropdownMenuItem(
                            text = { Text("Nicht wiederkehrend") },
                            enabled = series != null && !pending,
                            onClick = {
                                menuOpen = false
                                series?.let { onIgnore(it.seriesKey) }
                            },
                        )
                    }
                }
            }

            if (recurringError != null) {
                Text(
                    recurringError,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }
            if (series != null) {
                Text(
                    "${recurringIntervalText(series)} · nächste am ${merchantHistoryDate(series.nextDue)}",
                    style = MaterialTheme.typography.bodyMedium,
                )
                val amount = formatMoney(series.amountCents, booking.currency, masked)
                Text(
                    if (series.source == "MANUAL") {
                        "Manuell markiert · ca. $amount"
                    } else {
                        "Automatisch erkannt aus ${series.occurrences} Buchungen · ca. $amount"
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else if (recurringError == null) {
                Text(
                    "Nicht als wiederkehrend erkannt. Markieren Sie die Buchung, damit sie in den " +
                        "anstehenden Fixkosten erscheint.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }

    if (customOpen) {
        CustomDatesDialog(
            initialDates = if (series?.interval == RecurrenceInterval.Custom.coreName) {
                series.customDates
            } else {
                emptyList()
            },
            onDismiss = { customOpen = false },
            onSave = { dates ->
                customOpen = false
                onSaveCustomDates(dates)
            },
        )
    }
}

/**
 * Custom recurrence dates dialog (Apple `CustomDatesSheet`): edit "15.03., 15.08.", preview the
 * valid days and keep invalid tokens visible instead of dropping them.
 */
@Composable
fun CustomDatesDialog(
    initialDates: List<String>,
    onDismiss: () -> Unit,
    onSave: (List<String>) -> Unit,
) {
    var text by remember(initialDates) {
        mutableStateOf(initialDates.joinToString(", ") { customDateShort(it) })
    }
    val parsed = remember(text) { parseCustomDates(text) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Individueller Turnus") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "Tage im Jahr, an denen die Buchung fällig ist, z. B. „15.03., 15.08.“.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                OutlinedTextField(
                    value = text,
                    onValueChange = { text = it },
                    singleLine = true,
                    label = { Text("15.03., 15.08.") },
                    modifier = Modifier.fillMaxWidth(),
                )
                when {
                    parsed.invalid.isNotEmpty() -> Text(
                        "Kein gültiges Datum: ${parsed.invalid.joinToString(", ")}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                    parsed.valid.isNotEmpty() -> Text(
                        "Jedes Jahr am ${parsed.valid.joinToString(", ") { customDateLong(it) }}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = parsed.valid.isNotEmpty() && parsed.invalid.isEmpty(),
                onClick = { onSave(parsed.valid) },
            ) { Text("Speichern") }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Abbrechen") }
        },
    )
}
