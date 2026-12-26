package de.girocrab.app.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorType
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.ModalBottomSheetProperties
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import de.girocrab.app.model.Account
import de.girocrab.app.model.FileImportUiState
import de.girocrab.app.security.CoreFileImportPreview
import de.girocrab.app.security.CoreFileImportResult
import de.girocrab.app.security.CoreFileImportSample

/** Obergrenze für Datei-Importe (25 MB), um Speicherüberläufe bei versehentlich großen Dateien zu vermeiden. */
const val MAX_FILE_IMPORT_BYTES: Long = 25L * 1024L * 1024L

/** Prüft die Dateigröße vor dem Einlesen; `null` bedeutet zulässig. */
fun validateFileImportSize(sizeBytes: Long): String? = when {
    sizeBytes <= 0L -> "Die ausgewählte Datei ist leer."
    sizeBytes > MAX_FILE_IMPORT_BYTES -> "Die Datei ist zu groß (maximal 25 MB)."
    else -> null
}

/** Alle nicht archivierten Konten (online und offline) mit gültiger Kern-Id als Importziel. */
fun eligibleImportAccounts(accounts: List<Account>): List<Account> =
    accounts.filter { !it.archived && it.id.toLongOrNull() != null }

/** Übernimmt den Vorschlag des Kerns, wenn er auf ein aktives Zielkonto zeigt; sonst `null` (neues Archivkonto). */
fun resolveInitialImportTarget(suggestedAccountId: Long?, accounts: List<Account>): Long? {
    val id = suggestedAccountId ?: return null
    return id.takeIf { candidate ->
        eligibleImportAccounts(accounts).any { it.id.toLongOrNull() == candidate }
    }
}

/** Beschriftung eines Zielkontos im Dropdown; maskiert Kontonamen im Privatsphäre-Modus. */
fun importAccountOptionLabel(account: Account, privacyMode: Boolean): String {
    if (privacyMode) return "••••"
    val bank = account.bankName.trim()
    val name = account.name.trim()
    return when {
        bank.isNotEmpty() && name.isNotEmpty() && !bank.equals(name, ignoreCase = true) -> "$bank · $name"
        name.isNotEmpty() -> name
        bank.isNotEmpty() -> bank
        else -> "Konto ${account.id}"
    }
}

/** Anzeige für das aktuell gewählte Importziel (inkl. „Neues Archivkonto anlegen“). */
fun importTargetLabel(
    targetAccountId: Long?,
    accounts: List<Account>,
    suggestedAccountName: String?,
    privacyMode: Boolean,
): String {
    if (targetAccountId == null) {
        val suggested = suggestedAccountName?.trim().orEmpty()
        return if (!privacyMode && suggested.isNotEmpty()) {
            "Neues Archivkonto anlegen ($suggested)"
        } else {
            "Neues Archivkonto anlegen"
        }
    }
    val match = accounts.firstOrNull { it.id.toLongOrNull() == targetAccountId }
    return if (match != null) importAccountOptionLabel(match, privacyMode) else "Neues Archivkonto anlegen"
}

/** Formatiert den Datumsbereich der Vorschau, oder `null` wenn keine Daten vorliegen. */
fun formatImportDateRange(start: String?, end: String?): String? {
    val s = start?.trim().orEmpty()
    val e = end?.trim().orEmpty()
    return when {
        s.isNotEmpty() && e.isNotEmpty() && s != e -> "$s – $e"
        s.isNotEmpty() -> s
        e.isNotEmpty() -> e
        else -> null
    }
}

/** Titel einer Beispielbuchung; maskiert Gegenpartei/Verwendungszweck im Privatsphäre-Modus. */
fun formatImportSampleTitle(sample: CoreFileImportSample, privacyMode: Boolean): String {
    if (privacyMode) return "••••"
    return sample.merchantName.trim()
        .ifEmpty { sample.counterparty.trim() }
        .ifEmpty { sample.purpose.trim() }
        .ifEmpty { "Ohne Beschreibung" }
}

/** Fehlertext im Import-Dialog; im Privatsphäre-Modus ohne Kernmeldung, die Kontonamen enthalten kann. */
fun formatImportError(message: String, privacyMode: Boolean): String {
    if (privacyMode) return "Import nicht möglich. Details sind im Privatsphäre-Modus ausgeblendet."
    return message
}

/** Kurze Ergebnis-Meldung für den Hinweis nach erfolgreichem Datei-Import. */
fun formatFileImportNotice(result: CoreFileImportResult): String {
    val parts = mutableListOf<String>()
    parts += when (result.imported) {
        1 -> "1 Buchung importiert"
        else -> "${result.imported} Buchungen importiert"
    }
    if (result.duplicates > 0) {
        val dupWord = if (result.duplicates == 1) "Duplikat" else "Duplikate"
        parts += if (result.enriched > 0) {
            "${result.duplicates} $dupWord (${result.enriched} ergänzt)"
        } else {
            "${result.duplicates} $dupWord übersprungen"
        }
    }
    if (result.accountCreated) {
        parts += "neues Archivkonto angelegt"
    }
    return parts.joinToString(", ") + "."
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FileImportSheet(
    importState: FileImportUiState,
    accounts: List<Account>,
    privacyMode: Boolean,
    onSelectTarget: (Long?) -> Unit,
    onConfirmImport: (preserveCategories: Boolean, preserveNotes: Boolean) -> Unit,
    onDismiss: () -> Unit,
) {
    val eligibleAccounts = remember(accounts) { eligibleImportAccounts(accounts) }
    var targetMenuOpen by remember { mutableStateOf(false) }
    var preserveCategories by rememberSaveable(importState.fileName) { mutableStateOf(true) }
    var preserveNotes by rememberSaveable(importState.fileName) { mutableStateOf(true) }

    val isImporting by rememberUpdatedState(importState.importing)
    val sheetState = rememberModalBottomSheetState(
        skipPartiallyExpanded = true,
        confirmValueChange = { target -> !isImporting || target != SheetValue.Hidden },
    )
    val scope = rememberCoroutineScope()
    ModalBottomSheet(
        onDismissRequest = {
            if (!isImporting) onDismiss() else scope.launch { sheetState.show() }
        },
        sheetState = sheetState,
        properties = ModalBottomSheetProperties(shouldDismissOnBackPress = !isImporting),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .widthIn(max = 560.dp)
                .verticalScroll(rememberScrollState())
                .navigationBarsPadding()
                .padding(horizontal = 16.dp)
                .padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                "Buchungen aus Datei importieren",
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.SemiBold,
            )

            if (importState.fileName.isNotBlank()) {
                Text(
                    text = if (privacyMode) "••••" else importState.fileName,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }

            if (importState.loading || importState.importing) {
                LinearProgressIndicator(Modifier.fillMaxWidth())
                Text(
                    text = if (importState.importing) "Buchungen werden importiert …" else "Vorschau wird erstellt …",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            importState.error?.let { message ->
                Card(
                    colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        text = formatImportError(message, privacyMode),
                        color = MaterialTheme.colorScheme.onErrorContainer,
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.padding(12.dp),
                    )
                }
            }

            if (importState.preview != null || importState.fileName.isNotBlank()) {
                ExposedDropdownMenuBox(
                    expanded = targetMenuOpen,
                    onExpandedChange = { if (!importState.importing) targetMenuOpen = it },
                ) {
                    OutlinedTextField(
                        value = importTargetLabel(
                            targetAccountId = importState.targetAccountId,
                            accounts = eligibleAccounts,
                            suggestedAccountName = importState.preview?.suggestedAccountName,
                            privacyMode = privacyMode,
                        ),
                        onValueChange = {},
                        readOnly = true,
                        enabled = !importState.importing,
                        label = { Text("Zielkonto") },
                        trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(targetMenuOpen) },
                        modifier = Modifier
                            .menuAnchor(MenuAnchorType.PrimaryNotEditable)
                            .fillMaxWidth(),
                    )
                    ExposedDropdownMenu(
                        expanded = targetMenuOpen,
                        onDismissRequest = { targetMenuOpen = false },
                    ) {
                        DropdownMenuItem(
                            text = { Text("Neues Archivkonto anlegen") },
                            onClick = {
                                targetMenuOpen = false
                                onSelectTarget(null)
                            },
                        )
                        eligibleAccounts.forEach { account ->
                            val coreId = account.id.toLongOrNull() ?: return@forEach
                            DropdownMenuItem(
                                text = { Text(importAccountOptionLabel(account, privacyMode)) },
                                onClick = {
                                    targetMenuOpen = false
                                    onSelectTarget(coreId)
                                },
                            )
                        }
                    }
                }
            }

            importState.preview?.let { preview ->
                FileImportPreviewCard(preview = preview, privacyMode = privacyMode)

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text("Kategorien übernehmen", style = MaterialTheme.typography.bodyMedium)
                    Switch(
                        checked = preserveCategories,
                        onCheckedChange = { preserveCategories = it },
                        enabled = !importState.importing,
                    )
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text("Notizen übernehmen", style = MaterialTheme.typography.bodyMedium)
                    Switch(
                        checked = preserveNotes,
                        onCheckedChange = { preserveNotes = it },
                        enabled = !importState.importing,
                    )
                }
            }

            Spacer(Modifier.height(4.dp))

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                OutlinedButton(
                    onClick = onDismiss,
                    enabled = !importState.importing,
                    modifier = Modifier.weight(1f).heightIn(min = 48.dp),
                ) {
                    Text("Abbrechen")
                }
                Button(
                    onClick = { onConfirmImport(preserveCategories, preserveNotes) },
                    enabled = !importState.loading && !importState.importing && importState.preview != null,
                    modifier = Modifier.weight(1f).heightIn(min = 48.dp),
                ) {
                    Text("Importieren")
                }
            }
        }
    }
}

@Composable
private fun FileImportPreviewCard(
    preview: CoreFileImportPreview,
    privacyMode: Boolean,
) {
    Card(
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.45f)),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text("Vorschau", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            PreviewStatRow("Zeilen in Datei", preview.totalRows.toString())
            PreviewStatRow("Neue Buchungen", preview.newBookings.toString())
            PreviewStatRow("Duplikate (übersprungen/ergänzt)", preview.duplicatesSkippedOrEnriched.toString())
            formatImportDateRange(preview.dateRangeStart, preview.dateRangeEnd)?.let { range ->
                PreviewStatRow("Zeitraum", range)
            }
            PreviewStatRow("Erkannte Kategorien", preview.detectedCategories.size.toString())
            PreviewStatRow("Notizen", preview.notesCount.toString())

            val samples = preview.sampleBookings.take(4)
            if (samples.isNotEmpty()) {
                HorizontalDivider(modifier = Modifier.padding(vertical = 4.dp))
                Text(
                    "Beispielbuchungen",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                samples.forEach { sample ->
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f).padding(end = 8.dp)) {
                            Text(
                                text = formatImportSampleTitle(sample, privacyMode),
                                style = MaterialTheme.typography.bodySmall,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                text = sample.bookingDate,
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Text(
                            text = formatMoney(sample.amountCents, sample.currency, masked = privacyMode),
                            style = MaterialTheme.typography.bodySmall,
                            fontWeight = FontWeight.Medium,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun PreviewStatRow(label: String, value: String) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value, style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.Medium)
    }
}
