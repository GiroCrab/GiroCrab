package de.girocrab.app.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.SheetValue
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.DirectDebitMandate
import de.girocrab.app.model.MandateScheme
import de.girocrab.app.model.VaultState
import de.girocrab.app.model.collectableFrom
import de.girocrab.app.model.debitAccounts
import de.girocrab.app.security.CollectionItem
import de.girocrab.app.security.DebitFile
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset

/**
 * One editable line of the collection sheet (iOS `CollectionLine`). The amount is optional only
 * while the line is not included; an included line must carry a positive amount.
 */
data class CollectionLineDraft(
    val mandateId: Long,
    val debtorName: String,
    val reference: String,
    val nextSequence: String,
    val included: Boolean,
    val amountText: String,
    val purpose: String,
    val lastCollection: Boolean,
    /**
     * Why "Einzug vorbereiten" does not tick this line by itself: a collection already submitted
     * and due today or later, or an unclear outcome (`unclearDue`). The user can still tick it.
     */
    val holdReason: String? = null,
    /** Cached parse result: `parseCents` uses BigDecimal and must not rerun on every recomposition. */
    val cents: Long? = parseCents(amountText),
) {
    val error: String?
        get() = when {
            !included -> null
            amountText.isBlank() -> "Betrag fehlt."
            cents == null -> "Betrag muss größer als 0 sein."
            cents!! > SEPA_MAX_AMOUNT_CENTS -> "Betrag ist größer als SEPA erlaubt."
            else -> null
        }

    /** Last collection only changes the sequence of a recurring mandate (`RCUR` -> `FNAL`). */
    fun toItem(): CollectionItem? {
        val amountCents = cents ?: return null
        if (!included || error != null) return null
        return CollectionItem(
            mandateId = mandateId,
            amountCents = amountCents,
            purpose = purpose.trim(),
            lastCollection = lastCollection && nextSequence == "RCUR",
        )
    }
}

/** The collectable mandates of [accountId] as editable sheet lines (default amount and purpose). */
fun collectionLines(
    mandates: List<DirectDebitMandate>,
    accountId: String,
    today: LocalDate = LocalDate.now(),
): List<CollectionLineDraft> =
    mandates.filter { it.collectableFrom(accountId) }.mapNotNull { m ->
        val mandateId = m.id.toLongOrNull() ?: return@mapNotNull null
        val holdReason = when {
            m.unclearDue != null ->
                "Status unklar, bitte bei der Bank prüfen (fällig am ${dateFmt.format(m.unclearDue)})"
            m.lastCollected != null && !m.lastCollected.isBefore(today) ->
                "bereits eingereicht, fällig am ${dateFmt.format(m.lastCollected)}"
            else -> null
        }
        CollectionLineDraft(
            mandateId = mandateId,
            debtorName = m.debtorName,
            reference = m.reference,
            nextSequence = m.nextSequence,
            included = holdReason == null,
            amountText = m.defaultAmountCents.takeIf { it > 0 }?.let { collectionCents(it) }.orEmpty(),
            purpose = m.defaultPurpose,
            lastCollection = false,
            holdReason = holdReason,
        )
    }

/**
 * Merges stored sheet edits over the freshly loaded [sourceLines] by mandate id. A line that
 * carries a hold reason that differs from the stored one is unticked (while keeping its amount
 * and purpose edits): the stored selection was made before this hold was known, so it must not
 * submit the line without a deliberate re-check. A deliberate re-check made after the hold
 * appeared already carries that same reason and stays selected (#4098 review).
 */
internal fun mergeStoredCollectionLines(
    stored: List<CollectionLineDraft>?,
    sourceLines: List<CollectionLineDraft>,
    uncertain: Boolean = false,
): List<CollectionLineDraft> {
    if (uncertain || stored.isNullOrEmpty()) return if (uncertain) emptyList() else sourceLines
    val byId = stored.associateBy { it.mandateId }
    if (sourceLines.none { it.mandateId in byId }) return sourceLines
    return sourceLines.map { source ->
        val line = byId[source.mandateId] ?: return@map source
        val newlyHeld = source.holdReason != null && source.holdReason != line.holdReason
        line.copy(holdReason = source.holdReason, included = line.included && !newlyHeld)
    }
}

/** The included, valid lines as the core's `CollectionItem`s. */
fun collectionItems(lines: List<CollectionLineDraft>): List<CollectionItem> =
    lines.mapNotNull { it.toItem() }

/** Plain German amount form used as the editable default in the sheet (`12,34`). */
fun collectionCents(cents: Long): String = "%d,%02d".format(java.util.Locale.ROOT, cents / 100, cents % 100)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CollectionSheet(
    state: AppUiState,
    today: LocalDate = LocalDate.now(),
    onDismiss: () -> Unit,
    onSelectAccount: (String) -> Unit,
    onSaveCreditorId: (String) -> Unit,
    onEditLines: (List<CollectionLineDraft>) -> Unit,
    onDueChange: (LocalDate) -> Unit,
    onBuild: (Long, List<CollectionItem>, String) -> Unit,
    onSubmit: (Boolean, String) -> Unit,
    onMarkCollected: (String) -> Unit,
    onClearFiles: () -> Unit,
    onExportFile: (DebitFile) -> Unit = {},
    onAcknowledgeUnknown: () -> Unit = {},
) {
    val accounts = remember(state.data.accounts) { debitAccounts(state.data.accounts) }
    val account = accounts.firstOrNull { it.id == state.collectionAccountId }
    val sourceLines = remember(state.collectionAccountId, state.data.mandates, account?.id, today) {
        account?.let { collectionLines(state.data.mandates, it.id, today) } ?: emptyList()
    }
    // An unknown bank outcome must not fall back to these default lines: they would come back
    // selected with valid default amounts and could resend mandates the bank may have accepted.
    val uncertainAccountId = state.collectionAccountId
    val uncertain = uncertainAccountId != null && uncertainAccountId in state.collectionUncertainAccountIds
    // Edited lines and the due date are kept in ViewModel memory (not saved state): a failed
    // submission or a recreated composition returns to the user's entries instead of mandate
    // defaults, while the payment data never enters the plaintext process-death bundle (1312).
    // Merge stored edits over the current account's mandates by id: an account switch or a newly
    // collectable mandate must not show an empty or stale subset; when none of the stored lines
    // belongs to this account, start fresh from sourceLines.
    val editedLines = mergeStoredCollectionLines(state.collectionLines, sourceLines, uncertain)
    val due = state.collectionDraftDue
        ?: state.collectionDue?.let { runCatching { LocalDate.parse(it) }.getOrNull() }
        ?: today.plusDays(5)
    var pickDate by remember { mutableStateOf(false) }
    var accountOpen by remember { mutableStateOf(false) }
    var creditorText by remember(state.collectionAccountId, state.creditorId) {
        mutableStateOf(state.creditorId.orEmpty())
    }
    val own = state.vaultState == VaultState.Own && !state.demoActive
    var b2bConfirmed by remember(state.collectionAccountId, state.collectionFiles, own) {
        mutableStateOf(false)
    }
    // Banking PIN belongs to one built collection of one vault; clearing files, switching
    // account or re-locking must not leave a PIN for a later, different submission.
    var pin by remember(state.collectionAccountId, state.collectionFiles, own) { mutableStateOf("") }

    val dueIso = due.toString()
    val items = collectionItems(editedLines)
    val includedCount = editedLines.count { it.included }
    val invalidCount = editedLines.count { it.included && it.error != null }
    val totalCents = editedLines.sumOf { if (it.included && it.error == null) it.cents ?: 0L else 0L }
    val files = state.collectionFiles
    val hasB2b = files.any { it.scheme == MandateScheme.B2b }
    val busy = state.collectionBusy || state.saving || state.transferBusy || state.debitProgress != null
    val masked = state.privacyMode
    val canBuild = own && !masked && account?.id?.toLongOrNull() != null && !uncertain && !due.isBefore(today) && !busy &&
        files.isEmpty() &&
        !state.creditorId.isNullOrBlank() &&
        creditorText?.trim() == state.creditorId.orEmpty() &&
        includedCount > 0 && invalidCount == 0
    val canSubmit = own && !masked && !uncertain && files.isNotEmpty() && !busy && !(hasB2b && !b2bConfirmed)
    val canMark = own && !masked && !uncertain && files.isNotEmpty() && !busy

    // Ignoring onDismissRequest while busy does not keep a ModalBottomSheet visible: it would
    // still animate to Hidden while collectionOpen stays true, and the remembered sheet state
    // would stay hidden when the sheet is opened again (1314). Block the Hidden transition while
    // a write/build/submission is in flight and read the current busy flag through the state.
    val busyState = rememberUpdatedState(busy)
    val sheetState = rememberModalBottomSheetState(
        skipPartiallyExpanded = true,
        confirmValueChange = { value -> value != SheetValue.Hidden || !busyState.value },
    )

    ModalBottomSheet(
        onDismissRequest = { if (!busyState.value) onDismiss() },
        sheetState = sheetState,
    ) {
        excludeWindowFromAutofill()
        LazyColumn(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (state.demoActive) item { DemoHintBanner() }
            item { Text("Einzug vorbereiten", style = MaterialTheme.typography.titleLarge) }
            if (!own) {
                item {
                    Text(
                        "Lastschriften lassen sich nur mit einem eigenen Tresor und einem FinTS-Konto " +
                            "erzeugen und einreichen. Im Demo-Tresor wird nichts gesendet.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }

            item {
                Text("Gläubigerkonto", style = MaterialTheme.typography.labelMedium)
                Column {
                    OutlinedButton(
                        onClick = { accountOpen = true },
                        enabled = own && !busy && files.isEmpty(),
                    ) {
                        Text(
                            account?.let { if (masked) "••••••" else "${it.name} · ${it.bankName}" }
                                ?: "Konto wählen",
                            maxLines = 1,
                        )
                    }
                    DropdownMenu(expanded = accountOpen, onDismissRequest = { accountOpen = false }) {
                        accounts.forEach { a ->
                            DropdownMenuItem(
                                text = { Text(if (masked) "••••••" else "${a.name} · ${a.bankName}") },
                                onClick = { accountOpen = false; onSelectAccount(a.id) },
                            )
                        }
                    }
                }
            }
            if (account == null) {
                item {
                    Text(
                        "Kein aktives FinTS-Girokonto mit IBAN vorhanden.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }

            if (account != null) {
                item {
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        OutlinedTextField(
                            value = if (masked) "••••••" else creditorText,
                            onValueChange = { if (!masked) creditorText = it },
                            label = { Text("Gläubiger-ID") },
                            singleLine = true,
                            // Built files embed the stored id; editing stays locked until they are discarded.
                            enabled = own && !busy && !masked && files.isEmpty() && state.creditorId != null,
                            supportingText = {
                                Text(
                                    when {
                                        masked -> "Im Datenschutzmodus ausgeblendet"
                                        !own -> "Nur im eigenen Tresor"
                                        state.creditorId == null -> "wird gelesen …"
                                        state.creditorId.isNullOrBlank() -> "Noch keine Gläubiger-ID hinterlegt"
                                        files.isNotEmpty() -> "Erst „Zeilen bearbeiten“, um sie zu ändern"
                                        else -> "SEPA-Gläubiger-ID des Kontos"
                                    },
                                )
                            },
                            modifier = Modifier.weight(1f),
                        )
                        OutlinedButton(
                            onClick = { onSaveCreditorId(creditorText.trim()) },
                            enabled = own && !busy && !masked && files.isEmpty() &&
                                creditorText.trim() != state.creditorId.orEmpty(),
                        ) { Text("Speichern") }
                    }
                }
            }

            state.collectionError?.let { error ->
                item {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Icon(Icons.Default.Warning, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.error)
                        Text(error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                }
            }

            if (files.isEmpty()) {
                if (uncertain) {
                    item {
                        Text(
                            "Der vorige Einzug dieses Kontos ist beim Abgleich mit der Bank noch " +
                                "ungeklärt. Bitte im Online-Banking prüfen, ob er angenommen wurde — " +
                                "erst danach lassen sich wieder Dateien vorbereiten.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    item {
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                        ) {
                            TextButton(onClick = onDismiss, enabled = !busy) { Text("Schließen") }
                            OutlinedButton(
                                onClick = onAcknowledgeUnknown,
                                enabled = own && !busy && !masked,
                            ) { Text("Im Online-Banking geprüft") }
                        }
                    }
                } else {
                item {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton(onClick = { pickDate = true }, enabled = own && !busy) {
                            Text("Fälligkeit: ${due.format(dateFmt)}")
                        }
                    }
                }

                if (editedLines.isEmpty()) {
                    item {
                        Text(
                            "Für dieses Konto gibt es keine einziehbaren Mandate (aktiv und noch nicht " +
                                "eingezogen bei einmaligen Mandaten).",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                items(editedLines, key = { it.mandateId }) { line ->
                    Card(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Row(
                                Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                Checkbox(
                                    checked = line.included,
                                    onCheckedChange = { on ->
                                        onEditLines(editedLines.map { if (it.mandateId == line.mandateId) it.copy(included = on) else it })
                                    },
                                    enabled = !busy && !masked,
                                )
                                Column(Modifier.weight(1f)) {
                                    Text(
                                        if (masked) "••••••" else line.debtorName,
                                        fontWeight = FontWeight.Medium,
                                        maxLines = 1,
                                    )
                                    Text(
                                        "${if (masked) "••••" else line.reference} · ${line.nextSequence}",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                    if (!masked) {
                                        line.holdReason?.let {
                                            Text(
                                                it,
                                                style = MaterialTheme.typography.labelSmall,
                                                color = MaterialTheme.colorScheme.error,
                                            )
                                        }
                                    }
                                }
                            }
                            Row(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                OutlinedTextField(
                                    value = if (masked) "••••••" else line.amountText,
                                    onValueChange = { v ->
                                        if (!masked) {
                                            val capped = v.take(24)
                                            onEditLines(editedLines.map {
                                                if (it.mandateId == line.mandateId) {
                                                    it.copy(amountText = capped, cents = parseCents(capped))
                                                } else it
                                            })
                                        }
                                    },
                                    label = { Text("Betrag") },
                                    singleLine = true,
                                    enabled = line.included && !busy && !masked,
                                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                                    isError = !masked && line.included && line.amountText.isNotBlank() && line.error != null,
                                    supportingText = {
                                        if (!masked && line.included && line.amountText.isNotBlank()) {
                                            line.error?.let { Text(it) }
                                        }
                                    },
                                    modifier = Modifier.weight(1f),
                                )
                                OutlinedTextField(
                                    value = if (masked) "••••••" else line.purpose,
                                    onValueChange = { v ->
                                        if (!masked) {
                                            onEditLines(editedLines.map { if (it.mandateId == line.mandateId) it.copy(purpose = v.take(140)) else it })
                                        }
                                    },
                                    label = { Text("Verwendungszweck") },
                                    singleLine = true,
                                    enabled = line.included && !busy && !masked,
                                    modifier = Modifier.weight(1f),
                                )
                            }
                            if (line.nextSequence == "RCUR") {
                                Row(
                                    Modifier.fillMaxWidth(),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                ) {
                                    Text("Letzter Einzug (FNAL)", style = MaterialTheme.typography.bodySmall)
                                    Switch(
                                        checked = line.lastCollection,
                                        onCheckedChange = { on ->
                                            onEditLines(editedLines.map { if (it.mandateId == line.mandateId) it.copy(lastCollection = on) else it })
                                        },
                                        enabled = line.included && !busy && !masked,
                                    )
                                }
                            }
                        }
                    }
                }

                item {
                    Text(
                        "$includedCount Lastschriften · Summe ${formatMoney(totalCents, masked = masked)}" +
                            if (invalidCount > 0) " · $invalidCount mit ungültigem Betrag" else "",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }

                item {
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                    ) {
                        TextButton(onClick = onDismiss, enabled = !busy) { Text("Schließen") }
                        Button(
                            onClick = {
                                val id = account?.id?.toLongOrNull() ?: return@Button
                                onBuild(id, items, dueIso)
                            },
                            enabled = canBuild,
                        ) { Text(if (state.collectionBusy) "Erzeuge Dateien …" else "Dateien erzeugen") }
                    }
                }
                }
            } else {
                if (uncertain) {
                    item {
                        Text(
                            "Der vorige Einzug dieses Kontos ist beim Abgleich mit der Bank noch " +
                                "ungeklärt. Bitte im Online-Banking prüfen, ob er angenommen wurde — " +
                                "erst danach lassen sich die Dateien weiter bearbeiten oder einreichen.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    item {
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                        ) {
                            TextButton(onClick = onDismiss, enabled = !busy) { Text("Schließen") }
                            OutlinedButton(
                                onClick = onAcknowledgeUnknown,
                                enabled = own && !busy && !masked,
                            ) { Text("Im Online-Banking geprüft") }
                        }
                    }
                }
                item { Text("Dateien", style = MaterialTheme.typography.titleMedium) }
                items(files) { file ->
                    Card(
                        Modifier.fillMaxWidth().clickable(enabled = own && !busy && !masked && !uncertain) { onExportFile(file) },
                    ) {
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Row(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    file.fileName,
                                    fontWeight = FontWeight.Medium,
                                    style = MaterialTheme.typography.bodyMedium,
                                    modifier = Modifier.weight(1f),
                                )
                                TextButton(
                                    onClick = { onExportFile(file) },
                                    enabled = own && !busy && !masked && !uncertain,
                                ) { Text("Speichern") }
                            }
                            Text(
                                "${file.scheme.uiLabel} · ${file.sequence} · ${file.count} Lastschriften · " +
                                    formatMoney(file.totalCents, masked = masked),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }

                item {
                    TextButton(
                        onClick = onClearFiles,
                        enabled = own && !busy && !uncertain,
                    ) { Text("Zeilen bearbeiten") }
                }
                if (own) {
                    if (hasB2b) {
                        item {
                            Row(
                                Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Text(
                                    "Die Firmenlastschrift-Mandate sind bei den Banken der Zahlungspflichtigen hinterlegt",
                                    style = MaterialTheme.typography.bodySmall,
                                    modifier = Modifier.weight(1f),
                                )
                                Switch(
                                    checked = b2bConfirmed,
                                    onCheckedChange = { b2bConfirmed = it },
                                    enabled = !busy && !uncertain && !masked,
                                )
                            }
                        }
                    }
                    item {
                        OutlinedTextField(
                            value = if (masked) "••••••" else pin,
                            onValueChange = { if (!masked) pin = it },
                            label = { Text("Banking-PIN") },
                            singleLine = true,
                            enabled = !busy && !uncertain && !masked,
                            visualTransformation = PasswordVisualTransformation(),
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                            supportingText = { Text("Leer lassen, wenn die PIN im Tresor gespeichert ist") },
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    state.debitProgress?.let { progress ->
                        item {
                            Text(
                                "Datei ${progress.done + 1} von ${progress.total} wird eingereicht …",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.primary,
                            )
                        }
                    }
                    item {
                        Text(
                            "GiroCrab reicht jede Datei bei der Bank ein; du bestätigst jede mit einer TAN. " +
                                "Danach stehen die Einzüge unter „Geplant“ und die Mandate laufen als Folgeeinzug weiter. " +
                                "Die Bank prüft Mandate und Gläubiger-ID selbst.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    item {
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                        ) {
                            TextButton(onClick = onDismiss, enabled = !busy) { Text("Schließen") }
                            OutlinedButton(
                                onClick = { onMarkCollected(dueIso) },
                                enabled = canMark,
                            ) { Text("Als eingezogen markieren") }
                            Button(
                                onClick = {
                                    val submittedPin = pin
                                    pin = ""
                                    onSubmit(b2bConfirmed, submittedPin)
                                },
                                enabled = canSubmit,
                            ) { Text("Bei der Bank einreichen") }
                        }
                    }
                    item {
                        Text(
                            "Alternativ reichst du die Dateien selbst bei deiner Bank ein und markierst " +
                                "die Mandate danach als eingezogen, damit der nächste Einzug als Folgeeinzug läuft.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                } else {
                    item {
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End),
                        ) {
                            TextButton(onClick = onDismiss, enabled = !busy) { Text("Schließen") }
                        }
                    }
                }
            }
            item { Spacer(Modifier.padding(bottom = 16.dp)) }
        }
    }

    if (pickDate) {
        val st = rememberDatePickerState(
            initialSelectedDateMillis = maxOf(due, today).atStartOfDay().toInstant(ZoneOffset.UTC).toEpochMilli(),
            selectableDates = object : SelectableDates {
                override fun isSelectableDate(utcTimeMillis: Long): Boolean =
                    !Instant.ofEpochMilli(utcTimeMillis).atZone(ZoneOffset.UTC).toLocalDate().isBefore(today)

                override fun isSelectableYear(year: Int): Boolean = year >= today.year
            },
        )
        AlertDialog(
            onDismissRequest = { pickDate = false },
            confirmButton = {
                TextButton(onClick = {
                    st.selectedDateMillis?.let { ms ->
                        val d = Instant.ofEpochMilli(ms).atZone(ZoneOffset.UTC).toLocalDate()
                        val picked = d.takeIf { it >= today }
                        if (picked != null) onDueChange(picked)
                    }
                    pickDate = false
                }) { Text("OK") }
            },
            dismissButton = { TextButton(onClick = { pickDate = false }) { Text("Abbrechen") } },
            text = { DatePicker(state = st, showModeToggle = false) },
        )
    }
}
