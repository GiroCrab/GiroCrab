package de.girocrab.app.ui.screens

import de.girocrab.app.model.Booking
import de.girocrab.app.model.Category
import de.girocrab.app.model.CategoryAmount
import de.girocrab.app.model.CategoryRole
import de.girocrab.app.model.FlowTotals
import de.girocrab.app.model.SplitPart
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.LocalDate
import java.time.YearMonth

/** JVM tests for the core-backed month header and top categories (#3148). */
class StreamCoreTotalsTest {
    private val month = YearMonth.of(2026, 1)
    private val day = LocalDate.of(2026, 1, 15)
    private val categories = listOf(
        category("1", "Lebensmittel", CategoryRole.Consumption),
        category("2", "Miete", CategoryRole.Consumption),
        category("3", "Umbuchung", CategoryRole.Neutral),
    )

    private fun booking(
        id: String,
        amount: Long,
        categoryId: String? = null,
        splits: List<SplitPart> = emptyList(),
    ) = Booking(
        id = id,
        accountId = "a1",
        bookingDate = day,
        amountCents = amount,
        counterparty = "Test",
        purpose = "Test",
        categoryId = categoryId,
        splits = splits,
    )

    private fun category(id: String, name: String, role: CategoryRole) = Category(
        id = id, name = name, colorHex = 0xFF112233, role = role,
    )

    private fun coreAmount(id: String, name: String, cents: Long) = CategoryAmount(
        id = id, name = name, colorHex = 0xFF112233, monthlyBudgetCents = null, amountCents = cents,
    )

    private val transfer = listOf(
        booking("t-in", 5_000L, categoryId = "3"),
        booking("t-out", -5_000L, categoryId = "3"),
    )

    @Test
    fun coreMonthHeaderUsesCoreFlowIncludingTrueZero() {
        val core = FlowTotals(incomeCents = 0L, expenseCents = 4_000L)
        val state = monthHeaderState(
            monthBookings = transfer + booking("grocery", -4_000L, "1"),
            categories = categories,
            demo = false,
            loading = false,
            core = core,
        )
        assertEquals(
            StreamSumsState.Ready(StreamSums(0L, 4_000L, fromCore = true)),
            state,
        )
        assertTrue((state as StreamSumsState.Ready).sums.fromCore)

        val zero = monthHeaderState(
            monthBookings = transfer,
            categories = categories,
            demo = false,
            loading = false,
            core = FlowTotals(0L, 0L),
        )
        assertEquals(StreamSumsState.Ready(StreamSums(0L, 0L, fromCore = true)), zero)
    }

    @Test
    fun missingCoreResponseNeverFallsBackToRawTransferSums() {
        assertEquals(
            StreamSumsState.Missing,
            monthHeaderState(transfer, categories, demo = false, loading = false, core = null),
        )
        assertEquals(
            TopCategoriesState.Missing,
            topCategoriesState(transfer, categories, demo = false, loading = false, core = null),
        )
        assertEquals(
            StreamSumsState.Loading,
            monthHeaderState(transfer, categories, demo = false, loading = true, core = null),
        )
        assertEquals(
            TopCategoriesState.Loading,
            topCategoriesState(transfer, categories, demo = false, loading = true, core = null),
        )
    }

    @Test
    fun coreTopCategoriesUseCoreSplitAndRoleAmounts() {
        val split = booking(
            "split", -10_000L,
            splits = listOf(
                SplitPart(categoryId = "1", amountCents = -7_000L),
                SplitPart(categoryId = "2", amountCents = -3_000L),
            ),
        )
        // Der Kern liefert die Teilbeträge je Kategorie und lässt Umbuchungen (Neutral) weg.
        val state = topCategoriesState(
            bookings = listOf(split) + transfer,
            categories = categories,
            demo = false,
            loading = false,
            core = listOf(
                coreAmount("1", "Lebensmittel", 7_000L),
                coreAmount("2", "Miete", 3_000L),
                coreAmount("", "Ohne Kategorie", 1_200L),
            ),
        )
        assertEquals(
            TopCategoriesState.Ready(
                listOf(
                    TopCategory("1", "Lebensmittel", 0xFF112233, 7_000L),
                    TopCategory("2", "Miete", 0xFF112233, 3_000L),
                    TopCategory(null, "Ohne Kategorie", 0xFF112233, 1_200L),
                ),
                fromCore = true,
            ),
            state,
        )
    }

    @Test
    fun trueEmptyCoreResultStaysDistinctFromMissing() {
        assertEquals(
            TopCategoriesState.Ready(emptyList(), fromCore = true),
            topCategoriesState(emptyList(), categories, demo = false, loading = false, core = emptyList()),
        )
    }

    @Test
    fun coreTopCategoriesAreLimitedToFiveSortedByAmount() {
        val state = topCategoriesState(
            bookings = emptyList(),
            categories = categories,
            demo = false,
            loading = false,
            core = (1..7).map { coreAmount("$it", "K$it", it * 100L) },
        )
        val items = (state as TopCategoriesState.Ready).items
        assertEquals(5, items.size)
        assertEquals(listOf(700L, 600L, 500L, 400L, 300L), items.map { it.amountCents })
    }

    @Test
    fun demoMonthHeaderRespectsSplitsAndNeutralRole() {
        val split = booking(
            "split", -10_000L,
            splits = listOf(
                SplitPart(categoryId = "1", amountCents = -7_000L),
                SplitPart(categoryId = "3", amountCents = -3_000L), // Umbuchung, Neutral
            ),
        )
        val demoBookings = listOf(
            booking("salary", 20_000L, categoryId = null),
            split,
            booking("refund", 1_000L, categoryId = "1"), // Erstattung keine Ausgabe
        )
        val state = monthHeaderState(demoBookings, categories, demo = true, loading = true, core = null)
        assertEquals(StreamSumsState.Ready(StreamSums(20_000L, 6_000L, fromCore = false)), state)
        assertFalse((state as StreamSumsState.Ready).sums.fromCore)
    }

    @Test
    fun demoTopCategoriesUseSplitPartsAndSkipNeutralRole() {
        val split = booking(
            "split", -10_000L,
            splits = listOf(
                SplitPart(categoryId = "1", amountCents = -7_000L),
                SplitPart(categoryId = "2", amountCents = -3_000L),
            ),
        )
        val state = topCategoriesState(
            bookings = listOf(split) + transfer + booking("refund", 2_000L, "1"),
            categories = categories,
            demo = true,
            loading = false,
            core = null,
        )
        assertEquals(
            TopCategoriesState.Ready(
                listOf(
                    TopCategory("1", "Lebensmittel", 0xFF112233, 7_000L),
                    TopCategory("2", "Miete", 0xFF112233, 3_000L),
                ),
                fromCore = false,
            ),
            state,
        )
    }

    @Test
    fun monthlyFlowsAreAddressedByIsoMonthKey() {
        val core = StreamCoreTotals(
            monthlyFlows = mapOf(month to FlowTotals(100L, 200L)),
            topCategories = emptyList(),
        )
        assertEquals(FlowTotals(100L, 200L), core.monthlyFlows[month])
        assertEquals(null, core.monthlyFlows[month.plusMonths(1)])
    }
}
