package de.girocrab.app.ui.screens

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement.spacedBy
import androidx.compose.material3.Card
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.layout.fillMaxSize
import de.girocrab.app.ui.theme.GiroColors
import de.girocrab.app.ui.theme.LocalGiroColors
import de.girocrab.app.ui.theme.amountTextStyle
import de.girocrab.app.ui.theme.tabular
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.VaultState
import de.girocrab.app.model.AppViewModel
import de.girocrab.app.model.Booking
import de.girocrab.app.model.BookingFilter
import de.girocrab.app.model.Direction
import java.time.LocalDate
import java.time.YearMonth
import java.time.format.TextStyle
import java.util.Locale
import kotlin.math.abs

// 1:1 with Swift Theme (Formatting.swift): inflow / outflow / accent, see de.girocrab.app.ui.theme.GiroColors.
private val IncomeColor: Color @Composable get() = LocalGiroColors.current.positive
private val ExpenseColor: Color @Composable get() = LocalGiroColors.current.outflow
private val NegativeColor: Color @Composable get() = LocalGiroColors.current.negative
private val WarningColor: Color @Composable get() = LocalGiroColors.current.warning
private val NetColor: Color @Composable get() = LocalGiroColors.current.accent

private data class MonthFlow(val month: YearMonth, val incomeCents: Long, val expenseCents: Long) {
    val netCents get() = incomeCents - expenseCents
}

private data class CategoryShare(
    val id: String?,
    val name: String,
    val color: Color,
    val cents: Long,
    val budgetCents: Long? = null,
)

private data class BudgetRow(
    val id: String,
    val name: String,
    val budgetCents: Long,
    val spentCents: Long,
)

/**
 * Anzeige im Budget-Dropdown: der Hierarchiepfad trennt gleichnamige Blätter
 * („Reisen › Essen" vs. „Zuhause › Essen"; CodeRabbit #3189 review), sonst der Name.
 */
private val de.girocrab.app.model.Category.displayPath: String
    get() = path.ifBlank { name }

/** Nettosumme aus `tag_totals` des Kerns — Einnahme/Ausgabe je Tag wäre eine zweite Wahrheit. */
private data class TagStat(
    val id: String,
    val name: String,
    val color: Color,
    val netCents: Long,
    val count: Int,
)

/** Bookings in the current scope, ignoring list filters/search (analytics has its own period). */
private fun scopeBookings(s: AppUiState): List<Booking> =
    AppViewModel.filterBookings(s.copy(filter = BookingFilter(), search = ""))

private fun formatEur(cents: Long, hide: Boolean, signed: Boolean = false): String {
    if (hide) return "•••• €"
    val abs = abs(cents)
    val body = String.format(Locale.GERMANY, "%,d,%02d €", abs / 100, abs % 100)
    return when {
        cents < 0 -> "−$body"
        signed && cents > 0 -> "+$body"
        else -> body
    }
}

private fun shortEur(cents: Long): String {
    val v = abs(cents) / 100
    return if (v >= 1000) String.format(Locale.GERMANY, "%.1fk", v / 1000.0) else v.toString()
}

/**
 * Der Kern wertet Budgets mit `list_category_budget_progress` pro Kalendermonat aus und
 * zählt jede Buchung vollständig in den Monat ihres Buchungsdatums. Eine anteilige
 * 1/12-Umlegung existiert weder im Kern noch im Referenzclient — deshalb zeigt die
 * Oberfläche keinen wirkungslosen Schalter, sondern diesen Hinweis.
 */
internal fun budgetPeriodNote(): String =
    "Jahreszahlungen zählen vollständig in den Monat der Buchung (keine anteilige 1/12-Umlegung)."
private fun parseColor(hex: Long) = Color(hex)
private fun paletteColor(i: Int, darkTheme: Boolean) =
    (if (darkTheme) GiroColors.ChartPaletteDark else GiroColors.ChartPaletteLight)[i % GiroColors.ChartPaletteLight.size]

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AnalyticsScreen(
    state: AppUiState,
    vm: AppViewModel,
    /** Called after a tap-to-filter so the host can switch to the booking list. */
    onShowBookings: () -> Unit = {},
    modifier: Modifier = Modifier,
) {
    var months by rememberSaveable { mutableIntStateOf(6) }
    val hide = state.privacyMode
    val darkTheme = isSystemInDarkTheme()

    val today = remember { LocalDate.now() }
    val periodStart = remember(months) { YearMonth.from(today).minusMonths((months - 1).toLong()).atDay(1) }
    val all = remember(state.data, state.scope) { scopeBookings(state) }
    val inPeriod = remember(all, periodStart) { all.filter { !it.bookingDate.isBefore(periodStart) } }

    // `vaultState` und `analyticsEpoch` im Key: ein Modus-/Tresorwechsel und ein Bank-Write
    // müssen neu laden, auch wenn scope und Monate gleich bleiben (# CodeRabbit #3189 review).
    LaunchedEffect(months, state.scope, state.vaultState, state.analyticsEpoch) { vm.reloadAnalytics(months) }

    // Der Demo-Zweig zuerst: ein eigener-Tresor-Stand darf nicht unter dem Demo-Banner stehen
    // (# CodeRabbit #3189 review).
    val monthly = remember(inPeriod, months, state.analyticsCashflow, state.demoActive) {
        if (state.demoActive) {
            val cur = YearMonth.from(today)
            (months - 1 downTo 0).map { back ->
                val ym = cur.minusMonths(back.toLong())
                val bs = inPeriod.filter { YearMonth.from(it.bookingDate) == ym }
                MonthFlow(
                    ym,
                    bs.filter { it.amountCents > 0 }.sumOf { it.amountCents },
                    -bs.filter { it.amountCents < 0 }.sumOf { it.amountCents },
                )
            }
        } else if (state.analyticsCashflow.isNotEmpty()) {
            state.analyticsCashflow.map { p ->
                MonthFlow(YearMonth.parse(p.key), p.incomeCents, p.expenseCents)
            }
        } else {
            emptyList()
        }
    }

    // Der Demo-Zweig zuerst (# CodeRabbit #3189 review); `id == ""` sind die unkategorisierten
    // Ausgaben und verhalten sich im Drill-down wie `null`.
    val categories = remember(
        inPeriod, state.data.categories, state.analyticsCategoryAmounts, state.demoActive, darkTheme,
    ) {
        if (state.demoActive) {
            val byId = state.data.categories.associateBy { it.id }
            val sums = HashMap<String?, Long>()
            for (b in inPeriod) {
                if (b.amountCents >= 0) continue
                if (b.splits.isEmpty()) {
                    sums.merge(b.categoryId, -b.amountCents, Long::plus)
                } else {
                    for (p in b.splits) sums.merge(p.categoryId, abs(p.amountCents), Long::plus)
                }
            }
            sums.map { (id, cents) ->
                val c = id?.let { byId[it] }
                CategoryShare(id, c?.name ?: "Ohne Kategorie", Color.Gray, cents, c?.monthlyBudgetCents)
            }.sortedByDescending { it.cents }.mapIndexed { i, s -> s.copy(color = paletteColor(i, darkTheme)) }
        } else if (state.analyticsCategoryAmounts.isNotEmpty()) {
            state.analyticsCategoryAmounts.map { c ->
                CategoryShare(
                    c.id.takeIf { it.isNotEmpty() }, c.name,
                    parseColor(c.colorHex), c.amountCents, c.monthlyBudgetCents,
                )
            }.sortedByDescending { it.cents }
        } else {
            emptyList()
        }
    }

    val tags = remember(inPeriod, state.data.tags, state.analyticsTagTotals, state.vaultState) {
        val byId = state.data.tags.associateBy { it.id.toLongOrNull() }
        val fromCore = state.analyticsTagTotals.mapNotNull { row ->
            // Der Summen-Eintrag ohne Tag hat keine id und ist hier nicht anklickbar.
            val id = row.tagId ?: return@mapNotNull null
            val tag = byId[id] ?: return@mapNotNull null
            TagStat(tag.id, tag.name, parseColor(tag.colorHex), row.netCents, row.count)
        }
        if (state.vaultState == VaultState.Own) {
            // Auch während des Ladens keine lokale Summe zeigen: das wäre eine zweite Wahrheit
            // (CodeRabbit #3469). Ein abgeschlossener leerer Kern-Status bleibt leer.
            fromCore.sortedByDescending { kotlin.math.abs(it.netCents) }
        } else {
            // Demo: der Kern hat keine Buchungen, die lokale Summe bleibt der einzige Pfad.
            state.data.tags.mapNotNull { t ->
                val bs = inPeriod.filter { t.id in it.tagIds }
                if (bs.isEmpty()) null else TagStat(
                    t.id, t.name, parseColor(t.colorHex),
                    bs.sumOf { it.amountCents }, bs.size,
                )
            }.sortedByDescending { kotlin.math.abs(it.netCents) }
        }
    }

    LazyColumn(
        modifier.fillMaxSize(),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp),
        verticalArrangement = spacedBy(16.dp),
    ) {
        item {
            val opts = listOf(3, 6, 12)
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                opts.forEachIndexed { i, m ->
                    SegmentedButton(
                        selected = months == m,
                        onClick = { months = m },
                        shape = SegmentedButtonDefaults.itemShape(i, opts.size, MaterialTheme.shapes.small),
                        colors = SegmentedButtonDefaults.colors(
                            activeContainerColor = MaterialTheme.colorScheme.surface,
                            activeContentColor = MaterialTheme.colorScheme.onSurface,
                            activeBorderColor = MaterialTheme.colorScheme.outline,
                            inactiveContainerColor = MaterialTheme.colorScheme.background,
                            inactiveContentColor = MaterialTheme.colorScheme.onSurfaceVariant,
                            inactiveBorderColor = MaterialTheme.colorScheme.outline,
                        ),
                        icon = {},
                    ) { Text("$m Monate", style = MaterialTheme.typography.labelLarge) }
                }
            }
        }
        incompleteBookingsNote(state.data.bookings.size, state.data.bookingsTotal)?.let { note ->
            item {
                Surface(
                    color = MaterialTheme.colorScheme.secondaryContainer,
                    shape = MaterialTheme.shapes.small,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        note,
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.padding(10.dp),
                    )
                }
            }
        }
        item {
            val inc = monthly.sumOf { it.incomeCents }
            val exp = monthly.sumOf { it.expenseCents }
            Card(
                Modifier.fillMaxWidth(),
                shape = MaterialTheme.shapes.medium,
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
            ) {
                Column(Modifier.padding(16.dp), verticalArrangement = spacedBy(12.dp)) {
                    Text("Einnahmen & Ausgaben", style = MaterialTheme.typography.titleMedium)
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        SummaryCell("Einnahmen", formatEur(inc, hide), IncomeColor)
                        SummaryCell("Ausgaben", formatEur(-exp, hide), ExpenseColor)
                        SummaryCell("Netto", formatEur(inc - exp, hide, signed = true), NetColor)
                    }
                    CashflowChart(monthly, hide)
                    run {
                        val rate = if (inc > 0) ((inc - exp) * 100f / inc) else 0f
                        androidx.compose.material3.Surface(
                            color = MaterialTheme.colorScheme.secondaryContainer,
                            shape = RoundedCornerShape(50),
                        ) {
                            Text(
                                "Sparquote " +
                                    (if (hide) "•••" else "%.0f %%".format(Locale.GERMANY, rate)),
                                Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                                style = MaterialTheme.typography.labelMedium,
                            )
                        }
                    }
                    Row(horizontalArrangement = spacedBy(16.dp)) {
                        LegendDot(IncomeColor, "Einnahmen")
                        LegendDot(ExpenseColor, "Ausgaben")
                        LegendDot(NetColor, "Netto")
                    }
                }
            }
        }
        item {
            Card(
                Modifier.fillMaxWidth(),
                shape = MaterialTheme.shapes.medium,
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
            ) {
                Column(Modifier.padding(16.dp), verticalArrangement = spacedBy(10.dp)) {
                    Text("Ausgaben nach Kategorie", style = MaterialTheme.typography.titleMedium)
                    val total = categories.sumOf { it.cents }
                    if (categories.isEmpty()) {
                        // Ladezustand statt stiller Nullen (# CodeRabbit #3189 review).
                        Text(
                            if (state.analyticsLoading) "Auswertung wird geladen …" else "Keine Ausgaben im Zeitraum",
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                    categories.forEach { c ->
                        ShareRow(
                            name = c.name,
                            color = c.color,
                            fraction = if (total > 0) c.cents.toFloat() / total else 0f,
                            amount = formatEur(-c.cents, hide),
                            onClick = {
                                vm.setFilter(
                                    BookingFilter(
                                        direction = Direction.Expense,
                                        categoryId = c.id,
                                        uncategorizedOnly = c.id == null,
                                        from = periodStart,
                                    ),
                                )
                                onShowBookings()
                            },
                        )
                    }
                }
            }
        }
        item {
            var editing by remember { androidx.compose.runtime.mutableStateOf<String?>(null) }
            var addingBudget by remember { androidx.compose.runtime.mutableStateOf(false) }
            var selectedCategoryId by remember { androidx.compose.runtime.mutableStateOf<String?>(null) }
            var categoryMissing by remember { androidx.compose.runtime.mutableStateOf(false) }
            var editText by remember { androidx.compose.runtime.mutableStateOf("") }
            var amountInvalid by remember { androidx.compose.runtime.mutableStateOf(false) }
            val income = monthly.lastOrNull()?.incomeCents ?: 0L
            val expense = monthly.lastOrNull()?.expenseCents ?: 0L
            Card(
                Modifier.fillMaxWidth(),
                shape = MaterialTheme.shapes.medium,
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
            ) {
                Column(Modifier.padding(16.dp), verticalArrangement = spacedBy(10.dp)) {
                    Text("Monatsbudgets & Sparquote", style = MaterialTheme.typography.titleMedium)
                    val rate = if (income > 0) (income - expense) * 100f / income else 0f
                    Text(
                        "Sparquote diesen Monat: " + (if (hide) "•••" else "%.0f %%".format(Locale.GERMANY, rate)),
                        style = MaterialTheme.typography.bodyMedium,
                    )
                    // Own: tresorweite Kernwerte (list_category_budget_progress) — wie iOS bewusst
                    // ohne Kontoauswahl; Demo: weiter die lokale Monatsrechnung.
                    val budgetRows: List<BudgetRow> = if (state.demoActive) {
                        categories.filter { it.budgetCents != null }.sortedBy { it.name }.map { c ->
                            BudgetRow(
                                id = c.id.orEmpty(),
                                name = c.name,
                                budgetCents = c.budgetCents ?: 0L,
                                spentCents = state.analyticsBudgetUsage[c.id] ?: 0L,
                            )
                        }
                    } else {
                        state.analyticsBudgetProgress.map { p ->
                            BudgetRow(
                                id = p.categoryId.toString(),
                                name = p.name,
                                budgetCents = p.budgetCents,
                                spentCents = p.spentCents,
                            )
                        }
                    }
                    if (!state.demoActive) {
                        Text(
                            "Budgets gelten für alle Konten",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Text(
                        budgetPeriodNote(),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    budgetRows.forEach { row ->
                        val limit = row.budgetCents
                        val used = row.spentCents
                        val frac = if (limit > 0) used.toFloat() / limit else 0f
                        val col = if (frac > 1f) NegativeColor else if (frac > 0.85f) WarningColor else IncomeColor
                        Column(Modifier.clickable {
                            editing = row.id; addingBudget = false; selectedCategoryId = row.id
                            categoryMissing = false; amountInvalid = false; editText = centsInput(limit)
                        }) {
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                Text(
                                    row.name,
                                    Modifier.weight(1f),
                                    style = MaterialTheme.typography.bodyMedium,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                Spacer(Modifier.width(8.dp))
                                Text(
                                    "${formatEur(used, hide)} / ${formatEur(limit, hide)}",
                                    style = MaterialTheme.typography.bodySmall.tabular(),
                                    color = col,
                                )
                            }
                            ShareBar(frac, col)
                        }
                    }
                    androidx.compose.material3.TextButton(onClick = {
                        addingBudget = true; editing = null; selectedCategoryId = null
                        categoryMissing = false; amountInvalid = false; editText = "100"
                    }) {
                        Text("Budget hinzufügen / ändern")
                    }
                }
            }
            if (addingBudget || editing != null) {
                val selectedName = selectedCategoryId?.let { id ->
                    state.data.categories.firstOrNull { it.id == id }?.displayPath ?: ""
                }.orEmpty()
                androidx.compose.material3.AlertDialog(
                    onDismissRequest = {
                        editing = null; addingBudget = false
                        selectedCategoryId = null; categoryMissing = false
                    },
                    title = { Text(if (addingBudget) "Budget hinzufügen" else "Limit für $selectedName (€)") },
                    text = {
                        Column {
                            if (addingBudget) {
                                // Kategorie per Id statt Namensvergleich (# CodeRabbit #3189 review).
                                var menuOpen by remember { androidx.compose.runtime.mutableStateOf(false) }
                                val categoryOptions = remember(state.data.categories) {
                                    state.data.categories.sortedBy { it.name }
                                }
                                ExposedDropdownMenuBox(expanded = menuOpen, onExpandedChange = { menuOpen = it }) {
                                    androidx.compose.material3.OutlinedTextField(
                                        value = categoryOptions.firstOrNull { it.id == selectedCategoryId }?.displayPath.orEmpty(),
                                        onValueChange = {},
                                        readOnly = true,
                                        label = { Text("Kategorie") },
                                        trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(menuOpen) },
                                        modifier = Modifier.menuAnchor().fillMaxWidth(),
                                    )
                                    ExposedDropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                                        categoryOptions.forEach { c ->
                                            DropdownMenuItem(
                                                text = { Text(c.displayPath) },
                                                onClick = {
                                                    selectedCategoryId = c.id
                                                    categoryMissing = false
                                                    menuOpen = false
                                                },
                                            )
                                        }
                                    }
                                }
                                if (categoryMissing) {
                                    Text("Kategorie wählen", color = MaterialTheme.colorScheme.error)
                                }
                            }
                            androidx.compose.material3.OutlinedTextField(
                                value = editText, onValueChange = { editText = it; amountInvalid = false },
                                label = { Text("Limit pro Monat (€)") }, singleLine = true,
                                isError = amountInvalid,
                                supportingText = if (amountInvalid) {
                                    { Text("Bitte einen Betrag über 0 eingeben, z. B. 45,50") }
                                } else null,
                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                            )
                        }
                    },
                    confirmButton = {
                        androidx.compose.material3.TextButton(onClick = {
                            val cents = parseCents(editText)
                            val categoryId = selectedCategoryId
                            if (categoryId == null) {
                                categoryMissing = true
                            } else if (cents == null) {
                                amountInvalid = true
                            } else {
                                vm.setCategoryBudget(categoryId, cents)
                                editing = null; addingBudget = false
                                selectedCategoryId = null; categoryMissing = false
                            }
                        }) { Text("Speichern") }
                    },
                    dismissButton = {
                        Row {
                            if (!addingBudget && editing != null) {
                                androidx.compose.material3.TextButton(onClick = {
                                    val categoryId = editing
                                    if (categoryId != null) {
                                        vm.setCategoryBudget(categoryId, null)
                                    }
                                    editing = null; addingBudget = false
                                    selectedCategoryId = null; categoryMissing = false
                                }) { Text("Entfernen") }
                            }
                            androidx.compose.material3.TextButton(onClick = {
                                editing = null; addingBudget = false
                                selectedCategoryId = null; categoryMissing = false
                            }) { Text("Abbrechen") }
                        }
                    },
                )
            }
        }
        item {
            Card(
                Modifier.fillMaxWidth(),
                shape = MaterialTheme.shapes.medium,
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
            ) {
                Column(Modifier.padding(16.dp), verticalArrangement = spacedBy(10.dp)) {
                    Text("Auswertung nach Tags", style = MaterialTheme.typography.titleMedium)
                    if (tags.isEmpty()) {
                        if (state.vaultState == VaultState.Own && state.analyticsLoading) {
                            Text("Tag-Summen werden geladen …", style = MaterialTheme.typography.bodyMedium)
                        } else {
                            Text("Keine getaggten Buchungen im Zeitraum", style = MaterialTheme.typography.bodyMedium)
                        }
                    } else {
                        val net = tags.sumOf { it.netCents }
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                            SummaryCell(
                                "Summe", formatEur(net, hide),
                                if (net < 0) ExpenseColor else IncomeColor,
                            )
                            SummaryCell("Buchungen", tags.sumOf { it.count }.toString(), MaterialTheme.colorScheme.onSurface)
                        }
                    }
                }
            }
        }
        items(tags, key = { it.id }) { t ->
            val totalAbs = tags.sumOf { kotlin.math.abs(it.netCents) }
            Card(
                Modifier.fillMaxWidth().clickable {
                    vm.setFilter(BookingFilter(tagId = t.id, from = periodStart))
                    onShowBookings()
                },
                shape = MaterialTheme.shapes.medium,
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
            ) {
                Column(Modifier.padding(16.dp), verticalArrangement = spacedBy(8.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Box(Modifier.size(10.dp).background(t.color, CircleShape))
                        Spacer(Modifier.width(8.dp))
                        Text(
                            "#${t.name}",
                            Modifier.weight(1f),
                            style = MaterialTheme.typography.titleSmall,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            "${t.count} Buchungen",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    ShareBar(if (totalAbs > 0) kotlin.math.abs(t.netCents).toFloat() / totalAbs else 0f, t.color)
                    Text(
                        formatEur(t.netCents, hide),
                        color = if (t.netCents < 0) ExpenseColor else IncomeColor,
                        style = amountTextStyle(MaterialTheme.typography.bodySmall),
                    )
                }
            }
        }
    }
}

@Composable
private fun SummaryCell(label: String, value: String, color: Color) {
    Column {
        Text(
            label,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(
            value,
            color = color,
            style = amountTextStyle(MaterialTheme.typography.titleSmall),
            maxLines = 1,
            softWrap = false,
        )
    }
}

@Composable
private fun LegendDot(color: Color, label: String) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(8.dp).background(color, CircleShape))
        Spacer(Modifier.width(4.dp))
        Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun ShareBar(fraction: Float, color: Color) {
    val track = MaterialTheme.colorScheme.surfaceVariant
    Box(Modifier.fillMaxWidth().height(8.dp).background(track, MaterialTheme.shapes.extraSmall)) {
        Box(
            Modifier.fillMaxWidth(fraction.coerceIn(0f, 1f)).height(8.dp)
                .background(color, MaterialTheme.shapes.extraSmall),
        )
    }
}

@Composable
private fun ShareRow(name: String, color: Color, fraction: Float, amount: String, onClick: () -> Unit) {
    Column(Modifier.fillMaxWidth().clickable(onClick = onClick), verticalArrangement = spacedBy(4.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(10.dp).background(color, CircleShape))
            Spacer(Modifier.width(8.dp))
            Text(name, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                "${(fraction * 100).toInt()} %",
                style = MaterialTheme.typography.labelMedium.tabular(),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                softWrap = false,
            )
            Spacer(Modifier.width(12.dp))
            Text(
                amount,
                style = amountTextStyle(MaterialTheme.typography.bodyMedium),
                maxLines = 1,
                softWrap = false,
            )
        }
        ShareBar(fraction, color)
    }
}

/** Grouped income/expense bars per month plus a net-cashflow trend line. */
@Composable
private fun CashflowChart(data: List<MonthFlow>, hide: Boolean) {
    val axis = MaterialTheme.colorScheme.outlineVariant
    val labelColor = MaterialTheme.colorScheme.onSurfaceVariant
    val incomeBar = IncomeColor.copy(alpha = GiroColors.BarAlpha)
    val expenseBar = ExpenseColor.copy(alpha = GiroColors.BarAlpha)
    val netColor = NetColor.copy(alpha = 0.8f)
    val gridColor = LocalGiroColors.current.tertiary.copy(alpha = 0.45f)
    val pointFill = MaterialTheme.colorScheme.surface
    val maxVal = (data.maxOfOrNull { maxOf(it.incomeCents, it.expenseCents) } ?: 0L).coerceAtLeast(1L)
    val minNet = (data.minOfOrNull { it.netCents } ?: 0L).coerceAtMost(0L)

    Column {
        Canvas(Modifier.fillMaxWidth().height(180.dp)) {
            if (hide || data.isEmpty()) {
                drawRoundRect(
                    axis.copy(alpha = 0.25f),
                    size = size,
                    cornerRadius = CornerRadius(8.dp.toPx()),
                )
                return@Canvas
            }
            val range = (maxVal - minNet).toFloat()
            fun y(v: Long) = size.height * (1f - (v - minNet) / range)
            val zeroY = y(0)
            val slot = size.width / data.size
            val barW = slot * 0.26f

            for (g in 1..3) {
                val gy = size.height * g / 4f
                drawLine(gridColor, Offset(0f, gy), Offset(size.width, gy), strokeWidth = 1.dp.toPx(), pathEffect = androidx.compose.ui.graphics.PathEffect.dashPathEffect(floatArrayOf(8f, 8f)))
            }
            drawLine(axis, Offset(0f, zeroY), Offset(size.width, zeroY), strokeWidth = 2f)

            data.forEachIndexed { i, m ->
                val cx = slot * i + slot / 2
                val incTop = y(m.incomeCents)
                drawRoundRect(incomeBar, Offset(cx - barW - 4.dp.toPx() / 2, incTop), Size(barW, (zeroY - incTop).coerceAtLeast(0f)), CornerRadius(1.5.dp.toPx()))
                val expTop = y(m.expenseCents)
                drawRoundRect(expenseBar, Offset(cx + 4.dp.toPx() / 2, expTop), Size(barW, (zeroY - expTop).coerceAtLeast(0f)), CornerRadius(1.5.dp.toPx()))
            }

            val path = Path()
            data.forEachIndexed { i, m ->
                val p = Offset(slot * i + slot / 2, y(m.netCents))
                if (i == 0) path.moveTo(p.x, p.y) else path.lineTo(p.x, p.y)
            }
            drawPath(path, netColor, style = Stroke(width = 5f, cap = StrokeCap.Round))
            data.forEachIndexed { i, m ->
                drawCircle(pointFill, 10f, Offset(slot * i + slot / 2, y(m.netCents)))
                drawCircle(netColor, 7f, Offset(slot * i + slot / 2, y(m.netCents)))
            }
        }
        Row(Modifier.fillMaxWidth()) {
            data.forEach { m ->
                Text(
                    m.month.month.getDisplayName(TextStyle.SHORT, Locale.GERMANY),
                    Modifier.weight(1f),
                    style = MaterialTheme.typography.labelSmall,
                    color = labelColor,
                    maxLines = 1,
                    textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                )
            }
        }
        if (!hide && data.isNotEmpty()) {
            Text(
                "Max. ${shortEur(maxVal)} € pro Monat",
                style = MaterialTheme.typography.labelSmall,
                color = labelColor,
            )
        }
    }
}
