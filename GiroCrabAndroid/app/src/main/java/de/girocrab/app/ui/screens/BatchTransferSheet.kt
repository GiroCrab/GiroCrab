package de.girocrab.app.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.SelectableDates
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.batchAccounts
import de.girocrab.app.security.BatchPayment
import de.girocrab.app.security.BatchTransferRequest
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset
import java.util.Locale

/** Largest single payment SEPA allows (`MAX_AMOUNT_CENTS` in the core). */
const val SEPA_MAX_AMOUNT_CENTS = 99_999_999_999L

private val batchRowIdCounter = java.util.concurrent.atomic.AtomicLong(0L)

private fun nextBatchRowId(): Long = batchRowIdCounter.incrementAndGet()

/** ISO 9362 BIC: 4-letter bank, 2-letter country, 2-char location, optional 3-char branch. */
fun isValidBic(raw: String): Boolean =
    raw.trim().matches(Regex("^[A-Za-z]{4}[A-Za-z]{2}[A-Za-z0-9]{2}([A-Za-z0-9]{3})?$"))

/**
 * One row of the batch-transfer editor. Mirrors the iOS `BatchRow`: the same limits the core
 * enforces (recipient 1..70, valid IBAN, amount > 0, purpose at most 140) are checked here so a
 * typo is visible before the whole batch goes to the bank.
 */
data class BatchRowDraft(
    val name: String = "",
    val iban: String = "",
    val bic: String = "",
    val amountText: String = "",
    val purpose: String = "",
    /** Stable Compose key for the lazy batch editor; preserved by [copy]. */
    val id: Long = nextBatchRowId(),
) {
    val cents: Long? get() = parseCents(amountText)

    val nameError: String?
        get() = when {
            name.trim().isEmpty() -> "Empfänger fehlt."
            name.trim().length > 70 -> "Empfänger höchstens 70 Zeichen."
            else -> null
        }

    val ibanError: String?
        get() = when {
            iban.isBlank() -> "IBAN fehlt."
            !isValidIban(iban) -> "IBAN-Prüfsumme ungültig."
            else -> null
        }

    val bicError: String?
        get() = when {
            bic.isBlank() -> null
            !isValidBic(bic) -> "BIC ungültig (8 oder 11 Zeichen, z. B. COBADEFFXXX)."
            else -> null
        }

    val amountError: String?
        get() = when {
            amountText.isBlank() -> "Betrag fehlt."
            cents == null -> "Betrag muss größer als 0 sein."
            cents!! > SEPA_MAX_AMOUNT_CENTS -> "Betrag ist größer als SEPA erlaubt."
            else -> null
        }

    val purposeError: String?
        get() = if (purpose.trim().length > 140) "Verwendungszweck höchstens 140 Zeichen." else null

    /** First validation problem of this row, null when the row can be sent. */
    val error: String? get() = nameError ?: ibanError ?: bicError ?: amountError ?: purposeError

    val isValid: Boolean get() = error == null

    fun toPayment(): BatchPayment? {
        if (!isValid) return null
        return BatchPayment(
            name = name.trim(),
            iban = iban.filter { !it.isWhitespace() },
            bic = bic.trim().uppercase(Locale.ROOT).takeIf { it.isNotEmpty() },
            amountCents = cents!!,
            purpose = purpose.trim(),
        )
    }
}

/** The batch being edited (account, rows, booking style, optional execution date). */
data class BatchTransferDraft(
    val accountId: String? = null,
    val rows: List<BatchRowDraft> = listOf(BatchRowDraft()),
    /** true = one booking for the sum, false = one booking per payment. */
    val batchBooking: Boolean = true,
    val executionDate: LocalDate? = null,
) {
    /** First thing that keeps the draft from being sent, null when it is valid. */
    fun problem(): String? {
        if (accountId.isNullOrBlank() || accountId.toLongOrNull() == null) return "Bitte ein Konto wählen."
        if (rows.isEmpty()) return "Bitte mindestens eine Zahlung anlegen."
        rows.forEachIndexed { index, row ->
            row.error?.let { return "Zeile ${index + 1}: $it" }
        }
        return null
    }

    /** Valid when [problem] is null; `executionDate` goes to the core as `YYYY-MM-DD`. */
    fun toRequest(): BatchTransferRequest? {
        if (problem() != null) return null
        return BatchTransferRequest(
            accountId = accountId!!.toLong(), // problem() checked it parses
            payments = rows.mapNotNull { it.toPayment() },
            batchBooking = batchBooking,
            executionDate = executionDate?.toString(),
        )
    }

    val totalCents: Long get() = rows.sumOf { it.cents ?: 0L }
}

/** Sum of the rows' valid amounts, for the sheet's summary line. */
fun batchRowSummary(rows: List<BatchRowDraft>): String =
    "${rows.count { it.isValid }} von ${rows.size} Zahlungen gültig"

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BatchTransferSheet(
    state: AppUiState,
    today: LocalDate = LocalDate.now(),
    onDismiss: () -> Unit,
    onDraftChange: (BatchTransferDraft) -> Unit,
    onSubmit: (BatchTransferDraft, String) -> Unit,
) {
    // The draft lives in ViewModel memory only and is never written to saved state: recipient
    // names, IBANs, amounts and purposes must not enter the plaintext process-death bundle.
    // Android recreates the ViewModel after process death, so the sheet then opens fresh — the
    // intentional privacy tradeoff that supersedes round-4 findings 1254/1274.
    val offered = remember(state.data.accounts) { batchAccounts(state.data.accounts) }
    // Local editing state is seeded from the ViewModel draft on entry; every edit is handed to
    // the ViewModel as well, so a reopened sheet restores the entries without saved state.
    var draft by remember { mutableStateOf(state.batchDraft ?: BatchTransferDraft()) }
    val updateDraft: (BatchTransferDraft) -> Unit = { next -> draft = next; onDraftChange(next) }
    // Keep a manual selection while the account list refreshes; fall back only if it disappears.
    val accountId = draft.accountId?.takeIf { id -> offered.any { it.id == id } }
        ?: offered.firstOrNull { it.id == state.selectedAccountId }?.id
        ?: offered.firstOrNull()?.id
    val rows = draft.rows
    val batchBooking = draft.batchBooking
    val date = draft.executionDate
    var pickDate by remember { mutableStateOf(false) }
    var accountOpen by remember { mutableStateOf(false) }
    // The PIN belongs to the account that will open the bank session; switching accounts must
    // not carry one connection's PIN over to another bank.
    var pin by remember(accountId) { mutableStateOf("") }

    // The effective account (explicit pick or fallback) is what validation and the core see.
    val effective = draft.copy(accountId = accountId)
    val problem = effective.problem()
        ?: date?.takeIf { !it.isAfter(today) }?.let { "Ausführungsdatum muss in der Zukunft liegen." }
    val masked = state.privacyMode
    val canSend = problem == null && !masked && !state.demoActive && !state.transferBusy &&
        !state.collectionBusy && state.debitProgress == null

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    ) {
        // Die Banking-PIN gehört in den Tresor, nicht in einen Passwortmanager.
        excludeWindowFromAutofill()
        LazyColumn(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (state.demoActive) item { DemoHintBanner() }
            item { Text("Sammelüberweisung", style = MaterialTheme.typography.titleLarge) }
            if (state.demoActive) {
                item {
                    Text(
                        "Im Demo-Tresor werden Sammelüberweisungen nicht an eine Bank gesendet. " +
                            "Zum Senden einen eigenen Tresor öffnen.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }

            item { Text("Von Konto", style = MaterialTheme.typography.labelMedium) }
            item {
                Column {
                    OutlinedButton(onClick = { accountOpen = true }) {
                        Text(
                            offered.firstOrNull { it.id == accountId }?.let {
                                if (masked) "••••••" else "${it.name} · ${it.bankName}"
                            } ?: "Konto wählen",
                            maxLines = 1,
                        )
                    }
                    DropdownMenu(expanded = accountOpen, onDismissRequest = { accountOpen = false }) {
                        offered.forEach { a ->
                            DropdownMenuItem(
                                text = { Text(if (masked) "••••••" else "${a.name} · ${a.bankName}") },
                                onClick = { updateDraft(draft.copy(accountId = a.id)); accountOpen = false },
                            )
                        }
                    }
                }
            }
            if (offered.isEmpty()) {
                item {
                    Text(
                        "Kein FinTS-Konto mit IBAN vorhanden — Sammelüberweisungen brauchen ein FinTS-Konto.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }

            itemsIndexed(rows, key = { _, row -> row.id }) { index, row ->
                Card(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text("Zahlung ${index + 1}", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Medium)
                            IconButton(
                                onClick = { updateDraft(draft.copy(rows = rows.filterIndexed { i, _ -> i != index })) },
                                enabled = rows.size > 1,
                            ) { Icon(Icons.Default.Delete, "Zeile entfernen") }
                        }
                        OutlinedTextField(
                            value = if (masked) "••••••" else row.name,
                            onValueChange = { v -> if (!masked) updateDraft(draft.copy(rows = rows.mapIndexed { i, r -> if (i == index) r.copy(name = v) else r })) },
                            label = { Text("Empfänger") },
                            singleLine = true,
                            enabled = !masked,
                            isError = !masked && row.name.isNotBlank() && row.nameError != null,
                            supportingText = {
                                if (!masked && row.name.isNotBlank()) row.nameError?.let { Text(it) }
                            },
                            modifier = Modifier.fillMaxWidth(),
                        )
                        OutlinedTextField(
                            value = if (masked) "••••••" else row.iban,
                            onValueChange = { v -> if (!masked) updateDraft(draft.copy(rows = rows.mapIndexed { i, r -> if (i == index) r.copy(iban = formatIban(v)) else r })) },
                            label = { Text("IBAN") },
                            singleLine = true,
                            enabled = !masked,
                            isError = !masked && row.iban.isNotBlank() && row.ibanError != null,
                            supportingText = {
                                if (!masked) {
                                    when {
                                        row.iban.isBlank() -> {}
                                        row.ibanError == null -> Text("✓ IBAN-Prüfsumme gültig")
                                        else -> Text("✗ ${row.ibanError}")
                                    }
                                }
                            },
                            modifier = Modifier.fillMaxWidth(),
                        )
                        OutlinedTextField(
                            value = if (masked) "••••••" else row.bic,
                            onValueChange = { v -> if (!masked) updateDraft(draft.copy(rows = rows.mapIndexed { i, r -> if (i == index) r.copy(bic = v.uppercase(Locale.ROOT)) else r })) },
                            label = { Text("BIC (optional)") },
                            singleLine = true,
                            enabled = !masked,
                            isError = !masked && row.bic.isNotBlank() && row.bicError != null,
                            supportingText = {
                                if (!masked) {
                                    when {
                                        row.bic.isBlank() -> {}
                                        row.bicError == null -> Text("✓ BIC gültig")
                                        else -> Text("✗ ${row.bicError}")
                                    }
                                }
                            },
                            modifier = Modifier.fillMaxWidth(),
                        )
                        OutlinedTextField(
                            value = if (masked) "••••••" else row.amountText,
                            onValueChange = { v -> if (!masked) updateDraft(draft.copy(rows = rows.mapIndexed { i, r -> if (i == index) r.copy(amountText = v) else r })) },
                            label = { Text("Betrag (EUR)") },
                            singleLine = true,
                            enabled = !masked,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                            isError = !masked && row.amountText.isNotBlank() && row.amountError != null,
                            supportingText = {
                                if (!masked && row.amountText.isNotBlank()) row.amountError?.let { Text(it) }
                            },
                            modifier = Modifier.fillMaxWidth(),
                        )
                        OutlinedTextField(
                            value = if (masked) "••••••" else row.purpose,
                            onValueChange = { v -> if (!masked) updateDraft(draft.copy(rows = rows.mapIndexed { i, r -> if (i == index) r.copy(purpose = v) else r })) },
                            label = { Text("Verwendungszweck") },
                            enabled = !masked,
                            isError = !masked && row.purposeError != null,
                            supportingText = {
                                if (!masked) Text(row.purposeError ?: "${row.purpose.trim().length}/140")
                            },
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                }
            }

            item {
                OutlinedButton(
                    onClick = { updateDraft(draft.copy(rows = rows + BatchRowDraft())) },
                    modifier = Modifier.fillMaxWidth(),
                ) { Text("Zahlung hinzufügen") }
            }

            item {
                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text("Sammelbuchung", style = MaterialTheme.typography.bodyLarge)
                        Text(
                            if (batchBooking) "Eine Buchung für die Summe" else "Eine Buchung pro Zahlung",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Switch(batchBooking, { updateDraft(draft.copy(batchBooking = it)) })
                }
            }

            item {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(onClick = { pickDate = true }) {
                        Text(date?.format(dateFmt) ?: "Ausführung: sofort")
                    }
                    if (date != null) TextButton(onClick = { updateDraft(draft.copy(executionDate = null)) }) { Text("Zurücksetzen") }
                }
            }

            item {
                Text(
                    "${rows.size} Zahlungen · Summe ${formatMoney(draft.totalCents, masked = masked)} · " +
                        batchRowSummary(rows),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (problem != null) {
                item {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Icon(Icons.Default.Warning, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.error)
                        Text(problem, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                }
            }

            if (!state.demoActive) {
                item {
                    OutlinedTextField(
                        value = if (masked) "••••••" else pin,
                        onValueChange = { if (!masked) pin = it },
                        label = { Text("Banking-PIN") },
                        singleLine = true,
                        enabled = !masked,
                        visualTransformation = PasswordVisualTransformation(),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                        supportingText = { Text("Leer lassen, wenn die PIN im Tresor gespeichert ist") },
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }

            item {
                Row(
                    Modifier.fillMaxWidth().padding(bottom = 24.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                ) {
                    TextButton(onClick = onDismiss) { Text("Abbrechen") }
                    Button(
                        enabled = canSend,
                        onClick = { onSubmit(effective, pin) },
                    ) { Text("Weiter zur Freigabe") }
                }
            }
        }
    }

    if (pickDate) {
        val st = rememberDatePickerState(
            initialSelectedDateMillis = (date?.takeIf { it.isAfter(today) } ?: today.plusDays(1)).atStartOfDay()
                .toInstant(ZoneOffset.UTC).toEpochMilli(),
            selectableDates = object : SelectableDates {
                override fun isSelectableDate(utcTimeMillis: Long): Boolean =
                    Instant.ofEpochMilli(utcTimeMillis).atZone(ZoneOffset.UTC).toLocalDate().isAfter(today)

                override fun isSelectableYear(year: Int): Boolean = year >= today.year
            },
        )
        AlertDialog(
            onDismissRequest = { pickDate = false },
            confirmButton = {
                TextButton(onClick = {
                    st.selectedDateMillis?.let { ms ->
                        val d = Instant.ofEpochMilli(ms).atZone(ZoneOffset.UTC).toLocalDate()
                        // Only a date after today schedules the batch; anything else leaves the
                        // existing execution date untouched (never silently falls back to immediate).
                        if (d.isAfter(today)) updateDraft(draft.copy(executionDate = d))
                    }
                    pickDate = false
                }) { Text("OK") }
            },
            dismissButton = { TextButton(onClick = { pickDate = false }) { Text("Abbrechen") } },
            text = { DatePicker(state = st, showModeToggle = false) },
        )
    }
}
