package de.girocrab.app.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountEditDraft
import de.girocrab.app.model.AccountEditField
import de.girocrab.app.model.AccountKind
import java.util.Locale

/** Die zwölf Farben aus `ACCOUNT_COLOR_PALETTE` im Kern (`user_groups.rs`), in derselben Reihenfolge. */
private val ACCOUNT_COLORS = listOf(
    "#2563EB", "#D97706", "#059669", "#DC2626", "#C026D3", "#65A30D",
    "#DB2777", "#7C3AED", "#0891B2", "#EA580C", "#4F46E5", "#0D9488",
)

private val editedFieldsSaver = listSaver<Set<AccountEditField>, String>(
    save = { it.map(AccountEditField::name) },
    restore = { names ->
        names.mapNotNull { runCatching { AccountEditField.valueOf(it) }.getOrNull() }.toSet()
    },
)

/** Fehlertext im Konto-Editor; im Privatsphäre-Modus ohne Kernmeldung, die Kontodaten enthalten kann. */
internal fun formatAccountEditError(message: String, privacyMode: Boolean): String =
    if (privacyMode) "Aktion nicht möglich. Details sind im Privatsphäre-Modus ausgeblendet."
    else message

/** Im Privatsphäre-Modus stehen nur Punkte da: kein Lesen, kein Kopieren, kein Editieren. */
internal fun accountEditDisplay(raw: String, privacyMode: Boolean): String =
    if (privacyMode) "••••••" else raw

internal fun accountEditReadOnly(privacyMode: Boolean, editable: Boolean = true): Boolean =
    privacyMode || !editable

private fun argb(hex: String): Long = 0xFF000000L or hex.removePrefix("#").toLongOrNull(16)!!

/**
 * Exakte Cent-Formatierung ohne Double-Umweg: oberhalb von 2^53 Cent verliert ein `Double`
 * einzelne Cent und ein uneditierter Entwurf würde beim Speichern einen verschobenen Wert
 * zurückschreiben. Ganze und Nachkommastellen bleiben auch bei `Long.MIN_VALUE` im Long-Bereich.
 */
internal fun centsInput(cents: Long): String =
    (if (cents < 0) "-" else "") +
        String.format(Locale.ROOT, "%d,%02d", kotlin.math.abs(cents / 100), kotlin.math.abs(cents % 100))

/**
 * 4.2 Konten pflegen: Stammdaten eines Kontos, gespiegelt an iOS `SidebarView`/`AccountSettingsView`.
 * Der eigene Tresor schreibt über den Kern, die Demo ändert lokal. Abgelehnte Schreibvorgänge
 * erscheinen als Fehlertext im Sheet statt hinter dem Modal im Snackbar der Activity zu verschwinden.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AccountEditSheet(
    account: Account,
    privacyMode: Boolean = false,
    error: String? = null,
    onClearError: () -> Unit = {},
    onDismiss: () -> Unit,
    onSave: (AccountEditDraft) -> Unit,
    onCorrect: (Long) -> Unit,
) {
    var name by rememberSaveable(account.id) { mutableStateOf(account.name) }
    var owner by rememberSaveable(account.id) { mutableStateOf(account.holder) }
    var iban by rememberSaveable(account.id) { mutableStateOf(account.iban ?: "") }
    var includeInTotal by rememberSaveable(account.id) { mutableStateOf(account.includeInTotal) }
    var note by rememberSaveable(account.id) { mutableStateOf(account.note) }
    // null = die Standardfarbe des Kerns zurücksetzen, statt eine Farbe zu schreiben.
    var color by rememberSaveable(account.id) { mutableStateOf<Long?>(account.colorHex) }
    var archived by rememberSaveable(account.id) { mutableStateOf(account.archived) }
    var kind by rememberSaveable(account.id) { mutableStateOf(account.kind) }
    var kindMenuOpen by remember(account.id) { mutableStateOf(false) }
    var confirmArchive by remember(account.id) { mutableStateOf(false) }
    var opening by remember(account.id) {
        mutableStateOf(account.openingBalanceCents?.let(::centsInput) ?: "")
    }
    var correctionTarget by remember(account.id) { mutableStateOf("") }
    var confirmCorrection by remember(account.id) { mutableStateOf(false) }
    // Dirty-Felder überleben Rotation und Prozess-Tod: ein nicht angefasster Entwurf darf einen
    // während des offenen Sheets nachgeladenen Kernwert (z. B. Inhaber aus dem Bank-Sync) nicht
    // überschreiben (#3670 review).
    var editedFields by rememberSaveable(account.id, stateSaver = editedFieldsSaver) {
        mutableStateOf(emptySet<AccountEditField>())
    }
    fun markEdited(field: AccountEditField) {
        editedFields = editedFields + field
    }
    val showOpening = account.balanceDerived && !account.archived
    // Der Kern prüft selbst; wir blenden den Knopf nur dort ein, wo er nicht sicher scheitert.
    val canCorrect = account.connectionId == null && !account.archived &&
        account.kind != AccountKind.Depot && account.kind != AccountKind.Loan
    val openingCents = parseBalanceCents(opening)
    val correctionCents = parseBalanceCents(correctionTarget)
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)
                .statusBarsPadding().navigationBarsPadding().padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text("Konto bearbeiten", style = MaterialTheme.typography.titleLarge)
            Text(
                "Name, Inhaber und IBAN liegen im Tresor; Änderungen werden direkt gespeichert.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            // Der Snackbar der Activity liegt hinter diesem Sheet; ein abgelehnter Write oder eine
            // gescheiterte Saldokorrektur bleibt hier sichtbar, ohne das Sheet zu schließen (#3670 review).
            error?.let { message ->
                Row(
                    Modifier.fillMaxWidth()
                        .clip(MaterialTheme.shapes.medium)
                        .background(MaterialTheme.colorScheme.errorContainer)
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        formatAccountEditError(message, privacyMode),
                        Modifier.weight(1f),
                        color = MaterialTheme.colorScheme.onErrorContainer,
                        style = MaterialTheme.typography.bodySmall,
                    )
                    TextButton(onClick = onClearError) { Text("OK") }
                }
            }
            // Im Datenschutzmodus stehen nur Punkte da: kein Lesen, kein Kopieren, kein Editieren.
            // Der echte Entwurf bleibt im State, damit ein unveränderter Speichern nichts schreibt.
            val hiddenHint: @Composable () -> Unit = { Text("Zum Bearbeiten den Datenschutzmodus ausschalten.") }
            OutlinedTextField(
                value = accountEditDisplay(name, privacyMode),
                onValueChange = { if (!privacyMode) { name = it; markEdited(AccountEditField.Name) } },
                label = { Text("Name") },
                singleLine = true,
                readOnly = accountEditReadOnly(privacyMode),
                supportingText = if (privacyMode) hiddenHint else null,
                visualTransformation = if (privacyMode) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = accountEditDisplay(owner, privacyMode),
                onValueChange = { if (!privacyMode) { owner = it; markEdited(AccountEditField.Owner) } },
                label = { Text("Kontoinhaber") },
                singleLine = true,
                readOnly = accountEditReadOnly(privacyMode),
                supportingText = if (privacyMode) hiddenHint else null,
                visualTransformation = if (privacyMode) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = accountEditDisplay(iban, privacyMode),
                onValueChange = { if (!privacyMode) { iban = it; markEdited(AccountEditField.Iban) } },
                label = { Text("IBAN") },
                singleLine = true,
                readOnly = accountEditReadOnly(privacyMode, account.ibanEditable),
                supportingText = when {
                    privacyMode -> hiddenHint
                    !account.ibanEditable -> { { Text("Die IBAN kommt von der Bank.") } }
                    else -> null
                },
                visualTransformation = if (privacyMode) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("In Gesamtsummen einbeziehen", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                Switch(
                    checked = includeInTotal,
                    onCheckedChange = { includeInTotal = it; markEdited(AccountEditField.IncludeInTotal) },
                )
            }
            OutlinedTextField(
                value = accountEditDisplay(note, privacyMode),
                onValueChange = { if (!privacyMode) { note = it; markEdited(AccountEditField.Note) } },
                label = { Text("Notiz") },
                supportingText = when {
                    privacyMode -> hiddenHint
                    else -> { { Text("Erscheint unter dem Kontonamen.") } }
                },
                maxLines = 3,
                readOnly = accountEditReadOnly(privacyMode),
                visualTransformation = if (privacyMode) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )
            if (showOpening) {
                OutlinedTextField(
                    value = accountEditDisplay(opening, privacyMode),
                    onValueChange = { if (!privacyMode) { opening = it; markEdited(AccountEditField.OpeningBalance) } },
                    label = { Text("Startsaldo") },
                    supportingText = {
                        Text(
                            if (privacyMode) "Zum Bearbeiten den Datenschutzmodus ausschalten."
                            else "Leer löscht das Startsaldo.",
                        )
                    },
                    isError = !privacyMode && opening.isNotBlank() && openingCents == null,
                    singleLine = true,
                    readOnly = accountEditReadOnly(privacyMode),
                    visualTransformation = if (privacyMode) PasswordVisualTransformation() else VisualTransformation.None,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
            if (canCorrect) {
                Text("Saldo korrigieren", style = MaterialTheme.typography.titleSmall)
                OutlinedTextField(
                    value = accountEditDisplay(correctionTarget, privacyMode),
                    onValueChange = { if (!privacyMode) correctionTarget = it },
                    label = { Text("Neuer Saldo") },
                    supportingText = {
                        Text(
                            if (privacyMode) "Zum Bearbeiten den Datenschutzmodus ausschalten."
                            else "Die Differenz wird als eigene Buchung angelegt.",
                        )
                    },
                    isError = !privacyMode && correctionTarget.isNotBlank() && correctionCents == null,
                    singleLine = true,
                    readOnly = privacyMode,
                    visualTransformation = if (privacyMode) PasswordVisualTransformation() else VisualTransformation.None,
                    modifier = Modifier.fillMaxWidth(),
                )
                TextButton(
                    enabled = !privacyMode && correctionCents != null,
                    onClick = { confirmCorrection = true },
                    contentPadding = PaddingValues(
                        horizontal = 0.dp,
                        vertical = ButtonDefaults.TextButtonContentPadding.calculateTopPadding(),
                    ),
                ) { Text("Korrekturbuchung anlegen") }
            }

            Text("Farbe", style = MaterialTheme.typography.titleSmall)
            ACCOUNT_COLORS.chunked(6).forEach { row ->
                Row(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    row.forEach { hex ->
                        val value = argb(hex)
                        Box(
                            Modifier
                                .size(30.dp)
                                .clip(CircleShape)
                                .background(Color(value))
                                .selectable(
                                    selected = color == value,
                                    onClick = { color = value; markEdited(AccountEditField.Color) },
                                )
                                .semantics(mergeDescendants = true) {
                                    contentDescription = "Farbe $hex"
                                    stateDescription = if (color == value) "ausgewählt" else "nicht ausgewählt"
                                }
                                .then(
                                    if (color == value) {
                                        Modifier.border(2.dp, MaterialTheme.colorScheme.onSurface, CircleShape)
                                    } else Modifier,
                                ),
                        )
                    }
                }
            }
            TextButton(
                onClick = { color = null; markEdited(AccountEditField.Color) },
                contentPadding = PaddingValues(
                    horizontal = 0.dp,
                    vertical = ButtonDefaults.TextButtonContentPadding.calculateTopPadding(),
                ),
            ) { Text("Standardfarbe") }

            ExposedDropdownMenuBox(expanded = kindMenuOpen, onExpandedChange = { kindMenuOpen = it }) {
                OutlinedTextField(
                    value = accountKindLabel(kind),
                    onValueChange = {},
                    readOnly = true,
                    label = { Text("Kontoart") },
                    trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(kindMenuOpen) },
                    modifier = Modifier.menuAnchor().fillMaxWidth(),
                )
                ExposedDropdownMenu(expanded = kindMenuOpen, onDismissRequest = { kindMenuOpen = false }) {
                    AccountKind.values().forEach { option ->
                        DropdownMenuItem(
                            text = { Text(accountKindLabel(option)) },
                            onClick = { kind = option; kindMenuOpen = false; markEdited(AccountEditField.Kind) },
                        )
                    }
                }
            }

            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("Das Konto wurde aufgelöst", style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                Switch(
                    checked = archived,
                    onCheckedChange = { checked ->
                        if (checked && !account.archived) {
                            markEdited(AccountEditField.Archived)
                            confirmArchive = true
                        } else {
                            archived = checked
                            markEdited(AccountEditField.Archived)
                        }
                    },
                )
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                TextButton(onClick = onDismiss) { Text("Abbrechen") }
                TextButton(
                    enabled = name.isNotBlank() && !(showOpening && opening.isNotBlank() && openingCents == null),
                    onClick = {
                        onSave(
                            AccountEditDraft(
                                name = name,
                                owner = owner,
                                iban = iban,
                                includeInTotal = includeInTotal,
                                note = note,
                                colorHex = color,
                                archived = archived,
                                kind = kind,
                                openingCents = if (showOpening) openingCents else null,
                                editedFields = editedFields,
                            ),
                        )
                        onDismiss()
                    },
                ) { Text("Speichern") }
            }
        }
    }

    if (confirmArchive) {
        AlertDialog(
            onDismissRequest = { confirmArchive = false },
            title = { Text("Konto archivieren?") },
            text = { Text("Buchungen, Notizen und Dokumente bleiben erhalten. Das Konto erscheint nicht mehr in den Summen und wird nicht mehr abgerufen.") },
            confirmButton = {
                TextButton(onClick = { archived = true; confirmArchive = false }) { Text("Archivieren") }
            },
            dismissButton = { TextButton(onClick = { confirmArchive = false }) { Text("Abbrechen") } },
        )
    }
    if (confirmCorrection) {
        AlertDialog(
            onDismissRequest = { confirmCorrection = false },
            title = { Text("Saldo korrigieren?") },
            text = { Text("Die Differenz zum aktuellen Saldo wird heute als eigene Buchung „Saldokorrektur“ angelegt. Das Startsaldo bleibt unverändert.") },
            confirmButton = {
                TextButton(onClick = {
                    correctionCents?.let(onCorrect)
                    confirmCorrection = false
                }) { Text("Buchung anlegen") }
            },
            dismissButton = { TextButton(onClick = { confirmCorrection = false }) { Text("Abbrechen") } },
        )
    }
}
