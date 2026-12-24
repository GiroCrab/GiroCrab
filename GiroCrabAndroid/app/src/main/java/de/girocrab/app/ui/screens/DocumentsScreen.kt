package de.girocrab.app.ui.screens

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Badge
import androidx.compose.material3.Card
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
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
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
) {
    var scope by rememberSaveable { mutableStateOf(DocumentScope.All) }
    var search by rememberSaveable { mutableStateOf("") }
    var accountId by rememberSaveable { mutableStateOf<Long?>(null) }
    var connectionId by rememberSaveable { mutableStateOf<Long?>(null) }
    var unlinkedOnly by rememberSaveable { mutableStateOf(false) }
    var unseenOnly by rememberSaveable { mutableStateOf(false) }

    val filter = DocumentFilter(
        accountId = accountId,
        search = search.trim().takeIf { it.isNotEmpty() },
        unlinkedOnly = unlinkedOnly,
        connectionId = connectionId,
    )

    // `documentsEpoch` stößt nach einem Bank-Sync neu an, der Dokumente importiert, ohne dass
    // sich `vaultState` oder der Filter ändert (#3602 review).
    LaunchedEffect(filter, state.vaultState, state.documentsEpoch) {
        if (state.vaultState == VaultState.Own) onLoad(filter)
    }

    val visible = filterDocumentsForUi(state.documents, scope, unseenOnly)
    val connectionAccountsKnown = connectionId == null ||
        (!state.documentsLoading && state.documentsError == null &&
            state.documentConnectionAccountIdsFor == connectionId)
    val accounts = remember(
        state.data.accounts, state.documentAccountIds, state.documentConnectionAccountIds,
        connectionId, connectionAccountsKnown,
    ) {
        state.data.accounts.filter { account ->
            val id = account.id.toLongOrNull()
            val hasDocs = state.documentAccountIds.isEmpty() || id in state.documentAccountIds
            // Bevor der Leselauf zur gewählten Verbindung zurückkam (oder wenn er fehlschlug),
            // ist die Verbindungs-Menge nicht bekannt; danach schränkt sie die Auswahl ein.
            val inConnection = connectionId == null || !connectionAccountsKnown ||
                id in state.documentConnectionAccountIds
            hasDocs && inConnection
        }
    }
    // Ein Konto, das nicht zur neu gewählten Verbindung gehört, darf nicht als Filter stehen
    // bleiben (iOS `selectDocumentsConnection`). Validiert wird ausschließlich nach einem
    // erfolgreichen Leselauf für die aktuell gewählte Verbindung: weder eine veraltete Antwort
    // der vorherigen Verbindung noch ein fehlgeschlagener Lauf darf die Auswahl löschen
    // (#3602 follow-up).
    LaunchedEffect(state.documentsLoadedGen, connectionId) {
        if (connectionId != null && state.documentsLoadedGen > 0 &&
            !state.documentsLoading && state.documentsError == null &&
            state.documentConnectionAccountIdsFor == connectionId &&
            accountId != null && accountId !in state.documentConnectionAccountIds
        ) {
            accountId = null
        }
    }
    val connections = state.bankConnections
    val masked = state.privacyMode
    val accountLabel = if (masked && accountId != null) "••••"
        else (accounts.firstOrNull { it.id.toLongOrNull() == accountId }?.name ?: "Alle Konten")
    val connectionLabel = if (masked && connectionId != null) "••••"
        else (connections.firstOrNull { it.id == connectionId }?.let(::connectionLabel)
            ?: "Alle Verbindungen")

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
            value = if (masked) "••••••" else search,
            onValueChange = { if (!masked) search = it },
            label = { Text("Suchen") },
            singleLine = true,
            readOnly = masked,
            visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
            modifier = Modifier.fillMaxWidth().testTag("document-search"),
        )

        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterMenu(
                label = accountLabel,
                active = accountId != null,
                modifier = Modifier.weight(1f),
                options = listOf<Pair<Long?, String>>(null to "Alle Konten") +
                    accounts.map { account -> account.id.toLongOrNull() to maskOr(account.name, masked) },
                onSelect = { accountId = it },
            )
            FilterMenu(
                label = connectionLabel,
                active = connectionId != null,
                modifier = Modifier.weight(1f),
                options = listOf<Pair<Long?, String>>(null to "Alle Verbindungen") +
                    connections.map { connection -> connection.id to maskOr(connectionLabel(connection), masked) },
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
            DocumentRow(doc = doc, privacyMode = masked, onMarkSeen = onMarkSeen, onOpen = onOpen)
        }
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
    privacyMode: Boolean,
    onMarkSeen: (List<Long>, Boolean) -> Unit,
    onOpen: (DocumentInfo) -> Unit,
) {
    val rowModifier = Modifier
        .fillMaxWidth()
        .let { if (doc.canPreview && !privacyMode) it.clickable { onOpen(doc) } else it }
    Card(
        modifier = rowModifier,
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = if (privacyMode) "••••••" else doc.title.ifBlank { doc.fileName.ifBlank { "Dokument" } },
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
                maskOr(doc.originLabel, privacyMode),
                doc.docType.takeIf { it.isNotBlank() },
                doc.docDate.takeIf { it.isNotBlank() },
                maskOr(doc.accountName, privacyMode),
                maskOr(doc.bookingLabel, privacyMode),
            ).joinToString(" · ")
            if (details.isNotBlank()) {
                Text(details, style = MaterialTheme.typography.bodySmall)
            }
            if (doc.isLinkReceipt) {
                Text(
                    "Link-Beleg ohne gespeicherte Datei",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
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

private fun maskOr(value: String, privacyMode: Boolean): String =
    if (value.isBlank()) "" else if (privacyMode) "••••••" else value

private fun connectionLabel(connection: BankConnection): String =
    connection.displayName.ifBlank { connection.loginName }.ifBlank { "Zugang ${connection.id}" }
