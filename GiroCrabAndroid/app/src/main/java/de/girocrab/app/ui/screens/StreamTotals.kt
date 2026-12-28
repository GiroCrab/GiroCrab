package de.girocrab.app.ui.screens

import de.girocrab.app.model.Booking
import de.girocrab.app.model.Category
import de.girocrab.app.model.CategoryAmount
import de.girocrab.app.model.CategoryRole
import de.girocrab.app.model.FlowTotals
import java.time.YearMonth

/**
 * Core-derived totals for the booking stream (#3148), loaded through [de.girocrab.app.model.AppViewModel].
 * `null` in the UI state means "no core answer", never "zero".
 */
data class StreamCoreTotals(
    val monthlyFlows: Map<YearMonth, FlowTotals>,
    val topCategories: List<CategoryAmount>,
)

/** Income/expense pair for one month header or the analytics panel. */
data class StreamSums(
    val incomeCents: Long,
    val expenseCents: Long,
    /** `false` only in demo mode, where no core vault exists. */
    val fromCore: Boolean,
)

/** Explicit tri-state: loading, missing core answer, or a valid (possibly true-zero) result. */
sealed interface StreamSumsState {
    data object Loading : StreamSumsState
    data object Missing : StreamSumsState
    data class Ready(val sums: StreamSums) : StreamSumsState
}

/** One row of the "Top-Kategorien" bars. `id == null` means uncategorized. */
data class TopCategory(
    val id: String?,
    val name: String,
    val colorHex: Long,
    val amountCents: Long,
)

/** Explicit tri-state for the core-derived top categories. */
sealed interface TopCategoriesState {
    data object Loading : TopCategoriesState
    data object Missing : TopCategoriesState
    data class Ready(val items: List<TopCategory>, val fromCore: Boolean) : TopCategoriesState
}

/**
 * Month-header sums: core `cashflow_by_period` in an own vault, local amounts in demo only.
 * A failed core request stays [StreamSumsState.Missing] instead of substituting raw sums
 * that would count transfers between own accounts twice (#3148).
 */
fun monthHeaderState(
    monthBookings: List<Booking>,
    categories: List<Category>,
    demo: Boolean,
    loading: Boolean,
    core: FlowTotals?,
): StreamSumsState = when {
    demo -> {
        val sums = demoFlowTotals(monthBookings, categories)
        StreamSumsState.Ready(StreamSums(sums.incomeCents, sums.expenseCents, fromCore = false))
    }
    loading -> StreamSumsState.Loading
    core == null -> StreamSumsState.Missing
    else -> StreamSumsState.Ready(StreamSums(core.incomeCents, core.expenseCents, fromCore = true))
}

/**
 * Top categories: core `list_categories_filtered_amount` in an own vault, split-aware local
 * sums in demo only. Loading and missing core answers are kept distinct from a true-empty list.
 */
fun topCategoriesState(
    bookings: List<Booking>,
    categories: List<Category>,
    demo: Boolean,
    loading: Boolean,
    core: List<CategoryAmount>?,
    limit: Int = 5,
): TopCategoriesState = when {
    demo -> TopCategoriesState.Ready(demoTopCategories(bookings, categories, limit), fromCore = false)
    loading -> TopCategoriesState.Loading
    core == null -> TopCategoriesState.Missing
    else -> TopCategoriesState.Ready(coreTopCategories(core, limit), fromCore = true)
}

/** Core category rows are already positive and split-aware, like the analytics tab (#3189). */
internal fun coreTopCategories(core: List<CategoryAmount>, limit: Int): List<TopCategory> =
    core.asSequence()
        .filter { it.amountCents > 0 }
        .sortedByDescending { it.amountCents }
        .take(limit)
        .map { TopCategory(it.id.takeIf { id -> id.isNotEmpty() }, it.name, it.colorHex, it.amountCents) }
        .toList()

/**
 * Demo has no core vault: sum split parts individually and follow the core's category roles
 * (Neutral = transfer, positive Consumption = refund reducing expenses) instead of counting
 * a split booking's raw total.
 */
internal fun demoFlowTotals(bookings: List<Booking>, categories: List<Category>): FlowTotals {
    var income = 0L
    var expense = 0L
    for (b in bookings) {
        val parts = if (b.splits.isEmpty()) {
            listOf(b.categoryId to b.amountCents)
        } else {
            b.splits.map { it.categoryId to it.amountCents }
        }
        for ((categoryId, cents) in parts) {
            val role = roleOf(categoryId, categories)
            if (role == CategoryRole.Neutral) continue
            when (role) {
                CategoryRole.Consumption -> expense -= cents
                CategoryRole.Income, CategoryRole.Salary -> income += cents
                CategoryRole.Investment, CategoryRole.Loan -> if (cents < 0) expense -= cents
                else -> if (cents > 0) income += cents else expense -= cents
            }
        }
    }
    return FlowTotals(income, expense)
}

/** Demo top categories, split-aware and neutral-role aware (same rules as [demoFlowTotals]). */
internal fun demoTopCategories(
    bookings: List<Booking>,
    categories: List<Category>,
    limit: Int,
): List<TopCategory> {
    val byId = categories.associateBy { it.id }
    val sums = HashMap<String?, Long>()
    for (b in bookings) {
        val parts = if (b.splits.isEmpty()) {
            listOf(b.categoryId to b.amountCents)
        } else {
            b.splits.map { it.categoryId to it.amountCents }
        }
        for ((categoryId, cents) in parts) {
            if (cents >= 0 || roleOf(categoryId, categories) == CategoryRole.Neutral) continue
            sums.merge(categoryId, -cents, Long::plus)
        }
    }
    return sums.map { (id, cents) ->
        val c = id?.let { byId[it] }
        TopCategory(id, c?.name ?: "Ohne Kategorie", c?.colorHex ?: 0xFF9E9E9E, cents)
    }.sortedByDescending { it.amountCents }.take(limit)
}

private fun roleOf(id: String?, categories: List<Category>): CategoryRole? {
    val c = id?.let { categories.firstOrNull { cat -> cat.id == it } } ?: return null
    return c.role ?: c.inheritedRole
}
