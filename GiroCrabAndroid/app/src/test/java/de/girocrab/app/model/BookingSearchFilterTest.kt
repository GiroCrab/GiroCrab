package de.girocrab.app.model

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** Regression tests for applying search and dialog filter together (CodeRabbit review #4529). */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class BookingSearchFilterTest {

    private val categories = listOf(
        Category(id = "1", name = "Lebensmittel"),
        Category(id = "2", name = "Freizeit"),
    )

    @Before
    fun setUp() {
        Dispatchers.setMain(Dispatchers.Unconfined)
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    private fun vm(): AppViewModel {
        val snapshot = VaultSnapshot(categories = categories)
        val vault = FakeDebitVault(current = snapshot)
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot, vault)
        return vm
    }

    @Test
    fun searchResolvesCategoryWhenFilterHasNone() {
        val vm = vm()
        vm.setSearchAndFilter("Lebensmittel", BookingFilter())
        assertEquals("1", vm.state.value.filter.categoryId)
        assertEquals("1", vm.state.value.searchAppliedCategoryId)
    }

    @Test
    fun clearingSearchRemovesSearchDerivedCategory() {
        val vm = vm()
        vm.setSearchAndFilter("Lebensmittel", BookingFilter())
        vm.setSearchAndFilter("", BookingFilter())
        assertNull(vm.state.value.filter.categoryId)
        assertNull(vm.state.value.searchAppliedCategoryId)
    }

    @Test
    fun changingSearchRecomputesCategory() {
        val vm = vm()
        vm.setSearchAndFilter("Lebensmittel", BookingFilter())
        vm.setSearchAndFilter("Freizeit", BookingFilter())
        assertEquals("2", vm.state.value.filter.categoryId)
        assertEquals("2", vm.state.value.searchAppliedCategoryId)
    }

    @Test
    fun explicitCategoryWinsOverSearch() {
        val vm = vm()
        vm.setSearchAndFilter("Freizeit", BookingFilter(categoryId = "1"))
        assertEquals("1", vm.state.value.filter.categoryId)
        assertNull(vm.state.value.searchAppliedCategoryId)
    }

    @Test
    fun uncategorizedChoiceWinsOverSearch() {
        val vm = vm()
        vm.setSearchAndFilter("Lebensmittel", BookingFilter(uncategorizedOnly = true))
        assertTrue(vm.state.value.filter.uncategorizedOnly)
        assertNull(vm.state.value.filter.categoryId)
        assertNull(vm.state.value.searchAppliedCategoryId)
    }
}
