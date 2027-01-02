package de.girocrab.app.model

import java.time.LocalDate
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** Vermögen im eigenen Tresor: Sachwerte schreiben, Kurse abrufen und der Gesamtverlauf. Nur erfundene Daten. */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class TangibleAssetWriteTest {

    private val bought = LocalDate.of(2025, 3, 1)
    private val bike = TangibleAsset(
        id = "7",
        name = "Fahrrad",
        valueCents = 200_000,
        acquiredDate = bought,
        accountId = "5",
        quantity = 4.0,
        currentQuantity = 2.0,
        startValueCents = 120_000,
    )

    private class AssetVault(
        snapshot: VaultSnapshot,
        private val tangibleAccounts: List<Long> = listOf(5L),
        private val pointDates: List<String> = emptyList(),
    ) : FakeDebitVault(current = snapshot) {
        val writes = mutableListOf<String>()
        val historyCalls = mutableListOf<List<List<Long>>>()
        var otherCurrenciesFail = false
        var prices = AssetPriceRefresh(requested = true, pricesStored = 3, error = null)

        override fun listTangibleAccountIds() = tangibleAccounts
        override fun createTangibleAccount(name: String): Long {
            writes += "account($name)"
            return 9L
        }
        override fun assetItemPointDates(itemId: Long) = pointDates
        override fun saveAssetItem(asset: TangibleAsset): Long {
            writes += "save(${asset.id.ifEmpty { "neu" }}, ${asset.accountId}, ${asset.name}, " +
                "${asset.quantity}, ${asset.acquiredDate}, ${asset.startValueCents})"
            return asset.id.toLongOrNull() ?: 8L
        }
        override fun setAssetValue(itemId: Long, date: String, valueCents: Long) {
            writes += "value($itemId, $date, $valueCents)"
        }
        override fun deleteAssetItem(itemId: Long) {
            writes += "delete($itemId)"
        }
        override suspend fun refreshAssetPrices(force: Boolean) = prices
        override fun depotValueHistory(accountIds: List<Long>, days: Int): List<DepotValuePoint> = emptyList()
        override fun wealthHistory(
            cashIds: List<Long>, depotIds: List<Long>, itemIds: List<Long>, liabilityIds: List<Long>, days: Int,
        ): List<WealthHistoryPointRow> {
            historyCalls += listOf(cashIds, depotIds, itemIds, liabilityIds)
            return listOf(WealthHistoryPointRow("2026-12-31", 100, 90))
        }
        override fun wealthHistoryOtherCurrencies(
            cashIds: List<Long>, depotIds: List<Long>, itemIds: List<Long>, liabilityIds: List<Long>, days: Int,
        ): List<CurrencyWealthHistoryRow> =
            if (otherCurrenciesFail) throw IllegalStateException("nicht lesbar") else emptyList()
    }

    private fun account(id: String, kind: AccountKind = AccountKind.Depot, inHistory: Boolean = true) = Account(
        id = id, groupId = "g", bankName = "Musterbank", name = "Konto $id", iban = null,
        kind = kind, balanceCents = 0, inHistory = inHistory,
    )

    private fun own(vault: AssetVault) = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        .also { it.adoptOwnVault(vault.current, vault) }

    /** Speichert und liefert die Meldung des Dialogs; null heißt gespeichert. */
    private fun save(vm: AppViewModel, asset: TangibleAsset): String? {
        var answered = false
        var message: String? = null
        vm.upsertAsset(asset) { answered = true; message = it }
        runBlocking { vm.lastWrite?.join() }
        assertTrue("the dialog got an answer", answered)
        return message
    }

    @Before
    fun setUp() = Dispatchers.setMain(Dispatchers.Unconfined)

    @After
    fun tearDown() = Dispatchers.resetMain()

    @Test
    fun newAssetGoesIntoTheExistingTangibleAccount() {
        val vault = AssetVault(VaultSnapshot(accounts = listOf(account("5"))))
        val new = TangibleAsset("a_1", "Kamera", 120_050, bought)
        assertNull(save(own(vault), new))
        assertEquals(listOf("save(neu, 5, Kamera, 1.0, 2025-03-01, 120050)"), vault.writes)
    }

    /** Nach dem ersten Sachwert kann das Neuladen scheitern: Das Konto gibt es dann schon, nur die Liste kennt es nicht. */
    @Test
    fun anAccountMissingFromTheListIsUsedAndAnArchivedOneIsNot() {
        val new = TangibleAsset("a_1", "Kamera", 120_050, bought)
        val unlisted = AssetVault(VaultSnapshot())
        assertNull(save(own(unlisted), new))
        assertEquals(listOf("save(neu, 5, Kamera, 1.0, 2025-03-01, 120050)"), unlisted.writes)

        val archived = AssetVault(VaultSnapshot(accounts = listOf(account("5").copy(archived = true))))
        assertNull(save(own(archived), new))
        assertEquals("account(Sachwerte)", archived.writes.first())
    }

    @Test
    fun firstAssetCreatesTheTangibleAccount() {
        val vault = AssetVault(VaultSnapshot(), tangibleAccounts = emptyList())
        assertNull(save(own(vault), TangibleAsset("a_1", "Kamera", 120_050, bought)))
        assertEquals(
            listOf("account(Sachwerte)", "save(neu, 9, Kamera, 1.0, 2025-03-01, 120050)"),
            vault.writes,
        )
    }

    @Test
    fun renamingKeepsTheStoredValuesAndAddsNoValuePoint() {
        val vault = AssetVault(VaultSnapshot(accounts = listOf(account("5")), assets = listOf(bike)))
        assertNull(save(own(vault), bike.copy(name = "Rennrad")))
        assertEquals(listOf("save(7, 5, Rennrad, 4.0, 2025-03-01, 120000)"), vault.writes)
    }

    @Test
    fun newValueIsStoredPerPieceForTodayOnly() {
        val vault = AssetVault(VaultSnapshot(accounts = listOf(account("5")), assets = listOf(bike)))
        assertNull(save(own(vault), bike.copy(valueCents = 180_000)))
        // Zwei der vier Stück sind noch da: 1.800 € sind 900 € je Stück, der Kaufwert bleibt.
        assertEquals(
            listOf("save(7, 5, Fahrrad, 4.0, 2025-03-01, 120000)", "value(7, ${LocalDate.now()}, 90000)"),
            vault.writes,
        )
    }

    @Test
    fun valueThatDoesNotSplitIntoCentsIsRefusedBeforeWriting() {
        val vault = AssetVault(VaultSnapshot(accounts = listOf(account("5")), assets = listOf(bike)))
        val message = save(own(vault), bike.copy(valueCents = 180_001))
        assertTrue("$message", message!!.contains("nicht centgenau"))
        assertEquals(emptyList<String>(), vault.writes)
    }

    @Test
    fun purchaseDateMustNotSwallowALaterValue() {
        val vault = AssetVault(
            VaultSnapshot(accounts = listOf(account("5")), assets = listOf(bike)),
            pointDates = listOf("2025-03-01", "2025-06-01"),
        )
        val message = save(own(vault), bike.copy(acquiredDate = LocalDate.of(2025, 7, 1)))
        assertTrue("$message", message!!.contains("Erwerbsdatum"))
        assertEquals(emptyList<String>(), vault.writes)
    }

    @Test
    fun deletingRemovesExactlyThisAsset() {
        val vault = AssetVault(VaultSnapshot(accounts = listOf(account("5")), assets = listOf(bike)))
        val vm = own(vault)
        vm.deleteAsset("7")
        runBlocking { vm.lastWrite?.join() }
        assertEquals(listOf("delete(7)"), vault.writes)
    }

    @Test
    fun priceRefreshReportsTheResultAndEnds() {
        val vault = AssetVault(VaultSnapshot())
        val vm = own(vault)
        vm.refreshAssetPrices()
        runBlocking { vm.lastWrite?.join() }
        assertEquals("Metallkurse aktualisiert", vm.state.value.notice)
        assertFalse(vm.state.value.assetPriceRefreshing)

        vault.prices = AssetPriceRefresh(requested = true, pricesStored = 0, error = "kein Netz")
        vm.refreshAssetPrices()
        runBlocking { vm.lastWrite?.join() }
        assertTrue(vm.state.value.notice.orEmpty().contains("kein Netz"))
        assertFalse(vm.state.value.assetPriceRefreshing)
    }

    @Test
    fun wealthHistorySortsAccountsIntoTheirClasses() {
        val vault = AssetVault(
            VaultSnapshot(
                accounts = listOf(
                    account("1", AccountKind.Giro), account("2", AccountKind.CreditCard),
                    account("3", AccountKind.Loan), account("4"), account("5"),
                    account("6", AccountKind.Savings, inHistory = false),
                ),
                assets = listOf(bike),
            ),
        )
        val vm = own(vault)
        vm.setDepotHistoryDays(30)
        awaitHistory(vm)
        assertEquals(listOf(listOf(1L), listOf(4L), listOf(7L), listOf(2L, 3L)), vault.historyCalls.last())
        assertEquals(90L, vm.state.value.wealthHistory.single().netCents)
        assertNull(vm.state.value.wealthHistoryError)
    }

    @Test
    fun unreadableForeignCurrenciesAreReportedAndKeepTheEuroHistory() {
        val vault = AssetVault(VaultSnapshot(accounts = listOf(account("1", AccountKind.Giro))))
        vault.otherCurrenciesFail = true
        val vm = own(vault)
        vm.setDepotHistoryDays(30)
        awaitHistory(vm)
        assertEquals(1, vm.state.value.wealthHistory.size)
        assertTrue(vm.state.value.wealthHistoryError.orEmpty().contains("Fremdwährungen"))
    }

    private fun awaitHistory(vm: AppViewModel) {
        val deadline = System.currentTimeMillis() + 3_000
        while (vm.state.value.wealthHistoryLoading || vm.state.value.wealthHistory.isEmpty()) {
            check(System.currentTimeMillis() < deadline) { "history did not load" }
            Thread.sleep(10)
        }
    }
}
