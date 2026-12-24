package de.girocrab.app.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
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
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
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

/** Saves the batch rows as flat strings so an open sheet survives recreation. */
private val batchRowsSaver = listSaver<List<BatchRowDraft>, String>(
    save = { rows -> rows.flatMap { listOf(it.name, it.iban, it.bic, it.amountText, it.purpose) } },
    restore = { flat ->
        flat.chunked(5).filter { it.size == 5 }.map { p ->
            BatchRowDraft(name = p[0], iban = p[1], bic = p[2], amountText = p[3], purpose = p[4])
        }.ifEmpty { listOf(BatchRowDraft()) }
    },
)

/** Saves the whole batch draft (rows included) so `retainedBatch` survives process death. */
internal val BatchTransferDraftSaver = listSaver<BatchTransferDraft?, String>(
    save = { draft ->
        if (draft == null) {
            listOf("0")
        } else {
            buildList {
                add("1")
                add(draft.accountId.orEmpty())
                add(if (draft.batchBooking) "1" else "0")
                add(draft.executionDate?.toString().orEmpty())
                draft.rows.forEach { row ->
                    add(row.name)
                    add(row.iban)
                    add(row.bic)
                    add(row.amountText)
                    add(row.purpose)
                }
            }
        }
    },
    restore = { saved ->
        if (saved.getOrNull(0) != "1") {
            null
        } else {
            val rows = saved.drop(4).chunked(5).filter { it.size == 5 }.map { p ->
                BatchRowDraft(name = p[0], iban = p[1], bic = p[2], amountText = p[3], purpose = p[4])
            }
            BatchTransferDraft(
                accountId = saved.getOrNull(1)?.takeIf { it.isNotEmpty() },
                rows = rows.ifEmpty { listOf(BatchRowDraft()) },
                batchBooking = saved.getOrNull(2) == "1",
                executionDate = saved.getOrNull(3)?.takeIf { it.isNotEmpty() }?.let { iso ->
                    runCatching { LocalDate.parse(iso) }.getOrNull()
                },
            )
        }
    },
)

/** Sum of the rows' valid amounts, for the sheet's summary line. */
fun batchRowSummary(rows: List<BatchRowDraft>): String =
    "${rows.count { it.isValid }} von ${rows.size} Zahlungen gültig"

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BatchTransferSheet(
    state: AppUiState,
    initial: BatchTransferDraft? = null,
    today: LocalDate = LocalDate.now(),
    onDismiss: () -> Unit,
    onSubmit: (BatchTransferDraft, String) -> Unit,
) {
    val offered = remember(state.data.accounts) { batchAccounts(state.data.accounts) }
    // Keep a manual selection while the account list refreshes; fall back only if it disappears.
    var pickedAccountId by rememberSaveable(initial) { mutableStateOf(initial?.accountId) }
    val accountId = pickedAccountId?.takeIf { id -> offered.any { it.id == id } }
        ?: offered.firstOrNull { it.id == state.selectedAccountId }?.id
        ?: offered.firstOrNull()?.id
    var rows by rememberSaveable(initial, stateSaver = batchRowsSaver) {
        mutableStateOf(initial?.rows ?: listOf(BatchRowDraft()))
    }
    var batchBooking by rememberSaveable(initial) { mutableStateOf(initial?.batchBooking ?: true) }
    var dateDay by rememberSaveable(initial) { mutableStateOf(initial?.executionDate?.toEpochDay()) }
    val date = dateDay?.let(LocalDate::ofEpochDay)
    var pickDate by remember { mutableStateOf(false) }
    var accountOpen by remember { mutableStateOf(false) }
    var pin by remember { mutableStateOf("") }

    val draft = BatchTransferDraft(accountId, rows, batchBooking, date)
    val problem = draft.problem()
        ?: date?.takeIf { !it.isAfter(today) }?.let { "Ausführungsdatum muss in der Zukunft liegen." }
    val canSend = problem == null && !state.demoActive && !state.transferBusy &&
        !state.collectionBusy && state.debitProgress == null
    val masked = state.privacyMode

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    ) {
        // Die Banking-PIN gehört in den Tresor, nicht in einen Passwortmanager.
        excludeWindowFromAutofill()
        Column(
            Modifier.padding(horizontal = 16.dp).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (state.demoActive) DemoHintBanner()
            Text("Sammelüberweisung", style = MaterialTheme.typography.titleLarge)
            if (state.demoActive) {
                Text(
                    "Im Demo-Tresor werden Sammelüberweisungen nicht an eine Bank gesendet. " +
                        "Zum Senden einen eigenen Tresor öffnen.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            Text("Von Konto", style = MaterialTheme.typography.labelMedium)
            Column {
                OutlinedButton(onClick = { accountOpen = true }) {
                    Text(
                        offered.firstOrNull { it.id == accountId }?.let { "${it.name} · ${it.bankName}" }
                            ?: "Konto wählen",
                        maxLines = 1,
                    )
                }
                DropdownMenu(expanded = accountOpen, onDismissRequest = { accountOpen = false }) {
                    offered.forEach { a ->
                        DropdownMenuItem(
                            text = { Text("${a.name} · ${a.bankName}") },
                            onClick = { pickedAccountId = a.id; accountOpen = false },
                        )
                    }
                }
            }
            if (offered.isEmpty()) {
                Text(
                    "Kein FinTS-Konto mit IBAN vorhanden — Sammelüberweisungen brauchen ein FinTS-Konto.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }

            rows.forEachIndexed { index, row ->
                Card(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text("Zahlung ${index + 1}", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Medium)
                            IconButton(
                                onClick = { rows = rows.filterIndexed { i, _ -> i != index } },
                                enabled = rows.size > 1,
                            ) { Icon(Icons.Default.Delete, "Zeile entfernen") }
                        }
                        OutlinedTextField(
                            value = row.name,
                            onValueChange = { v -> rows = rows.mapIndexed { i, r -> if (i == index) r.copy(name = v) else r } },
                            label = { Text("Empfänger") },
                            singleLine = true,
                            isError = row.name.isNotBlank() && row.nameError != null,
                            supportingText = {
                                if (row.name.isNotBlank()) row.nameError?.let { Text(it) }
                            },
                            modifier = Modifier.fillMaxWidth(),
                        )
                        OutlinedTextField(
                            value = row.iban,
                            onValueChange = { v -> rows = rows.mapIndexed { i, r -> if (i == index) r.copy(iban = formatIban(v)) else r } },
                            label = { Text("IBAN") },
                            singleLine = true,
                            isError = row.iban.isNotBlank() && row.ibanError != null,
                            supportingText = {
                                when {
                                    row.iban.isBlank() -> {}
                                    row.ibanError == null -> Text("✓ IBAN-Prüfsumme gültig")
                                    else -> Text("✗ ${row.ibanError}")
                                }
                            },
                            modifier = Modifier.fillMaxWidth(),
                        )
                        OutlinedTextField(
                            value = row.bic,
                            onValueChange = { v -> rows = rows.mapIndexed { i, r -> if (i == index) r.copy(bic = v.uppercase(Locale.ROOT)) else r } },
                            label = { Text("BIC (optional)") },
                            singleLine = true,
                            isError = row.bic.isNotBlank() && row.bicError != null,
                            supportingText = {
                                when {
                                    row.bic.isBlank() -> {}
                                    row.bicError == null -> Text("✓ BIC gültig")
                                    else -> Text("✗ ${row.bicError}")
                                }
                            },
                            modifier = Modifier.fillMaxWidth(),
                        )
                        OutlinedTextField(
                            value = row.amountText,
                            onValueChange = { v -> rows = rows.mapIndexed { i, r -> if (i == index) r.copy(amountText = v) else r } },
                            label = { Text("Betrag (EUR)") },
                            singleLine = true,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                            isError = row.amountText.isNotBlank() && row.amountError != null,
                            supportingText = {
                                if (row.amountText.isNotBlank()) row.amountError?.let { Text(it) }
                            },
                            modifier = Modifier.fillMaxWidth(),
                        )
                        OutlinedTextField(
                            value = row.purpose,
                            onValueChange = { v -> rows = rows.mapIndexed { i, r -> if (i == index) r.copy(purpose = v) else r } },
                            label = { Text("Verwendungszweck") },
                            isError = row.purposeError != null,
                            supportingText = { Text(row.purposeError ?: "${row.purpose.trim().length}/140") },
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                }
            }

            OutlinedButton(
                onClick = { rows = rows + BatchRowDraft() },
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Zahlung hinzufügen") }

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
                Switch(batchBooking, { batchBooking = it })
            }

            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { pickDate = true }) {
                    Text(date?.format(dateFmt) ?: "Ausführung: sofort")
                }
                if (date != null) TextButton(onClick = { dateDay = null }) { Text("Zurücksetzen") }
            }

            Text(
                "${rows.size} Zahlungen · Summe ${formatMoney(draft.totalCents, masked = masked)} · " +
                    batchRowSummary(rows),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (problem != null) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Icon(Icons.Default.Warning, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.error)
                    Text(problem, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                }
            }

            if (!state.demoActive) {
                OutlinedTextField(
                    value = pin,
                    onValueChange = { pin = it },
                    label = { Text("Banking-PIN") },
                    singleLine = true,
                    visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                    supportingText = { Text("Leer lassen, wenn die PIN im Tresor gespeichert ist") },
                    modifier = Modifier.fillMaxWidth(),
                )
            }

            Row(
                Modifier.fillMaxWidth().padding(bottom = 24.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
            ) {
                TextButton(onClick = onDismiss) { Text("Abbrechen") }
                Button(
                    enabled = canSend,
                    onClick = { onSubmit(draft, pin) },
                ) { Text("Weiter zur Freigabe") }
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
                        if (d.isAfter(today)) dateDay = d.toEpochDay()
                    }
                    pickDate = false
                }) { Text("OK") }
            },
            dismissButton = { TextButton(onClick = { pickDate = false }) { Text("Abbrechen") } },
            text = { DatePicker(state = st, showModeToggle = false) },
        )
    }
}
