package de.girocrab.app.ui.screens

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.FileDownload
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.DoneAll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.BottomAppBar
import androidx.compose.material3.Card
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import de.girocrab.app.R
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
@OptIn(ExperimentalMaterial3Api::class)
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
    /** 4.1: export visible/all documents into a SAF folder, optionally under an account subfolder. */
    onExport: (List<Long>, String) -> Unit = { _, _ -> },
    onLinkDocuments: (List<Long>, Long) -> Unit = { _, _ -> },
    onUnlinkDocuments: (List<Long>) -> Unit = {},
    onSetAccount: (List<Long>, Long?) -> Unit = { _, _ -> },
    onDeleteDocuments: (List<Long>) -> Unit = {},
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
    var bookingSearch by remember { mutableStateOf("") }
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
    val visibleIds = visible.map { it.id }.toSet()
    val masked = state.privacyMode
    val allAccounts = state.data.accounts
    // Nur sichtbare Belege bleiben Ziele der Sammelaktionen: was Scope oder „Ungelesen“
    // ausblendet, darf nicht still mitgelöscht oder umgehängt werden.
    val selectedDocs = visible.filter { it.id in selectedIds }
    val selectedIdList = selectedDocs.map { it.id }
    val linkedSelectedIds = selectedDocs.filter { it.bookingId != null }.map { it.id }
    // While a reload temporarily clears state.documents, visibleIds is empty; pruning then would
    // permanently drop a multi-selection that returns once the load finishes.
    LaunchedEffect(visibleIds, state.documentsLoading) {
        if (!state.documentsLoading) selectedIds = selectedIds.intersect(visibleIds)
    }
    // Dialogs open their own window above the lock overlay, so a background lock must close them.
    LaunchedEffect(state.vaultState) {
        if (state.vaultState != VaultState.Own) {
            deleting = emptyList()
            assigningBooking = false
        }
    }
    val relevantAccountIds = if (connectionId != null) {
        state.documentConnectionAccountIds
    } else {
        state.documentAccountIds
    }
    val accounts = remember(state.data.accounts, relevantAccountIds, state.documentsLoading, connectionId) {
        state.data.accounts.filter { account ->
            (relevantAccountIds.isEmpty() && (connectionId == null || state.documentsLoading)) ||
                account.id.toLongOrNull() in relevantAccountIds
        }
    }
    // Ein Konto, das nicht zur gewählten Verbindung gehört, darf nicht als Filter stehen
    // bleiben (iOS `selectDocumentsConnection`). Validiert wird ausschließlich gegen den
    // erfolgreichen Leselauf für die aktuell gewählte Verbindung: weder veraltete Ids einer
    // vorherigen Verbindung noch ein laufender oder fehlgeschlagener Lauf dürfen die Auswahl
    // löschen (#3602 follow-up).
    val connectionAccountsKnown = connectionId == null ||
        (state.documentsLoadedGen > 0 && !state.documentsLoading && state.documentsError == null &&
            state.documentConnectionAccountIdsFor == connectionId)
    LaunchedEffect(state.documentsLoadedGen, connectionId, relevantAccountIds) {
        if (
            connectionAccountsKnown && accountId != null &&
            (connectionId != null || relevantAccountIds.isNotEmpty()) &&
            accountId !in relevantAccountIds
        ) {
            accountId = null
        }
    }
    val connections = state.bankConnections
    val accountLabel = accounts.firstOrNull { it.id.toLongOrNull() == accountId }
        ?.let { if (masked) "••••••" else it.name } ?: "Alle Konten"
    val connectionLabel = connections.firstOrNull { it.id == connectionId }
        ?.let { connectionLabel(it, masked) }
        ?: "Alle Verbindungen"
    val exportFiltered = scope != DocumentScope.All || search.isNotBlank() ||
        accountId != null || connectionId != null || unlinkedOnly || unseenOnly
    val exportIds = if (exportFiltered) visible.map { it.id } else emptyList()
    val exportSubfolder = if (masked) "" else {
        accounts.firstOrNull { it.id.toLongOrNull() == accountId }?.name.orEmpty()
    }

    Scaffold(
        modifier = modifier,
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        topBar = {
            TopAppBar(
                windowInsets = WindowInsets(0, 0, 0, 0),
                title = {
                    Text(
                        "Belege & Postbox",
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.testTag("documents-title"),
                    )
                },
                navigationIcon = {
                    if (onBack != null) {
                        IconButton(onClick = onBack, modifier = Modifier.testTag("documents-back")) {
                            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = stringResource(R.string.documents_back))
                        }
                    }
                },
                actions = {
                    IconButton(
                        onClick = { onExport(exportIds, exportSubfolder) },
                        enabled = !masked && visible.isNotEmpty(),
                        modifier = Modifier.testTag("document-export"),
                    ) { Icon(Icons.Default.FileDownload, contentDescription = "Belege exportieren") }
                    IconButton(
                        onClick = onImport,
                        modifier = Modifier.testTag("document-import"),
                    ) { Icon(Icons.Filled.Add, contentDescription = stringResource(R.string.documents_add)) }
                    IconButton(
                        onClick = onMarkAllSeen,
                        enabled = state.unseenDocuments > 0,
                        modifier = Modifier.testTag("document-mark-all"),
                    ) { Icon(Icons.Filled.DoneAll, contentDescription = stringResource(R.string.documents_mark_all_read)) }
                },
            )
        },
        bottomBar = {
            if (selectedDocs.isNotEmpty()) {
                BottomAppBar(windowInsets = WindowInsets(0, 0, 0, 0)) {
                    Row(
                        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Text(
                            "${selectedDocs.size} ausgewählt",
                            style = MaterialTheme.typography.labelLarge,
                            modifier = Modifier.padding(horizontal = 8.dp),
                        )
                        TextButton(
                            onClick = { onUnlinkDocuments(linkedSelectedIds) },
                            enabled = linkedSelectedIds.isNotEmpty() && !masked,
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
                                    enabled = !masked,
                                    onClick = {
                                        accountMenuOpen = false
                                        onSetAccount(selectedIdList, null)
                                    },
                                )
                                allAccounts.forEach { account ->
                                    val target = account.id.toLongOrNull() ?: return@forEach
                                    DropdownMenuItem(
                                        enabled = !masked,
                                        text = { Text(if (masked) "••••••" else account.name) },
                                        onClick = {
                                            accountMenuOpen = false
                                            onSetAccount(selectedIdList, target)
                                        },
                                        modifier = Modifier.testTag("document-account-${account.id}"),
                                    )
                                }
                            }
                        }
                        TextButton(
                            onClick = {
                                bookingSearch = ""
                                assigningBooking = true
                            },
                            modifier = Modifier.testTag("document-set-booking"),
                        ) { Text("Buchung zuordnen") }
                        TextButton(
                            onClick = { deleting = selectedDocs },
                            enabled = !masked,
                            modifier = Modifier.testTag("document-delete"),
                        ) { Text("Löschen") }
                        TextButton(
                            onClick = { selectedIds = emptySet() },
                            modifier = Modifier.testTag("document-clear-selection"),
                        ) { Text("Auswahl aufheben") }
                    }
                }
            }
        },
    ) { inner ->
        BoxWithConstraints(Modifier.padding(inner).fillMaxSize()) {
          val filtersMax = maxHeight * 0.45f
          Column(Modifier.fillMaxSize()) {
            // Filter bleiben unter der Titelleiste sichtbar; in kurzen Fenstern sind sie
            // selbst scrollbar, damit die Liste nie auf null Höhe zusammengedrückt wird.
            Column(
                Modifier.fillMaxWidth().heightIn(max = filtersMax)
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 4.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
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
                        label = accountLabel,
                        active = accountId != null,
                        modifier = Modifier.weight(1f),
                        options = listOf<Pair<Long?, String>>(null to "Alle Konten") +
                            accounts.map { account ->
                                account.id.toLongOrNull() to if (masked) "••••••" else account.name
                            },
                        onSelect = { accountId = it },
                    )
                    FilterMenu(
                        label = connectionLabel,
                        active = connectionId != null,
                        modifier = Modifier.weight(1f),
                        options = listOf<Pair<Long?, String>>(null to "Alle Verbindungen") +
                            connections.map { connection -> connection.id to connectionLabel(connection, masked) },
                        onSelect = {
                            connectionId = it
                            accountId = null
                        },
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
            }
            LazyColumn(
                modifier = Modifier.weight(1f).fillMaxWidth().testTag("documents-list"),
                contentPadding = PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                state.documentsError?.let { message ->
                    item {
                        Text(message, color = MaterialTheme.colorScheme.error)
                    }
                }
                if (state.documentsLoading && state.documents.isEmpty()) {
                    item {
                        Text("Dokumente werden geladen …", style = MaterialTheme.typography.bodySmall)
                    }
                }
                if (visible.isEmpty() && !state.documentsLoading) {
                    item {
                        Text(
                            "Keine Dokumente",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                items(visible, key = { it.id }) { doc ->
                    DocumentRow(
                        doc = doc,
                        selected = doc.id in selectedIds,
                        masked = masked,
                        onToggleSelect = {
                            selectedIds = if (doc.id in selectedIds) selectedIds - doc.id else selectedIds + doc.id
                        },
                        onMarkSeen = onMarkSeen,
                        onOpen = onOpen,
                    )
                }
            }
          }
        }
    }

    if (assigningBooking && state.vaultState == VaultState.Own) {
        AlertDialog(
            onDismissRequest = { assigningBooking = false },
            title = { Text("Buchung zuordnen") },
            text = {
                val choices = remember(state.data.bookings, bookingSearch) {
                    val query = bookingSearch.trim()
                    state.data.bookings.mapNotNull { booking ->
                        booking.id.toLongOrNull()?.let { booking to it }
                    }.filter { (booking, _) ->
                        query.isEmpty() || listOf(
                            booking.counterparty,
                            booking.purpose,
                            booking.bookingDate.toString(),
                            booking.id,
                        ).any { it.contains(query, ignoreCase = true) }
                    }
                }
                Column(Modifier.fillMaxWidth()) {
                    OutlinedTextField(
                        value = bookingSearch,
                        onValueChange = { bookingSearch = it },
                        label = { Text("Buchung suchen") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth().testTag("document-booking-search"),
                    )
                    if (choices.isEmpty()) {
                        Text(
                            "Keine Buchung vorhanden.",
                            modifier = Modifier.padding(top = 8.dp),
                        )
                    } else {
                        LazyColumn(
                            Modifier
                                .fillMaxWidth()
                                .heightIn(max = 320.dp)
                                .padding(top = 8.dp),
                        ) {
                            items(choices, key = { it.first.id }) { (booking, bookingId) ->
                                TextButton(
                                    enabled = !masked,
                                    onClick = {
                                        assigningBooking = false
                                        onLinkDocuments(selectedIdList, bookingId)
                                    },
                                    modifier = Modifier.fillMaxWidth().testTag("document-booking-${booking.id}"),
                                ) {
                                    Text(
                                        listOf(
                                            booking.bookingDate.toString(),
                                            if (masked) {
                                                "••••••"
                                            } else {
                                                booking.counterparty.ifBlank { booking.purpose }.ifBlank { booking.id }
                                            },
                                        ).joinToString(" · "),
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                            }
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { assigningBooking = false }) { Text("Abbrechen") }
            },
        )
    }

    if (deleting.isNotEmpty() && state.vaultState == VaultState.Own) {
        val count = deleting.size
        AlertDialog(
            onDismissRequest = { deleting = emptyList() },
            title = { Text(if (count == 1) "Beleg löschen?" else "$count Belege löschen?") },
            text = {
                Text(
                    if (count == 1) {
                        val title = if (masked) "••••••" else deleting.first().title
                        "„$title“ wird unwiderruflich gelöscht."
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
    masked: Boolean,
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
                enabled = !doc.isLinkReceipt,
                modifier = Modifier.testTag("document-select-${doc.id}"),
            )
            Column(
                Modifier.weight(1f).padding(start = 6.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = if (masked) {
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
                val details = listOfNotNull(
                    doc.originLabel,
                    doc.docType.takeIf { it.isNotBlank() },
                    doc.docDate.takeIf { it.isNotBlank() },
                    doc.accountName.takeIf { it.isNotBlank() }?.let { if (masked) "••••••" else it },
                    doc.bookingLabel.takeIf { it.isNotBlank() }?.let { if (masked) "••••••" else it },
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

private fun connectionLabel(connection: BankConnection, masked: Boolean): String {
    if (masked) return "••••••"
    return connection.displayName.ifBlank { connection.loginName }.ifBlank { "Zugang ${connection.id}" }
}
