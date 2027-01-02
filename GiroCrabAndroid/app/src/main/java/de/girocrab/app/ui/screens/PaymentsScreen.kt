package de.girocrab.app.ui.screens

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.ArrowBack
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.ChevronRight
import androidx.compose.material.icons.filled.Delete
import androidx.activity.compose.BackHandler
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.QrCodeScanner
import androidx.compose.material.icons.filled.Science
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.isShiftPressed
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import de.girocrab.app.ui.theme.LocalGiroColors
import de.girocrab.app.ui.theme.amountTextStyle
import de.girocrab.app.ui.theme.tabular
import de.girocrab.app.model.Account
import de.girocrab.app.security.CoreRecurringSeries
import de.girocrab.app.security.DebitFile
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.Booking
import de.girocrab.app.model.ConnectorKind
import de.girocrab.app.model.CorePaymentDetails
import de.girocrab.app.model.KnownRecipient
import de.girocrab.app.model.VaultState
import de.girocrab.app.model.CorePaymentParser
import de.girocrab.app.model.DirectDebitMandate
import de.girocrab.app.model.RecurrenceInterval
import de.girocrab.app.security.CollectionItem
import de.girocrab.app.model.StandingOrder
import de.girocrab.app.model.noNextRunNote
import de.girocrab.app.model.StandingOrderRun
import de.girocrab.app.security.TransferTemplate
import de.girocrab.app.model.TransferDoneKind
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import kotlin.math.abs

// ---------------------------------------------------------------------------
// Pure helpers (testable without Compose)
// ---------------------------------------------------------------------------

/** Horizon filter of the planned-payments tab (mirrors `PlannedHorizon`). */
enum class PlannedHorizon(val label: String, val days: Long) {
    D30("30 Tage", 30), D90("90 Tage", 90), Y1("1 Jahr", 365)
}

enum class SequenceType(val code: String, val label: String) {
    FRST("FRST", "Erstlastschrift"), RCUR("RCUR", "Folgelastschrift"), OOFF("OOFF", "Einmalig")
}

/**
 * Where a hint about the recipient comes from. Only the bank checks the name — and only at
 * release; the entries below are from the user's own history (#2401).
 */
enum class CheckSource { LocalHistory, None }

/** What the source says about name and IBAN; `Unavailable` means "no statement at all". */
enum class CheckResult { Match, CloseMatch, NoMatch, Unavailable }

data class RecipientCheck(val source: CheckSource, val result: CheckResult)

/** One planned payment, either from a standing order or a detected recurring contract. */
data class PlannedPayment(
    val id: String,
    val accountId: String,
    val counterparty: String,
    val purpose: String,
    val amountCents: Long,
    val date: LocalDate,
    val kindText: String,
)

/**
 * The upcoming standing-order runs as the core computed them: each date comes from
 * list_planned_payments; the app does not recompute the recurrence.
 */
fun expandStandingOrders(
    orders: List<StandingOrder>,
    runs: List<StandingOrderRun>,
    today: LocalDate,
    horizon: PlannedHorizon,
): List<PlannedPayment> {
    val end = today.plusDays(horizon.days)
    val byId = orders.associateBy { it.id }
    return runs.mapNotNull { run ->
        val o = byId[run.orderId] ?: return@mapNotNull null
        // A snapshot taken before midnight can still carry yesterday's run: it is history, not planned.
        if (run.date < today || run.date > end) return@mapNotNull null
        PlannedPayment(
            id = "so-${o.id}-${run.date}",
            accountId = o.accountId,
            counterparty = o.recipient,
            purpose = o.purpose,
            amountCents = -abs(o.amountCents),
            date = run.date,
            kindText = "Dauerauftrag · ${o.rhythm}",
        )
    }
}

/**
 * The next run per order for the standing-order card: the earliest core-reported run on or after
 * [today]. Like the planned tab, a run from a snapshot loaded before midnight is history, not next.
 */
fun nextStandingOrderRuns(runs: List<StandingOrderRun>, today: LocalDate): Map<String, LocalDate> =
    runs.filter { it.date >= today }
        .groupBy { it.orderId }
        .mapValues { (_, list) -> list.minOf { it.date } }

/**
 * The core's recurring series become planned payments: `next_due` and the interval come from
 * `list_recurring`. No amount/date guessing in Kotlin (#3440).
 */
fun recurringToPlanned(series: List<CoreRecurringSeries>, today: LocalDate, horizon: PlannedHorizon): List<PlannedPayment> {
    val end = today.plusDays(horizon.days)
    fun next(date: LocalDate, interval: String): LocalDate? = when (interval) {
        "MONTHLY" -> date.plusMonths(1)
        "QUARTERLY" -> date.plusMonths(3)
        "HALF_YEARLY" -> date.plusMonths(6)
        "YEARLY" -> date.plusYears(1)
        else -> null // CUSTOM has several dates per year; only the next core date is certain.
    }
    return series.flatMap { s ->
        val first = runCatching { LocalDate.parse(s.nextDue) }.getOrNull()
            ?: return@flatMap emptyList()
        // Der Kern behält überfällige Serien eine Weile: historische Termine sind keine
        // künftigen Zahlungen und dürfen das Limit nicht aufbrauchen.
        generateSequence(first) { next(it, s.interval) }.dropWhile { it < today }
            .takeWhile { it <= end }.take(14).map { date ->
            PlannedPayment(
                id = "rc-${s.seriesKey}-$date",
                accountId = s.accountId.toString(),
                counterparty = s.name,
                purpose = "",
                amountCents = s.amountCents,
                date = date,
                kindText = "Vertrag · ${intervalLabel(s.interval)}",
            )
        }.toList()
    }
}

/** Lesbares Intervall, statt eines UniFFI-Enum-Namens in der Oberfläche. */
/**
 * Eine Serie ist nur dann derselbe Zahlungsauftrag wie ein Dauerauftrag, wenn Konto, Name,
 * Betrag und Rhythmus übereinstimmen. Einnahmen sind immer eigenständig; ein gleicher Name
 * allein ist keine Dublette (#3459 review).
 */
fun coveredByStandingOrder(series: CoreRecurringSeries, orders: List<StandingOrder>): Boolean {
    // Einnahmen (Vorzeichen > 0) werden nie durch einen Dauerauftrag abgedeckt.
    if (series.amountCents >= 0) return false
    val amount = abs(series.amountCents)
    if (amount == 0L) return false
    val months = when (series.interval) {
        "MONTHLY" -> 1
        "QUARTERLY" -> 3
        "HALF_YEARLY" -> 6
        "YEARLY" -> 12
        else -> return false // CUSTOM hat mehrere Termine pro Jahr: kein sicherer Vergleich.
    }
    return orders.any { o ->
        o.accountId == series.accountId.toString() &&
            o.recipient.equals(series.name, ignoreCase = true) &&
            abs(abs(o.amountCents) - amount) * 10 <= amount &&
            o.unit == "M" && o.every == months
    }
}

fun intervalLabel(interval: String): String = when (interval) {
    "MONTHLY" -> "monatlich"
    "QUARTERLY" -> "vierteljährlich"
    "HALF_YEARLY" -> "halbjährlich"
    "YEARLY" -> "jährlich"
    "CUSTOM" -> "individuell"
    else -> interval.lowercase()
}

/** ISO 13616 mod-97 check. */
fun isValidIban(raw: String): Boolean {
    val s = raw.filter { !it.isWhitespace() }.uppercase(Locale.ROOT)
    if (s.length !in 15..34 || !s.all { it.isLetterOrDigit() } || !s[0].isLetter() || !s[1].isLetter()) return false
    val r = s.substring(4) + s.substring(0, 4)
    var rem = 0
    for (ch in r) {
        val v = if (ch.isDigit()) ch - '0' else ch - 'A' + 10
        rem = if (v < 10) (rem * 10 + v) % 97 else (rem * 100 + v) % 97
    }
    return rem == 1
}

fun formatIban(raw: String) = raw.filter { !it.isWhitespace() }.uppercase(Locale.ROOT).chunked(4).joinToString(" ")

private const val PURPOSE_MAX_CHARS = 140
private const val PURPOSE_MAX_LINES = 4

/**
 * Applies the transfer purpose rules to an edit: at most four lines, overflow lines joined with
 * spaces (including empty lines), and at most [PURPOSE_MAX_CHARS] characters. An edit that would
 * grow past the limit is rejected instead of trimming existing text; shortening an imported
 * over-long value is allowed so Backspace can bring it below the limit.
 */
fun editPurpose(current: String, typed: String): String {
    val lines = typed.lines()
    val normalized = if (lines.size > PURPOSE_MAX_LINES) {
        (lines.take(PURPOSE_MAX_LINES - 1) + lines.drop(PURPOSE_MAX_LINES - 1).joinToString(" ")).joinToString("\n")
    } else typed
    return if (normalized.length <= PURPOSE_MAX_CHARS || normalized.length < current.length) normalized else current
}

/**
 * Parses an amount like "12,50", "12.50" or "1.250,00" into cents; null if invalid or ≤ 0.
 * Separators follow the core's `parse_cents` (money.rs): with both `.` and `,` the last one is the
 * decimal separator. A single kind is a thousands separator only when it repeats in groups of three,
 * or appears once with exactly three digits after 1–3 digits without a leading zero ("1.250").
 */
fun parseCents(text: String): Long? = parseSignedCents(text)?.takeIf { it > 0 }

/**
 * Wie [parseCents], akzeptiert aber 0 und negative Beträge — Startsaldo und Saldokorrektur können
 * beides sein. Leerzeichen werden wie dort getrimmt; ein leeres Feld bleibt `null`.
 */
fun parseBalanceCents(text: String): Long? = parseSignedCents(text)

private fun parseSignedCents(text: String): Long? {
    var t = text.trim()
    val negative = t.startsWith('-')
    if (t.startsWith('-') || t.startsWith('+')) t = t.substring(1)
    if (t.startsWith('+') || t.startsWith('-')) return null
    // Amounts are plain digits with optional `,`/`.` grouping or decimal marks. Scientific
    // notation such as `1e2147483647` is not an amount and makes BigDecimal overflow while the
    // edit sheet renders, so reject it before parsing.
    if (t.isEmpty() || t.any { it !in '0'..'9' && it != '.' && it != ',' }) return null
    val lastDot = t.lastIndexOf('.')
    val lastComma = t.lastIndexOf(',')
    val normalized = when {
        lastDot >= 0 && lastComma >= 0 -> {
            val dec = if (lastDot > lastComma) '.' else ','
            val group = if (dec == '.') ',' else '.'
            val parts = t.split(dec)
            if (parts.size != 2 || !isDigitGrouped(parts[0], group)) return null
            parts[0].replace(group.toString(), "") + "." + parts[1]
        }
        lastDot >= 0 || lastComma >= 0 -> {
            val sep = if (lastDot >= 0) '.' else ','
            val parts = t.split(sep)
            val head = parts[0]
            val thousands = parts.size > 2 ||
                (parts[1].length == 3 && head.length in 1..3 && !head.startsWith('0') && head.all { it.isDigit() })
            when {
                !thousands -> "$head.${parts[1]}"
                isDigitGrouped(t, sep) -> t.replace(sep.toString(), "")
                else -> return null
            }
        }
        else -> t
    }
    val v = normalized.toBigDecimalOrNull() ?: return null
    val c = try {
        val scaled = v.movePointRight(2).setScale(0, java.math.RoundingMode.HALF_UP)
        if (negative) scaled.negate().longValueExact() else scaled.longValueExact()
    } catch (e: ArithmeticException) {
        // Mehr als ~19 Stellen oder außerhalb des Long-Bereichs: Eingabefehler, kein Absturz.
        return null
    }
    return c
}

/** True if [s] has no [sep] or is "1–3 digits" followed by groups of exactly three digits. */
private fun isDigitGrouped(s: String, sep: Char): Boolean {
    val parts = s.split(sep)
    if (parts.size == 1) return true
    return parts[0].length in 1..3 && parts[0].all { it.isDigit() } &&
        parts.drop(1).all { p -> p.length == 3 && p.all { it.isDigit() } }
}

/**
 * Compares the name with the user's own history — the app has no bank answer before sending.
 * A hit is therefore `LocalHistory`, never a verification: the bank's own check (Verification of
 * Payee) comes out of the core as `PayeeCheck` at release (#2401).
 *
 * `null` means the form cannot say anything yet (no name or no valid IBAN) — the banner stays away
 * instead of claiming something about an empty form.
 */
fun localRecipientCheck(name: String, iban: String, known: List<KnownRecipient>): RecipientCheck? {
    if (name.isBlank() || !isValidIban(iban)) return null
    fun ibanKey(s: String) = s.filter { c -> !c.isWhitespace() }.uppercase(Locale.ROOT)
    val needle = ibanKey(iban)
    val hit = known.firstOrNull { ibanKey(it.iban) == needle }
        ?: return RecipientCheck(CheckSource.None, CheckResult.Unavailable)
    fun norm(s: String) = s.lowercase(Locale.ROOT).filter { it.isLetterOrDigit() }
    val a = norm(name); val b = norm(hit.name)
    val result = when {
        a == b -> CheckResult.Match
        a.isNotEmpty() && (a in b || b in a) -> CheckResult.CloseMatch
        else -> CheckResult.NoMatch
    }
    return RecipientCheck(CheckSource.LocalHistory, result)
}

/** The banner text. A history hit is labelled as one; "Empfängerprüfung" is the bank's wording. */
fun recipientCheckText(check: RecipientCheck): String = when (check.source) {
    CheckSource.None ->
        "Die Bank prüft den Empfängernamen erst bei der Freigabe (Verification of Payee)."
    CheckSource.LocalHistory -> when (check.result) {
        CheckResult.Match ->
            "Bekannter Empfänger aus deinem Verlauf, Name dort genauso gespeichert. " +
                "Keine Bankbestätigung — die Bank prüft den Namen erst bei der Freigabe."
        CheckResult.CloseMatch ->
            "Bekannter Empfänger aus deinem Verlauf, aber der Name weicht dort ab. Bitte prüfen. " +
                "Die Bank prüft den Namen erst bei der Freigabe."
        CheckResult.NoMatch ->
            "Diese IBAN steht in deinem Verlauf unter einem anderen Namen. Bitte prüfen. " +
                "Die Bank prüft den Namen erst bei der Freigabe."
        CheckResult.Unavailable ->
            "Die Bank prüft den Empfängernamen erst bei der Freigabe (Verification of Payee)."
    }
}

/**
 * Known recipients of the transfer form: the core's own list (#2401) — bookings and standing orders,
 * one row per IBAN, ordered and filtered by the core. Only the demo has no own vault, and there the
 * demo data answers instead; the app never builds a second list next to the core.
 */
fun knownRecipients(state: AppUiState): List<KnownRecipient> =
    if (state.vaultState == VaultState.Own) {
        state.knownRecipients.filter { !it.hidden }
    } else {
        demoRecipients(state)
    }

private fun demoRecipients(state: AppUiState): List<KnownRecipient> {
    val fromOrders = state.data.standingOrders.map { KnownRecipient(it.recipient, it.iban) }
    val fromBookings = state.data.bookings.filter { it.amountCents < 0 }.mapNotNull { b ->
        b.counterpartyIban.takeIf { isValidIban(it) }?.let { KnownRecipient(b.counterparty, it) }
    }
    return (fromOrders + fromBookings).distinctBy { it.name.lowercase(Locale.ROOT) + it.iban }
}

/**
 * One row of the suggestion list under the recipient field. Privacy mode hides the payee's name
 * and IBAN there like everywhere else (#2499); the last four characters tell the rows apart.
 */
fun recipientSuggestionLabel(k: KnownRecipient, masked: Boolean): String =
    if (masked) "•••••• · •••• •••• ${k.iban.filter { !it.isWhitespace() }.takeLast(4)}"
    else "${k.name} · ${formatIban(k.iban)}"

/** EPC-QR (GiroCode) payload: BCD/001/…; returns null if it is not a valid EPC payload. */
data class EpcPayload(val name: String, val iban: String, val amountCents: Long?, val purpose: String)

fun parseEpcQr(text: String): EpcPayload? {
    val l = text.lines().map { it.trim() }
    if (l.size < 7 || l[0] != "BCD" || l[3] != "SCT") return null
    val iban = l[6].filter { !it.isWhitespace() }
    if (!isValidIban(iban)) return null
    val amount = l.getOrNull(7)?.removePrefix("EUR")?.takeIf { it.isNotBlank() }?.let { parseCents(it.replace('.', ',')) }
    val purpose = l.getOrNull(10)?.takeIf { it.isNotBlank() } ?: l.getOrNull(9).orEmpty()
    return EpcPayload(l[5], iban, amount, purpose)
}

/**
 * Payment data from a scanned EPC QR or pasted text, via the core parser (EPC first, then free text).
 * Without the native core it falls back to [parseEpcQr]. A result needs an IBAN with a valid checksum.
 */
fun parsePaymentInput(text: String): EpcPayload? {
    val core = CorePaymentParser.parseEpcPayload(text)?.takeIf { it.hasValidIban() }
        ?: CorePaymentParser.parsePaymentText(text)?.takeIf { it.hasValidIban() }
    if (core != null) {
        return EpcPayload(core.name.orEmpty(), core.iban.orEmpty().filter { !it.isWhitespace() }, core.amountCents?.takeIf { it > 0 }, core.purpose.orEmpty())
    }
    return parseEpcQr(text)
}

private fun CorePaymentDetails.hasValidIban(): Boolean = iban?.let { isValidIban(it.filter { c -> !c.isWhitespace() }) } == true

/**
 * What the core says the next collection gets (`FRST`/`RCUR`/`OOFF`). A mandate marked as one-off
 * and a manual override in the sheet win over it; an empty or unknown value falls back to what the
 * mandate's own history implies.
 */
fun sequenceTypeFor(m: DirectDebitMandate, oneOff: Set<String>): SequenceType = when {
    m.id in oneOff || m.oneOff -> SequenceType.OOFF
    else -> when (m.nextSequence.uppercase(Locale.ROOT)) {
        "FRST" -> SequenceType.FRST
        "OOFF" -> SequenceType.OOFF
        "RCUR" -> SequenceType.RCUR
        else -> if (m.lastCollected == null) SequenceType.FRST else SequenceType.RCUR
    }
}

/**
 * Minimal pain.008.001.02 skeleton for a collection. Kept as a tested helper for the future
 * core-backed submit path; it is deliberately **not** wired to any UI action — a local XML file
 * has no way to reach a bank (#3441). One payment block per scheme and sequence type: SEPA does
 * not allow CORE and B2B collections in the same `PmtInf`.
 */
fun buildPain008(
    creditorName: String, creditorIban: String, creditorId: String,
    items: List<Triple<DirectDebitMandate, Long, SequenceType>>, collectionDate: LocalDate,
): String {
    fun esc(s: String) = s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
    val total = items.sumOf { it.second }
    fun eur(c: Long) = "%d.%02d".format(Locale.ROOT, c / 100, c % 100)
    return buildString {
        appendLine("""<?xml version="1.0" encoding="UTF-8"?>""")
        appendLine("""<Document xmlns="urn:iso:std:iso:20022:tech:xsd:pain.008.001.02"><CstmrDrctDbtInitn>""")
        appendLine("<GrpHdr><MsgId>GC-${collectionDate}</MsgId><NbOfTxs>${items.size}</NbOfTxs><CtrlSum>${eur(total)}</CtrlSum><InitgPty><Nm>${esc(creditorName)}</Nm></InitgPty></GrpHdr>")
        for ((scheme, seq) in items.map { it.first.scheme to it.third }.distinct()) {
            val g = items.filter { it.first.scheme == scheme && it.third == seq }
            appendLine("<PmtInf><PmtMtd>DD</PmtMtd><NbOfTxs>${g.size}</NbOfTxs><PmtTpInf><SvcLvl><Cd>SEPA</Cd></SvcLvl><LclInstrm><Cd>${scheme.label}</Cd></LclInstrm><SeqTp>${seq.code}</SeqTp></PmtTpInf>")
            appendLine("<ReqdColltnDt>$collectionDate</ReqdColltnDt><Cdtr><Nm>${esc(creditorName)}</Nm></Cdtr>")
            appendLine("<CdtrAcct><Id><IBAN>${creditorIban.filter { !it.isWhitespace() }}</IBAN></Id></CdtrAcct>")
            appendLine("<CdtrSchmeId><Id><PrvtId><Othr><Id>${esc(creditorId)}</Id></Othr></PrvtId></Id></CdtrSchmeId>")
            for ((m, cents, _) in g) {
                appendLine("<DrctDbtTxInf><InstdAmt Ccy=\"EUR\">${eur(cents)}</InstdAmt><DrctDbtTx><MndtRltdInf><MndtId>${esc(m.reference)}</MndtId><DtOfSgntr>${m.signedDate}</DtOfSgntr></MndtRltdInf></DrctDbtTx><Dbtr><Nm>${esc(m.debtorName)}</Nm></Dbtr><DbtrAcct><Id><IBAN>${esc(m.debtorIban.filter { !it.isWhitespace() })}</IBAN></Id></DbtrAcct></DrctDbtTxInf>")
            }
            appendLine("</PmtInf>")
        }
        append("</CstmrDrctDbtInitn></Document>")
    }
}

/** What the user entered in the transfer sheet; handed to the core/connector by the caller. */
data class SepaTransferDraft(
    val accountId: String,
    val recipient: String,
    val iban: String,
    val amountCents: Long,
    val purpose: String,
    val instant: Boolean,
    val executionDate: LocalDate?,
    // Carried only so reopening a retained draft does not lose the template's BIC; the transfer
    // request itself stays IBAN-only (see startTransfer).
    val bic: String = "",
)

/**
 * What the user entered in the standing-order form (`begin_standing_order`). `unit` is `M` or `W`,
 * `execDay` is the core's day of month (1–31) or weekday (1 = Monday … 7).
 */
data class StandingOrderDraft(
    val accountId: String,
    val recipient: String,
    val iban: String,
    val bic: String,
    val amountCents: Long,
    val purpose: String,
    val firstDate: LocalDate,
    val lastDate: LocalDate?,
    val unit: String,
    val interval: Int,
    val execDay: Int,
)

/**
 * FinTS accounts a standing order can be placed on. The core refuses every other connector, so the
 * form does not offer them; archived accounts and accounts without an IBAN cannot send either.
 */
fun standingOrderAccounts(state: AppUiState): List<Account> =
    state.data.accounts.filter {
        !it.archived && it.iban != null && it.connector == ConnectorKind.FinTS
    }

/**
 * The execution day for a first date and rhythm. Derived so the core's `first_date_fits` check
 * always holds: day of month for `M`, weekday (Monday = 1) for `W`.
 */
fun execDayFor(firstDate: LocalDate, unit: String): Int =
    if (unit == "W") firstDate.dayOfWeek.value else firstDate.dayOfMonth

internal val dateFmt = DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(Locale.GERMANY)

// ---------------------------------------------------------------------------
// Screen
// ---------------------------------------------------------------------------

private const val TARGET_PLANNED = "planned"
private const val TARGET_DIRECT_DEBITS = "direct"
private const val TARGET_SUBSCRIPTIONS = "subscriptions"
private const val TARGET_STANDING_ORDERS = "standing"

/**
 * Payments screen. [onScanQr] starts the platform scanner and delivers the raw EPC text through the callback
 * (null = scanner unavailable, the button then offers pasting the payload instead).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PaymentsScreen(
    state: AppUiState,
    onSubmitTransfer: (SepaTransferDraft, String) -> Unit,
    onSubmitTransferCode: (String) -> Unit = {},
    onConfirmTransferPayee: () -> Unit = {},
    onCancelTransfer: () -> Unit = {},
    onDismissTransfer: () -> Unit = {},
    onClearError: () -> Unit = {},
    onLoadTransferTemplates: () -> Unit = {},
    onSaveTransferTemplate: (TransferTemplate) -> Unit = {},
    onDeleteTransferTemplate: (Long) -> Unit = {},
    onSubmitStandingOrder: (StandingOrderDraft, String) -> Unit = { _, _ -> },
    onSubmitBatchTransfer: (BatchTransferDraft, String) -> Unit = { _, _ -> },
    onBatchDraftChange: (BatchTransferDraft) -> Unit = {},
    onCloseBatch: () -> Unit = {},
    onOpenCollection: () -> Unit = {},
    onCloseCollection: () -> Unit = {},
    onSelectCollectionAccount: (String) -> Unit = {},
    onSaveCreditorId: (String) -> Unit = {},
    onEditCollectionLines: (List<CollectionLineDraft>) -> Unit = {},
    onChangeCollectionDue: (LocalDate) -> Unit = {},
    onBuildCollection: (Long, List<CollectionItem>, String) -> Unit = { _, _, _ -> },
    onSubmitCollection: (Boolean, String) -> Unit = { _, _ -> },
    onMarkCollected: (String) -> Unit = {},
    onClearCollectionFiles: () -> Unit = {},
    onExportCollectionFile: (DebitFile) -> Unit = {},
    onAcknowledgeCollectionUnknown: () -> Unit = {},
    onScanQr: (((String) -> Unit) -> Unit)? = null,
    onPasteClipboard: () -> String? = { null },
    onIgnoreRecurring: (String) -> Unit = {},
    onResetRecurring: (String) -> Unit = {},
    onSetRecurringInterval: (CoreRecurringSeries, RecurrenceInterval) -> Unit = { _, _ -> },
    modifier: Modifier = Modifier,
    today: LocalDate = LocalDate.now(),
) {
    var target by rememberSaveable { mutableStateOf<String?>(null) }
    if (target != null) BackHandler { target = null }
    var showTransfer by rememberSaveable { mutableStateOf(false) }
    var showStandingOrder by rememberSaveable { mutableStateOf(false) }
    val canStanding = state.vaultState == VaultState.Own && !state.privacyMode &&
        standingOrderAccounts(state).isNotEmpty() && !state.transferBusy &&
        state.transferChallenge == null && state.transferPayee == null && state.transferUnknown == null
    var showBatch by rememberSaveable { mutableStateOf(false) }
    // A batch submission only closes the sheet once the ViewModel accepts it and sets
    // transferBusy; a synchronous refusal must keep the sheet open to show its error.
    var batchAwaitingStart by remember { mutableStateOf(false) }
    LaunchedEffect(state.transferBusy, batchAwaitingStart) {
        if (batchAwaitingStart && state.transferBusy) {
            batchAwaitingStart = false
            showBatch = false
        }
    }
    var prefill by remember { mutableStateOf<EpcPayload?>(null) }
    // The draft outlives the sheet (#2311 review): a refused start or a declined instant transfer
    // closes it, and the user has to retype a 27-character IBAN otherwise. Cleared only when this
    // payment ends (or both when an unknown/unbooked warning is dismissed); see below.
    var retained by remember { mutableStateOf<SepaTransferDraft?>(null) }
    // Same for the standing-order form: a core refusal or an expired TAN closes the sheet before
    // the outcome is known, so recipient, IBAN, amount, rhythm and dates come back on reopen.
    // The banking PIN is deliberately not kept here — it belongs only to the open sheet, as for
    // transfers.
    var retainedStanding by remember { mutableStateOf<StandingOrderDraft?>(null) }
    // The batch draft lives in ViewModel memory only (state.batchDraft) and is never written to
    // saved state, so recipient names, IBANs, amounts and purposes cannot outlive the process
    // outside the encrypted vault. Process death therefore clears the batch draft intentionally.
    var pasteProblem by remember { mutableStateOf<String?>(null) }
    // Zählt erfolgreiche Einfüge-Vorgänge: ein zweiter identischer Einfüge-Inhalt ändert
    // `prefill` nicht, muss die Formularfelder aber trotzdem neu befüllen.
    var pasteRevision by remember { mutableStateOf(0) }
    val masked = state.privacyMode

    LaunchedEffect(state.transferDoneSeq, state.transferDone, state.transferDoneKind, state.transferDoneIsStanding) {
        // Only the draft whose own run finished is cleared: a completed single transfer (including
        // the demo's local-only completion) must not discard a retained batch or debit draft.
        if (state.transferDoneIsStanding) retainedStanding = null
        if (state.transferDoneKind == TransferDoneKind.SingleSuccess) retained = null
    }

    Scaffold(
        modifier = modifier,
        floatingActionButton = {
            if (target == TARGET_STANDING_ORDERS && canStanding) {
                ExtendedFloatingActionButton(
                    onClick = { showStandingOrder = true },
                    icon = { Icon(Icons.Default.Add, null) },
                    text = { Text("Dauerauftrag") },
                )
            }
        },
    ) { pad ->
        Box(Modifier.padding(pad).fillMaxSize()) {
            Column(Modifier.fillMaxSize()) {
                if (target == null) {
                    Column(
                        Modifier.weight(1f).verticalScroll(rememberScrollState())
                            .padding(bottom = if (state.demoActive) 56.dp else 0.dp),
                    ) {
                        Text(
                            "Zahlungen", style = MaterialTheme.typography.headlineSmall,
                            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                        )
                        TransferHome(
                            onNew = { prefill = null; showTransfer = true },
                            onBatch = { showBatch = true },
                            onQuickFill = {
                                if (onScanQr != null) {
                                    onScanQr { raw -> parsePaymentInput(raw)?.let { prefill = it; showTransfer = true } }
                                } else {
                                    val parsed = onPasteClipboard()?.let { raw -> parsePaymentInput(raw) }
                                    if (parsed != null) {
                                        prefill = parsed
                                        pasteRevision++
                                        showTransfer = true
                                    } else {
                                        pasteProblem = "In der Zwischenablage wurden keine Zahlungsdaten erkannt."
                                    }
                                }
                            },
                        )
                        Text(
                            "Weitere Zahlungen",
                            style = MaterialTheme.typography.labelLarge,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 4.dp),
                        )
                        val destinations = listOf(
                            Triple(TARGET_PLANNED, "Geplante Zahlungen", "Daueraufträge und wiederkehrende Zahlungen aus dem Kern"),
                            Triple(TARGET_DIRECT_DEBITS, "Lastschrifteinzug", "Mandate aus dem Tresor"),
                            Triple(TARGET_SUBSCRIPTIONS, "Abos & Verträge", "Wiederkehrende Zahlungen mit Rhythmus und nächstem Termin"),
                            Triple(TARGET_STANDING_ORDERS, "Daueraufträge", "Von der Bank beauftragte wiederkehrende Überweisungen"),
                        )
                        Card(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 2.dp)) {
                            Column {
                                destinations.forEachIndexed { index, (key, title, _) ->
                                    Row(
                                        Modifier.fillMaxWidth().clickable { target = key }
                                            .padding(horizontal = 16.dp, vertical = 12.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text(
                                            title, style = MaterialTheme.typography.bodyLarge,
                                            modifier = Modifier.weight(1f),
                                        )
                                        Icon(Icons.Default.ChevronRight, null)
                                    }
                                    if (index < destinations.lastIndex) {
                                        HorizontalDivider(Modifier.padding(horizontal = 16.dp))
                                    }
                                }
                            }
                        }
                    }
                } else {
                    if (state.demoActive) DemoHintBanner()
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        IconButton(onClick = { target = null }) {
                            Icon(Icons.Default.ArrowBack, "Zurück zur Übersicht")
                        }
                        Text(
                            when (target) {
                                TARGET_PLANNED -> "Geplante Zahlungen"
                                TARGET_DIRECT_DEBITS -> "Lastschrifteinzug"
                                TARGET_STANDING_ORDERS -> "Daueraufträge"
                                else -> "Abos & Verträge"
                            },
                            style = MaterialTheme.typography.titleLarge,
                        )
                    }
                    when (target) {
                        TARGET_PLANNED -> PlannedTab(state, today, masked)
                        TARGET_DIRECT_DEBITS -> DirectDebitsTab(state, today, masked, onOpenCollection)
                        TARGET_STANDING_ORDERS -> StandingOrdersTab(state, today, masked)
                        else -> SubscriptionsTab(state, masked, onIgnoreRecurring, onResetRecurring, onSetRecurringInterval)
                    }
                }
            }
            if (state.demoActive && target == null) {
                DemoHintPill(
                    Modifier.align(Alignment.BottomCenter)
                        .padding(horizontal = 16.dp, vertical = 10.dp),
                )
            }
        }
    }

    if (showTransfer) {
        TransferSheet(
            state = state,
            prefill = prefill,
            revision = pasteRevision,
            initial = retained,
            today = today,
            onDismiss = { showTransfer = false },
            onSubmit = { draft, pin -> retained = draft; onSubmitTransfer(draft, pin); showTransfer = false },
            templates = state.transferTemplates,
            onLoadTemplates = onLoadTransferTemplates,
            onSaveTemplate = onSaveTransferTemplate,
            onDeleteTemplate = onDeleteTransferTemplate,
            onClearError = onClearError,
            onScanQr = onScanQr?.let { scan -> { scan { raw -> parsePaymentInput(raw)?.let { prefill = it } } } },
            onPaste = {
                val parsed = onPasteClipboard()?.let { raw -> parsePaymentInput(raw) }
                if (parsed != null) {
                    prefill = parsed
                    pasteRevision++
                } else {
                    pasteProblem = "In der Zwischenablage wurden keine Zahlungsdaten erkannt."
                }
            },
        )
    }

    if (showStandingOrder) {
        StandingOrderSheet(
            state = state,
            today = today,
            initial = retainedStanding,
            onDismiss = { showStandingOrder = false },
            onSubmit = { draft, pin ->
                retainedStanding = draft
                onSubmitStandingOrder(draft, pin)
                showStandingOrder = false
            },
            onLoadTemplates = onLoadTransferTemplates,
            onSaveTemplate = onSaveTransferTemplate,
            onDeleteTemplate = onDeleteTransferTemplate,
            onClearError = onClearError,
        )
    }

    if (showBatch) {
        BatchTransferSheet(
            state = state,
            today = today,
            onDismiss = { onCloseBatch(); showBatch = false; batchAwaitingStart = false },
            onDraftChange = onBatchDraftChange,
            onSubmit = { draft, pin ->
                batchAwaitingStart = true
                onSubmitBatchTransfer(draft, pin)
            },
        )
    }

    // The core's state machine drives the sheet: TAN/code, push approval, name check, and the two
    // endings that must not be mistaken for success (instant declined, outcome unknown).
    TransferRunDialogs(
        state = state,
        onSubmitCode = onSubmitTransferCode,
        onConfirmPayee = onConfirmTransferPayee,
        onCancel = onCancelTransfer,
        onDismiss = {
            // An unknown outcome or an unbooked order may already be at the bank. Once the user
            // dismisses that warning, no retained draft may remain to resend it with one tap.
            if (state.transferUnknown != null || state.transferSentNotBooked != null) {
                retained = null
                retainedStanding = null
            }
            onDismissTransfer()
        },
    )

    if (state.collectionOpen) {
        CollectionSheet(
            state = state,
            today = today,
            onDismiss = onCloseCollection,
            onSelectAccount = onSelectCollectionAccount,
            onSaveCreditorId = onSaveCreditorId,
            onEditLines = onEditCollectionLines,
            onDueChange = onChangeCollectionDue,
            onBuild = onBuildCollection,
            onSubmit = onSubmitCollection,
            onMarkCollected = onMarkCollected,
            onClearFiles = onClearCollectionFiles,
            onExportFile = onExportCollectionFile,
            onAcknowledgeUnknown = onAcknowledgeCollectionUnknown,
        )
    }

    pasteProblem?.let { message ->
        AlertDialog(
            onDismissRequest = { pasteProblem = null },
            title = { Text("Zwischenablage") },
            text = { Text(message) },
            confirmButton = { TextButton(onClick = { pasteProblem = null }) { Text("OK") } },
        )
    }
}

/** Demo hint: nothing is sent to a bank while the demo vault is active. */
@Composable
fun DemoHintBanner(modifier: Modifier = Modifier) {
    Surface(
        modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.tertiaryContainer,
        contentColor = MaterialTheme.colorScheme.onTertiaryContainer,
    ) {
        Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Default.Science, null, Modifier.size(18.dp))
            Spacer(Modifier.width(8.dp))
            Text("Demo – Überweisungen werden nicht an eine Bank gesendet.", style = MaterialTheme.typography.labelLarge)
        }
    }
}

/** Compact translucent demo hint that floats over the payments overview. */
@Composable
private fun DemoHintPill(modifier: Modifier = Modifier) {
    Surface(
        modifier,
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.tertiaryContainer.copy(alpha = 0.88f),
        contentColor = MaterialTheme.colorScheme.onTertiaryContainer,
        tonalElevation = 2.dp,
        shadowElevation = 4.dp,
    ) {
        Row(
            Modifier.padding(horizontal = 14.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Icons.Default.Science, null, Modifier.size(16.dp))
            Spacer(Modifier.width(8.dp))
            Text("Demo – Überweisungen werden nicht an eine Bank gesendet.", style = MaterialTheme.typography.labelMedium)
        }
    }
}

// ---------------------------------------------------------------------------
// Tabs
// ---------------------------------------------------------------------------

@Composable
private fun PlannedTab(state: AppUiState, today: LocalDate, masked: Boolean) {
    var horizon by rememberSaveable { mutableStateOf(PlannedHorizon.D30) }
    var accountFilter by rememberSaveable { mutableStateOf<String?>(null) }
    var withContracts by rememberSaveable { mutableStateOf(true) }
    val accounts = state.data.accounts

    val planned = remember(state.data, state.recurring, horizon, accountFilter, withContracts, today) {
        val so = expandStandingOrders(state.data.standingOrders, state.data.standingOrderRuns, today, horizon)
        val rc = if (withContracts) {
            recurringToPlanned(
                state.recurring.filterNot { coveredByStandingOrder(it, state.data.standingOrders) },
                today, horizon,
            )
        } else emptyList()
        (so + rc).filter { accountFilter == null || it.accountId == accountFilter }.sortedBy { it.date }
    }
    val byMonth = planned.groupBy { it.date.withDayOfMonth(1) }

    LazyColumn(Modifier.fillMaxSize(), contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        item {
            Text("Zahlungen, die bei der Bank bereits beauftragt, aber noch nicht gebucht sind – plus wiederkehrende Zahlungen aus dem Kern.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                PlannedHorizon.entries.forEach { h ->
                    FilterChip(selected = horizon == h, onClick = { horizon = h }, label = { Text(h.label) })
                }
            }
        }
        item {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                AccountDropdown(accounts, accountFilter, allowAll = true, onSelect = { accountFilter = it }, enabled = !masked, masked = masked)
                Spacer(Modifier.weight(1f))
                Text("Verträge", style = MaterialTheme.typography.labelLarge)
                Switch(checked = withContracts, onCheckedChange = { withContracts = it })
            }
        }
        item {
            val out = planned.filter { it.amountCents < 0 }.sumOf { it.amountCents }
            val inc = planned.filter { it.amountCents > 0 }.sumOf { it.amountCents }
            if (LocalDensity.current.fontScale >= 1.3f) {
                Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    TotalCell("Ausgehend", out, masked, Modifier.fillMaxWidth())
                    TotalCell("Eingehend", inc, masked, Modifier.fillMaxWidth())
                    TotalCell("Saldo", out + inc, masked, Modifier.fillMaxWidth())
                }
            } else {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    TotalCell("Ausgehend", out, masked, Modifier.weight(1f))
                    TotalCell("Eingehend", inc, masked, Modifier.weight(1f))
                    TotalCell("Saldo", out + inc, masked, Modifier.weight(1f))
                }
            }
        }
        if (planned.isEmpty()) {
            item {
                Column(Modifier.fillMaxWidth().padding(vertical = 32.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text("Keine geplanten Zahlungen", style = MaterialTheme.typography.titleMedium)
                    Text("Terminüberweisungen und Daueraufträge deiner Bank erscheinen hier bis zur Ausführung.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
        byMonth.forEach { (month, list) ->
            item(key = "h-$month") {
                val monthLabel = month.format(DateTimeFormatter.ofPattern("LLLL yyyy", Locale.GERMANY))
                val monthSum = formatMoney(list.sumOf { it.amountCents }, masked = masked)
                if (LocalDensity.current.fontScale >= 1.3f) {
                    Column(Modifier.fillMaxWidth().padding(top = 8.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(monthLabel, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        Text(monthSum, style = amountTextStyle(MaterialTheme.typography.labelLarge))
                    }
                } else {
                    Row(Modifier.fillMaxWidth().padding(top = 8.dp), horizontalArrangement = Arrangement.SpaceBetween) {
                        Text(
                            monthLabel,
                            style = MaterialTheme.typography.titleSmall,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.weight(1f),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Spacer(Modifier.width(8.dp))
                        Text(
                            monthSum,
                            style = amountTextStyle(MaterialTheme.typography.labelLarge),
                            maxLines = 1,
                            softWrap = false,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
            items(list, key = { it.id }) { p ->
                val accName = accounts.firstOrNull { it.id == p.accountId }?.name.orEmpty()
                Card(
                    Modifier.fillMaxWidth(),
                    shape = MaterialTheme.shapes.medium,
                    colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
                    border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
                ) {
                    Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(
                                if (masked) "••••••" else p.counterparty,
                                fontWeight = FontWeight.Medium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            // Purpose and account name are data like the counterparty: while the app is
                            // masked the line disappears entirely, as in the standing-order card.
                            if (!masked) {
                                Text(
                                    listOf(p.purpose, accName).filter { it.isNotBlank() }.joinToString(" · "),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            Text(p.kindText, style = MaterialTheme.typography.labelSmall, color = LocalGiroColors.current.tertiary)
                        }
                        Spacer(Modifier.width(8.dp))
                        Column(horizontalAlignment = Alignment.End) {
                            Text(
                                formatMoney(p.amountCents, masked = masked),
                                style = amountTextStyle(MaterialTheme.typography.bodyMedium),
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                p.date.format(dateFmt),
                                style = MaterialTheme.typography.bodySmall.tabular(),
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun TotalCell(label: String, cents: Long, masked: Boolean, modifier: Modifier = Modifier) {
    Column(modifier) {
        Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(
            formatMoney(cents, masked = masked),
            style = amountTextStyle(MaterialTheme.typography.titleSmall),
        )
    }
}

@Composable
private fun StandingOrdersTab(state: AppUiState, today: LocalDate, masked: Boolean) {
    // Checked against today, not taken from the snapshot: one loaded before midnight still carries
    // yesterday's run as the order's next execution.
    val nextRuns = nextStandingOrderRuns(state.data.standingOrderRuns, today)
    fun nextOf(o: StandingOrder): LocalDate? = nextRuns[o.id]
    val orders = state.data.standingOrders.sortedBy { nextOf(it) ?: LocalDate.MAX }
    val canNew = state.vaultState == VaultState.Own && !state.privacyMode &&
        standingOrderAccounts(state).isNotEmpty()
    val busy = state.transferBusy || state.transferChallenge != null ||
        state.transferPayee != null || state.transferUnknown != null
    LazyColumn(Modifier.fillMaxSize(), contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (!canNew || busy) {
            item {
                Text(
                    when {
                        state.vaultState != VaultState.Own -> "Daueraufträge lassen sich nur im eigenen Tresor anlegen."
                        state.privacyMode -> "Zum Anlegen eines Dauerauftrags den Datenschutzmodus ausschalten."
                        !canNew -> "Für Daueraufträge ist ein aktives FinTS-Konto nötig."
                        else -> "Ein laufender Zahlungsauftrag muss erst abgeschlossen werden."
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        if (orders.isEmpty()) item { Text("Keine Daueraufträge vorhanden.", color = MaterialTheme.colorScheme.onSurfaceVariant) }
        items(orders, key = { it.id }) { o ->
            val acc = state.data.accounts.firstOrNull { it.id == o.accountId }
            Card(
                Modifier.fillMaxWidth(),
                shape = MaterialTheme.shapes.medium,
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
            ) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        Text(
                            if (masked) "••••••" else o.recipient,
                            fontWeight = FontWeight.Medium,
                            modifier = Modifier.weight(1f),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Spacer(Modifier.width(8.dp))
                        Text(
                            formatMoney(-abs(o.amountCents), masked = masked),
                            style = amountTextStyle(MaterialTheme.typography.bodyMedium),
                            maxLines = 1,
                            softWrap = false,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Text(if (masked) "••••" else formatIban(o.iban), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (o.purpose.isNotBlank() && !masked) Text(o.purpose, style = MaterialTheme.typography.bodySmall)
                    val next = nextOf(o)
                    val note = o.noNextRunNote(next, today)
                    // "seit" is the start of the order, "bis" its end as the bank reported it (which
                    // may lie in the future); the next execution is the core's.
                    val end = o.lastDate?.format(dateFmt)
                    Text(
                        "${o.rhythm} · seit ${o.firstDate.format(dateFmt)}" +
                            (end?.let { " · bis $it" } ?: "") +
                            " · nächste Ausführung ${next?.format(dateFmt) ?: note}" +
                            // The account name is data like the recipient: hidden while the app is masked.
                            acc?.takeUnless { masked }?.let { " · ${it.name}" }.orEmpty(),
                        style = MaterialTheme.typography.labelSmall,
                        color = LocalGiroColors.current.tertiary,
                    )
                }
            }
        }
    }
}

@Composable
private fun DirectDebitsTab(state: AppUiState, today: LocalDate, masked: Boolean, onOpenCollection: () -> Unit) {
    val mandates = state.data.mandates

    LazyColumn(Modifier.fillMaxSize(), contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        item {
            Text("SEPA-Mandate", style = MaterialTheme.typography.titleMedium)
            Text(
                "Die Mandate kommen aus dem Tresor. Einzüge werden als pain.008-Dateien erzeugt und " +
                    "Datei für Datei mit eigener TAN bei der Bank eingereicht; alternativ markierst du " +
                    "sie nach einer Einreichung im Online-Banking hier als eingezogen.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.padding(top = 6.dp))
            Button(
                onClick = onOpenCollection,
                enabled = !state.transferBusy && !state.collectionBusy && state.debitProgress == null,
            ) { Text("Einzug vorbereiten") }
        }
        if (mandates.isEmpty()) item {
            Text(
                "Keine Lastschriftmandate vorhanden.\n\n" +
                    "Mit dem Lastschrifteinzug lassen sich fällige Beträge von anderen Konten einziehen, " +
                    "etwa Mitgliedsbeiträge oder Mieten. " +
                    "Voraussetzung sind eine Gläubiger-ID und eine Vereinbarung mit der Bank. " +
                    "Abbuchungen vom eigenen Konto stehen in den Umsätzen.",
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        items(mandates, key = { it.id }) { m ->
            // Der Kern nennt die nächste Sequenz; eine lokale Umschaltung gäbe nur vor, etwas zu ändern.
            val seq = sequenceTypeFor(m, emptySet())
            Card(
                Modifier.fillMaxWidth(),
                shape = MaterialTheme.shapes.medium,
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
            ) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            if (masked) "••••••" else m.debtorName,
                            fontWeight = FontWeight.Medium,
                            modifier = Modifier.weight(1f),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Spacer(Modifier.width(8.dp))
                        Text(seq.code, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                    }
                    Text(if (masked) "••••" else formatIban(m.debtorIban), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(
                        "Schema ${m.scheme.label} · Mandatsreferenz ${if (masked) "••••" else m.reference}",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    if (m.defaultAmountCents > 0) {
                        Text("Vorgabe ${formatMoney(m.defaultAmountCents, masked = masked)}", style = MaterialTheme.typography.bodySmall.tabular())
                    }
                    Text(
                        "Unterschrieben ${m.signedDate.format(dateFmt)} · zuletzt eingezogen ${m.lastCollected?.format(dateFmt) ?: "nie"}",
                        style = MaterialTheme.typography.labelSmall,
                        color = LocalGiroColors.current.tertiary,
                    )
                    Text(seq.label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.primary)
                }
            }
        }
    }

}

// ---------------------------------------------------------------------------
// Account picker
// ---------------------------------------------------------------------------

@Composable
private fun AccountDropdown(
    accounts: List<Account>,
    selectedId: String?,
    allowAll: Boolean,
    onSelect: (String?) -> Unit,
    enabled: Boolean = true,
    masked: Boolean = false,
) {
    var open by remember { mutableStateOf(false) }
    val label = if (masked) "••••••" else accounts.firstOrNull { it.id == selectedId }?.name ?: if (allowAll) "Alle Konten" else "Konto wählen"
    Column {
        OutlinedButton(onClick = { open = true }, enabled = enabled) { Text(label, maxLines = 1) }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            if (allowAll) DropdownMenuItem(text = { Text("Alle Konten") }, onClick = { onSelect(null); open = false }, enabled = !masked)
            accounts.forEach { a ->
                DropdownMenuItem(
                    text = { Text(if (masked) "••••••" else "${a.name} · ${a.bankName}") },
                    onClick = { onSelect(a.id); open = false },
                    enabled = !masked,
                )
            }
        }
    }
}

// ---------------------------------------------------------------------------
// SEPA transfer sheet
// ---------------------------------------------------------------------------

/**
 * „Vorlagen“ in the transfer and standing-order forms (iOS `TransferTemplatesMenu`): apply a
 * saved recipient, save the current draft under a name, delete one after confirmation. Privacy
 * mode masks the list and keeps every action read-only; the core remains the validator.
 */
@Composable
private fun TransferTemplatesControl(
    templates: List<TransferTemplate>,
    draftRecipient: String,
    draftIban: String,
    draftBic: String,
    draftAmountText: String,
    draftPurpose: String,
    masked: Boolean,
    errorMessage: String? = null,
    onClearError: () -> Unit = {},
    onApply: (TransferTemplate) -> Unit,
    onSave: (TransferTemplate) -> Unit,
    onDelete: (Long) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    var naming by remember { mutableStateOf(false) }
    var deleting by remember { mutableStateOf<TransferTemplate?>(null) }
    var name by remember { mutableStateOf("") }
    val canSaveDraft = !masked && draftRecipient.isNotBlank() && draftIban.isNotBlank()

    OutlinedButton(onClick = { open = true }) {
        Text("Vorlagen")
    }

    if (open) {
        AlertDialog(
            onDismissRequest = { open = false },
            title = { Text("Vorlagen") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    errorMessage?.let { message ->
                        Row(
                            Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Text(
                                message,
                                Modifier.weight(1f),
                                color = MaterialTheme.colorScheme.error,
                                style = MaterialTheme.typography.bodySmall,
                            )
                            TextButton(onClick = onClearError) { Text("OK") }
                        }
                    }
                    if (masked) {
                        Text(
                            "Datenschutzmodus: Vorlagen sind schreibgeschützt und maskiert.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    if (templates.isEmpty()) {
                        Text("Noch keine Vorlagen gespeichert.", style = MaterialTheme.typography.bodyMedium)
                    } else {
                        LazyColumn(
                            Modifier.weight(1f, fill = false),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            items(templates, key = { it.id }) { t ->
                                Row(
                                    Modifier
                                        .fillMaxWidth()
                                        .clickable(enabled = !masked) {
                                            onApply(t)
                                            open = false
                                        },
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Column(Modifier.weight(1f)) {
                                        Text(
                                            if (masked) "••••••" else "${t.name} · ${t.recipientName}",
                                            style = MaterialTheme.typography.bodyLarge,
                                            maxLines = 1,
                                        )
                                        Text(
                                            if (masked) {
                                                "•••• •••• ${t.recipientIban.filter { !it.isWhitespace() }.takeLast(4)}"
                                            } else {
                                                formatIban(t.recipientIban)
                                            },
                                            style = MaterialTheme.typography.bodySmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                            maxLines = 1,
                                        )
                                    }
                                    IconButton(onClick = { deleting = t }, enabled = !masked) {
                                        Icon(Icons.Default.Delete, contentDescription = "Vorlage löschen")
                                    }
                                }
                            }
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(
                    enabled = canSaveDraft,
                    onClick = {
                        name = draftRecipient.trim()
                        naming = true
                    },
                ) { Text("Als Vorlage speichern …") }
            },
            dismissButton = {
                TextButton(onClick = { open = false }) { Text("Schließen") }
            },
        )
    }

    if (naming) {
        AlertDialog(
            onDismissRequest = { naming = false },
            title = { Text("Vorlage speichern") },
            text = {
                OutlinedTextField(
                    value = if (masked) "••••••" else name,
                    onValueChange = { if (!masked) name = it },
                    label = { Text("Name der Vorlage") },
                    singleLine = true,
                    readOnly = masked,
                    visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                    modifier = Modifier.fillMaxWidth(),
                )
            },
            confirmButton = {
                TextButton(
                    enabled = !masked && name.isNotBlank(),
                    onClick = {
                        onSave(
                            TransferTemplate(
                                id = 0,
                                name = name.trim(),
                                recipientName = draftRecipient.trim(),
                                recipientIban = draftIban.filter { !it.isWhitespace() },
                                recipientBic = draftBic.trim(),
                                defaultAmountCents = parseCents(draftAmountText)?.takeIf { it > 0 },
                                defaultPurpose = draftPurpose.trim(),
                            ),
                        )
                        naming = false
                    },
                ) { Text("Speichern") }
            },
            dismissButton = {
                TextButton(onClick = { naming = false }) { Text("Abbrechen") }
            },
        )
    }

    deleting?.let { t ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text("Vorlage löschen?") },
            text = { Text(if (masked) "Vorlage „••••••“ löschen?" else "Vorlage „${t.name}“ löschen?") },
            confirmButton = {
                TextButton(onClick = {
                    deleting = null
                    onDelete(t.id)
                }) { Text("Löschen") }
            },
            dismissButton = {
                TextButton(onClick = { deleting = null }) { Text("Abbrechen") }
            },
        )
    }
}

/** Whether the single-transfer sheet may submit; privacy mode always refuses. */
internal fun canSendTransfer(
    masked: Boolean,
    accountValid: Boolean,
    recipient: String,
    ibanOk: Boolean,
    cents: Long?,
    instant: Boolean,
    date: LocalDate?,
): Boolean = !masked && accountValid && recipient.isNotBlank() && ibanOk && cents != null && !(instant && date != null)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TransferSheet(
    state: AppUiState,
    prefill: EpcPayload?,
    revision: Int,
    initial: SepaTransferDraft?,
    today: LocalDate,
    onDismiss: () -> Unit,
    onSubmit: (SepaTransferDraft, String) -> Unit,
    templates: List<TransferTemplate>,
    onLoadTemplates: () -> Unit,
    onSaveTemplate: (TransferTemplate) -> Unit,
    onDeleteTemplate: (Long) -> Unit,
    onClearError: () -> Unit,
    onScanQr: (() -> Unit)?,
    onPaste: () -> Unit,
) {
    LaunchedEffect(Unit) { onLoadTemplates() }
    val payable = state.data.accounts.filter { it.iban != null && it.kind in setOf(AccountKind.Giro, AccountKind.CreditCard, AccountKind.Savings) }
    // Die Empfänger des Kerns kommen asynchron nach `data` (#2401, #2536 review): hinge die Liste
    // nur an `state.data`, bliebe sie beim Öffnen des Formulars leer, wenn der Tresor noch liest.
    val known = remember(state.data, state.knownRecipients, state.vaultState) { knownRecipients(state) }
    var accountId by remember(initial) { mutableStateOf(initial?.accountId ?: payable.firstOrNull()?.id) }
    // `revision` im Schlüssel: derselbe eingefügte Inhalt erneut eingefügt (nach Bearbeitung)
    // muss die Felder neu setzen, obwohl `prefill` gleich bleibt.
    var recipientTyped by remember(prefill, initial, revision) { mutableStateOf(prefill?.name ?: initial?.recipient.orEmpty()) }
    // the field takes a line break; checks, suggestions and the bank get one line
    val recipient = recipientTyped.lines().joinToString(" ")
    var iban by remember(prefill, initial, revision) {
        mutableStateOf(prefill?.iban?.let(::formatIban) ?: initial?.iban?.let(::formatIban).orEmpty())
    }
    var amount by remember(prefill, initial, revision) {
        val cents = prefill?.amountCents ?: initial?.amountCents
        mutableStateOf(cents?.let { "%d,%02d".format(it / 100, it % 100) }.orEmpty())
    }
    var purpose by remember(prefill, initial, revision) { mutableStateOf(prefill?.purpose ?: initial?.purpose.orEmpty()) }
    // A template may carry a BIC; the transfer request itself stays IBAN-only (see startTransfer),
    // but keeping it here means saving the same recipient again does not drop the template's BIC.
    var bic by remember(prefill, initial, revision) {
        mutableStateOf(if (prefill != null) "" else initial?.bic.orEmpty())
    }
    var instant by remember(initial) { mutableStateOf(initial?.instant == true) }
    var date by remember(initial) { mutableStateOf(initial?.executionDate) }
    var pickDate by remember { mutableStateOf(false) }
    var suggestOpen by remember { mutableStateOf(false) }
    // Going out to the bank needs the PIN; empty means "use the one stored in the vault".
    var pin by remember { mutableStateOf("") }

    val cents = parseCents(amount)
    val ibanOk = isValidIban(iban)
    val check = remember(recipient, iban, known) { localRecipientCheck(recipient, iban, known) }
    val suggestions = remember(recipient, known) {
        if (recipient.length < 2) emptyList() else known.filter { it.name.contains(recipient, ignoreCase = true) && it.name != recipient }.take(4)
    }
    val masked = state.privacyMode
    val balance = payable.firstOrNull { it.id == accountId }?.balanceCents
    val canSend = canSendTransfer(
        masked = masked,
        accountValid = accountId != null && payable.any { it.id == accountId },
        recipient = recipient,
        ibanOk = ibanOk,
        cents = cents,
        instant = instant,
        date = date,
    )

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        // Compose inserts a tab in multiline fields; the form keeps the Tab contract of the
        // one-line fields (#2777 review). Read the focus manager inside the sheet: it owns a
        // separate Compose owner with its own focus manager.
        val focusManager = LocalFocusManager.current
        val tabMovesFocus: (KeyEvent) -> Boolean = { event ->
            if (event.type == KeyEventType.KeyDown && event.key == Key.Tab) {
                focusManager.moveFocus(if (event.isShiftPressed) FocusDirection.Previous else FocusDirection.Next)
                true
            } else false
        }
        // Die Banking-PIN gehört in den Tresor, nicht in einen Passwortmanager: Bitwarden
        // schlägt sonst hier das Tresor-/Backup-Passwort vor (Match läuft über die App-ID,
        // nicht über das Feld). Das Sheet ist ein eigenes Fenster → Exclusion ist zulässig.
        excludeWindowFromAutofill()
        Column(Modifier.padding(horizontal = 16.dp).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            if (state.demoActive) DemoHintBanner()
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Text("SEPA-Überweisung", style = MaterialTheme.typography.titleLarge)
                OutlinedButton(onClick = { onScanQr?.invoke() ?: onPaste() }, enabled = !masked) {
                    Icon(Icons.Default.QrCodeScanner, null, Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("GiroCode / Rechnung einfügen")
                }
            }
            if (masked) {
                Text(
                    "Datenschutzmodus: Die Felder sind schreibgeschützt. Zum Senden den Datenschutzmodus ausschalten.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            state.error?.let { message ->
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        message,
                        Modifier.weight(1f),
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodySmall,
                    )
                    TextButton(onClick = onClearError) { Text("OK") }
                }
            }
            TransferTemplatesControl(
                templates = templates,
                draftRecipient = recipient,
                draftIban = iban,
                draftBic = bic,
                draftAmountText = amount,
                draftPurpose = purpose,
                masked = masked,
                errorMessage = state.error,
                onClearError = onClearError,
                onApply = { t ->
                    recipientTyped = t.recipientName
                    iban = formatIban(t.recipientIban)
                    bic = t.recipientBic
                    amount = t.defaultAmountCents?.let { "%d,%02d".format(it / 100, it % 100) }.orEmpty()
                    purpose = t.defaultPurpose
                },
                onSave = onSaveTemplate,
                onDelete = onDeleteTemplate,
            )
            Text("Von Konto", style = MaterialTheme.typography.labelMedium)
            AccountDropdown(payable, accountId, allowAll = false, onSelect = { accountId = it }, enabled = !masked, masked = masked)
            if (balance != null) Text("Saldo ${formatMoney(balance, masked = masked)}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)

            Column {
                OutlinedTextField(
                    value = if (masked) "••••••" else recipientTyped,
                    onValueChange = { typed ->
                        if (!masked) {
                            val l = typed.lines()
                            recipientTyped = if (l.size > 2) l[0] + "\n" + l.drop(1).joinToString(" ") else typed
                            suggestOpen = true
                        }
                    },
                    label = { Text("Empfänger") }, minLines = 2, maxLines = 2,
                    readOnly = masked,
                    visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                    modifier = Modifier.fillMaxWidth().onPreviewKeyEvent(tabMovesFocus),
                )
                if (suggestOpen && !masked) suggestions.forEach { k ->
                    Text(
                        recipientSuggestionLabel(k, masked = masked),
                        Modifier.fillMaxWidth().clickable {
                            recipientTyped = k.name
                            iban = formatIban(k.iban)
                            bic = "" // the suggestion carries no BIC; never keep a template's
                            suggestOpen = false
                        }.padding(8.dp),
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }
            }
            OutlinedTextField(
                value = if (masked) "••••••" else iban,
                onValueChange = { raw ->
                    if (!masked) {
                        val next = formatIban(raw)
                        // The BIC has no field here and is only filled by applying a template. As soon as
                        // the IBAN points somewhere else, that hidden BIC is stale — drop it rather than
                        // saving a new template that pairs the new IBAN with the old bank's BIC.
                        if (next.filter { !it.isWhitespace() } != iban.filter { !it.isWhitespace() }) bic = ""
                        iban = next
                    }
                },
                label = { Text("IBAN") }, singleLine = true, modifier = Modifier.fillMaxWidth(),
                readOnly = masked,
                isError = !masked && iban.isNotBlank() && !ibanOk,
                supportingText = {
                    if (!masked) {
                        when {
                            iban.isBlank() -> {}
                            ibanOk -> Text("✓ IBAN-Prüfsumme gültig")
                            else -> Text("✗ IBAN-Prüfsumme ungültig – bitte Tippfehler prüfen")
                        }
                    }
                },
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
            )
            if (!masked) RecipientNotice(check)
            OutlinedTextField(
                value = if (masked) "••••••" else amount,
                onValueChange = { if (!masked) amount = it },
                label = { Text("Betrag (EUR)") }, singleLine = true, modifier = Modifier.fillMaxWidth(),
                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Decimal),
                readOnly = masked,
                isError = !masked && amount.isNotBlank() && cents == null,
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
            )
            OutlinedTextField(
                value = if (masked) "••••••" else purpose,
                onValueChange = { typed -> if (!masked) purpose = editPurpose(purpose, typed) },
                label = { Text("Verwendungszweck") }, modifier = Modifier.fillMaxWidth().onPreviewKeyEvent(tabMovesFocus),
                minLines = PURPOSE_MAX_LINES, maxLines = PURPOSE_MAX_LINES,
                readOnly = masked,
                supportingText = { if (!masked) Text("${purpose.length}/$PURPOSE_MAX_CHARS") },
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
            )

            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Echtzeitüberweisung", style = MaterialTheme.typography.bodyLarge)
                    Text("Gutschrift in Sekunden, nur sofortige Ausführung", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Switch(instant, { if (!masked) { instant = it; if (it) date = null } }, enabled = !masked)
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { pickDate = true }, enabled = !masked && !instant) {
                    Text(if (masked) "••••••" else (date?.format(dateFmt) ?: "Ausführung: sofort"))
                }
                if (!masked && date != null) TextButton(onClick = { date = null }) { Text("Zurücksetzen") }
            }

            // Without a bank there is no PIN to ask for; the demo books locally, as it always did.
            if (!state.demoActive) {
                OutlinedTextField(
                    value = if (masked) "••••••" else pin,
                    onValueChange = { if (!masked) pin = it },
                    label = { Text("Banking-PIN") },
                    singleLine = true,
                    readOnly = masked,
                    visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Password),
                    supportingText = { Text("Leer lassen, wenn die PIN im Tresor gespeichert ist") },
                    modifier = Modifier.fillMaxWidth(),
                )
            }

            Row(Modifier.fillMaxWidth().padding(bottom = 24.dp), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
                TextButton(onClick = onDismiss) { Text("Abbrechen") }
                Button(
                    enabled = canSend,
                    onClick = {
                        onSubmit(
                            SepaTransferDraft(accountId!!, recipient.trim(), iban.filter { !it.isWhitespace() }, cents!!, purpose.trim(), instant, date, bic.trim()),
                            pin,
                        )
                    },
                ) { Text(if (state.demoActive) "Testen" else "Weiter zur Freigabe") }
            }
        }
    }

    if (pickDate) {
        val st = rememberDatePickerState(initialSelectedDateMillis = today.plusDays(1).atStartOfDay().toInstant(ZoneOffset.UTC).toEpochMilli())
        AlertDialog(
            onDismissRequest = { pickDate = false },
            confirmButton = {
                TextButton(onClick = {
                    st.selectedDateMillis?.let { ms ->
                        val d = Instant.ofEpochMilli(ms).atZone(ZoneOffset.UTC).toLocalDate()
                        date = d.takeIf { it > today }
                    }
                    pickDate = false
                }) { Text("OK") }
            },
            dismissButton = { TextButton(onClick = { pickDate = false }) { Text("Abbrechen") } },
            text = { DatePicker(state = st, showModeToggle = false) },
        )
    }
}

// ---------------------------------------------------------------------------
// Standing order form (create; the same TAN rail as a transfer)
// ---------------------------------------------------------------------------

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun StandingOrderSheet(
    state: AppUiState,
    today: LocalDate,
    initial: StandingOrderDraft?,
    onDismiss: () -> Unit,
    onSubmit: (StandingOrderDraft, String) -> Unit,
    onLoadTemplates: () -> Unit,
    onSaveTemplate: (TransferTemplate) -> Unit,
    onDeleteTemplate: (Long) -> Unit,
    onClearError: () -> Unit,
) {
    LaunchedEffect(Unit) { onLoadTemplates() }
    val accounts = standingOrderAccounts(state)
    val masked = state.privacyMode
    var accountId by remember(initial) { mutableStateOf(initial?.accountId ?: accounts.firstOrNull()?.id) }
    LaunchedEffect(accounts) { if (accountId == null) accountId = accounts.firstOrNull()?.id }
    var recipient by remember(initial) { mutableStateOf(initial?.recipient.orEmpty()) }
    var iban by remember(initial) { mutableStateOf(initial?.iban?.let(::formatIban).orEmpty()) }
    var bic by remember(initial) { mutableStateOf(initial?.bic.orEmpty()) }
    var amount by remember(initial) {
        val initialCents = initial?.amountCents
        mutableStateOf(initialCents?.let { "%d,%02d".format(it / 100, it % 100) }.orEmpty())
    }
    var purpose by remember(initial) { mutableStateOf(initial?.purpose.orEmpty()) }
    var unit by remember(initial) { mutableStateOf(initial?.unit ?: "M") }
    var intervalText by remember(initial) { mutableStateOf(initial?.interval?.toString() ?: "1") }
    var firstDate by remember(initial) { mutableStateOf(initial?.firstDate ?: today.plusDays(1)) }
    var hasEnd by remember(initial) { mutableStateOf(initial?.lastDate != null) }
    var lastDate by remember(initial) { mutableStateOf(initial?.lastDate ?: today.plusYears(1)) }
    var pickFirst by remember { mutableStateOf(false) }
    var pickLast by remember { mutableStateOf(false) }
    var pin by remember { mutableStateOf("") }

    val cents = parseCents(amount)
    val ibanOk = isValidIban(iban)
    val interval = intervalText.toIntOrNull()
    val intervalOk = interval != null && interval in 1..99
    val nameOk = recipient.trim().length in 1..70
    val firstOk = firstDate > today
    val lastOk = !hasEnd || !lastDate.isBefore(firstDate)
    val purposeOk = purpose.length <= 140
    val canSend = !masked && accounts.any { it.id == accountId } && nameOk && ibanOk && cents != null && cents > 0 &&
        intervalOk && firstOk && lastOk && purposeOk && !state.saving

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    ) {
        excludeWindowFromAutofill()
        Column(
            Modifier.padding(horizontal = 16.dp).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text("Neuer Dauerauftrag", style = MaterialTheme.typography.titleLarge)
            if (masked) {
                Text(
                    "Datenschutzmodus: Die Felder sind schreibgeschützt. Zum Anlegen den Datenschutzmodus ausschalten.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            state.error?.let { message ->
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        message,
                        Modifier.weight(1f),
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodySmall,
                    )
                    TextButton(onClick = onClearError) { Text("OK") }
                }
            }
            TransferTemplatesControl(
                templates = state.transferTemplates,
                draftRecipient = recipient,
                draftIban = iban,
                draftBic = bic,
                draftAmountText = amount,
                draftPurpose = purpose,
                masked = masked,
                errorMessage = state.error,
                onClearError = onClearError,
                onApply = { t ->
                    recipient = t.recipientName
                    iban = formatIban(t.recipientIban)
                    bic = t.recipientBic
                    amount = t.defaultAmountCents?.let { "%d,%02d".format(it / 100, it % 100) }.orEmpty()
                    purpose = t.defaultPurpose
                },
                onSave = onSaveTemplate,
                onDelete = onDeleteTemplate,
            )

            Text("Von Konto", style = MaterialTheme.typography.labelMedium)
            AccountDropdown(accounts, accountId, allowAll = false, onSelect = { accountId = it }, enabled = !masked, masked = masked)

            OutlinedTextField(
                value = if (masked) "••••••" else recipient,
                onValueChange = { if (!masked) recipient = it.take(70) },
                label = { Text("Empfänger") },
                singleLine = true,
                readOnly = masked,
                isError = !masked && recipient.isNotBlank() && !nameOk,
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = if (masked) "•••• •••• ${iban.filter { !it.isWhitespace() }.takeLast(4)}" else iban,
                onValueChange = { raw ->
                    if (!masked) {
                        val next = formatIban(raw)
                        if (next.filter { !it.isWhitespace() } != iban.filter { !it.isWhitespace() }) bic = ""
                        iban = next
                    }
                },
                label = { Text("IBAN") },
                singleLine = true,
                readOnly = masked,
                isError = !masked && iban.isNotBlank() && !ibanOk,
                supportingText = {
                    if (!masked && iban.isNotBlank()) {
                        Text(if (ibanOk) "✓ IBAN-Prüfsumme gültig" else "✗ IBAN-Prüfsumme ungültig – bitte Tippfehler prüfen")
                    }
                },
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = if (masked) "••••••" else bic,
                onValueChange = { if (!masked) bic = it.take(11).uppercase(Locale.ROOT) },
                label = { Text("BIC (optional)") },
                singleLine = true,
                readOnly = masked,
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = if (masked) "••••••" else amount,
                onValueChange = { if (!masked) amount = it },
                label = { Text("Betrag (EUR)") },
                singleLine = true,
                readOnly = masked,
                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Decimal),
                isError = !masked && amount.isNotBlank() && cents == null,
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = if (masked) "••••••" else purpose,
                onValueChange = { if (!masked) purpose = it.take(140) },
                label = { Text("Verwendungszweck") },
                readOnly = masked,
                supportingText = { if (!masked) Text("${purpose.length}/140") },
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )

            Text("Rhythmus", style = MaterialTheme.typography.labelMedium)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(
                    selected = unit == "M",
                    onClick = { if (!masked) unit = "M" },
                    enabled = !masked,
                    label = { Text("Monatlich") },
                )
                FilterChip(
                    selected = unit == "W",
                    onClick = { if (!masked) unit = "W" },
                    enabled = !masked,
                    label = { Text("Wöchentlich") },
                )
            }
            OutlinedTextField(
                value = if (masked) "••" else intervalText,
                onValueChange = { if (!masked) intervalText = it.filter { c -> c.isDigit() }.take(2) },
                label = { Text(if (unit == "W") "Alle … Wochen" else "Alle … Monate") },
                singleLine = true,
                readOnly = masked,
                isError = !masked && intervalText.isNotBlank() && !intervalOk,
                supportingText = { if (!masked && intervalText.isNotBlank() && !intervalOk) Text("Der Rhythmus muss zwischen 1 und 99 liegen.") },
                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Number),
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )

            Text("Erster Termin", style = MaterialTheme.typography.labelMedium)
            OutlinedButton(onClick = { pickFirst = true }, enabled = !masked) {
                Text(if (masked) "••••••" else firstDate.format(dateFmt))
            }
            if (!masked && !firstOk) {
                Text(
                    "Der erste Termin muss in der Zukunft liegen.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Befristet", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                Switch(checked = hasEnd, onCheckedChange = { if (!masked) hasEnd = it }, enabled = !masked)
            }
            if (hasEnd) {
                OutlinedButton(onClick = { pickLast = true }, enabled = !masked) {
                    Text(if (masked) "••••••" else lastDate.format(dateFmt))
                }
                if (!masked && !lastOk) {
                    Text(
                        "Der letzte Termin darf nicht vor dem ersten liegen.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }

            OutlinedTextField(
                value = pin,
                onValueChange = { if (!masked) pin = it },
                label = { Text("Banking-PIN") },
                singleLine = true,
                readOnly = masked,
                visualTransformation = PasswordVisualTransformation(),
                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(keyboardType = KeyboardType.Password),
                supportingText = { Text("Leer lassen, wenn die PIN im Tresor gespeichert ist") },
                modifier = Modifier.fillMaxWidth(),
            )

            Row(
                Modifier.fillMaxWidth().padding(bottom = 24.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TextButton(onClick = onDismiss) { Text("Abbrechen") }
                Button(
                    enabled = canSend,
                    onClick = {
                        val acc = accountId ?: return@Button
                        val centsNow = cents ?: return@Button
                        val intervalNow = interval ?: return@Button
                        onSubmit(
                            StandingOrderDraft(
                                accountId = acc,
                                recipient = recipient.trim(),
                                iban = iban.filter { !it.isWhitespace() },
                                bic = bic.trim(),
                                amountCents = centsNow,
                                purpose = purpose.trim(),
                                firstDate = firstDate,
                                lastDate = if (hasEnd) lastDate else null,
                                unit = unit,
                                interval = intervalNow,
                                execDay = execDayFor(firstDate, unit),
                            ),
                            pin,
                        )
                    },
                ) { Text("Weiter zur Freigabe") }
            }
        }
    }

    if (pickFirst) {
        val st = rememberDatePickerState(
            initialSelectedDateMillis = firstDate.atStartOfDay().toInstant(ZoneOffset.UTC).toEpochMilli(),
        )
        AlertDialog(
            onDismissRequest = { pickFirst = false },
            confirmButton = {
                TextButton(onClick = {
                    st.selectedDateMillis?.let { ms ->
                        firstDate = Instant.ofEpochMilli(ms).atZone(ZoneOffset.UTC).toLocalDate()
                    }
                    pickFirst = false
                }) { Text("OK") }
            },
            dismissButton = { TextButton(onClick = { pickFirst = false }) { Text("Abbrechen") } },
            text = { DatePicker(state = st, showModeToggle = false) },
        )
    }
    if (pickLast) {
        val st = rememberDatePickerState(
            initialSelectedDateMillis = lastDate.atStartOfDay().toInstant(ZoneOffset.UTC).toEpochMilli(),
        )
        AlertDialog(
            onDismissRequest = { pickLast = false },
            confirmButton = {
                TextButton(onClick = {
                    st.selectedDateMillis?.let { ms ->
                        lastDate = Instant.ofEpochMilli(ms).atZone(ZoneOffset.UTC).toLocalDate()
                    }
                    pickLast = false
                }) { Text("OK") }
            },
            dismissButton = { TextButton(onClick = { pickLast = false }) { Text("Abbrechen") } },
            text = { DatePicker(state = st, showModeToggle = false) },
        )
    }
}

// ---------------------------------------------------------------------------
// The bank's side: TAN / push / redirect / name check and the two dim endings
// ---------------------------------------------------------------------------

/**
 * What the bank wants before the order goes out, and what it answered. The ViewModel owns the state
 * machine (`TransferStep`); this only shows the current step and reports the user's input. Closing the
 * sheet is not offered while a session is open: the bank still waits, and a stray tap would look like
 * "nothing happened" while the order is live.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TransferRunDialogs(
    state: AppUiState,
    onSubmitCode: (String) -> Unit,
    onConfirmPayee: () -> Unit,
    onCancel: () -> Unit,
    onDismiss: () -> Unit,
) {
    val challenge = state.transferChallenge
    val payee = state.transferPayee

    if (challenge != null || payee != null) {
        var code by remember(challenge) { mutableStateOf("") }
        val uri = androidx.compose.ui.platform.LocalUriHandler.current
        ModalBottomSheet(
            onDismissRequest = { },
            sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        ) {
            Column(
                Modifier.padding(horizontal = 16.dp).verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text(
                    challenge?.title?.takeIf { it.isNotBlank() } ?: "Empfänger prüfen",
                    style = MaterialTheme.typography.titleLarge,
                )
                if (state.transferBusy) {
                    androidx.compose.material3.LinearProgressIndicator(Modifier.fillMaxWidth())
                }

                if (payee != null) {
                    PayeeCheckBody(payee, masked = state.privacyMode)
                } else if (challenge != null) {
                    if (challenge.methodName.isNotBlank()) {
                        Text(challenge.methodName, style = MaterialTheme.typography.labelLarge)
                    }
                    if (challenge.message.isNotBlank()) Text(challenge.message)

                    when (challenge.kind) {
                        de.girocrab.app.security.ChallengeKind.PUSH,
                        de.girocrab.app.security.ChallengeKind.PROGRESS -> Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            androidx.compose.material3.CircularProgressIndicator(Modifier.size(18.dp))
                            Text("Warten auf die Freigabe in der Bank …")
                        }

                        de.girocrab.app.security.ChallengeKind.IMAGE_CODE -> {
                            val image = challenge.image
                            val bitmap = remember(image) {
                                image?.let { bytes ->
                                    android.graphics.BitmapFactory
                                        .decodeByteArray(bytes, 0, bytes.size)
                                        ?.asImageBitmap()
                                }
                            }
                            if (bitmap != null) {
                                androidx.compose.foundation.Image(
                                    bitmap = bitmap,
                                    contentDescription = "photoTAN-Code",
                                    modifier = Modifier.fillMaxWidth(),
                                    contentScale = androidx.compose.ui.layout.ContentScale.Fit,
                                )
                            }
                        }

                        de.girocrab.app.security.ChallengeKind.REDIRECT -> challenge.redirectUrl?.let { url ->
                            OutlinedButton(onClick = { runCatching { uri.openUri(url) } }) {
                                Text("Bei der Bank öffnen")
                            }
                        }

                        de.girocrab.app.security.ChallengeKind.CODE -> Unit
                    }

                    val needsCode = challenge.kind == de.girocrab.app.security.ChallengeKind.CODE ||
                        challenge.kind == de.girocrab.app.security.ChallengeKind.IMAGE_CODE ||
                        challenge.kind == de.girocrab.app.security.ChallengeKind.REDIRECT
                    if (needsCode) {
                        OutlinedTextField(
                            code,
                            { code = it },
                            label = {
                                Text(
                                    if (challenge.kind == de.girocrab.app.security.ChallengeKind.REDIRECT) {
                                        "Ergebnis der Bank einfügen"
                                    } else {
                                        "TAN"
                                    },
                                )
                            },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    if (challenge.expiresInSeconds != null) {
                        Text(
                            "Gültig noch ${challenge.expiresInSeconds} Sekunden",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }

                Row(
                    Modifier.fillMaxWidth().padding(bottom = 24.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                ) {
                    TextButton(onClick = onCancel, enabled = !state.transferBusy) { Text("Abbrechen") }
                    when {
                        payee != null -> Button(onClick = onConfirmPayee, enabled = !state.transferBusy) {
                            Text("Trotzdem senden")
                        }
                        needsCodeOf(challenge) -> Button(
                            onClick = { onSubmitCode(code) },
                            enabled = code.isNotBlank() && !state.transferBusy,
                        ) { Text("Freigeben") }
                    }
                }
            }
        }
    }

    state.transferDone?.let { line ->
        AlertDialog(
            onDismissRequest = onDismiss,
            confirmButton = { TextButton(onClick = onDismiss) { Text("OK") } },
            text = { Text(line) },
        )
    }

    state.transferSentNotBooked?.let { line ->
        AlertDialog(
            onDismissRequest = onDismiss,
            title = { Text("Gesendet, aber nicht gebucht") },
            text = {
                Text(
                    line + "\n\nDer Auftrag liegt bei der Bank, in der App fehlt die Buchung. Bitte das " +
                        "Konto prüfen und die Überweisung nicht erneut senden — sonst geht sie zweimal raus.",
                )
            },
            confirmButton = { TextButton(onClick = onDismiss) { Text("Verstanden") } },
        )
    }

    state.transferUnknown?.let { unknown ->
        AlertDialog(
            onDismissRequest = onDismiss,
            title = { Text("Status unklar") },
            text = {
                val what = if (state.transferIsStanding) "Der Dauerauftrag" else "Die Überweisung"
                Text(
                    unknown.reason + "\n\n$what kann ausgeführt worden sein. Bitte das Konto prüfen und " +
                        "nicht erneut senden." +
                        if (unknown.endToEndId.isNotBlank()) "\n\nEnde-zu-Ende-Kennung: ${unknown.endToEndId}" else "",
                )
            },
            confirmButton = { TextButton(onClick = onDismiss) { Text("Verstanden") } },
        )
    }

    state.transferInstantDeclined?.let { reason ->
        AlertDialog(
            onDismissRequest = onDismiss,
            title = { Text("Echtzeitüberweisung nicht möglich") },
            text = {
                Text(
                    reason + "\n\nEs wurde nichts gesendet. Die Überweisung lässt sich ohne „Echtzeit“ erneut starten.",
                )
            },
            confirmButton = { TextButton(onClick = onDismiss) { Text("OK") } },
        )
    }

    state.transferCancelNotice?.let { notice ->
        AlertDialog(
            onDismissRequest = onDismiss,
            title = { Text("Abbruch nicht bestätigt") },
            text = {
                Text(
                    describeCancel(notice) + "\n\nDie Bank hat den Auftrag nicht als storniert gemeldet. „Erneut prüfen“ " +
                        "fragt nach, bevor irgendetwas gesendet wird.",
                )
            },
            confirmButton = { TextButton(onClick = onCancel) { Text("Erneut prüfen") } },
            dismissButton = { TextButton(onClick = onDismiss) { Text("Später") } },
        )
    }
}

private fun needsCodeOf(challenge: de.girocrab.app.security.TransferChallenge?): Boolean =
    challenge != null && (
        challenge.kind == de.girocrab.app.security.ChallengeKind.CODE ||
            challenge.kind == de.girocrab.app.security.ChallengeKind.IMAGE_CODE ||
            challenge.kind == de.girocrab.app.security.ChallengeKind.REDIRECT
        )

private fun describeCancel(notice: de.girocrab.app.security.TransferCancel): String = when (notice) {
    is de.girocrab.app.security.TransferCancel.Cancelled -> "Abgebrochen."
    is de.girocrab.app.security.TransferCancel.Pending -> "Die Bank hat den Abbruch angenommen, zeigt den Auftrag aber noch offen: ${notice.reason}"
    is de.girocrab.app.security.TransferCancel.Unknown -> "Keine Antwort auf den Abbruch: ${notice.reason}"
    is de.girocrab.app.security.TransferCancel.Failed -> "Die Bank hat den Abbruch abgelehnt: ${notice.reason}"
}

@Composable
private fun PayeeCheckBody(check: de.girocrab.app.security.PayeeCheck, masked: Boolean) {
    val headline = when (check.result) {
        de.girocrab.app.security.PayeeMatch.MATCH -> "Der Name passt zum Konto."
        de.girocrab.app.security.PayeeMatch.CLOSE_MATCH -> "Der Name passt nur ungefähr."
        de.girocrab.app.security.PayeeMatch.NO_MATCH -> "Der Name passt nicht zum Konto."
        de.girocrab.app.security.PayeeMatch.NOT_POSSIBLE -> "Der Name konnte nicht geprüft werden."
    }
    Text(headline, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.SemiBold)
    // Privacy mode covers this dialog too (#2311 review, CWE-359): it names the account holder and
    // shows the full IBAN, which is exactly what the rest of the app hides.
    if (check.bankName != null) {
        Text("Bei der Bank hinterlegt: ${if (masked) "••••••" else check.bankName}")
    }
    check.reason?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
    check.notice?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
    Text(
        if (masked) "•••• •••• ${check.iban.takeLast(4)}" else formatIban(check.iban),
        style = MaterialTheme.typography.bodySmall,
    )
    Text(
        "Eingegeben: ${if (masked) "••••••" else check.enteredName}",
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun RecipientNotice(check: RecipientCheck?) {
    if (check == null) return
    // A history hit is not a confirmation: it stays in the neutral colour and says where it comes
    // from. Only a differing name is worth a warning, because the IBAN is known under another name.
    val (icon, container) = when (check.result) {
        CheckResult.NoMatch, CheckResult.CloseMatch ->
            Icons.Default.Warning to MaterialTheme.colorScheme.errorContainer
        CheckResult.Match, CheckResult.Unavailable ->
            Icons.Default.Info to MaterialTheme.colorScheme.surfaceVariant
    }
    Surface(
        Modifier.fillMaxWidth(),
        color = container,
        shape = MaterialTheme.shapes.small,
    ) {
        Row(Modifier.padding(10.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(icon, null, Modifier.size(18.dp))
            Spacer(Modifier.width(8.dp))
            Text(recipientCheckText(check), style = MaterialTheme.typography.bodySmall)
        }
    }
}

@Composable
private fun TransferHome(onNew: () -> Unit, onBatch: () -> Unit, onQuickFill: () -> Unit) {
    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text("SEPA-Überweisung", style = MaterialTheme.typography.titleMedium)
        Button(onClick = onNew, modifier = Modifier.fillMaxWidth()) { Text("Neue Überweisung") }
        Text(
            "Die IBAN wird per Prüfsumme kontrolliert; den Namen gleicht die App mit Ihrem Verlauf ab. Die Bank prüft ihn erst bei der Freigabe (Verification of Payee).",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        OutlinedButton(onClick = onQuickFill, modifier = Modifier.fillMaxWidth()) {
            Icon(Icons.Default.QrCodeScanner, null, Modifier.size(18.dp))
            Spacer(Modifier.width(6.dp))
            Text("GiroCode / Rechnung einfügen")
        }
        OutlinedButton(onClick = onBatch, modifier = Modifier.fillMaxWidth()) { Text("Sammelüberweisung") }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun SubscriptionsTab(
    state: AppUiState,
    masked: Boolean,
    onIgnore: (String) -> Unit,
    onReset: (String) -> Unit,
    onSetInterval: (CoreRecurringSeries, RecurrenceInterval) -> Unit,
) {
    val series = state.recurring.sortedBy { it.nextDue }
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item {
            Text(
                "Wiederkehrende Zahlungen, die der Kern aus den Buchungen erkennt oder die du selbst markiert hast. Betrag und nächster Termin kommen aus dem Tresor.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        state.recurringError?.let { error ->
            item { Text(error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
        }
        if (series.isEmpty() && state.recurringError == null) {
            item {
                Text(
                    "Keine wiederkehrenden Zahlungen gefunden. Markiere eine Buchung im Buchungsdetail als wiederkehrend.",
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        }
        items(series, key = { it.seriesKey }) { r ->
            val account = state.data.accounts.firstOrNull { it.id == r.accountId.toString() }
            val accountName = account?.name.orEmpty()
            val currency = account?.currency ?: "EUR"
            Card(
                Modifier.fillMaxWidth(),
                shape = MaterialTheme.shapes.medium,
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
            ) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        Text(
                            if (masked) "••••••" else r.name,
                            fontWeight = FontWeight.Medium,
                            modifier = Modifier.weight(1f),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Spacer(Modifier.width(8.dp))
                        Text(
                            formatMoney(r.amountCents, currency, masked),
                            style = amountTextStyle(MaterialTheme.typography.bodyMedium),
                            maxLines = 1,
                            softWrap = false,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Text(
                        listOfNotNull(
                            intervalLabel(r.interval),
                            r.categoryName.takeIf { it.isNotBlank() },
                            accountName.takeIf { it.isNotBlank() && !masked },
                        ).joinToString(" · "),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Text(
                        "Zuletzt ${r.lastDate.takeIf { it.isNotBlank() } ?: "–"} · nächste ${r.nextDue.takeIf { it.isNotBlank() } ?: "–"} · ${r.occurrences} Buchungen",
                        style = MaterialTheme.typography.labelSmall,
                        color = LocalGiroColors.current.tertiary,
                    )
                    FlowRow(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        // iOS `seriesActions`: fixed interval choices; the series' latest booking
                        // carries the manual mark (`mark_booking_recurring`).
                        var intervalMenu by remember(r.seriesKey) { mutableStateOf(false) }
                        Box {
                            TextButton(
                                onClick = { intervalMenu = true },
                                enabled = !state.recurringPending,
                            ) { Text("Turnus ändern") }
                            DropdownMenu(
                                expanded = intervalMenu,
                                onDismissRequest = { intervalMenu = false },
                            ) {
                                RecurrenceInterval.fixed.forEach { interval ->
                                    val selected = r.interval == interval.coreName
                                    DropdownMenuItem(
                                        text = { Text(interval.label) },
                                        enabled = !state.recurringPending,
                                        leadingIcon = if (selected) {
                                            { Icon(Icons.Default.Check, contentDescription = "Aktuell") }
                                        } else null,
                                        onClick = {
                                            intervalMenu = false
                                            if (!state.recurringPending) onSetInterval(r, interval)
                                        },
                                    )
                                }
                            }
                        }
                        TextButton(
                            onClick = { onIgnore(r.seriesKey) },
                            enabled = !state.recurringPending,
                        ) { Text("Nicht wiederkehrend") }
                        if (r.source == "MANUAL") {
                            TextButton(
                                onClick = { onReset(r.seriesKey) },
                                enabled = !state.recurringPending,
                            ) { Text("Automatisch erkennen") }
                        }
                    }
                }
            }
        }
    }
}
