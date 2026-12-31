package de.girocrab.app.ui.screens

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.AppViewModel
import de.girocrab.app.model.SyncLogEntry
import de.girocrab.app.model.SyncLogOutcome
import de.girocrab.app.model.SyncLogSource
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/** Desktop-Labels aus `SyncLog.swift` — dieselben Wörter wie im Abruf-Protokoll-Fenster. */
fun syncLogSourceLabel(source: SyncLogSource): String = when (source) {
    SyncLogSource.MANUAL -> "Manuell"
    SyncLogSource.AUTOMATIC -> "Automatisch"
    SyncLogSource.STATEMENTS -> "Kontoauszüge"
}

fun syncLogOutcomeLabel(outcome: SyncLogOutcome): String = when (outcome) {
    SyncLogOutcome.OK -> "Erfolgreich"
    SyncLogOutcome.PARTIAL -> "Teilweise"
    SyncLogOutcome.ERROR -> "Fehler"
    SyncLogOutcome.CANCELLED -> "Abgebrochen"
    SyncLogOutcome.SKIPPED -> "Übersprungen"
}

/**
 * Dieselbe Filterung wie der Kern: alle Suchwörter müssen in Zugangsname oder Meldung vorkommen.
 * Im Privatmodus sind beide verdeckt, ein Suchwort findet dann nichts (sonst verrieten die Treffer den Text).
 */
fun filterSyncLog(
    entries: List<SyncLogEntry>,
    search: String,
    onlyErrors: Boolean,
    privacyMode: Boolean = false,
): List<SyncLogEntry> {
    val terms = search.split(Regex("\\s+")).filter { it.isNotEmpty() }.map { it.lowercase(Locale.ROOT) }
    return entries.asSequence()
        .filter { !onlyErrors || it.outcome == SyncLogOutcome.ERROR || it.outcome == SyncLogOutcome.PARTIAL }
        .filter { e ->
            val name = if (privacyMode) "" else e.connectionName.lowercase(Locale.ROOT)
            val message = if (privacyMode) "" else e.message.lowercase(Locale.ROOT)
            terms.all { term -> name.contains(term) || message.contains(term) }
        }
        .sortedByDescending { it.timestampMs }
        .toList()
}

private val logTime = DateTimeFormatter.ofPattern("dd.MM.yyyy HH:mm")

private fun formatLogTime(ms: Long): String =
    Instant.ofEpochMilli(ms).atZone(ZoneId.systemDefault()).format(logTime)

internal fun syncLogConnectionLabel(entry: SyncLogEntry, privacyMode: Boolean): String =
    if (privacyMode && entry.connectionName.isNotBlank()) "••••••" else entry.connectionName

internal fun syncLogMessageLabel(entry: SyncLogEntry, privacyMode: Boolean): String =
    if (privacyMode && entry.message.isNotBlank()) "••••••••••••" else entry.message

/**
 * „Mehr › Allgemein › Hilfe › Abrufprotokoll“ (#238). Die Meldungen werden unverändert aus dem
 * Kern angezeigt: `sync_log.rs` scrubt sie beim Schreiben (Logins, PINs, TANs, Tokens, IBANs,
 * lange Zahlen). Eine zweite, abweichende Maskierung wie auf dem Desktop gibt es nicht.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SyncLogSheet(state: AppUiState, vm: AppViewModel, onDismiss: () -> Unit) {
    // Beim Öffnen einmal lesen; schreibt ein Abruf danach eine Zeile, steigt die Revision und
    // das offene Protokoll liest neu — sonst fehlt der Eintrag bis zum Schließen/Öffnen.
    LaunchedEffect(state.syncLogRevision) { vm.loadSyncLog() }

    var search by remember { mutableStateOf("") }
    var onlyErrors by remember { mutableStateOf(false) }
    var confirmClear by remember { mutableStateOf(false) }
    val entries = filterSyncLog(state.syncLog, search, onlyErrors, state.privacyMode)
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text("Abrufprotokoll", style = MaterialTheme.typography.titleLarge)
            Text(
                "Meldungen sind beim Speichern vom Kern bereinigt — genau wie im Desktop-Protokoll.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            OutlinedTextField(
                value = search,
                onValueChange = { search = it },
                label = { Text("Suche") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                Row(Modifier.clickable { onlyErrors = !onlyErrors }, verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(checked = onlyErrors, onCheckedChange = { onlyErrors = it })
                    Text("Nur Fehler", style = MaterialTheme.typography.bodyMedium)
                }
                Spacer(Modifier.weight(1f))
                TextButton(onClick = { confirmClear = true }) { Text("Leeren") }
            }
            state.syncLogError?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            }
            if (entries.isEmpty()) {
                Text(
                    "Keine Einträge. Ein Abruf schreibt eine Zeile mit Ergebnis und Meldung.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else {
                LazyColumn(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    items(entries, key = { it.id }) { entry -> SyncLogRow(entry, state.privacyMode) }
                }
            }
        }
    }

    if (confirmClear) {
        AlertDialog(
            onDismissRequest = { confirmClear = false },
            title = { Text("Abrufprotokoll leeren") },
            text = { Text("Alle Einträge des Abruf-Protokolls werden gelöscht. Das lässt sich nicht widerrufen.") },
            confirmButton = {
                TextButton(onClick = {
                    vm.clearSyncLog()
                    confirmClear = false
                }) { Text("Leeren") }
            },
            dismissButton = { TextButton(onClick = { confirmClear = false }) { Text("Abbrechen") } },
        )
    }
}

@Composable
private fun SyncLogRow(entry: SyncLogEntry, privacyMode: Boolean) {
    ListItem(
        headlineContent = {
            Text(
                "${formatLogTime(entry.timestampMs)} · ${syncLogSourceLabel(entry.source)} · ${syncLogOutcomeLabel(entry.outcome)}",
                style = MaterialTheme.typography.labelSmall,
            )
        },
        supportingContent = {
            Column {
                if (entry.connectionName.isNotBlank()) Text(syncLogConnectionLabel(entry, privacyMode))
                // Unverändert aus dem Kern: keine zweite Redaktion, kein Erfinden eines Namens.
                if (entry.message.isNotBlank()) Text(syncLogMessageLabel(entry, privacyMode))
                if (entry.imported > 0) Text("${entry.imported} neue Buchungen", style = MaterialTheme.typography.labelSmall)
            }
        },
        modifier = Modifier.fillMaxWidth().padding(vertical = 2.dp),
    )
}
