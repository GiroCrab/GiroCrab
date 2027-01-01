package de.girocrab.app.ui.screens

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import de.girocrab.app.ui.theme.GiroColors
import de.girocrab.app.ui.theme.LocalGiroColors
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.AttachFile
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.DoneAll
import androidx.compose.material.icons.filled.Insights
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.Sync
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.TextButton
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountGroup
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.Booking
import de.girocrab.app.model.BookingFilter
import de.girocrab.app.model.Category
import de.girocrab.app.model.FlowTotals
import de.girocrab.app.model.ConnectorKind
import de.girocrab.app.model.Direction
import de.girocrab.app.model.Scope
import de.girocrab.app.model.Tag
import de.girocrab.app.model.VaultState
import de.girocrab.app.model.selectionTotals
import java.time.LocalDate
import kotlinx.coroutines.delay
import java.time.YearMonth
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToLong

enum class TimeRange(val label: String, val days: Long? = null) {
    All("Alle"),
    Days30("30 Tage", 30),
    Days60("60 Tage", 60),
    Days90("90 Tage", 90),
    Days120("120 Tage", 120),
    Days365("365 Tage", 365),
    ThisYear("Dieses Jahr"),
    PayPeriod("Gehaltsperiode (15.–14.)"),
    Custom("Benutzerdefiniert");

    fun presetFrom(today: LocalDate): LocalDate? = when {
        days != null -> today.minusDays(days - 1)
        this == ThisYear -> today.withDayOfYear(1)
        this == PayPeriod -> if (today.dayOfMonth >= 15) today.withDayOfMonth(15) else today.minusMonths(1).withDayOfMonth(15)
        else -> null
    }
}

enum class StatusFilter(val label: String) {
    All("Alle"), Unchecked("Ungeprüft"), Checked("Geprüft")
}

private data class BookingFilterDraft(
    val search: String,
    val filter: BookingFilter,
    val range: TimeRange,
    val paymentMethod: String?,
    val statusFilter: StatusFilter,
    val docsOnly: Boolean,
    val transferOnly: Boolean,
    val scope: Scope,
)

/**
 * Der Filterdialog verwaltet die Kategorie nicht selbst. Eine aus der Suche aufgelöste Kategorie
 * darf deshalb nicht als explizite Auswahl in den Entwurf wandern, sonst bliebe sie nach dem
 * Leeren oder Ändern der Suche stehen (CodeRabbit review #4529).
 */
internal fun dialogBaseFilter(filter: BookingFilter, searchAppliedCategoryId: String?): BookingFilter =
    if (searchAppliedCategoryId != null && filter.categoryId == searchAppliedCategoryId) {
        filter.copy(categoryId = null)
    } else {
        filter
    }

private val DE: Locale = Locale.GERMANY
private val dayFmt: DateTimeFormatter = DateTimeFormatter.ofPattern("dd.MM.", DE)
private val tabular = FontFamily.Default
private val tnum = androidx.compose.ui.text.TextStyle(fontFeatureSettings = "tnum")

private fun color(hex: Long) = Color(hex)

/** Pure grouping helper: newest month first. Header sums come from [StreamCoreTotals], not raw amounts. */
data class MonthGroup(val month: YearMonth, val items: List<Booking>)

fun groupByMonth(bookings: List<Booking>): List<MonthGroup> =
    bookings.groupBy { YearMonth.from(it.bookingDate) }
        .toSortedMap(compareByDescending { it })
        .map { (m, l) -> MonthGroup(m, l) }

/**
 * Booking stream: balance header, filter bar and month-grouped list.
 *
 * @param bookings pre-filtered by scope/search/filter (AppViewModel.visibleBookings)
 */
/**
 * Text des Split-Abzeichens in der Buchungsliste (#3148). `shownCents` ist der Wert, den der
 * Kern für den gezeigten Teil liefert; ohne ihn bleibt die ehrliche Zählung erhalten.
 */
fun splitBadgeText(booking: de.girocrab.app.model.Booking, masked: Boolean): String {
    val shown = booking.shownCents
    return if (shown != null) {
        "${formatMoney(shown, booking.currency, masked)} von " +
            formatMoney(booking.amountCents, booking.currency, masked)
    } else {
        "${booking.splits.size} Teile"
    }
}

/** Die Ziehgeste darf nur denselben Abruf wie der Kopfzeilen-Knopf auslösen. */
fun pullToRefreshAllowed(
    demoActive: Boolean,
    fetchableInScope: Boolean,
    syncBusy: Boolean,
    saving: Boolean,
): Boolean = !demoActive && fetchableInScope && !syncBusy && !saving

/** Ein Konto ist abrufbar, wenn sein Connector nicht offline/nur importiert ist. */
private fun fetchableAccount(a: Account): Boolean =
    a.connector != null && a.connector != ConnectorKind.Manual && a.connector != ConnectorKind.Import

/** Ob der gewählte Scope mindestens ein abrufbares Konto enthält (wie „Abrufen“ im Kopf). */
fun scopeHasFetchableAccount(
    scope: Scope,
    accounts: List<Account>,
    hasBankConnections: Boolean,
): Boolean = when (scope) {
    is Scope.OneAccount -> accounts.any { it.id == scope.accountId && fetchableAccount(it) }
    is Scope.Group -> accounts.any { it.groupId == scope.groupId && fetchableAccount(it) }
    Scope.All -> hasBankConnections
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BookingStreamScreen(
    state: AppUiState,
    bookings: List<Booking>,
    onSearch: (String) -> Unit,
    onFilter: (BookingFilter) -> Unit,
    onFetch: () -> Unit = {},
    onNewTransfer: () -> Unit = {},
    onOpenBooking: (Booking) -> Unit = {},
    onToggleChecked: (String) -> Unit = {},
    onMarkAllChecked: (List<String>) -> Unit = {},
    selectedIds: Set<String> = emptySet(),
    onToggleSelection: (String) -> Unit = {},
    onAddSelection: (String) -> Unit = {},
    onClearSelection: () -> Unit = {},
    onScope: (Scope) -> Unit = {},
    onApplySuggestion: (bookingId: String, categoryId: String) -> Unit = { _, _ -> },
    onSetCategory: (bookingIds: List<String>, categoryId: String?) -> Unit = { _, _ -> },
    onClearScope: () -> Unit = {},
    onBackToAccounts: (() -> Unit)? = null,
    onSearchAndFilter: ((String, BookingFilter) -> Unit)? = null,
    modifier: Modifier = Modifier,
) {
    // Suche und Filter zusammen anwenden, damit ein aus der Suche aufgelöster Kategorie-Filter
    // nicht vom veralteten Dialog-Filter überschrieben wird (CodeRabbit review).
    val applySearchAndFilter: (String, BookingFilter) -> Unit =
        onSearchAndFilter ?: { text, filter -> onFilter(filter); onSearch(text) }
    val masked = state.privacyMode
    val selectionActive = selectedIds.isNotEmpty()
    val listState = rememberLazyListState()
    val bookingIds = remember(bookings) { bookings.map { it.id }.toSet() }
    val currentOnAddSelection by rememberUpdatedState(onAddSelection)
    var dragSelecting by remember { mutableStateOf(false) }
    var dragY by remember { mutableStateOf(0f) }
    var edgeScroll by remember { mutableStateOf(0f) }
    fun selectBookingsBetween(y1: Float, y2: Float) {
        val top = minOf(y1, y2)
        val bottom = maxOf(y1, y2)
        listState.layoutInfo.visibleItemsInfo.forEach { item ->
            if (item.offset + item.size > top && item.offset < bottom + 1f) {
                val id = item.key as? String ?: return@forEach
                if (id in bookingIds) currentOnAddSelection(id)
            }
        }
    }
    fun selectBookingAt(y: Float) = selectBookingsBetween(y, y)
    val density = LocalDensity.current
    LaunchedEffect(dragSelecting) {
        if (!dragSelecting) return@LaunchedEffect
        val edge = with(density) { 64.dp.toPx() }
        val maxStep = with(density) { 14.dp.toPx() }
        while (dragSelecting) {
            val viewport = listState.layoutInfo.viewportSize.height.toFloat()
            if (viewport > 0f) {
                val y = dragY
                edgeScroll = when {
                    y < edge -> -((edge - y) / edge).coerceIn(0f, 1f) * maxStep
                    y > viewport - edge -> ((y - (viewport - edge)) / edge).coerceIn(0f, 1f) * maxStep
                    else -> 0f
                }
                // Der Finger darf beim Auto-Scroll unter dem sichtbaren Bereich liegen; dann
                // müssen die Zeilen an der Kante ausgewählt werden, an denen er vorbeizieht.
                selectBookingAt(y.coerceIn(0f, viewport))
            }
            val step = edgeScroll
            if (step != 0f) listState.scrollBy(step)
            delay(16L)
        }
        edgeScroll = 0f
    }
    var range by rememberSaveable { mutableStateOf(TimeRange.All) }
    var paymentMethod by rememberSaveable { mutableStateOf<String?>(null) }
    var statusFilter by rememberSaveable { mutableStateOf(StatusFilter.All) }
    var transferOnly by rememberSaveable { mutableStateOf(false) }
    var showFilterDialog by rememberSaveable { mutableStateOf(false) }
    var docsOnly by rememberSaveable { mutableStateOf(false) }
    var analytics by rememberSaveable { mutableStateOf(false) }
    var compact by rememberSaveable { mutableStateOf(false) }
    var categoryPickerBookingIds by rememberSaveable(
        stateSaver = listSaver(save = { ids: List<String> -> ids }, restore = { it }),
    ) { mutableStateOf<List<String>>(emptyList()) }
    // Keep the last resolved targets across a transient Loading snapshot so the sheet is not
    // removed from composition (which would reset its saveable search query).
    var lastReadyPickerTargets by remember { mutableStateOf<List<Booking>>(emptyList()) }

    val shown = bookings
        .filter { b ->
            when (statusFilter) {
                StatusFilter.All -> true
                StatusFilter.Unchecked -> !b.checked
                StatusFilter.Checked -> b.checked
            }
        }
        .filter { paymentMethod == null || it.paymentMethod.equals(paymentMethod, ignoreCase = true) }
        .filter { !transferOnly || it.isTransfer }
        .filter { !docsOnly || it.documentCount > 0 }
    val data = state.data
    val paymentMethods = remember(data.bookings) {
        data.bookings.map { it.paymentMethod.trim() }.filter { it.isNotEmpty() }.distinct().sorted()
    }
    val activeFilterCount = listOf(
        state.search.isNotBlank(),
        state.filter.from != null || state.filter.to != null,
        state.filter.direction != Direction.Any,
        state.filter.minCents != null || state.filter.maxCents != null,
        paymentMethod != null,
        statusFilter != StatusFilter.All,
        docsOnly,
        transferOnly,
        state.filter.uncategorizedOnly,
        state.filter.categoryId != null,
        state.filter.tagId != null,
        state.scope != Scope.All,
    ).count { it }
    // Nur Tags anbieten, die in der aktuell sichtbaren Liste vorkommen; der aktive
    // Filter bleibt sichtbar, damit er auch bei leerer Treffermenge abwählbar ist.
    val filterTags = remember(data.tags, shown, state.filter.tagId) {
        val present = shown.flatMap { it.tagIds }.toSet()
        data.tags.filter { it.id in present || it.id == state.filter.tagId }
    }
    val groups = remember(shown) { groupByMonth(shown) }
    val demo = state.vaultState == VaultState.Demo
    val coreLoading = state.vaultState == VaultState.Own && state.streamCoreTotalsLoading
    val monthStates = remember(shown, groups, data.categories, demo, coreLoading, state.streamCoreTotals) {
        groups.associate { g ->
            g.month to monthHeaderState(
                monthBookings = g.items,
                categories = data.categories,
                demo = demo,
                loading = coreLoading,
                core = state.streamCoreTotals?.monthlyFlows?.get(g.month),
            )
        }
    }
    val topCategoriesState = remember(shown, data.categories, demo, coreLoading, state.streamCoreTotals) {
        topCategoriesState(
            bookings = shown,
            categories = data.categories,
            demo = demo,
            loading = coreLoading,
            core = state.streamCoreTotals?.topCategories,
        )
    }
    val uncheckedVisible = shown.filter { !it.checked }
    val fetchableInScope = scopeHasFetchableAccount(state.scope, data.accounts, state.bankConnections.isNotEmpty())
    // onFetch dispatched async; latch synchronously so a second pull before state.syncBusy
    // flips cannot start a duplicate fetch.
    var refreshLatched by remember { mutableStateOf(false) }
    LaunchedEffect(state.syncBusy, refreshLatched) { if (!state.syncBusy) refreshLatched = false }

    Column(modifier.fillMaxSize()) {
    PullToRefreshBox(
        isRefreshing = state.syncBusy || refreshLatched,
        onRefresh = {
            if (!refreshLatched && pullToRefreshAllowed(
                    demoActive = state.demoActive,
                    fetchableInScope = fetchableInScope,
                    syncBusy = state.syncBusy,
                    saving = state.saving,
                )
            ) {
                refreshLatched = true
                onFetch()
            }
        },
        modifier = Modifier.fillMaxWidth().weight(1f),
    ) {
    LazyColumn(
        Modifier.fillMaxSize().pointerInput(selectionActive, bookingIds) {
            if (!selectionActive) return@pointerInput
            awaitEachGesture {
                try {
                    val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    var dragging = false
                    var movedY = 0f
                    while (true) {
                        val event = awaitPointerEvent(PointerEventPass.Initial)
                        val change = event.changes.firstOrNull { it.id == down.id } ?: break
                        if (!change.pressed) break
                        movedY += change.positionChange().y
                        if (!dragging && abs(movedY) > viewConfiguration.touchSlop) {
                            dragging = true
                            dragY = down.position.y
                            selectBookingsBetween(down.position.y, down.position.y)
                            dragSelecting = true
                        }
                        if (dragging) {
                            change.consume()
                            dragY = change.position.y
                            selectBookingsBetween(down.position.y, change.position.y)
                        }
                    }
                } finally {
                    dragSelecting = false
                    edgeScroll = 0f
                }
            }
        },
        state = listState,
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        item {
            BalanceHeaderCard(
                state = state,
                masked = masked,
                onFetch = onFetch,
                onNewTransfer = onNewTransfer,
                onMarkAllChecked = if (uncheckedVisible.isEmpty()) null else {
                    { onMarkAllChecked(uncheckedVisible.map { it.id }) }
                },
                onClearScope = onClearScope,
                onBackToAccounts = onBackToAccounts,
            )
        }
        // Keyset paging reads every page at unlock (#1429, 3.3). A mismatch can still happen if
        // the core's count moved during the read; saying so is the point, because a silently cut
        // list looks like the vault holds no more than this.
        if (data.bookingsTotal > data.bookings.size) {
            item {
                Surface(
                    color = MaterialTheme.colorScheme.secondaryContainer,
                    shape = MaterialTheme.shapes.small,
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
                ) {
                    Text(
                        "Es werden die ersten ${data.bookings.size} von ${data.bookingsTotal} Buchungen " +
                            "angezeigt. Die vollständige Liste folgt mit dem Blättern.",
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.padding(10.dp),
                    )
                }
            }
        }
        item {
            FilterBar(
                search = state.search,
                onSearch = onSearch,
                activeFilterCount = activeFilterCount,
                onOpenDetails = { showFilterDialog = true },
                categories = data.categories,
                categoryId = state.filter.categoryId,
                onCategory = { onFilter(state.filter.copy(categoryId = it, uncategorizedOnly = false)) },
                tags = filterTags,
                tagId = state.filter.tagId,
                onTag = { onFilter(state.filter.copy(tagId = it)) },
                docsOnly = docsOnly,
                onDocs = { docsOnly = it; onClearSelection() },
                analytics = analytics,
                onAnalytics = { analytics = it; onClearSelection() },
                compact = compact,
                onCompact = { requested ->
                    if (shouldChangeBookingDensity(compact, requested)) {
                        compact = requested
                        onClearSelection()
                    }
                },
            )
        }
        item {
            Column {
                AnimatedVisibility(analytics) {
                    AnalyticsPanel(
                        shown, masked, state.flowTotals,
                        topState = topCategoriesState,
                        demo = state.vaultState == VaultState.Demo,
                        loading = state.vaultState == VaultState.Own && state.flowTotalsLoading,
                    )
                }
            }
        }
        if (groups.isEmpty()) {
            item {
                Text(
                    if (state.search.isEmpty()) "Konto abrufen oder anderen Zeitraum wählen." else "Nichts gefunden.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(24.dp),
                )
            }
        }
        groups.forEach { g ->
            item(key = "h_${g.month}") {
                MonthHeader(g, monthStates[g.month] ?: StreamSumsState.Missing, masked)
            }
            items(g.items, key = { it.id }) { b ->
                val suggestion = state.categorySuggestions[b.id]
                val suggestedCategory = suggestion?.let { s ->
                    data.categories.firstOrNull { it.id == s.categoryId }
                }
                BookingRow(
                    booking = b,
                    category = data.categories.firstOrNull { it.id == b.categoryId },
                    suggestedCategory = suggestedCategory,
                    unchecked = !b.checked,
                    hasDocument = b.documentCount > 0,
                    masked = masked,
                    compact = compact,
                    selected = b.id in selectedIds,
                    selectionActive = selectionActive,
                    onToggleChecked = { onToggleChecked(b.id) },
                    onApplySuggestion = { catId -> onApplySuggestion(b.id, catId) },
                    onPickCategory = {
                        if (b.splits.isNotEmpty()) onOpenBooking(b)
                        else categoryPickerBookingIds = listOf(b.id)
                    },
                    onClick = {
                        // Normal mode matches iOS (single tap opens detail sheet); in Android's
                        // long-press multi-selection mode, single tap intentionally toggles
                        // selection so users can pick multiple rows for SelectionSummaryBar.
                        when (bookingRowTapAction(selectionActive)) {
                            BookingRowTapAction.ToggleSelection -> onToggleSelection(b.id)
                            BookingRowTapAction.OpenDetail -> onOpenBooking(b)
                        }
                    },
                    onLongClick = { onToggleSelection(b.id) },
                    onOpen = { onOpenBooking(b) },
                )
            }
        }
    }
    }
    if (selectionActive) {
        val eligibleForCategory = data.bookings.filter { it.id in selectedIds && it.splits.isEmpty() }.map { it.id }
        val categorizeLabel = selectionCategorizeButtonLabel(eligibleForCategory.size, selectedIds.size)
        SelectionSummaryBar(
            state = state,
            selectedIds = selectedIds,
            masked = masked,
            onClearSelection = onClearSelection,
            categorizeLabel = categorizeLabel,
            onCategorizeSelection = if (eligibleForCategory.isNotEmpty()) {
                // Die ursprüngliche Auswahl behalten: wird ein zuvor ungesplittetes Mitglied
                // während des offenen Pickers gesplittet, erkennt die Auflösung die
                // Mehrfachauswahl und schließt das Sheet, statt zur Detailansicht zu springen.
                { categoryPickerBookingIds = selectedIds.toList() }
            } else null,
            modifier = Modifier,
        )
    }
    val pickerResolution = if (categoryPickerBookingIds.isNotEmpty()) {
        resolveCategoryPickerTargets(categoryPickerBookingIds, data.bookings, state.loading)
    } else null

    LaunchedEffect(pickerResolution) {
        when (pickerResolution) {
            is CategoryPickerResolution.RedirectToSplitDetail -> {
                lastReadyPickerTargets = emptyList()
                categoryPickerBookingIds = emptyList()
                onOpenBooking(pickerResolution.booking)
            }
            CategoryPickerResolution.Empty -> {
                lastReadyPickerTargets = emptyList()
                categoryPickerBookingIds = emptyList()
            }
            is CategoryPickerResolution.Ready -> {
                lastReadyPickerTargets = pickerResolution.targets
            }
            CategoryPickerResolution.Loading,
            null,
            -> Unit
        }
    }

    val sheetTargets = when (val r = pickerResolution) {
        is CategoryPickerResolution.Ready -> r.targets
        CategoryPickerResolution.Loading -> lastReadyPickerTargets
        else -> emptyList()
    }
    if (sheetTargets.isNotEmpty()) {
        val targets = sheetTargets
        val distinctAssigned = targets.map { it.categoryId }.toSet()
        val single = targets.singleOrNull()
        val suggested = if (single != null && single.categoryId == null) {
            state.categorySuggestions[single.id]?.let { s ->
                data.categories.firstOrNull { it.id == s.categoryId }
            }
        } else null
        QuickCategoryPickerSheet(
            categories = data.categories,
            currentCategoryId = if (distinctAssigned.size == 1) distinctAssigned.first() else null,
            suggestedCategory = suggested,
            targetCount = targets.size,
            canRemove = targets.any { it.categoryId != null },
            onPick = { picked ->
                onSetCategory(targets.map { it.id }, picked)
                lastReadyPickerTargets = emptyList()
                categoryPickerBookingIds = emptyList()
            },
            onDismiss = {
                lastReadyPickerTargets = emptyList()
                categoryPickerBookingIds = emptyList()
            },
        )
    }
    }
    if (showFilterDialog) {
        BookingFilterDialog(
            search = state.search,
            filter = dialogBaseFilter(state.filter, state.searchAppliedCategoryId),
            range = range,
            paymentMethod = paymentMethod,
            statusFilter = statusFilter,
            docsOnly = docsOnly,
            transferOnly = transferOnly,
            scope = state.scope,
            masked = state.privacyMode,
            paymentMethods = paymentMethods,
            accounts = data.accounts,
            groups = data.groups,
            onDismiss = { showFilterDialog = false },
            onReset = {
                range = TimeRange.All
                paymentMethod = null
                statusFilter = StatusFilter.All
                docsOnly = false
                transferOnly = false
                onSearch("")
                onFilter(BookingFilter())
                onScope(Scope.All)
                onClearSelection()
                showFilterDialog = false
            },
            onApply = { draft ->
                range = draft.range
                paymentMethod = draft.paymentMethod
                statusFilter = draft.statusFilter
                docsOnly = draft.docsOnly
                transferOnly = draft.transferOnly
                applySearchAndFilter(draft.search, draft.filter)
                onScope(draft.scope)
                onClearSelection()
                showFilterDialog = false
            },
        )
    }
}

@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
fun BalanceHeaderCard(
    state: AppUiState,
    masked: Boolean,
    onFetch: () -> Unit,
    onNewTransfer: () -> Unit,
    onMarkAllChecked: (() -> Unit)? = null,
    onClearScope: () -> Unit = {},
    onBackToAccounts: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
) {
    val data = state.data
    val account: Account? = state.selectedAccountId?.let { id -> data.accounts.firstOrNull { it.id == id } }
    val title = when (val s = state.scope) {
        Scope.All -> "Alle Konten"
        is Scope.Group -> data.groups.firstOrNull { it.id == s.groupId }?.name ?: "Gruppe"
        is Scope.OneAccount -> account?.name ?: "Konto"
    }
    val subtitle = when {
        account != null -> listOfNotNull(account.bankName, account.iban?.let { maskIban(it, masked) }).joinToString(" · ")
        else -> "${state.scopedAccountIds.size} Konten"
    }
    var liquid by rememberSaveable { mutableStateOf(false) }
    // Abrufen gibt es nur, wenn es etwas abzurufen gibt — kein Demo-Tresor und mindestens ein
    // abrufbares Konto im gewählten Scope. Das Konto entscheidet über seinen eigenen Connector:
    // eine Gruppe kann Konten verschiedener Banken und Offline-Konten mischen (dann ist der
    // Gruppen-Connector Manual, die Bankkonten darin sind aber sehr wohl abrufbar).
    val fetchableInScope = scopeHasFetchableAccount(state.scope, data.accounts, state.bankConnections.isNotEmpty())
    val canFetch = !state.demoActive && fetchableInScope
    val showLiquid = liquid && state.scope == Scope.All
    val shownCents = if (showLiquid) {
        data.accounts.filter { it.id in state.scopedAccountIds && it.kind == AccountKind.Giro }.sumOf { it.balanceCents }
    } else state.totalBalanceCents
    Column(modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (state.scope != Scope.All && onBackToAccounts != null) {
                IconButton(onClick = onBackToAccounts) {
                    Icon(
                        Icons.AutoMirrored.Filled.ArrowBack,
                        contentDescription = "Zurück zu Konten",
                        modifier = Modifier.size(20.dp),
                    )
                }
                Spacer(Modifier.width(4.dp))
            }
            Text(
                "$title · $subtitle",
                style = MaterialTheme.typography.labelLarge,
                fontWeight = FontWeight.SemiBold,
                color = if (state.scope == Scope.All) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (state.scope == Scope.All) {
                Spacer(Modifier.width(8.dp))
                Surface(
                    onClick = { liquid = !liquid },
                    shape = RoundedCornerShape(50),
                    color = MaterialTheme.colorScheme.primary.copy(alpha = if (showLiquid) 0.28f else GiroColors.SelectionAlpha),
                ) {
                    Text(
                        (if (showLiquid) "Verfügbar" else "Gesamtvermögen") + " ▾",
                        Modifier.padding(horizontal = 10.dp, vertical = 3.dp),
                        style = MaterialTheme.typography.labelMedium,
                    )
                }
            } else {
                Spacer(Modifier.width(8.dp))
                Surface(
                    onClick = onClearScope,
                    shape = RoundedCornerShape(50),
                    color = MaterialTheme.colorScheme.primary.copy(alpha = GiroColors.SelectionAlpha),
                    contentColor = MaterialTheme.colorScheme.primary,
                ) {
                    Row(
                        Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Text(
                            "Alle Konten",
                            style = MaterialTheme.typography.labelMedium,
                            fontWeight = FontWeight.Medium,
                            maxLines = 1,
                        )
                        Icon(
                            Icons.Filled.Close,
                            contentDescription = "Kontofilter aufheben",
                            modifier = Modifier.size(14.dp),
                        )
                    }
                }
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                formatMoney(shownCents, masked = masked),
                style = MaterialTheme.typography.titleLarge.copy(fontFeatureSettings = "tnum"),
                fontFamily = tabular,
                fontWeight = FontWeight.Bold,
                maxLines = 1,
                modifier = Modifier.weight(1f),
            )
            if (canFetch) {
                HeaderPill("Abrufen", Icons.Filled.Sync, filled = true, onClick = onFetch)
                Spacer(Modifier.width(6.dp))
            }
            if (onMarkAllChecked != null) {
                HeaderPill("Alle als geprüft", Icons.Filled.DoneAll, filled = false, onClick = onMarkAllChecked)
                Spacer(Modifier.width(6.dp))
            }
            HeaderPill("Überweisen", Icons.AutoMirrored.Filled.Send, filled = false, onClick = onNewTransfer)
        }
    }
}

@Composable
private fun HeaderPill(label: String, icon: androidx.compose.ui.graphics.vector.ImageVector, filled: Boolean, onClick: () -> Unit) {
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(50),
        color = if (filled) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.primary.copy(alpha = GiroColors.SelectionAlpha),
        contentColor = if (filled) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.primary,
    ) {
        Row(Modifier.padding(horizontal = 10.dp, vertical = 5.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(icon, null, Modifier.size(14.dp))
            Spacer(Modifier.width(4.dp))
            Text(label, style = MaterialTheme.typography.labelMedium, maxLines = 1)
        }
    }
}

private fun maskIban(iban: String, masked: Boolean): String =
    if (masked) "•••• •••• ${iban.takeLast(4)}" else iban.chunked(4).joinToString(" ")

private fun parseFilterAmountCents(text: String): Long? {
    val raw = text.trim()
    if (raw.isEmpty()) return null
    val normalized = when {
        raw.contains(',') -> raw.replace(".", "").replace(',', '.')
        raw.count { it == '.' } == 1 && raw.substringAfterLast('.').length == 3 &&
            raw.substringBeforeLast('.').isNotEmpty() -> raw.replace(".", "")
        else -> raw
    }
    val value = normalized.toDoubleOrNull() ?: return null
    if (!value.isFinite() || value < 0.0) return null
    return (value * 100.0).roundToLong()
}

private fun parseFilterDate(text: String): LocalDate? =
    runCatching { LocalDate.parse(text.trim()) }.getOrNull()

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun BookingFilterDialog(
    search: String,
    filter: BookingFilter,
    range: TimeRange,
    paymentMethod: String?,
    statusFilter: StatusFilter,
    docsOnly: Boolean,
    transferOnly: Boolean,
    scope: Scope,
    masked: Boolean,
    paymentMethods: List<String>,
    accounts: List<Account>,
    groups: List<AccountGroup>,
    onDismiss: () -> Unit,
    onReset: () -> Unit,
    onApply: (BookingFilterDraft) -> Unit,
) {
    val presetFrom = range.presetFrom(LocalDate.now())
    val matchedRange = when {
        range == TimeRange.Custom -> TimeRange.Custom
        filter.from == presetFrom && filter.to == null -> range
        filter.from == null && filter.to == null -> TimeRange.All
        else -> TimeRange.Custom
    }
    var dSearch by rememberSaveable { mutableStateOf(search) }
    var dRange by rememberSaveable { mutableStateOf(matchedRange) }
    var dDocsOnly by rememberSaveable { mutableStateOf(docsOnly) }
    var dTransferOnly by rememberSaveable { mutableStateOf(transferOnly) }
    var dUncategorized by rememberSaveable { mutableStateOf(filter.uncategorizedOnly) }
    val scopeSaver = listSaver<Scope, String>(
        save = { sc ->
            when (sc) {
                Scope.All -> listOf("all")
                is Scope.Group -> listOf("group", sc.groupId)
                is Scope.OneAccount -> listOf("account", sc.accountId)
            }
        },
        restore = { parts ->
            when (parts.firstOrNull()) {
                "group" -> Scope.Group(parts.getOrElse(1) { "" })
                "account" -> Scope.OneAccount(parts.getOrElse(1) { "" })
                else -> Scope.All
            }
        },
    )
    var dScope by rememberSaveable(stateSaver = scopeSaver) { mutableStateOf(scope) }
    var dFrom by rememberSaveable {
        mutableStateOf(if (matchedRange == TimeRange.Custom) filter.from?.toString().orEmpty() else "")
    }
    var dTo by rememberSaveable {
        mutableStateOf(if (matchedRange == TimeRange.Custom) filter.to?.toString().orEmpty() else "")
    }
    var dDirection by rememberSaveable { mutableStateOf(filter.direction) }
    var dPayment by rememberSaveable { mutableStateOf(paymentMethod) }
    var dStatus by rememberSaveable { mutableStateOf(statusFilter) }
    var dMin by rememberSaveable { mutableStateOf(filter.minCents?.let { plainCentsOrEmpty(it) } ?: "") }
    var dMax by rememberSaveable { mutableStateOf(filter.maxCents?.let { plainCentsOrEmpty(it) } ?: "") }
    var error by rememberSaveable { mutableStateOf<String?>(null) }
    val directions = listOf(
        Direction.Any to "Alle",
        Direction.Income to "Einnahmen",
        Direction.Expense to "Ausgaben",
    )
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Details & Filter") },
        text = {
            Column(
                Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                OutlinedTextField(
                    value = dSearch,
                    onValueChange = { dSearch = it },
                    label = { Text("Suchtext") },
                    placeholder = { Text("Händler, Zweck, Notiz …") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Text("Zeitraum", style = MaterialTheme.typography.labelLarge)
                LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    items(TimeRange.entries, key = { it.name }) { r ->
                        CompactFilterChip(
                            label = r.label,
                            selected = dRange == r,
                            onClick = {
                                dRange = r
                                if (r != TimeRange.Custom) { dFrom = ""; dTo = "" }
                            },
                        )
                    }
                }
                if (dRange == TimeRange.Custom) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            value = dFrom,
                            onValueChange = { dFrom = it },
                            label = { Text("Von (JJJJ-MM-TT)") },
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                        OutlinedTextField(
                            value = dTo,
                            onValueChange = { dTo = it },
                            label = { Text("Bis (JJJJ-MM-TT)") },
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                    }
                }
                Text("Richtung", style = MaterialTheme.typography.labelLarge)
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                    directions.forEachIndexed { index, (direction, label) ->
                        SegmentedButton(
                            selected = dDirection == direction,
                            onClick = { dDirection = direction },
                            shape = SegmentedButtonDefaults.itemShape(index, directions.size),
                        ) { Text(label, maxLines = 1) }
                    }
                }
                Text("Umsatzart", style = MaterialTheme.typography.labelLarge)
                LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    item {
                        CompactFilterChip(
                            label = "Alle",
                            selected = dPayment == null,
                            onClick = { dPayment = null },
                        )
                    }
                    items(paymentMethods, key = { it }) { method ->
                        CompactFilterChip(
                            label = method,
                            selected = dPayment == method,
                            onClick = { dPayment = if (dPayment == method) null else method },
                        )
                    }
                }
                Text("Status", style = MaterialTheme.typography.labelLarge)
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    StatusFilter.entries.forEach { status ->
                        CompactFilterChip(
                            label = status.label,
                            selected = dStatus == status,
                            onClick = { dStatus = status },
                        )
                    }
                }
                Text("Betrag (optional)", style = MaterialTheme.typography.labelLarge)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = dMin,
                        onValueChange = { dMin = it },
                        label = { Text("Von €") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = dMax,
                        onValueChange = { dMax = it },
                        label = { Text("Bis €") },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                }
                Text("Konten", style = MaterialTheme.typography.labelLarge)
                LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    item {
                        CompactFilterChip(
                            label = "Alle Konten",
                            selected = dScope == Scope.All,
                            onClick = { dScope = Scope.All },
                        )
                    }
                    items(accounts, key = { "account:${it.id}" }) { account ->
                        CompactFilterChip(
                            label = if (masked) "•••••" else account.name,
                            selected = dScope == Scope.OneAccount(account.id),
                            onClick = {
                                dScope = if (dScope == Scope.OneAccount(account.id)) Scope.All
                                else Scope.OneAccount(account.id)
                            },
                        )
                    }
                    items(groups, key = { "group:${it.id}" }) { group ->
                        CompactFilterChip(
                            label = if (masked) "•••••" else group.name,
                            selected = dScope == Scope.Group(group.id),
                            onClick = {
                                dScope = if (dScope == Scope.Group(group.id)) Scope.All
                                else Scope.Group(group.id)
                            },
                        )
                    }
                }
                Text("Weitere Filter", style = MaterialTheme.typography.labelLarge)
                LazyRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    item {
                        CompactFilterChip(
                            label = "Ohne Kategorie",
                            selected = dUncategorized,
                            onClick = { dUncategorized = !dUncategorized },
                        )
                    }
                    item {
                        CompactFilterChip(
                            label = "Mit Beleg",
                            selected = dDocsOnly,
                            onClick = { dDocsOnly = !dDocsOnly },
                        )
                    }
                    item {
                        CompactFilterChip(
                            label = "Nur Umbuchungen",
                            selected = dTransferOnly,
                            onClick = { dTransferOnly = !dTransferOnly },
                        )
                    }
                }
                error?.let {
                    Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
            }
        },
        confirmButton = {
            TextButton(onClick = {
                val fromDate = if (dRange == TimeRange.Custom) parseFilterDate(dFrom) else null
                val toDate = if (dRange == TimeRange.Custom) parseFilterDate(dTo) else null
                val minCents = parseFilterAmountCents(dMin)
                val maxCents = parseFilterAmountCents(dMax)
                val problem = when {
                    dRange == TimeRange.Custom && dFrom.isNotBlank() && fromDate == null ->
                        "Von-Datum bitte als JJJJ-MM-TT eingeben."
                    dRange == TimeRange.Custom && dTo.isNotBlank() && toDate == null ->
                        "Bis-Datum bitte als JJJJ-MM-TT eingeben."
                    dRange == TimeRange.Custom && dFrom.isBlank() && dTo.isBlank() ->
                        "Bitte Von- oder Bis-Datum angeben."
                    dRange == TimeRange.Custom && fromDate != null && toDate != null && fromDate.isAfter(toDate) ->
                        "Das Von-Datum muss vor dem Bis-Datum liegen."
                    dMin.isNotBlank() && minCents == null -> "Betrag von ist ungültig."
                    dMax.isNotBlank() && maxCents == null -> "Betrag bis ist ungültig."
                    minCents != null && maxCents != null && minCents > maxCents ->
                        "Betrag von darf nicht größer als Betrag bis sein."
                    else -> null
                }
                if (problem != null) {
                    error = problem
                } else {
                    val from = when (dRange) {
                        TimeRange.All -> null
                        TimeRange.Custom -> fromDate
                        else -> dRange.presetFrom(LocalDate.now())
                    }
                    val to = if (dRange == TimeRange.Custom) toDate else null
                    onApply(
                        BookingFilterDraft(
                            search = dSearch,
                            filter = filter.copy(
                                direction = dDirection,
                                minCents = minCents,
                                maxCents = maxCents,
                                from = from,
                                to = to,
                                uncategorizedOnly = dUncategorized,
                                categoryId = if (dUncategorized) null else filter.categoryId,
                            ),
                            range = dRange,
                            paymentMethod = dPayment,
                            statusFilter = dStatus,
                            docsOnly = dDocsOnly,
                            transferOnly = dTransferOnly,
                            scope = dScope,
                        ),
                    )
                }
            }) { Text("Übernehmen") }
        },
        dismissButton = {
            Row {
                TextButton(onClick = onReset) { Text("Zurücksetzen") }
                TextButton(onClick = onDismiss) { Text("Abbrechen") }
            }
        },
    )
}

private fun plainCentsOrEmpty(cents: Long): String =
    if (cents % 100 == 0L) (cents / 100).toString() else String.format(Locale.GERMANY, "%.2f", cents / 100.0)

@Composable
private fun FilterBar(
    search: String,
    onSearch: (String) -> Unit,
    activeFilterCount: Int,
    onOpenDetails: () -> Unit,
    categories: List<Category>,
    categoryId: String?,
    onCategory: (String?) -> Unit,
    tags: List<Tag>,
    tagId: String?,
    onTag: (String?) -> Unit,
    docsOnly: Boolean,
    onDocs: (Boolean) -> Unit,
    analytics: Boolean,
    onAnalytics: (Boolean) -> Unit,
    compact: Boolean,
    onCompact: (Boolean) -> Unit,
) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(0.dp)) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            androidx.compose.foundation.text.BasicTextField(
                value = search,
                onValueChange = onSearch,
                modifier = Modifier.weight(1f).heightIn(min = 48.dp),
                singleLine = true,
                textStyle = MaterialTheme.typography.bodyMedium.copy(color = MaterialTheme.colorScheme.onSurface),
                cursorBrush = androidx.compose.ui.graphics.SolidColor(MaterialTheme.colorScheme.primary),
                decorationBox = { inner ->
                    Surface(shape = RoundedCornerShape(50), color = MaterialTheme.colorScheme.surfaceVariant) {
                        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                            Icon(Icons.Filled.Search, null, Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                            Spacer(Modifier.width(8.dp))
                            Box(Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
                                if (search.isEmpty()) {
                                    Text("Suchen", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                                inner()
                            }
                            if (search.isNotEmpty()) {
                                IconButton({ onSearch("") }) { Icon(Icons.Filled.Close, "Suche löschen", Modifier.size(16.dp)) }
                            }
                        }
                    }
                },
            )
            Spacer(Modifier.width(8.dp))
            FilledTonalButton(
                onClick = onOpenDetails,
                modifier = Modifier.heightIn(min = 48.dp),
            ) {
                Icon(Icons.Filled.Tune, null, Modifier.size(18.dp))
                Spacer(Modifier.width(6.dp))
                Text(if (activeFilterCount > 0) "Details ($activeFilterCount)" else "Details")
            }
        }
        LazyRow(
            modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
            contentPadding = PaddingValues(horizontal = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            item {
                val cat = categories.firstOrNull { it.id == categoryId }
                DropdownChip(
                    cat?.name ?: "Kategorie",
                    listOf("Alle Kategorien" to { onCategory(null) }) + categories.map { c -> c.name to { onCategory(c.id) } },
                    selected = cat != null,
                )
            }
            item {
                CompactFilterChip(
                    label = "Analysen",
                    selected = analytics,
                    onClick = { onAnalytics(!analytics) },
                    leadingIcon = { Icon(Icons.Filled.Insights, null, Modifier.size(16.dp)) },
                )
            }
            items(tags, key = { it.id }) { t ->
                CompactFilterChip(
                    label = "#${t.name}",
                    selected = tagId == t.id,
                    onClick = { onTag(if (tagId == t.id) null else t.id) },
                )
            }
            item {
                CompactFilterChip(
                    label = "Kompakt",
                    selected = compact,
                    onClick = { onCompact(!compact) },
                    modifier = Modifier.testTag("booking-density-compact"),
                )
            }
            item {
                CompactFilterChip(
                    label = "Dokumente",
                    selected = docsOnly,
                    onClick = { onDocs(!docsOnly) },
                    leadingIcon = { Icon(Icons.Filled.AttachFile, null, Modifier.size(16.dp)) },
                )
            }
        }
    }
}

@Composable
private fun DropdownChip(label: String, options: List<Pair<String, () -> Unit>>, selected: Boolean) {
    var open by remember { mutableStateOf(false) }
    Box {
        CompactFilterChip(
            label = label,
            selected = selected,
            onClick = { open = true },
            trailingIcon = { Icon(Icons.Filled.ArrowDropDown, null, Modifier.size(16.dp)) },
            isDropdown = true,
        )
        DropdownMenu(open, { open = false }) {
            options.forEach { (text, action) ->
                DropdownMenuItem(text = { Text(text) }, onClick = { open = false; action() })
            }
        }
    }
}

// A failed core request must never turn own-account transfers into income and expense.
internal fun streamTotals(bookings: List<Booking>, demo: Boolean, core: FlowTotals?): FlowTotals? {
    if (!demo) return core
    return FlowTotals(
        incomeCents = bookings.filter { it.amountCents > 0 }.sumOf { it.amountCents },
        expenseCents = bookings.filter { it.amountCents < 0 }.sumOf { -it.amountCents },
    )
}

/**
 * MD3 filter chip look with a flat visual container and the full 48 dp touch target.
 * The stock FilterChip/AssistChip height story made the category row look tall.
 */
@Composable
private fun CompactFilterChip(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    leadingIcon: (@Composable () -> Unit)? = null,
    trailingIcon: (@Composable () -> Unit)? = null,
    isDropdown: Boolean = false,
) {
    val contentColor = if (selected) MaterialTheme.colorScheme.onSecondaryContainer
    else MaterialTheme.colorScheme.onSurfaceVariant
    val interaction = if (isDropdown) {
        Modifier.clickable(role = Role.Button, onClick = onClick)
    } else {
        Modifier.selectable(selected = selected, role = Role.Checkbox, onClick = onClick)
    }
    Box(
        modifier.heightIn(min = 48.dp).then(interaction),
        contentAlignment = Alignment.Center,
    ) {
        Surface(
            shape = RoundedCornerShape(50),
            color = if (selected) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent,
            border = BorderStroke(
                1.dp,
                if (selected) MaterialTheme.colorScheme.secondary else MaterialTheme.colorScheme.outlineVariant,
            ),
            modifier = Modifier.height(28.dp),
        ) {
            Row(
                Modifier.padding(horizontal = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                if (selected) Icon(Icons.Filled.Check, null, Modifier.size(14.dp), tint = contentColor)
                leadingIcon?.invoke()
                Text(
                    label,
                    style = MaterialTheme.typography.labelMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    color = contentColor,
                )
                trailingIcon?.invoke()
            }
        }
    }
}

@Composable
private fun AnalyticsPanel(
    bookings: List<Booking>,
    masked: Boolean,
    flowTotals: FlowTotals?,
    topState: TopCategoriesState,
    demo: Boolean,
    loading: Boolean,
) {
    val totals = streamTotals(bookings, demo, flowTotals)
    Card(
        Modifier.fillMaxWidth().padding(12.dp),
        shape = MaterialTheme.shapes.medium,
        colors = androidx.compose.material3.CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
        border = androidx.compose.foundation.BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            if (loading) {
                Text(
                    "Einnahmen und Ausgaben werden geladen …",
                    style = MaterialTheme.typography.bodyMedium,
                )
            } else if (totals == null) {
                Text(
                    "Einnahmen und Ausgaben sind nicht verfügbar.",
                    style = MaterialTheme.typography.bodyMedium,
                )
            } else {
                SumRow("Einnahmen", totals.incomeCents, masked)
                SumRow("Ausgaben", totals.expenseCents, masked)
                SumRow("Saldo", totals.incomeCents - totals.expenseCents, masked)
            }
            if (!demo && !loading && totals != null) {
                Text(
                    "Summen für die gewählten Konten und den Zeitraum; Filter ändern nur die angezeigten Buchungen.",
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            when (topState) {
                is TopCategoriesState.Loading -> Text(
                    "Top-Kategorien werden geladen …", style = MaterialTheme.typography.bodySmall,
                )
                is TopCategoriesState.Missing -> Text(
                    "Top-Kategorien sind nicht verfügbar.", style = MaterialTheme.typography.bodySmall,
                )
                is TopCategoriesState.Ready -> {
                    val top = topState.items
                    if (top.isNotEmpty()) {
                        Text("Top-Kategorien", style = MaterialTheme.typography.labelLarge, modifier = Modifier.padding(top = 6.dp))
                        val max = top.first().amountCents.coerceAtLeast(1)
                        top.forEach { row ->
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text(row.name, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis, fontSize = MaterialTheme.typography.bodySmall.fontSize)
                                Box(
                                    Modifier.width((90f * row.amountCents / max).dp.coerceAtLeast(2.dp)).size(width = 90.dp, height = 6.dp)
                                        .clip(RoundedCornerShape(3.dp)).background(color(row.colorHex)),
                                )
                                Text(formatMoney(row.amountCents, masked = masked), Modifier.width(90.dp), fontFamily = tabular, style = tnum, fontSize = MaterialTheme.typography.bodySmall.fontSize)
                            }
                        }
                        if (topState.fromCore) {
                            Text(
                                "Monatssummen umfassen ganze Kalendermonate – auch Buchungen außerhalb des gewählten Zeitraums, wenn er mitten im Monat beginnt oder endet. Kategorien berücksichtigen die gewählten Konten, den Zeitraum und Filter nach Kategorie, Tag, Betrag und Richtung; Suche und Dokumentfilter ändern nur die angezeigten Buchungen.",
                                style = MaterialTheme.typography.bodySmall,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SumRow(label: String, cents: Long, masked: Boolean) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(label, style = MaterialTheme.typography.bodyMedium)
        Text(formatMoney(cents, masked = masked), fontFamily = tabular, style = tnum, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
private fun MonthHeader(g: MonthGroup, totals: StreamSumsState, masked: Boolean) {
    Row(
        Modifier.fillMaxWidth().height(26.dp).background(MaterialTheme.colorScheme.surface).padding(start = 10.dp, end = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            "${g.month.month.getDisplayName(TextStyle.FULL, DE)} ${g.month.year}",
            Modifier.weight(1f),
            style = MaterialTheme.typography.labelMedium,
            fontWeight = FontWeight.Bold,
        )
        when (totals) {
            is StreamSumsState.Loading -> Text("…", fontFamily = tabular, style = tnum, fontSize = MaterialTheme.typography.labelMedium.fontSize, color = MaterialTheme.colorScheme.onSurfaceVariant)
            is StreamSumsState.Missing -> Text("–", fontFamily = tabular, style = tnum, fontSize = MaterialTheme.typography.labelMedium.fontSize, color = MaterialTheme.colorScheme.onSurfaceVariant)
            is StreamSumsState.Ready -> {
                Text(formatMoney(totals.sums.incomeCents, masked = masked), fontFamily = tabular, style = tnum, fontSize = MaterialTheme.typography.labelMedium.fontSize, color = LocalGiroColors.current.positive)
                Spacer(Modifier.width(10.dp))
                Text(formatMoney(totals.sums.expenseCents, masked = masked), fontFamily = tabular, style = tnum, fontSize = MaterialTheme.typography.labelMedium.fontSize, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun BookingRow(
    booking: Booking,
    category: Category?,
    suggestedCategory: Category?,
    unchecked: Boolean,
    hasDocument: Boolean,
    masked: Boolean,
    compact: Boolean,
    selected: Boolean,
    selectionActive: Boolean,
    onToggleChecked: () -> Unit,
    onApplySuggestion: (String) -> Unit,
    onPickCategory: () -> Unit,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
    onOpen: () -> Unit,
) {
    // iOS: merchant name, else booking text; the purpose line is the cleaned text.
    val titleLine = bookingListTitle(booking)
    val purposeLine = bookingPurposeLine(booking)
    Row(
        Modifier.fillMaxWidth()
            .combinedClickable(onClick = onClick, onLongClick = onLongClick)
            .background(
                if (selected) MaterialTheme.colorScheme.primary.copy(alpha = 0.14f)
                else Color.Transparent,
            )
            .padding(start = 10.dp, end = 12.dp, top = bookingRowVerticalPadding(compact), bottom = bookingRowVerticalPadding(compact)),
        verticalAlignment = Alignment.Top,
    ) {
        Box(Modifier.padding(end = 8.dp).clickable(onClick = if (selectionActive) onClick else onToggleChecked)) {
            Surface(
                modifier = Modifier.size(bookingRowAvatarSize(compact)),
                shape = CircleShape,
                color = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.secondaryContainer,
            ) {
                Box(contentAlignment = Alignment.Center) {
                    Text(
                        if (selected) "✓" else if (masked) "••" else if (titleLine.isEmpty()) "?" else merchantInitials(titleLine),
                        style = MaterialTheme.typography.labelLarge,
                        fontSize = MaterialTheme.typography.bodySmall.fontSize,
                        color = if (selected) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSecondaryContainer,
                    )
                }
            }
            if (unchecked) Box(Modifier.align(Alignment.TopEnd).size(9.dp).clip(CircleShape).background(MaterialTheme.colorScheme.primary))
        }
        Column(Modifier.weight(1f).padding(end = 8.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                if (masked) "••••••" else titleLine,
                style = MaterialTheme.typography.bodyMedium,
                fontWeight = FontWeight.SemiBold,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            Row(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(booking.bookingDate.format(dayFmt), fontSize = MaterialTheme.typography.labelSmall.fontSize, maxLines = 1, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (category != null) {
                    val pillColor = color(category.colorHex)
                    Text(
                        category.name,
                        fontSize = MaterialTheme.typography.labelSmall.fontSize,
                        maxLines = 1,
                        color = pillColor,
                        modifier = Modifier.clip(RoundedCornerShape(50))
                            .background(pillColor.copy(alpha = 0.15f))
                            .semantics { contentDescription = categoryPillContentDescription(category.name, selectionActive) }
                            .combinedClickable(
                                // Das Kind-Clickable schluckt den Tap, sodass der Row nicht
                                // zusätzlich onClick auslöst. Im Langpress-Auswahlmodus hat
                                // das Umschalten der Auswahl Vorrang vor dem Kategorie-Picker.
                                onClick = {
                                    when (bookingCategoryPillTapAction(selectionActive)) {
                                        BookingCategoryPillTapAction.ToggleSelection -> onClick()
                                        BookingCategoryPillTapAction.PickCategory -> onPickCategory()
                                    }
                                },
                                onLongClick = onLongClick,
                                role = Role.Button,
                            )
                            .padding(vertical = 1.dp, horizontal = 6.dp),
                    )
                } else {
                    Text(
                        "Ohne Kategorie",
                        fontSize = MaterialTheme.typography.labelSmall.fontSize,
                        maxLines = 1,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    if (suggestedCategory != null) {
                        Text(
                            "⟲ ${suggestedCategory.name}",
                            fontSize = MaterialTheme.typography.labelSmall.fontSize,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            color = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.clip(RoundedCornerShape(50))
                                .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.12f))
                                .clickable { if (selectionActive) onClick() else onApplySuggestion(suggestedCategory.id) }
                                .padding(vertical = 1.dp, horizontal = 6.dp),
                        )
                    }
                }
                if (booking.splits.isNotEmpty()) {
                    Text(
                        "⑂ " + splitBadgeText(booking, masked),
                        fontSize = MaterialTheme.typography.labelSmall.fontSize,
                        maxLines = 1,
                        color = MaterialTheme.colorScheme.secondary,
                        modifier = Modifier.clip(RoundedCornerShape(50))
                            .background(MaterialTheme.colorScheme.secondary.copy(alpha = 0.12f))
                            .clickable(onClick = if (selectionActive) onClick else onOpen)
                            .padding(vertical = 1.dp, horizontal = 6.dp),
                    )
                }
                if (hasDocument) Icon(Icons.Filled.AttachFile, "Dokument", Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                if (bookingRowShowsPurpose(compact, purposeLine)) {
                    Text(
                        if (masked) "••••••••••" else purposeLine,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false),
                    )
                }
            }
        }
        Text(
            formatMoney(booking.amountCents, booking.currency, masked),
            fontFamily = tabular, style = tnum,
            fontWeight = FontWeight.Medium,
            color = if (booking.amountCents > 0) LocalGiroColors.current.positive else MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
            softWrap = false,
        )
    }
}

@Composable
private fun SelectionSummaryBar(
    state: AppUiState,
    selectedIds: Set<String>,
    masked: Boolean,
    onClearSelection: () -> Unit,
    categorizeLabel: String = "Kategorie",
    onCategorizeSelection: (() -> Unit)? = null,
    modifier: Modifier = Modifier,
) {
    val selected = state.data.bookings.filter { it.id in selectedIds }
    val kpi = state.selectionKpi
    val totals = selectionTotals(selected, kpi, kpi?.complete == true)
    Surface(
        modifier = modifier.fillMaxWidth(),
        color = MaterialTheme.colorScheme.surfaceVariant,
        tonalElevation = 3.dp,
        shadowElevation = 6.dp,
    ) {
        Column(
            Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "${selectedIds.size} Buchungen ausgewählt",
                    style = MaterialTheme.typography.labelLarge,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.weight(1f),
                )
                if (onCategorizeSelection != null) {
                    TextButton(onClick = onCategorizeSelection) { Text(categorizeLabel) }
                }
                TextButton(onClick = onClearSelection) { Text("Fertig") }
            }
            totals.forEach { t ->
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        Text(t.currency, style = MaterialTheme.typography.labelMedium)
                        Text(
                            formatMoney(t.amountCents, t.currency, masked),
                            fontFamily = tabular,
                            style = tnum,
                            fontWeight = FontWeight.SemiBold,
                        )
                    }
                    if (t.incomeCents != null && t.expenseCents != null) {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                            Text("Einnahmen", style = MaterialTheme.typography.bodySmall)
                            Text(
                                formatMoney(t.incomeCents, t.currency, masked),
                                fontFamily = tabular,
                                style = MaterialTheme.typography.bodySmall.copy(fontFeatureSettings = "tnum"),
                            )
                        }
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                            Text("Ausgaben", style = MaterialTheme.typography.bodySmall)
                            Text(
                                formatMoney(t.expenseCents, t.currency, masked),
                                fontFamily = tabular,
                                style = MaterialTheme.typography.bodySmall.copy(fontFeatureSettings = "tnum"),
                            )
                        }
                    }
                }
            }
        }
    }
}

/** Two-letter initials of a merchant name, e.g. "LI" for LIDL, "RE" for REWE. */
private fun merchantInitials(name: String): String {
    val words = name.trim().split(Regex("\\s+")).filter { w -> w.any { it.isLetterOrDigit() } }
    val letters = when {
        words.isEmpty() -> return "—"
        words.size == 1 -> words[0].filter { it.isLetterOrDigit() }.take(2)
        else -> words.take(2).map { w -> w.first { it.isLetterOrDigit() } }.joinToString("")
    }
    return letters.uppercase()
}

/**
 * Action for a single tap on a booking row in [BookingStreamScreen].
 *
 * Outside selection mode (`selectionActive == false`), a single tap opens `BookingDetailSheet`,
 * matching iOS `BookingListView.swift:selectRow()` (`model.showBookingSheet = true`).
 *
 * Intentional Android divergence when `selectionActive == true`: unlike iOS (which has no touch
 * multi-selection mode and always replaces selection and opens the detail sheet), Android enters
 * multi-selection via long-press (`SelectionSummaryBar`) because touch devices lack macOS
 * ⌘/⇧-click modifiers. While selection mode is active, single tap toggles the tapped row in the
 * selection instead of opening the detail sheet; "Fertig" or Back exits selection mode.
 */
internal enum class BookingRowTapAction {
    OpenDetail,
    ToggleSelection,
}

internal fun bookingRowTapAction(selectionActive: Boolean): BookingRowTapAction =
    if (selectionActive) BookingRowTapAction.ToggleSelection
    else BookingRowTapAction.OpenDetail

/**
 * Local presentation density of the booking stream (iOS: `BookingDensity.swift`):
 * never changes the vault or the booking filter, only how each row is rendered.
 */
internal fun bookingRowVerticalPadding(compact: Boolean): Dp = if (compact) 2.dp else 4.dp

internal fun bookingRowAvatarSize(compact: Boolean): Dp = if (compact) 28.dp else 32.dp

internal fun bookingRowShowsPurpose(compact: Boolean, purposeLine: String?): Boolean =
    !compact && !purposeLine.isNullOrBlank()

/** Matches the German singular/plural style used elsewhere in the UI (e.g. SyncFlow). */
internal fun bookingCountLabel(count: Int): String =
    if (count == 1) "1 Buchung" else "$count Buchungen"

/** A tap on the already selected density segment is a no-op and must not clear selection. */
internal fun shouldChangeBookingDensity(current: Boolean, requested: Boolean): Boolean =
    requested != current

/** Tap auf die Kategoriekapsel: normalerweise Einzelfach-Picker, im Auswahlmodus Auswahl toggeln. */
internal enum class BookingCategoryPillTapAction {
    PickCategory,
    ToggleSelection,
}

internal fun bookingCategoryPillTapAction(selectionActive: Boolean): BookingCategoryPillTapAction =
    if (selectionActive) BookingCategoryPillTapAction.ToggleSelection
    else BookingCategoryPillTapAction.PickCategory

internal fun categoryPillContentDescription(categoryName: String, selectionActive: Boolean = false): String =
    if (selectionActive) "Auswahl für Kategorie $categoryName umschalten"
    else "Kategorie $categoryName ändern"
