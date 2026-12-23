package de.girocrab.app.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Palette
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.Account
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.UserGroup
import de.girocrab.app.model.parentCandidates
import de.girocrab.app.model.userGroupAccountCountText
import de.girocrab.app.model.userGroupDeleteMessage
import de.girocrab.app.model.userGroupSubtree

/** Dieselben zwölf Farben wie im Kern (`ACCOUNT_COLOR_PALETTE`). */
private val GROUP_COLORS = listOf(
    "#2563EB", "#D97706", "#059669", "#DC2626", "#C026D3", "#65A30D",
    "#DB2777", "#7C3AED", "#0891B2", "#EA580C", "#4F46E5", "#0D9488",
)

/** Symbole, die der Kern als SF-Symbol-Namen speichert; Android zeigt sie als Namen. */
private val GROUP_SYMBOLS = listOf(
    "folder", "house", "briefcase", "person.2", "creditcard", "banknote",
    "chart.line.uptrend.xyaxis", "car", "airplane", "gift", "star", "tray",
)

private fun groupColor(hex: String): Color {
    val rgb = hex.removePrefix("#").toLongOrNull(16) ?: 0x607D8BL
    return Color(0xFF000000L or rgb)
}

/** Index des Wurzel-Eintrags des benachbarten Geschwister-Teilbaums im flachen parent-first-Baum. */
private fun siblingRootIndex(groups: List<UserGroup>, index: Int, up: Boolean): Int? {
    val group = groups.getOrNull(index) ?: return null
    var cursor = if (up) index - 1 else index + 1
    while (cursor in groups.indices && groups[cursor].depth > group.depth) {
        cursor += if (up) -1 else 1
    }
    val sibling = groups.getOrNull(cursor) ?: return null
    return if (sibling.depth == group.depth && sibling.parentUuid == group.parentUuid) cursor else null
}

/** End-Index (exklusiv) des Teilbaums, der beim Eintrag [start] beginnt. */
private fun subtreeEnd(groups: List<UserGroup>, start: Int): Int {
    val depth = groups[start].depth
    var end = start + 1
    while (end < groups.size && !groups[end].isUngrouped && groups[end].depth > depth) end++
    return end
}

/** Tauscht zwei benachbarte Geschwister-Teilbäume samt aller Untergruppen. */
private fun swapSiblingSubtrees(groups: List<UserGroup>, first: Int, second: Int): List<UserGroup> {
    val a = minOf(first, second)
    val b = maxOf(first, second)
    val aEnd = subtreeEnd(groups, a)
    val bEnd = subtreeEnd(groups, b)
    return groups.take(a) + groups.subList(b, bEnd) + groups.subList(a, aEnd) + groups.drop(bEnd)
}

private fun maskedGroupName(name: String, privacyMode: Boolean): String =
    if (privacyMode && name.isNotBlank()) "••••••" else name

private fun maskedGroupAccountDetail(account: Account, privacyMode: Boolean): String =
    if (!privacyMode) {
        listOf(account.bankName, account.iban ?: "").filter { it.isNotBlank() }.joinToString(" · ")
    } else {
        buildList {
            if (account.bankName.isNotBlank()) add("••••••")
            if (!account.iban.isNullOrBlank()) add("••••••••••••")
        }.joinToString(" · ")
    }

/**
 * 4.3 Konto-Gruppen pflegen, gespiegelt an iOS `GroupManagerSheet`/`AccountGroupsSettings`:
 * flache Gruppenliste mit Einrückung nach `depth`, alle Aktionen je Gruppe, dazu die Konten der
 * gewählten Gruppe zum Verschieben und Sortieren. Änderungen gehen sofort an den Kern; das Sheet
 * zeigt danach nur, was der Kern zurückliest. Bankgruppen ([de.girocrab.app.model.AccountGroup])
 * bleiben davon unberührt.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AccountGroupsSheet(
    state: AppUiState,
    onDismiss: () -> Unit,
    onCreate: (name: String, parentUuid: String?) -> Unit,
    onRename: (UserGroup, String) -> UserGroup?,
    onMerge: (UserGroup, UserGroup) -> Unit,
    onSetParent: (UserGroup, String?) -> Unit,
    onUpdate: (UserGroup, String?, String?, Boolean?) -> Unit,
    onColor: (UserGroup, String?) -> Unit,
    onDelete: (UserGroup) -> Unit,
    onMoveAccount: (String, String?) -> Unit,
    onReorderAccounts: (String?, List<String>) -> Unit,
    onReorderGroups: (List<String>) -> Unit,
) {
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val named = remember(state.data.userGroups) { state.data.userGroups.filterNot { it.isUngrouped } }
    val ungrouped = remember(state.data.userGroups, state.data.accounts) {
        state.data.userGroups.firstOrNull { it.isUngrouped } ?: syntheticUngrouped(state, named)
    }
    val groups = remember(named, ungrouped) { named + ungrouped }

    var selectedUuid by remember { mutableStateOf<String?>(null) }
    var showCreate by remember { mutableStateOf(false) }
    var createParent by remember { mutableStateOf<UserGroup?>(null) }
    var createText by remember { mutableStateOf("") }
    var renameTarget by remember { mutableStateOf<UserGroup?>(null) }
    var renameText by remember { mutableStateOf("") }
    var mergeFrom by remember { mutableStateOf<UserGroup?>(null) }
    var mergeInto by remember { mutableStateOf<UserGroup?>(null) }
    var deleteTarget by remember { mutableStateOf<UserGroup?>(null) }
    var moveParentTarget by remember { mutableStateOf<UserGroup?>(null) }
    var iconColorUuid by remember { mutableStateOf<String?>(null) }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text("Kontogruppen", style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                TextButton(onClick = onDismiss) { Text("Fertig") }
            }
            Text(
                "Mit Gruppen trennen Sie z. B. private und geschäftliche Konten. Änderungen werden direkt gespeichert.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            TextButton(onClick = { createParent = null; createText = ""; showCreate = true }) {
                Icon(Icons.Default.Add, contentDescription = null)
                Spacer(Modifier.size(6.dp))
                Text("Neue Gruppe …")
            }
            Column(Modifier.heightIn(max = 420.dp).verticalScroll(rememberScrollState())) {
                groups.forEach { group ->
                    GroupManagerRow(
                        group = group,
                        named = named,
                        selected = selectedUuid == group.uuid,
                        onSelect = { selectedUuid = if (selectedUuid == group.uuid) null else group.uuid },
                        onCreateSubgroup = { createParent = group; createText = ""; showCreate = true },
                        onRename = { renameTarget = group; renameText = group.name },
                        onIconColor = { iconColorUuid = group.uuid },
                        onMoveParent = { moveParentTarget = group },
                        onToggleTotal = { onUpdate(group, null, null, !group.includeInTotal) },
                        onDelete = { deleteTarget = group },
                        onMoveUp = {
                            siblingRootIndex(named, named.indexOfFirst { it.uuid == group.uuid }, up = true)
                                ?.let { sibling ->
                                    onReorderGroups(
                                        swapSiblingSubtrees(named, named.indexOfFirst { it.uuid == group.uuid }, sibling)
                                            .map { it.uuid },
                                    )
                                }
                        },
                        onMoveDown = {
                            siblingRootIndex(named, named.indexOfFirst { it.uuid == group.uuid }, up = false)
                                ?.let { sibling ->
                                    onReorderGroups(
                                        swapSiblingSubtrees(named, named.indexOfFirst { it.uuid == group.uuid }, sibling)
                                            .map { it.uuid },
                                    )
                                }
                        },
                    )
                    if (selectedUuid == group.uuid) {
                        GroupAccountsEditor(
                            group = group,
                            groups = groups,
                            accounts = state.data.accounts,
                            privacyMode = state.privacyMode,
                            onMoveAccount = onMoveAccount,
                            onReorderAccounts = onReorderAccounts,
                        )
                    }
                }
            }
        }
    }

    if (showCreate) {
        val parent = createParent
        AlertDialog(
            onDismissRequest = { showCreate = false },
            title = { Text(parent?.let { "Neue Untergruppe in „${it.name}“" } ?: "Neue Gruppe") },
            text = {
                OutlinedTextField(
                    value = createText,
                    onValueChange = { createText = it },
                    label = { Text("Name, z. B. „Privat“ oder „Geschäft“") },
                    singleLine = true,
                )
            },
            confirmButton = {
                TextButton(
                    enabled = createText.isNotBlank(),
                    onClick = {
                        onCreate(createText.trim(), parent?.uuid)
                        showCreate = false
                    },
                ) { Text("Anlegen") }
            },
            dismissButton = { TextButton(onClick = { showCreate = false }) { Text("Abbrechen") } },
        )
    }

    renameTarget?.let { target ->
        AlertDialog(
            onDismissRequest = { renameTarget = null },
            title = { Text("Gruppe umbenennen") },
            text = {
                OutlinedTextField(
                    value = renameText,
                    onValueChange = { renameText = it },
                    label = { Text("Name, z. B. „Privat“ oder „Geschäft“") },
                    singleLine = true,
                )
            },
            confirmButton = {
                TextButton(
                    enabled = renameText.isNotBlank(),
                    onClick = {
                        val clean = renameText.trim()
                        renameTarget = null
                        val other = onRename(target, clean)
                        if (other != null) {
                            mergeFrom = target
                            mergeInto = other
                        }
                    },
                ) { Text("Umbenennen") }
            },
            dismissButton = { TextButton(onClick = { renameTarget = null }) { Text("Abbrechen") } },
        )
    }

    val from = mergeFrom
    val into = mergeInto
    if (from != null && into != null) {
        AlertDialog(
            onDismissRequest = { mergeFrom = null; mergeInto = null },
            title = { Text("Mit „${into.name}“ zusammenführen?") },
            text = { Text("Die Konten aus „${from.name}“ kommen nach „${into.name}“. „${from.name}“ wird entfernt.") },
            confirmButton = {
                TextButton(onClick = {
                    onMerge(from, into)
                    mergeFrom = null
                    mergeInto = null
                }) { Text("Zusammenführen") }
            },
            dismissButton = { TextButton(onClick = { mergeFrom = null; mergeInto = null }) { Text("Abbrechen") } },
        )
    }

    deleteTarget?.let { target ->
        val parentName = state.data.userGroups.firstOrNull { it.uuid == target.parentUuid }?.name
        val subgroups = named.userGroupSubtree(target.uuid).size - 1
        AlertDialog(
            onDismissRequest = { deleteTarget = null },
            title = { Text("Gruppe „${target.name}“ löschen?") },
            text = { Text(userGroupDeleteMessage(target, parentName, subgroups)) },
            confirmButton = {
                TextButton(onClick = {
                    onDelete(target)
                    deleteTarget = null
                    if (selectedUuid == target.uuid) selectedUuid = null
                }) { Text("Löschen", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { deleteTarget = null }) { Text("Abbrechen") } },
        )
    }

    moveParentTarget?.let { target ->
        val live = state.data.userGroups.firstOrNull { it.uuid == target.uuid } ?: target
        val candidates = state.data.userGroups.parentCandidates(live)
        AlertDialog(
            onDismissRequest = { moveParentTarget = null },
            title = { Text("„${live.name}“ verschieben nach") },
            text = {
                Column(Modifier.heightIn(max = 360.dp).verticalScroll(rememberScrollState())) {
                    Row(
                        Modifier.fillMaxWidth().clickable {
                            onSetParent(live, null)
                            moveParentTarget = null
                        }.padding(vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(selected = live.parentUuid == null, onClick = null)
                        Spacer(Modifier.size(8.dp))
                        Text("Keine (oberste Ebene)")
                    }
                    candidates.forEach { candidate ->
                        Row(
                            Modifier.fillMaxWidth().clickable {
                                onSetParent(live, candidate.uuid)
                                moveParentTarget = null
                            }.padding(vertical = 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            RadioButton(selected = live.parentUuid == candidate.uuid, onClick = null)
                            Spacer(Modifier.size(8.dp))
                            Text("\u2003".repeat(candidate.depth) + candidate.name)
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { moveParentTarget = null }) { Text("Fertig") } },
        )
    }

    iconColorUuid?.let { uuid ->
        val live = state.data.userGroups.firstOrNull { it.uuid == uuid }
        if (live == null) {
            iconColorUuid = null
        } else {
            AlertDialog(
                onDismissRequest = { iconColorUuid = null },
                title = { Text("Symbol & Farbe") },
                text = {
                    Column(Modifier.heightIn(max = 420.dp).verticalScroll(rememberScrollState())) {
                        Text("Farbe", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        GROUP_COLORS.chunked(6).forEach { row ->
                            Row(
                                Modifier.horizontalScroll(rememberScrollState()).padding(vertical = 4.dp),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                row.forEach { hex ->
                                    val chosen = live.colorHex.equals(hex, ignoreCase = true)
                                    Box(
                                        Modifier.size(30.dp).clip(CircleShape)
                                            .background(groupColor(hex))
                                            .border(
                                                width = if (chosen) 2.dp else 0.dp,
                                                color = MaterialTheme.colorScheme.onSurface,
                                                shape = CircleShape,
                                            )
                                            .clickable { onColor(live, hex) },
                                    )
                                }
                            }
                        }
                        TextButton(onClick = { onColor(live, null) }) { Text("Keine Farbe") }
                        Text(
                            "Symbol",
                            style = MaterialTheme.typography.titleSmall,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.padding(top = 8.dp),
                        )
                        GROUP_SYMBOLS.chunked(2).forEach { row ->
                            Row(Modifier.fillMaxWidth()) {
                                row.forEach { symbol ->
                                    val chosen = live.sfSymbol == symbol
                                    Row(
                                        Modifier.weight(1f).clickable { onUpdate(live, null, symbol, null) }
                                            .padding(vertical = 8.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        if (chosen) {
                                            Icon(Icons.Default.Check, contentDescription = null, modifier = Modifier.size(18.dp))
                                        } else {
                                            Spacer(Modifier.size(18.dp))
                                        }
                                        Spacer(Modifier.size(6.dp))
                                        Text(symbol, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    }
                                }
                                if (row.size == 1) Spacer(Modifier.weight(1f))
                            }
                        }
                    }
                },
                confirmButton = { TextButton(onClick = { iconColorUuid = null }) { Text("Fertig") } },
            )
        }
    }
}

/** „Ohne Gruppe“, wenn der Kern keinen Eintrag liefert (keine gruppenlosen Konten). */
private fun syntheticUngrouped(state: AppUiState, named: List<UserGroup>): UserGroup {
    val known = named.map { it.uuid }.toSet()
    val ids = state.data.accounts.filter { it.userGroupUuid == null || it.userGroupUuid !in known }.map { it.id }
    return UserGroup(
        uuid = "",
        name = "Ohne Gruppe",
        sfSymbol = "tray",
        sortOrder = Int.MAX_VALUE,
        isUngrouped = true,
        accountIds = ids,
    )
}

@Composable
private fun GroupManagerRow(
    group: UserGroup,
    named: List<UserGroup>,
    selected: Boolean,
    onSelect: () -> Unit,
    onCreateSubgroup: () -> Unit,
    onRename: () -> Unit,
    onIconColor: () -> Unit,
    onMoveParent: () -> Unit,
    onToggleTotal: () -> Unit,
    onDelete: () -> Unit,
    onMoveUp: () -> Unit,
    onMoveDown: () -> Unit,
) {
    var menuOpen by remember(group.uuid) { mutableStateOf(false) }
    val index = named.indexOfFirst { it.uuid == group.uuid }
    Row(
        Modifier.fillMaxWidth()
            .background(
                if (selected) MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.35f) else Color.Transparent,
                RoundedCornerShape(8.dp),
            )
            .clickable(onClick = onSelect)
            .padding(start = (12 + group.depth * 16).dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Default.Folder, contentDescription = null, modifier = Modifier.size(20.dp))
        Spacer(Modifier.size(8.dp))
        Column(Modifier.weight(1f)) {
            Text(group.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                userGroupAccountCountText(group.accountIds.size) + if (!group.inTotal) " · nicht in Gesamtsumme" else "",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (!group.isUngrouped) {
            Box {
                IconButton(onClick = { menuOpen = true }) {
                    Icon(Icons.Default.MoreVert, contentDescription = "Gruppenaktionen")
                }
                DropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                    DropdownMenuItem(
                        text = { Text("Neue Untergruppe …") },
                        onClick = { menuOpen = false; onCreateSubgroup() },
                        leadingIcon = { Icon(Icons.Default.Add, contentDescription = null) },
                    )
                    DropdownMenuItem(
                        text = { Text("Umbenennen …") },
                        onClick = { menuOpen = false; onRename() },
                        leadingIcon = { Icon(Icons.Default.Edit, contentDescription = null) },
                    )
                    DropdownMenuItem(
                        text = { Text("Symbol & Farbe …") },
                        onClick = { menuOpen = false; onIconColor() },
                        leadingIcon = { Icon(Icons.Default.Palette, contentDescription = null) },
                    )
                    DropdownMenuItem(
                        text = { Text("Verschieben nach …") },
                        onClick = { menuOpen = false; onMoveParent() },
                    )
                    DropdownMenuItem(
                        text = { Text("In Gesamtsumme einbeziehen") },
                        onClick = { menuOpen = false; onToggleTotal() },
                        leadingIcon = {
                            if (group.includeInTotal) Icon(Icons.Default.Check, contentDescription = null)
                        },
                    )
                    if (siblingRootIndex(named, index, up = true) != null) {
                        DropdownMenuItem(
                            text = { Text("Nach oben") },
                            onClick = { menuOpen = false; onMoveUp() },
                            leadingIcon = { Icon(Icons.Default.ExpandLess, contentDescription = null) },
                        )
                    }
                    if (siblingRootIndex(named, index, up = false) != null) {
                        DropdownMenuItem(
                            text = { Text("Nach unten") },
                            onClick = { menuOpen = false; onMoveDown() },
                            leadingIcon = { Icon(Icons.Default.ExpandMore, contentDescription = null) },
                        )
                    }
                    DropdownMenuItem(
                        text = { Text("Gruppe löschen …") },
                        onClick = { menuOpen = false; onDelete() },
                        leadingIcon = { Icon(Icons.Default.Delete, contentDescription = null) },
                    )
                }
            }
        }
    }
}

@Composable
private fun GroupAccountsEditor(
    group: UserGroup,
    groups: List<UserGroup>,
    accounts: List<Account>,
    privacyMode: Boolean,
    onMoveAccount: (String, String?) -> Unit,
    onReorderAccounts: (String?, List<String>) -> Unit,
) {
    val byId = remember(accounts) { accounts.associateBy { it.id } }
    val members = remember(group.accountIds, byId) { group.accountIds.mapNotNull { byId[it] } }
    val target: String? = if (group.isUngrouped) null else group.uuid
    val addable = accounts.filter { it.userGroupUuid != target && !it.archived }
    var addOpen by remember(group.uuid) { mutableStateOf(false) }

    Column(
        Modifier.fillMaxWidth().padding(start = (28 + group.depth * 16).dp, end = 8.dp, bottom = 8.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (members.isEmpty()) {
            Text(
                if (group.isUngrouped) "Alle Konten sind in Gruppen." else "Noch keine Konten – mit + hinzufügen.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        members.forEachIndexed { index, account ->
            GroupAccountRow(
                account = account,
                groups = groups,
                currentGroupUuid = group.uuid,
                privacyMode = privacyMode,
                canMoveUp = index > 0,
                canMoveDown = index < members.lastIndex,
                onMoveTo = { targetUuid -> onMoveAccount(account.id, targetUuid) },
                onMoveUp = {
                    val ids = group.accountIds.toMutableList()
                    val item = ids.removeAt(index)
                    ids.add(index - 1, item)
                    onReorderAccounts(target, ids)
                },
                onMoveDown = {
                    val ids = group.accountIds.toMutableList()
                    val item = ids.removeAt(index)
                    ids.add(index + 1, item)
                    onReorderAccounts(target, ids)
                },
            )
        }
        Box {
            TextButton(onClick = { addOpen = true }, enabled = addable.isNotEmpty()) {
                Icon(Icons.Default.Add, contentDescription = null)
                Spacer(Modifier.size(6.dp))
                Text("Konto hinzufügen")
            }
            DropdownMenu(expanded = addOpen, onDismissRequest = { addOpen = false }) {
                addable.forEach { account ->
                    DropdownMenuItem(
                        text = { Text(maskedGroupName(account.name, privacyMode)) },
                        onClick = {
                            addOpen = false
                            onMoveAccount(account.id, target)
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun GroupAccountRow(
    account: Account,
    groups: List<UserGroup>,
    currentGroupUuid: String,
    privacyMode: Boolean,
    canMoveUp: Boolean,
    canMoveDown: Boolean,
    onMoveTo: (String?) -> Unit,
    onMoveUp: () -> Unit,
    onMoveDown: () -> Unit,
) {
    var moveOpen by remember(account.id) { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(maskedGroupName(account.name, privacyMode), maxLines = 1, overflow = TextOverflow.Ellipsis)
            val detail = maskedGroupAccountDetail(account, privacyMode)
            if (detail.isNotBlank()) {
                Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        IconButton(onClick = onMoveUp, enabled = canMoveUp) {
            Icon(Icons.Default.ExpandLess, contentDescription = "Konto nach oben")
        }
        IconButton(onClick = onMoveDown, enabled = canMoveDown) {
            Icon(Icons.Default.ExpandMore, contentDescription = "Konto nach unten")
        }
        Box {
            TextButton(onClick = { moveOpen = true }) { Text("Verschieben") }
            DropdownMenu(expanded = moveOpen, onDismissRequest = { moveOpen = false }) {
                groups.forEach { target ->
                    val targetUuid = if (target.isUngrouped) null else target.uuid
                    if (targetUuid != currentGroupUuid.takeIf { it.isNotEmpty() }) {
                        DropdownMenuItem(
                            text = { Text("\u2003".repeat(target.depth) + target.name) },
                            onClick = {
                                moveOpen = false
                                onMoveTo(targetUuid)
                            },
                        )
                    }
                }
            }
        }
    }
}
