package de.girocrab.app.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorType
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.Alignment
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.AccountKind
import java.math.BigDecimal
import java.util.Currency
import java.util.Locale

/**
 * Offline account kinds offered by "Neues Offline-Konto" — mirrors iOS
 * `OfflineAccountOptions.kinds` (`OfflineAccountsUI.swift:388`).
 * [Cash], [Savings], and [TimeDeposit] call `Vault::create_offline_account`;
 * [Loan] calls `Vault::create_offline_loan`.
 */
enum class OfflineAccountKindOption(
    val coreKind: String,
    val appKind: AccountKind,
    val label: String,
) {
    Cash("CASH", AccountKind.Cash, "Bargeld"),
    Savings("SAVINGS", AccountKind.Savings, "Sparkonto"),
    TimeDeposit("TIME_DEPOSIT", AccountKind.TimeDeposit, "Festgeld"),
    Loan("LOAN", AccountKind.Loan, "Darlehen / Kredit"),
}

/** ISO 4217 currency codes offered by default — mirrors iOS `OfflineAccountOptions.currencies`. */
val OfflineCurrencies = listOf("EUR", "USD", "CHF", "GBP", "SEK", "DKK", "NOK", "PLN", "CZK")

/** Picker sentinel for entering an arbitrary 3-letter ASCII ISO 4217 currency code. */
const val OFFLINE_CURRENCY_OTHER = "__other"

/**
 * Resolves the currency to create the account with: either a picked ISO code or, when
 * [picked] is [OFFLINE_CURRENCY_OTHER], a validated 3-letter ASCII ISO 4217 code (uppercased).
 * Matches iOS `OfflineAccountOptions.currency(picked:typed:)` and core `clean_currency`.
 */
fun resolveOfflineCurrency(picked: String, typed: String): String? {
    val raw = if (picked == OFFLINE_CURRENCY_OTHER) typed else picked
    val code = raw.trim().uppercase(Locale.ROOT)
    return code.takeIf { it.length == 3 && it.all { ch -> ch in 'A'..'Z' } }
}

internal fun formatOfflineCurrencyLabel(code: String, locale: Locale = Locale.getDefault()): String {
    if (code == OFFLINE_CURRENCY_OTHER) return "Andere …"
    val displayName = runCatching { Currency.getInstance(code).getDisplayName(locale) }.getOrNull()
    return if (!displayName.isNullOrBlank() && displayName != code) "$code – $displayName" else code
}

private fun isThreeDigitGrouped(s: String, sep: Char): Boolean {
    val parts = s.split(sep)
    if (parts.size == 1) return parts[0].isNotEmpty() && parts[0].all { it.isDigit() }
    return parts[0].length in 1..3 &&
        parts[0].all { it.isDigit() } &&
        parts.drop(1).all { p -> p.length == 3 && p.all { it.isDigit() } }
}

/**
 * Parses a signed Euro/currency amount into exact cents using [BigDecimal].
 *
 * Follows the core's `parse_cents` (`girocrab-core/src/money.rs`):
 * - Empty/blank input returns `0L`.
 * - An optional `€` is only stripped at the start or end (never inside the number, so `12€34` is rejected).
 * - With both `.` and `,`, the last separator is the decimal separator (1–2 digits) and the other
 *   must form valid 3-digit thousands groups (`1.234,56` and `1,234.56` both parse to `123456L`).
 * - With a single separator kind, repeated 3-digit groups (`1.234.567`) or a single separator before
 *   exactly 3 digits after 1–3 digits without a leading zero (`1.234`) are treated as thousands
 *   grouping; 1–2 trailing digits are treated as decimal (`12,50`, `12.34`, `-0.99`).
 * - Ambiguous or >2-decimal inputs (e.g. `0.123`, `1234.567`) and `Long` overflow return `null`.
 */
fun parseSignedAmountCents(raw: String): Long? {
    var s = raw.trim()
    if (s.isEmpty()) return 0L

    val hasLeadingEuro = s.startsWith('€')
    val hasTrailingEuro = s.endsWith('€')
    if (hasLeadingEuro && hasTrailingEuro) return null
    if (hasLeadingEuro) s = s.removePrefix("€").trimStart()
    else if (hasTrailingEuro) s = s.removeSuffix("€").trimEnd()
    if (s.isEmpty()) return null

    val negative = when {
        s.startsWith('-') || s.startsWith('\u2212') -> {
            s = s.substring(1).trimStart()
            true
        }
        s.startsWith('+') -> {
            s = s.substring(1).trimStart()
            false
        }
        else -> false
    }
    if (!hasLeadingEuro && !hasTrailingEuro && s.startsWith('€')) {
        s = s.removePrefix("€").trimStart()
    }
    if (s.isEmpty()) return null
    if (!s.all { it.isDigit() || it == '.' || it == ',' }) return null

    val lastDot = s.lastIndexOf('.')
    val lastComma = s.lastIndexOf(',')
    val normalized = when {
        lastDot >= 0 && lastComma >= 0 -> {
            val dec = if (lastDot > lastComma) '.' else ','
            val group = if (dec == '.') ',' else '.'
            val parts = s.split(dec)
            if (parts.size != 2) return null
            val intPart = parts[0]
            val fracPart = parts[1]
            if (fracPart.length !in 1..2 || !fracPart.all { it.isDigit() }) return null
            if (!isThreeDigitGrouped(intPart, group)) return null
            intPart.replace(group.toString(), "") + "." + fracPart
        }
        lastDot >= 0 || lastComma >= 0 -> {
            val sep = if (lastDot >= 0) '.' else ','
            val parts = s.split(sep)
            if (parts.size > 2) {
                if (!isThreeDigitGrouped(s, sep)) return null
                s.replace(sep.toString(), "")
            } else {
                val head = parts[0]
                val tail = parts[1]
                if (head.isEmpty() || tail.isEmpty()) return null
                when (tail.length) {
                    1, 2 -> "$head.$tail"
                    3 -> {
                        val validThousands = head.length in 1..3 && !head.startsWith('0')
                        if (!validThousands) return null
                        head + tail
                    }
                    else -> return null
                }
            }
        }
        else -> s
    }

    return runCatching {
        val bd = BigDecimal(normalized)
        val signed = if (negative) bd.negate() else bd
        signed.movePointRight(2).longValueExact()
    }.getOrNull()
}

/**
 * Combines the parsed amount text with the explicit +/- sign toggle.
 * Preserves an explicitly typed minus sign even when [negative] is false, and never double-negates.
 */
fun resolveSignedOpeningCents(raw: String, negative: Boolean): Long? {
    val parsed = parseSignedAmountCents(raw) ?: return null
    if (parsed == 0L) return 0L
    return if (negative && parsed > 0L) -parsed else parsed
}

/**
 * Removes one leading sign from an amount without parsing or reformatting it, so overflow
 * validation is untouched. A leading `€` may stand before the sign (`€ -50,00`); keep it there.
 */
internal fun stripLeadingAmountSign(raw: String, vararg signs: Char): String {
    val trimmed = raw.trimStart()
    if (trimmed.isEmpty()) return raw
    if (trimmed.startsWith('€')) {
        val afterCurrency = trimmed.substring(1).trimStart()
        if (afterCurrency.isNotEmpty() && afterCurrency[0] in signs) {
            val rest = afterCurrency.substring(1).trimStart()
            return if (rest.isEmpty()) "€" else "€ $rest"
        }
        return raw
    }
    if (trimmed[0] in signs) return trimmed.substring(1).trimStart()
    return raw
}

/** Validated payload produced by [OfflineAccountSheet] when the user taps "Anlegen". */
data class OfflineAccountSubmission(
    val name: String,
    val kind: OfflineAccountKindOption,
    val currency: String,
    val openingCents: Long,
    val loanOriginalCents: Long?,
    val note: String,
)

/** Validates form inputs and builds an [OfflineAccountSubmission], or `null` if not submittable. */
fun buildOfflineAccountSubmission(
    masked: Boolean,
    saving: Boolean,
    name: String,
    kind: OfflineAccountKindOption,
    currencySelection: String,
    customCurrency: String,
    openingText: String,
    openingNegative: Boolean,
    loanOriginalText: String,
    loanRemainingText: String,
    note: String,
): OfflineAccountSubmission? {
    if (masked || saving) return null
    val cleanName = name.trim()
    if (cleanName.isEmpty()) return null
    val currency = resolveOfflineCurrency(currencySelection, customCurrency) ?: return null
    return if (kind == OfflineAccountKindOption.Loan) {
        if (loanOriginalText.isBlank() || loanRemainingText.isBlank()) return null
        val original = parseSignedAmountCents(loanOriginalText)?.takeIf { it > 0L } ?: return null
        val remaining = parseSignedAmountCents(loanRemainingText)?.takeIf { it >= 0L } ?: return null
        OfflineAccountSubmission(
            name = cleanName,
            kind = kind,
            currency = currency,
            openingCents = remaining,
            loanOriginalCents = original,
            note = note.trim(),
        )
    } else {
        val opening = resolveSignedOpeningCents(openingText, openingNegative) ?: return null
        OfflineAccountSubmission(
            name = cleanName,
            kind = kind,
            currency = currency,
            openingCents = opening,
            loanOriginalCents = null,
            note = note.trim(),
        )
    }
}

/**
 * Sheet to create a new offline/manual account (mirrors iOS `OfflineAccountSheet` in
 * `OfflineAccountsUI.swift`).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun OfflineAccountSheet(
    masked: Boolean,
    saving: Boolean,
    error: String? = null,
    onClearError: () -> Unit = {},
    onCreate: (OfflineAccountSubmission) -> Unit,
    onDismiss: () -> Unit,
) {
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var name by rememberSaveable { mutableStateOf("") }
    var kindName by rememberSaveable { mutableStateOf(OfflineAccountKindOption.Cash.name) }
    var currencySelection by rememberSaveable { mutableStateOf("EUR") }
    var customCurrency by rememberSaveable { mutableStateOf("") }
    var openingText by rememberSaveable { mutableStateOf("0,00") }
    var openingNegative by rememberSaveable { mutableStateOf(false) }
    var loanOriginalText by rememberSaveable { mutableStateOf("") }
    var loanRemainingText by rememberSaveable { mutableStateOf("") }
    var note by rememberSaveable { mutableStateOf("") }
    var kindMenuOpen by remember { mutableStateOf(false) }
    var currencyMenuOpen by remember { mutableStateOf(false) }

    val kind = remember(kindName) {
        runCatching { OfflineAccountKindOption.valueOf(kindName) }.getOrDefault(OfflineAccountKindOption.Cash)
    }
    val resolvedCurrency = remember(currencySelection, customCurrency) {
        resolveOfflineCurrency(currencySelection, customCurrency)
    }
    val displayCurrency = resolvedCurrency ?: "—"
    val parsedOpening = remember(openingText, openingNegative) {
        resolveSignedOpeningCents(openingText, openingNegative)
    }
    val parsedLoanOriginal = remember(loanOriginalText) {
        loanOriginalText.takeIf { it.isNotBlank() }?.let(::parseSignedAmountCents)?.takeIf { it > 0L }
    }
    val parsedLoanRemaining = remember(loanRemainingText) {
        loanRemainingText.takeIf { it.isNotBlank() }?.let(::parseSignedAmountCents)?.takeIf { it >= 0L }
    }
    val submission = remember(
        masked, saving, name, kind, currencySelection, customCurrency,
        openingText, openingNegative, loanOriginalText, loanRemainingText, note,
    ) {
        buildOfflineAccountSubmission(
            masked = masked,
            saving = saving,
            name = name,
            kind = kind,
            currencySelection = currencySelection,
            customCurrency = customCurrency,
            openingText = openingText,
            openingNegative = openingNegative,
            loanOriginalText = loanOriginalText,
            loanRemainingText = loanRemainingText,
            note = note,
        )
    }
    val visual = if (masked) PasswordVisualTransformation() else VisualTransformation.None
    // While the core write is running every draft mutation is blocked, not just submitting again.
    val editable = !masked && !saving

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text("Neues Offline-Konto", style = MaterialTheme.typography.titleMedium)
            Text(
                if (masked) {
                    "Zum Anlegen den Datenschutzmodus ausschalten."
                } else {
                    "Für Bargeld oder Konten ohne Bankzugang. Buchungen erfasst du manuell; der Saldo berechnet sich aus Startsaldo und Buchungen."
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            // Der Snackbar der Activity liegt hinter diesem Sheet: ein Kernfehler (z. B. ein
            // zu langer Name) bleibt hier neben dem erhaltenen Entwurf sichtbar (#3676 review).
            error?.let { message ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clip(MaterialTheme.shapes.medium)
                        .background(MaterialTheme.colorScheme.errorContainer)
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        formatAccountEditError(message, masked),
                        Modifier.weight(1f),
                        color = MaterialTheme.colorScheme.onErrorContainer,
                        style = MaterialTheme.typography.bodySmall,
                    )
                    TextButton(onClick = onClearError) { Text("OK") }
                }
            }
            OutlinedTextField(
                value = if (masked) "••••••" else name,
                onValueChange = { if (editable) name = it },
                label = { Text("Name") },
                placeholder = { Text("z. B. ${kind.label}") },
                singleLine = true,
                readOnly = !editable,
                visualTransformation = visual,
                modifier = Modifier.fillMaxWidth(),
            )
            ExposedDropdownMenuBox(
                expanded = kindMenuOpen && editable,
                onExpandedChange = { if (editable) kindMenuOpen = it },
            ) {
                OutlinedTextField(
                    value = kind.label,
                    onValueChange = {},
                    readOnly = true,
                    singleLine = true,
                    label = { Text("Kontoart") },
                    trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(kindMenuOpen) },
                    modifier = Modifier
                        .menuAnchor(MenuAnchorType.PrimaryNotEditable)
                        .fillMaxWidth(),
                )
                ExposedDropdownMenu(
                    expanded = kindMenuOpen && editable,
                    onDismissRequest = { kindMenuOpen = false },
                ) {
                    OfflineAccountKindOption.entries.forEach { option ->
                        DropdownMenuItem(
                            enabled = editable,
                            text = { Text(option.label) },
                            onClick = {
                                kindName = option.name
                                kindMenuOpen = false
                            },
                        )
                    }
                }
            }
            ExposedDropdownMenuBox(
                expanded = currencyMenuOpen && editable,
                onExpandedChange = { if (editable) currencyMenuOpen = it },
            ) {
                OutlinedTextField(
                    value = formatOfflineCurrencyLabel(currencySelection),
                    onValueChange = {},
                    readOnly = true,
                    singleLine = true,
                    label = { Text("Währung") },
                    trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(currencyMenuOpen) },
                    modifier = Modifier
                        .menuAnchor(MenuAnchorType.PrimaryNotEditable)
                        .fillMaxWidth(),
                )
                ExposedDropdownMenu(
                    expanded = currencyMenuOpen && editable,
                    onDismissRequest = { currencyMenuOpen = false },
                ) {
                    OfflineCurrencies.forEach { code ->
                        DropdownMenuItem(
                            enabled = editable,
                            text = { Text(formatOfflineCurrencyLabel(code)) },
                            onClick = {
                                currencySelection = code
                                currencyMenuOpen = false
                            },
                        )
                    }
                    DropdownMenuItem(
                        enabled = editable,
                        text = { Text(formatOfflineCurrencyLabel(OFFLINE_CURRENCY_OTHER)) },
                        onClick = {
                            currencySelection = OFFLINE_CURRENCY_OTHER
                            currencyMenuOpen = false
                        },
                    )
                }
            }
            if (currencySelection == OFFLINE_CURRENCY_OTHER) {
                OutlinedTextField(
                    value = if (masked) "••••" else customCurrency,
                    onValueChange = { if (editable) customCurrency = it },
                    label = { Text("ISO-Code") },
                    placeholder = { Text("z. B. JPY") },
                    singleLine = true,
                    readOnly = !editable,
                    visualTransformation = visual,
                    isError = !masked && customCurrency.isNotBlank() && resolvedCurrency == null,
                    supportingText = if (!masked && customCurrency.isNotBlank() && resolvedCurrency == null) {
                        { Text("Dreistelliger ISO-Code (z. B. JPY)") }
                    } else null,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Characters),
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            if (kind == OfflineAccountKindOption.Loan) {
                OutlinedTextField(
                    value = if (masked) "••••" else loanOriginalText,
                    onValueChange = { if (editable) loanOriginalText = it },
                    label = { Text("Ursprünglicher Kreditbetrag ($displayCurrency)") },
                    singleLine = true,
                    readOnly = !editable,
                    visualTransformation = visual,
                    isError = !masked && loanOriginalText.isNotBlank() && parsedLoanOriginal == null,
                    supportingText = if (!masked && loanOriginalText.isNotBlank() && parsedLoanOriginal == null) {
                        { Text("Bitte positiven Betrag größer als 0 eingeben") }
                    } else null,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = if (masked) "••••" else loanRemainingText,
                    onValueChange = { if (editable) loanRemainingText = it },
                    label = { Text("Restschuld zum Start ($displayCurrency)") },
                    singleLine = true,
                    readOnly = !editable,
                    visualTransformation = visual,
                    isError = !masked && loanRemainingText.isNotBlank() && parsedLoanRemaining == null,
                    supportingText = if (!masked && loanRemainingText.isNotBlank() && parsedLoanRemaining == null) {
                        { Text("Bitte Betrag größer oder gleich 0 eingeben") }
                    } else null,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    modifier = Modifier.fillMaxWidth(),
                )
            } else {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(
                        selected = !openingNegative,
                        enabled = editable,
                        onClick = {
                            openingNegative = false
                            openingText = stripLeadingAmountSign(openingText, '-', '\u2212')
                        },
                        label = { Text("+ Guthaben") },
                    )
                    FilterChip(
                        selected = openingNegative,
                        enabled = editable,
                        onClick = {
                            openingNegative = true
                            openingText = stripLeadingAmountSign(openingText, '+')
                        },
                        label = { Text("− Negativ") },
                    )
                }
                OutlinedTextField(
                    value = if (masked) "••••" else openingText,
                    onValueChange = { if (editable) openingText = it },
                    label = { Text("Startsaldo ($displayCurrency)") },
                    singleLine = true,
                    readOnly = !editable,
                    visualTransformation = visual,
                    isError = !masked && openingText.isNotBlank() && parsedOpening == null,
                    supportingText = if (!masked && openingText.isNotBlank() && parsedOpening == null) {
                        { Text("Bitte gültigen Betrag eingeben (z. B. 0,00 oder 1.234,56)") }
                    } else null,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            OutlinedTextField(
                value = if (masked) "••••••" else note,
                onValueChange = { if (editable) note = it },
                label = { Text("Notiz (optional)") },
                readOnly = !editable,
                visualTransformation = visual,
                minLines = 2,
                maxLines = 4,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
            ) {
                TextButton(onClick = onDismiss) { Text("Abbrechen") }
                Button(
                    enabled = submission != null,
                    onClick = { submission?.let(onCreate) },
                ) { Text("Anlegen") }
            }
        }
    }
}
