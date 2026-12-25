package de.girocrab.app.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.Booking
import de.girocrab.app.model.Category

/** Resolution of active quick-picker target IDs against the current booking snapshot. */
internal sealed interface CategoryPickerResolution {
    /** Snapshot is transiently empty (e.g. during reload); keep the sheet state intact. */
    data object Loading : CategoryPickerResolution

    /** No eligible targets remain and no single newly-split target needs detail confirmation. */
    data object Empty : CategoryPickerResolution

    /** The sole target became split while the picker was open; route to detail confirmation. */
    data class RedirectToSplitDetail(val booking: Booking) : CategoryPickerResolution

    /** One or more non-split bookings are eligible for quick categorization. */
    data class Ready(val targets: List<Booking>) : CategoryPickerResolution
}

/**
 * Re-resolves picker targets against the current snapshot so bookings that became split while the
 * sheet was open are excluded, a single newly split target routes to detail confirmation, and a
 * transient empty booking list during reload does not close an open sheet.
 */
internal fun resolveCategoryPickerTargets(
    pickerBookingIds: List<String>,
    bookings: List<Booking>,
    loading: Boolean,
): CategoryPickerResolution {
    if (pickerBookingIds.isEmpty()) return CategoryPickerResolution.Empty
    // Nur ein echter Ladezustand hält das Sheet bei einem leeren Snapshot offen; ein
    // abgeschlossener Snapshot ohne Buchungen (z. B. gelöschte letzte Buchung) schließt es.
    if (bookings.isEmpty()) return if (loading) CategoryPickerResolution.Loading else CategoryPickerResolution.Empty
    val idSet = pickerBookingIds.toSet()
    val matched = bookings.filter { it.id in idSet }
    val eligible = matched.filter { it.splits.isEmpty() }
    if (eligible.isNotEmpty()) return CategoryPickerResolution.Ready(eligible)
    if (pickerBookingIds.size == 1) {
        val splitTarget = matched.singleOrNull { it.splits.isNotEmpty() }
        if (splitTarget != null) return CategoryPickerResolution.RedirectToSplitDetail(splitTarget)
    }
    return CategoryPickerResolution.Empty
}

/** Button label in `SelectionSummaryBar` that surfaces excluded split bookings in mixed selections. */
internal fun selectionCategorizeButtonLabel(eligibleCount: Int, totalSelected: Int): String =
    if (eligibleCount < totalSelected) "Kategorie ($eligibleCount/$totalSelected)" else "Kategorie"

/** Row in [QuickCategoryPickerSheet], indented by tree depth like iOS `BookingCategoryPicker`. */
data class CategoryPickerRow(
    val category: Category,
    val depth: Int,
)

/**
 * Pure tree-ordering and search helper mirroring iOS `CategoryManagerList.rows` /
 * `BookingCategoryPicker.rows`: roots first with children underneath; when searching, matching
 * categories plus their ancestors are kept so subcategories retain their tree context.
 */
fun categoryPickerRows(categories: List<Category>, query: String): List<CategoryPickerRow> {
    if (categories.isEmpty()) return emptyList()
    val byId = categories.associateBy { it.id }
    val childrenByParent = categories.groupBy { c ->
        c.parentId?.takeIf { it in byId && it != c.id }
    }
    val ordered = ArrayList<CategoryPickerRow>(categories.size)
    val visited = HashSet<String>(categories.size)
    fun visit(parentId: String?, depth: Int) {
        childrenByParent[parentId].orEmpty().forEach { c ->
            if (visited.add(c.id)) {
                ordered += CategoryPickerRow(c, depth)
                visit(c.id, depth + 1)
            }
        }
    }
    visit(null, 0)
    // Defensive fallback in case of orphaned cycles.
    categories.forEach { c ->
        if (visited.add(c.id)) ordered += CategoryPickerRow(c, 0)
    }

    val q = query.trim()
    if (q.isEmpty()) return ordered

    val keep = HashSet<String>()
    for (row in ordered) {
        val c = row.category
        if (c.name.contains(q, ignoreCase = true) || c.path.contains(q, ignoreCase = true)) {
            var cur: String? = c.id
            while (cur != null && keep.add(cur)) {
                cur = byId[cur]?.parentId?.takeIf { it in byId }
            }
        }
    }
    return ordered.filter { it.category.id in keep }
}

/**
 * Searchable bottom sheet for quick category assignment from the booking stream (mirrors iOS
 * `BookingCategoryPicker` / `CategoryAssignMenu` › „Kategorisieren …").
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun QuickCategoryPickerSheet(
    categories: List<Category>,
    currentCategoryId: String?,
    suggestedCategory: Category?,
    targetCount: Int,
    canRemove: Boolean,
    onPick: (String?) -> Unit,
    onDismiss: () -> Unit,
) {
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var query by rememberSaveable { mutableStateOf("") }
    val rows = remember(categories, query) { categoryPickerRows(categories, query) }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    if (targetCount > 1) "$targetCount Buchungen kategorisieren" else "Kategorie wählen",
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.weight(1f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (canRemove) {
                    TextButton(onClick = { onPick(null) }) {
                        Text("Entfernen")
                    }
                }
            }
            OutlinedTextField(
                value = query,
                onValueChange = { query = it },
                placeholder = { Text("Kategorie suchen …") },
                leadingIcon = { Icon(Icons.Filled.Search, contentDescription = null) },
                trailingIcon = {
                    if (query.isNotEmpty()) {
                        IconButton(onClick = { query = "" }) {
                            Icon(Icons.Filled.Close, contentDescription = "Suche löschen")
                        }
                    }
                },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            if (suggestedCategory != null && query.isBlank()) {
                Surface(
                    color = MaterialTheme.colorScheme.primaryContainer,
                    shape = MaterialTheme.shapes.small,
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 48.dp)
                        .clickable { onPick(suggestedCategory.id) },
                ) {
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .heightIn(min = 48.dp)
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Icon(
                            Icons.Filled.History,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.size(18.dp),
                        )
                        Text(
                            "Vorschlag übernehmen: ${suggestedCategory.name}",
                            style = MaterialTheme.typography.bodyMedium,
                            fontWeight = FontWeight.Medium,
                            color = MaterialTheme.colorScheme.onPrimaryContainer,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
            if (rows.isEmpty()) {
                Text(
                    if (query.isBlank()) "Keine Kategorien vorhanden." else "Keine passenden Kategorien.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(vertical = 16.dp),
                )
            } else {
                LazyColumn(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(max = 420.dp),
                ) {
                    items(rows, key = { it.category.id }) { row ->
                        val cat = row.category
                        val isCurrent = cat.id == currentCategoryId
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = 48.dp)
                                .clickable { onPick(cat.id) }
                                .padding(
                                    start = (row.depth * 16).dp,
                                    top = 10.dp,
                                    bottom = 10.dp,
                                    end = 4.dp,
                                ),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Box(Modifier.size(12.dp).background(Color(cat.colorHex), CircleShape))
                            Spacer(Modifier.width(12.dp))
                            Text(
                                cat.name,
                                style = MaterialTheme.typography.bodyLarge,
                                fontWeight = if (isCurrent) FontWeight.SemiBold else FontWeight.Normal,
                                color = if (isCurrent) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f),
                            )
                            if (isCurrent) {
                                Icon(
                                    Icons.Filled.Check,
                                    contentDescription = "Ausgewählt",
                                    tint = MaterialTheme.colorScheme.primary,
                                    modifier = Modifier.size(20.dp),
                                )
                            }
                        }
                        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                    }
                }
            }
        }
    }
}
