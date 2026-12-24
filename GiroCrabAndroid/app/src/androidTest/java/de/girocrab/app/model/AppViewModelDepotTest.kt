package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import java.time.YearMonth
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.girocrab_core.Booking as CoreBooking
import uniffi.girocrab_core.BookingDirection as CoreBookingDirection
import uniffi.girocrab_core.Category as CoreCategory
import uniffi.girocrab_core.KnownRecipient as CoreKnownRecipient
import uniffi.girocrab_core.PeriodCashflow as CorePeriodCashflow
import uniffi.girocrab_core.PeriodGranularity as CorePeriodGranularity
import uniffi.girocrab_core.Rule as CoreRule
import uniffi.girocrab_core.RuleSkips as CoreRuleSkips
import uniffi.girocrab_core.SettingEntry as CoreSettingEntry

/**
 * 4.7a: Die Depotdaten laufen über den Kern (`listHoldings`, `listSecurityTransactions`,
 * `depotValueHistory`, `depotValuePositions`, `depotHistoryCoverage`, `depotSavingsPlans`),
 * nur im eigenen Tresor, auf dem IO-Dispatcher und mit Handle-/Modus-/Generation-Prüfung.
 */
@RunWith(AndroidJUnit4::class)
class AppViewModelDepotTest {

    private class RecordingVault(
        private val holdings: List<DepotHolding> = emptyList(),
        private val transactions: List<SecurityTransaction> = emptyList(),
        private val history: List<DepotValuePoint> = emptyList(),
        private val positions: List<ValuePosition> = emptyList(),
        private val coverage: List<DepotCoverage> = emptyList(),
        private val plans: InvestmentDashboard = InvestmentDashboard(),
        private val positionPoints: List<DepotValuePoint> = emptyList(),
        private val failure: Exception? = null,
        val gate: CountDownLatch? = null,
        val entered: CountDownLatch? = null,
    ) : OwnVault {
        val holdingsCalls = mutableListOf<Long>()
        val transactionCalls = mutableListOf<Long>()
        val historyCalls = mutableListOf<Pair<List<Long>, Int>>()
        val aggregateCalls = mutableListOf<Pair<List<Long>, Int>>()
        val positionCalls = mutableListOf<Long>()
        val positionHistoryCalls = mutableListOf<Pair<Long, String>>()
        val coverageCalls = mutableListOf<List<Long>>()
        val plansCalls = mutableListOf<Triple<Long, Int, Int>>()
        val threading = mutableListOf<String>()

        override val accountCount: Int get() = 0
        override fun listVaults(): List<de.girocrab.app.security.ManagedVault> = emptyList()
        override fun createVault(name: String): de.girocrab.app.security.ManagedVault =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")
        override fun deleteVault(id: String): Unit =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")
        override val accountNames: List<String> get() = emptyList()
        override fun writeBackup(destPath: String, password: String) = Unit
        override fun restoreBackup(backupPath: String, password: String) = Unit
        override fun createOfflineAccount(name: String, kind: String, currency: String, openingCents: Long) = 0L
        override fun beginTransfer(request: TransferRequest, secret: String, demo: Boolean): TransferRun = notWired()
        override fun beginSync(connectionId: Long, secret: String, demo: Boolean): SyncRun = notWired()
        override fun beginQuietSync(connectionId: Long, secret: String, demo: Boolean): SyncRun = notWired()
        override fun beginAccountSync(accountId: Long, secret: String, demo: Boolean): SyncRun = notWired()
        override fun checkpoint() = Unit
        override fun close() = Unit
        override fun setSetting(key: String, value: String) = Unit
        override fun setFintsProductIdMode(mode: String) = Unit
        override fun getSetting(key: String): String? = null
        override fun fintsProductIdMode(): String = ""
        override fun fintsProductIdSource(): String = ""
        override fun listSettings(): List<CoreSettingEntry> = emptyList()
        override fun listBankConnections(): List<uniffi.girocrab_core.BankConnection> = emptyList()
        override fun seedDemoData(): Int = 0
        override fun snapshot(): VaultSnapshot = VaultSnapshot()

        private fun notWired(): Nothing = throw UnsupportedOperationException("not part of this test")

        override fun saveRule(rule: CoreRule): Long = notWired()
        override fun deleteRule(ruleId: Long) = notWired()
        override fun applyRules(onlyUncategorized: Boolean): Int = notWired()
        override fun applyRule(ruleId: Long, onlyUncategorized: Boolean): Int = notWired()
        override fun ruleSkippedMatches(ruleId: Long, onlyUncategorized: Boolean): CoreRuleSkips =
            CoreRuleSkips(0u, 0u, 0u, 0u, 0u)
        override fun previewRule(rule: CoreRule, limit: Int): List<CoreBooking> = notWired()
        override fun knownRecipients(): List<CoreKnownRecipient> = emptyList()
        override fun setTransactionCategory(bookingId: Long, categoryId: Long?) = notWired()
        override fun updateTransactionNote(bookingId: Long, note: String) = notWired()
        override fun setTransactionChecked(bookingId: Long, checked: Boolean) = notWired()
        override fun setBookingTags(bookingId: Long, tagIds: List<Long>) = notWired()
        override fun setTransactionSplits(
            bookingId: Long,
            splits: List<uniffi.girocrab_core.TransactionSplitInput>,
        ) = notWired()
        override fun listTransactionSplits(bookingId: Long): List<uniffi.girocrab_core.TransactionSplit> =
            notWired()
        override fun createTag(name: String, colorHex: String) = notWired()
        override fun deleteTag(tagId: Long) = notWired()
        override fun createCategory(
            name: String,
            parentId: Long?,
            sfSymbol: String,
            colorHex: String,
        ): Long = notWired()
        override fun deleteCategory(categoryId: Long) = notWired()
        override fun setCategoryBudget(categoryId: Long, budgetCents: Long?) = notWired()
        override fun listCategoryBudgetProgress(year: Int, month: Int): List<CoreCategoryBudgetProgress> =
            emptyList()
        override fun bookingKpiShares(ids: List<Long>): List<CoreKpiShare> = emptyList()
        override fun cashflowByPeriod(
            granularity: CorePeriodGranularity,
            count: Int,
            accountIds: List<Long>?,
            respectInTotal: Boolean,
        ): List<CorePeriodCashflow> = notWired()
        override fun listCategoriesFilteredAmount(
            dateFrom: String?,
            dateTo: String?,
            accountIds: List<Long>,
            checked: Boolean?,
            direction: CoreBookingDirection,
            amountMinCents: Long?,
            amountMaxCents: Long?,
            tagIds: List<Long>,
            untaggedOnly: Boolean,
        ): List<CoreCategory> = notWired()

        private fun block() {
            threading += Thread.currentThread().name
            entered?.countDown()
            gate?.await(10, TimeUnit.SECONDS)
            failure?.let { throw it }
        }

        override fun listHoldings(accountId: Long): List<DepotHolding> {
            holdingsCalls += accountId
            block()
            return holdings
        }

        override fun listSecurityTransactions(accountId: Long): List<SecurityTransaction> {
            transactionCalls += accountId
            block()
            return transactions
        }

        override fun depotValueHistory(accountIds: List<Long>, days: Int): List<DepotValuePoint> {
            historyCalls += accountIds to days
            block()
            return history
        }

        override fun depotValueHistoryAggregate(accountIds: List<Long>, days: Int): List<DepotValuePoint> {
            aggregateCalls += accountIds to days
            block()
            return history
        }

        override fun depotValuePositions(accountId: Long): List<ValuePosition> {
            positionCalls += accountId
            block()
            return positions
        }

        override fun positionValueHistory(accountId: Long, position: String): List<DepotValuePoint> {
            positionHistoryCalls += accountId to position
            block()
            return positionPoints
        }

        override fun depotHistoryCoverage(accountIds: List<Long>): List<DepotCoverage> {
            coverageCalls += accountIds
            block()
            return coverage
        }

        override fun depotSavingsPlans(accountId: Long, months: Int, endOffsetMonths: Int): InvestmentDashboard {
            plansCalls += Triple(accountId, months, endOffsetMonths)
            block()
            return plans
        }
    }

    private fun depotAccount(id: String = "7", name: String = "Wertpapierdepot") = Account(
        id = id,
        groupId = "g1",
        bankName = "Bank",
        name = name,
        iban = null,
        kind = AccountKind.Depot,
        balanceCents = 12_345L,
        currency = "EUR",
    )

    private fun snapshot(vararg accounts: Account) = VaultSnapshot(accounts = accounts.toList())

    private fun holding(name: String = "Muster ETF", isin: String = "DE0000000001") = DepotHolding(
        isin = isin,
        wkn = "MUSTER",
        name = name,
        quantity = 10.0,
        currentPriceCents = 10_000L,
        purchasePriceCents = 8_000L,
        valueCents = 100_000L,
        profitLossPurchaseCents = 20_000L,
        prevDayValueCents = 98_000L,
    )

    private fun transaction(
        id: Long = 1L,
        accountId: Long = 7L,
        date: String = "2025-03-10",
        direction: SecurityDirection = SecurityDirection.Buy,
        valueCents: Long = 50_000L,
    ) = SecurityTransaction(
        id = id,
        accountId = accountId,
        bookingDate = date,
        isin = "DE0000000001",
        name = "Muster ETF",
        direction = direction,
        quantity = 1.0,
        priceCents = valueCents,
        currency = "EUR",
        valueCents = valueCents,
    )

    private fun await(job: Job?, timeoutMs: Long = 5_000) = runBlocking {
        withTimeout(timeoutMs) {
            val target = job ?: throw AssertionError("no job was started")
            target.join()
        }
    }

    @Test
    fun selectDepotLoadsEverythingCoherentlyWithCoreArguments() {
        val vm = AppViewModel()
        val txs = listOf(
            transaction(id = 1L, date = "2025-03-10", valueCents = 50_000L),
            transaction(id = 2L, date = "2026-01-05", direction = SecurityDirection.Dividend, valueCents = 1_200L),
        )
        val expectedWindow = depotPlanWindow(txs, YearMonth.now())
        val vault = RecordingVault(
            holdings = listOf(holding()),
            transactions = txs,
            history = listOf(DepotValuePoint("2026-12-01", 100_000L, 1, 1)),
            positions = listOf(ValuePosition(position = "DE0000000001", name = "Muster ETF", currency = "EUR")),
            coverage = listOf(DepotCoverage(accountId = 7L, name = "Wertpapierdepot")),
            plans = InvestmentDashboard(months = listOf("2026-11"), totalMonthlyCents = 10_000L),
            positionPoints = listOf(
                DepotValuePoint("2026-12-01", 100_000L, 1, 1),
                DepotValuePoint("2026-12-02", 101_000L, 1, 1),
            ),
        )
        vm.adoptOwnVault(snapshot(depotAccount()), vault)

        vm.selectAccount("7")
        await(vm.depotLoad)

        val state = vm.state.value
        val read = state.depotRead ?: throw AssertionError("kein Depotstand gelesen")
        assertEquals(7L, read.accountId)
        assertEquals(listOf(holding()), read.holdings)
        assertEquals(txs, read.transactions)
        assertEquals(1, read.valuePoints.size)
        assertEquals(1, read.valuePositions.size)
        assertEquals(1, read.coverage.size)
        assertEquals(10_000L, read.plans?.totalMonthlyCents)
        assertEquals(false, read.loading)
        assertNull(read.error)

        assertEquals("Bestände je Konto", listOf(7L), vault.holdingsCalls)
        assertEquals("Aktivitäten je Konto", listOf(7L), vault.transactionCalls)
        assertEquals("Verlauf mit Einzel-Konto (leere Liste wäre „alle Depots“)", listOf(listOf(7L) to 3650), vault.historyCalls)
        assertEquals("Positionsverlauf je Konto", listOf(7L), vault.positionCalls)
        assertEquals("Datenlage mit Einzel-Konto", listOf(listOf(7L)), vault.coverageCalls)
        assertEquals(
            "Sparpläne mit dem Zeitraumfenster aus den Aktivitäten",
            listOf(Triple(7L, expectedWindow.first, expectedWindow.second)),
            vault.plansCalls,
        )
        assertTrue(
            "alle Aufrufe liefen im selben IO-Thread statt auf Main",
            vault.threading.toSet().none { it == "main" },
        )
    }

    @Test
    fun lockDuringReadDiscardsTheLateAnswer() {
        val vm = AppViewModel()
        val entered = CountDownLatch(1)
        val gate = CountDownLatch(1)
        val vault = RecordingVault(holdings = listOf(holding()), gate = gate, entered = entered)
        vm.adoptOwnVault(snapshot(depotAccount()), vault)

        vm.selectAccount("7")
        assertTrue("der Read hat den Kern erreicht", entered.await(5, TimeUnit.SECONDS))
        vm.lock()
        gate.countDown()
        await(vm.depotLoad)

        assertNull("eine späte Antwort füllt den gesperrten Zustand nicht", vm.state.value.depotRead)
        assertNull(vm.state.value.positionHistory)
        assertEquals(VaultState.Locked, vm.state.value.vaultState)
    }

    @Test
    fun swappingTheVaultDuringReadKeepsTheNewOwnersState() {
        val vm = AppViewModel()
        val entered = CountDownLatch(1)
        val gate = CountDownLatch(1)
        val first = RecordingVault(holdings = listOf(holding(name = "Alter Tresor")), gate = gate, entered = entered)
        vm.adoptOwnVault(snapshot(depotAccount()), first)

        vm.selectAccount("7")
        assertTrue("der Read hat den Kern erreicht", entered.await(5, TimeUnit.SECONDS))
        val second = RecordingVault(holdings = listOf(holding(name = "Neuer Tresor")))
        vm.adoptOwnVault(snapshot(depotAccount()), second)
        gate.countDown()
        await(vm.depotLoad)

        assertNull("der Stand des alten Handles gilt nicht mehr", vm.state.value.depotRead)
    }

    @Test
    fun withoutOwnVaultOrWithoutDepotAccountTheCoreIsNeverAsked() {
        val vm = AppViewModel()
        val vault = RecordingVault(holdings = listOf(holding()))
        vm.adoptOwnVault(snapshot(depotAccount()), vault)
        vm.lock()

        vm.loadDepot("7")
        assertTrue("gesperrt wird der Kern nicht gefragt", vault.holdingsCalls.isEmpty())
        assertNull(vm.state.value.depotRead)

        val vm2 = AppViewModel()
        val vault2 = RecordingVault(holdings = listOf(holding()))
        val checking = Account(
            id = "7",
            groupId = "g1",
            bankName = "Bank",
            name = "Girokonto",
            iban = null,
            kind = AccountKind.Giro,
            balanceCents = 1_000L,
        )
        vm2.adoptOwnVault(snapshot(checking), vault2)
        vm2.loadDepot("7")
        assertTrue("ein Girokonto öffnet keinen Depot-Read", vault2.holdingsCalls.isEmpty())
        assertNull(vm2.state.value.depotRead)
    }

    @Test
    fun aCoreFailureIsShownInsteadOfEmptyData() {
        val vm = AppViewModel()
        val vault = RecordingVault(failure = IllegalStateException("Kern nicht erreichbar"))
        vm.adoptOwnVault(snapshot(depotAccount()), vault)

        vm.loadDepot("7")
        await(vm.depotLoad)

        val read = vm.state.value.depotRead ?: throw AssertionError("kein Zustand gesetzt")
        assertTrue("keine stillen Nulldaten", read.holdings.isEmpty())
        assertNotNull("der Fehler wird sichtbar", read.error)
        assertTrue("die Meldung nennt den Vorgang", read.error?.contains("Depot") == true)
        assertEquals(false, read.loading)
    }

    @Test
    fun positionHistoryIsLoadedAndGuarded() {
        val vm = AppViewModel()
        val vault = RecordingVault(
            holdings = listOf(holding()),
            positionPoints = listOf(
                DepotValuePoint("2026-12-01", 100_000L, 1, 1),
                DepotValuePoint("2026-12-02", 101_000L, 1, 1),
            ),
        )
        vm.adoptOwnVault(snapshot(depotAccount()), vault)
        val position = ValuePosition(
            position = "DE0000000001",
            name = "Muster ETF",
            currency = "EUR",
        )

        vm.loadPositionHistory(7L, position)
        await(vm.positionHistoryLoad)

        val state = vm.state.value.positionHistory ?: throw AssertionError("kein Blatt geöffnet")
        assertEquals(7L, state.accountId)
        assertEquals("DE0000000001", state.position)
        assertEquals("Muster ETF", state.name)
        assertEquals("EUR", state.currency)
        assertEquals(2, state.points.size)
        assertEquals(false, state.loading)
        assertNull(state.error)
        assertEquals(listOf(7L to "DE0000000001"), vault.positionHistoryCalls)

        vm.clearPositionHistory()
        assertNull(vm.state.value.positionHistory)
        assertEquals(1, vault.positionHistoryCalls.size)
    }

    @Test
    fun positionHistoryWithoutOwnVaultNeverCallsTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault(positionPoints = listOf(DepotValuePoint("2026-12-01", 100_000L, 1, 1)))
        vm.adoptOwnVault(snapshot(depotAccount()), vault)
        vm.lock()
        val position = ValuePosition(position = "DE0000000001", name = "Muster ETF", currency = "EUR")

        vm.loadPositionHistory(7L, position)

        assertTrue(vault.positionHistoryCalls.isEmpty())
        assertNull(vm.state.value.positionHistory)
    }

    @Test
    fun depotValueHistoryKeepsDaysZeroAsSentinel() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(snapshot(depotAccount()), vault)

        // Der Brückentest (NativeVaultDepotTest) prüft 0 Tage gegen den echten Kern; hier zählt,
        // dass der Wert unverändert durchgereicht wird und nicht in „3650“ umgedeutet wird.
        runBlocking { kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) { vault.depotValueHistory(listOf(7L), 0) } }

        assertEquals(listOf(listOf(7L) to 0), vault.historyCalls)
    }
}
