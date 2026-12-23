package de.girocrab.app.ui.screens

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.Card
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.Account
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.BankConnection
import de.girocrab.app.model.DocumentFilter
import de.girocrab.app.model.DocumentInfo
import de.girocrab.app.model.DocumentScope
import de.girocrab.app.model.VaultState

/**
 * 4.1a: „Belege & Postbox“ — Dokumente aus dem Kern (`list_all_documents`). Scope (Alle/Belege/
 * Postbox) und Ungelesen-Filter sind lokal, wie iOS; Suche, Konto-, Verbindungs- und
 * Ohne-Buchung-Filter gehen an den Kern. Kein Import, Export, Anhang oder Spiegel in diesem Block.
 */
@Composable
fun DocumentsScreen(
    state: AppUiState,
    onLoad: (DocumentFilter) -> Unit,
    onMarkSeen: (List<Long>, Boolean) -> Unit,
    onMarkAllSeen: () -> Unit,
    onOpen: (DocumentInfo) -> Unit,
    modifier: Modifier = Modifier,
    onBack: (() -> Unit)? = null,
    onImport: () -> Unit = {},
    onLinkDocuments: (List<Long>, Long) -> Unit = { _, _ -> },
    onUnlinkDocuments: (List<Long>) -> Unit = {},
    onSetAccount: (List<Long>, Long?) -> Unit = { _, _ -> },
    onDeleteDocuments: (List<Long>) -> Unit = {},
    onExport: (List<Long>, String?) -> Unit = { _, _ -> },
) {
    var scope by rememberSaveable { mutableStateOf(DocumentScope.All) }
    var search by rememberSaveable { mutableStateOf("") }
    var accountId by rememberSaveable { mutableStateOf<Long?>(null) }
    var connectionId by rememberSaveable { mutableStateOf<Long?>(null) }
    var unlinkedOnly by rememberSaveable { mutableStateOf(false) }
    var unseenOnly by rememberSaveable { mutableStateOf(false) }
    var selectedIds by remember { mutableStateOf<Set<Long>>(emptySet()) }
    var deleting by remember { mutableStateOf<List<DocumentInfo>>(emptyList()) }
    var assigningBooking by remember { mutableStateOf(false) }
    var accountMenuOpen by remember { mutableStateOf(false) }

    val filter = DocumentFilter(
        accountId = accountId,
        search = search.trim().takeIf { it.isNotEmpty() },
        unlinkedOnly = unlinkedOnly,
        connectionId = connectionId,
    )

    LaunchedEffect(filter, state.vaultState) {
        if (state.vaultState == VaultState.Own) onLoad(filter)
    }

    val visible = filterDocumentsForUi(state.documents, scope, unseenOnly)
    val allAccounts = state.data.accounts
    val selectedDocs = state.documents.filter { it.id in selectedIds }
    val selectedIdList = selectedDocs.map { it.id }
    val linkedSelectedIds = selectedDocs.filter { it.bookingId != null }.map { it.id }
    LaunchedEffect(state.documents) {
        val present = state.documents.map { it.id }.toSet()
        selectedIds = selectedIds.intersect(present)
    }
    val accounts = remember(state.data.accounts, state.documentAccountIds) {
        state.data.accounts.filter { account ->
            state.documentAccountIds.isEmpty() ||
                account.id.toLongOrNull() in state.documentAccountIds
        }
    }
    val privacyMode = state.privacyMode
    val connections = state.bankConnections
    val accountLabel = accounts.firstOrNull { it.id.toLongOrNull() == accountId }?.name ?: "Alle Konten"
    val connectionLabel = connections.firstOrNull { it.id == connectionId }?.let { connectionLabel(it) }
        ?: "Alle Verbindungen"
    // iOS `exportSubfolder`: der Kontoordner nur, wenn die Liste auf ein Konto eingeengt ist.
    // Im Datenschutzmodus darf der Kontoname nicht als Zielordner in den SAF-Baum geschrieben werden.
    val exportSubfolder = if (privacyMode) null else
        accounts.firstOrNull { it.id.toLongOrNull() == accountId }?.name
    // 4.1c: Export nur, wenn der geladene Stand zum aktiven Filter passt. Bei laufendem oder
    // fehlgeschlagenem Load bleibt `documentsFilter` null, damit keine Dokumente aus Konto A
    // in den Unterordner von Konto B geschrieben werden.
    val exportEnabled = state.documentsFilter == filter &&
        !state.documentsLoading && state.documentsError == null && !state.documentsExporting

    Column(
        modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            if (onBack != null) {
                TextButton(onClick = onBack) { Text("Zurück") }
            }
            Text("Belege & Postbox", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
            TextButton(
                onClick = onMarkAllSeen,
                enabled = state.unseenDocuments > 0,
            ) { Text("Alle als gelesen") }
        }

        SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
            DocumentScope.entries.forEachIndexed { index, item ->
                SegmentedButton(
                    selected = scope == item,
                    onClick = { scope = item },
                    shape = SegmentedButtonDefaults.itemShape(index, DocumentScope.entries.size),
                    modifier = Modifier.testTag("document-scope-${item.name}"),
                ) {
                    Text(if (item == DocumentScope.All) "Alle" else item.label)
                }
            }
        }

        OutlinedTextField(
            value = search,
            onValueChange = { search = it },
            label = { Text("Suchen") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth().testTag("document-search"),
        )

        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterMenu(
                label = if (privacyMode && accountId != null) "••••" else accountLabel,
                active = accountId != null,
                modifier = Modifier.weight(1f),
                options = listOf<Pair<Long?, String>>(null to "Alle Konten") +
                    accounts.mapIndexed { index, account ->
                        account.id.toLongOrNull() to (if (privacyMode) "Konto ${index + 1}" else account.name)
                    },
                onSelect = { accountId = it },
            )
            FilterMenu(
                label = if (privacyMode && connectionId != null) "••••" else connectionLabel,
                active = connectionId != null,
                modifier = Modifier.weight(1f),
                options = listOf<Pair<Long?, String>>(null to "Alle Verbindungen") +
                    connections.mapIndexed { index, connection ->
                        connection.id to (if (privacyMode) "Zugang ${index + 1}" else connectionLabel(connection))
                    },
                onSelect = { connectionId = it },
            )
        }

        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(
                selected = unseenOnly,
                onClick = { unseenOnly = !unseenOnly },
                label = { Text("Ungelesen") },
                modifier = Modifier.testTag("document-unseen"),
            )
            FilterChip(
                selected = unlinkedOnly,
                onClick = { unlinkedOnly = !unlinkedOnly },
                label = { Text("Ohne Buchung") },
                modifier = Modifier.testTag("document-unlinked"),
            )
        }

        TextButton(
            onClick = onImport,
            modifier = Modifier.fillMaxWidth().testTag("document-import"),
        ) { Text("Beleg hinzufügen …") }

        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            TextButton(
                onClick = { onExport(visible.map { it.id }, exportSubfolder) },
                enabled = exportEnabled && visible.isNotEmpty(),
                modifier = Modifier.weight(1f).testTag("document-export-visible"),
            ) {
                Text(
                    if (visible.isNotEmpty()) "Alle sichtbaren exportieren …" else "Alle exportieren …",
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (state.documentsExporting) {
            Text(
                "Belege werden exportiert …",
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.testTag("document-export-progress"),
            )
        }
        state.documentsExportMessage?.let { message ->
            Text(
                message,
                style = MaterialTheme.typography.bodySmall,
                modifier = Modifier.testTag("document-export-message"),
            )
        }

        if (selectedDocs.isNotEmpty()) {
            Card(Modifier.fillMaxWidth()) {
                Column(
                    Modifier.padding(10.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text(
                        "${selectedDocs.size} ausgewählt",
                        style = MaterialTheme.typography.labelLarge,
                    )
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        TextButton(
                            onClick = { onUnlinkDocuments(linkedSelectedIds) },
                            enabled = linkedSelectedIds.isNotEmpty(),
                            modifier = Modifier.testTag("document-unlink"),
                        ) { Text("Zuordnung aufheben") }
                        Box {
                            TextButton(
                                onClick = { accountMenuOpen = true },
                                modifier = Modifier.testTag("document-set-account"),
                            ) { Text("Konto zuordnen") }
                            DropdownMenu(
                                expanded = accountMenuOpen,
                                onDismissRequest = { accountMenuOpen = false },
                            ) {
                                DropdownMenuItem(
                                    text = { Text("Ohne Konto") },
                                    onClick = {
                                        accountMenuOpen = false
                                        onSetAccount(selectedIdList, null)
                                    },
                                )
                                allAccounts.forEachIndexed { index, account ->
                                    val target = account.id.toLongOrNull() ?: return@forEachIndexed
                                    DropdownMenuItem(
                                        text = {
                                            Text(if (privacyMode) "Konto ${index + 1}" else account.name)
                                        },
                                        onClick = {
                                            accountMenuOpen = false
                                            onSetAccount(selectedIdList, target)
                                        },
                                        modifier = Modifier.testTag("document-account-${account.id}"),
                                    )
                                }
                            }
                        }
                    }
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        TextButton(
                            onClick = { assigningBooking = true },
                            modifier = Modifier.testTag("document-set-booking"),
                        ) { Text("Buchung zuordnen") }
                        TextButton(
                            onClick = { deleting = selectedDocs },
                            modifier = Modifier.testTag("document-delete"),
                        ) { Text("Löschen") }
                        TextButton(
                            onClick = { selectedIds = emptySet() },
                            modifier = Modifier.testTag("document-clear-selection"),
                        ) { Text("Auswahl aufheben") }
                    }
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        TextButton(
                            onClick = { onExport(selectedIdList, exportSubfolder) },
                            enabled = exportEnabled && selectedIdList.isNotEmpty(),
                            modifier = Modifier.testTag("document-export-selected"),
                        ) { Text("Auswahl exportieren …") }
                    }
                }
            }
        }

        state.documentsError?.let { message ->
            Text(message, color = MaterialTheme.colorScheme.error)
        }
        if (state.documentsLoading && state.documents.isEmpty()) {
            Text("Dokumente werden geladen …", style = MaterialTheme.typography.bodySmall)
        }
        if (visible.isEmpty() && !state.documentsLoading) {
            Text(
                "Keine Dokumente",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        visible.forEach { doc ->
            DocumentRow(
                doc = doc,
                selected = doc.id in selectedIds,
                privacyMode = privacyMode,
                onToggleSelect = {
                    selectedIds = if (doc.id in selectedIds) selectedIds - doc.id else selectedIds + doc.id
                },
                onMarkSeen = onMarkSeen,
                onOpen = onOpen,
            )
        }
    }

    if (assigningBooking) {
        AlertDialog(
            onDismissRequest = { assigningBooking = false },
            title = { Text("Buchung zuordnen") },
            text = {
                val choices = state.data.bookings.mapNotNull { booking ->
                    booking.id.toLongOrNull()?.let { booking to it }
                }
                Column(
                    Modifier.heightIn(max = 320.dp).verticalScroll(rememberScrollState()),
                ) {
                    if (choices.isEmpty()) {
                        Text("Keine Buchung vorhanden.")
                    }
                    choices.forEachIndexed { index, (booking, bookingId) ->
                        TextButton(
                            onClick = {
                                assigningBooking = false
                                onLinkDocuments(selectedIdList, bookingId)
                            },
                            modifier = Modifier.fillMaxWidth().testTag("document-booking-${booking.id}"),
                        ) {
                            Text(
                                if (privacyMode) "Buchung ${index + 1}" else listOf(
                                    booking.bookingDate.toString(),
                                    booking.counterparty.ifBlank { booking.purpose }.ifBlank { booking.id },
                                ).joinToString(" · "),
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { assigningBooking = false }) { Text("Abbrechen") }
            },
        )
    }

    if (deleting.isNotEmpty()) {
        val count = deleting.size
        AlertDialog(
            onDismissRequest = { deleting = emptyList() },
            title = { Text(if (count == 1) "Beleg löschen?" else "$count Belege löschen?") },
            text = {
                Text(
                    if (count == 1) {
                        "„${if (privacyMode) "••••••" else deleting.first().title}“ wird unwiderruflich gelöscht."
                    } else {
                        "$count Belege werden unwiderruflich gelöscht."
                    },
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        val ids = deleting.map { it.id }
                        deleting = emptyList()
                        selectedIds = emptySet()
                        onDeleteDocuments(ids)
                    },
                    modifier = Modifier.testTag("document-delete-confirm"),
                ) { Text("Löschen") }
            },
            dismissButton = {
                TextButton(onClick = { deleting = emptyList() }) { Text("Abbrechen") }
            },
        )
    }
}

@Composable
private fun FilterMenu(
    label: String,
    active: Boolean,
    options: List<Pair<Long?, String>>,
    onSelect: (Long?) -> Unit,
    modifier: Modifier = Modifier,
) {
    var expanded by remember { mutableStateOf(false) }
    Box(modifier) {
        FilterChip(
            selected = active,
            onClick = { expanded = true },
            label = { Text(label, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        )
        DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
            options.forEach { (value, title) ->
                DropdownMenuItem(
                    text = { Text(title) },
                    onClick = {
                        expanded = false
                        onSelect(value)
                    },
                )
            }
        }
    }
}

@Composable
private fun DocumentRow(
    doc: DocumentInfo,
    selected: Boolean,
    privacyMode: Boolean,
    onToggleSelect: () -> Unit,
    onMarkSeen: (List<Long>, Boolean) -> Unit,
    onOpen: (DocumentInfo) -> Unit,
) {
    val rowModifier = Modifier
        .fillMaxWidth()
        .let { if (doc.canPreview) it.clickable { onOpen(doc) } else it }
    Card(
        modifier = rowModifier,
    ) {
        Row(
            Modifier.padding(12.dp),
            verticalAlignment = Alignment.Top,
        ) {
            Checkbox(
                checked = selected,
                onCheckedChange = { onToggleSelect() },
                modifier = Modifier.testTag("document-select-${doc.id}"),
            )
            Column(
                Modifier.weight(1f).padding(start = 6.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = if (privacyMode && (doc.title.isNotBlank() || doc.fileName.isNotBlank())) {
                            "••••••"
                        } else {
                            doc.title.ifBlank { doc.fileName.ifBlank { "Dokument" } }
                        },
                        style = MaterialTheme.typography.titleSmall,
                        modifier = Modifier.weight(1f),
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (!doc.seen && !doc.isLinkReceipt) {
                        Text(
                            "Ungelesen",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.primary,
                        )
                    }
                }
                // Titel, Konto und Buchungsauswahl sind im Datenschutzmodus sensibel (iOS
                // `DocumentsUI.swift`: `.sensitive([.personal, .amounts])`) — Buchungsetikett
                // enthält auch den Betrag und darf nicht erscheinen.
                val details = listOfNotNull(
                    doc.originLabel,
                    doc.docType.takeIf { it.isNotBlank() },
                    doc.docDate.takeIf { it.isNotBlank() },
                    if (privacyMode) null else doc.accountName.takeIf { it.isNotBlank() },
                    if (privacyMode) null else doc.bookingLabel.takeIf { it.isNotBlank() },
                ).joinToString(" · ")
                if (details.isNotBlank()) {
                    Text(details, style = MaterialTheme.typography.bodySmall)
                }
                if (!doc.isLinkReceipt) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                        TextButton(onClick = { onMarkSeen(listOf(doc.id), !doc.seen) }) {
                            Text(if (doc.seen) "Als ungelesen" else "Als gelesen")
                        }
                    }
                }
            }
        }
    }
}

/**
 * Einstieg in „Mehr“ mit Ungelesen-Abzeichen; eigenständig, damit ein UI-Test das Badge prüfen
 * kann, ohne den ganzen Einstellungen-Screen zu rendern.
 */
@Composable
fun DocumentsEntryRow(
    unseen: Int,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    ListItem(
        headlineContent = { Text("Dokumente") },
        supportingContent = { Text("Belege & Postbox") },
        trailingContent = { if (unseen > 0) Badge { Text(unseen.toString()) } },
        modifier = modifier.clickable(onClick = onClick),
    )
}

/** Scope- und Ungelesen-Filter der Dokumentliste (wie iOS `documentsScope.includes`). */
fun filterDocumentsForUi(
    docs: List<DocumentInfo>,
    scope: DocumentScope,
    unseenOnly: Boolean,
): List<DocumentInfo> = docs.filter { doc ->
    scope.includes(doc) && (!unseenOnly || (!doc.seen && !doc.isLinkReceipt))
}

private fun connectionLabel(connection: BankConnection): String =
    connection.displayName.ifBlank { connection.loginName }.ifBlank { "Zugang ${connection.id}" }
