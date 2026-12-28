package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.StandingOrderRequest
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import de.girocrab.app.security.TransferTemplate
import java.time.LocalDate
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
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
 * 4.8a: Die Händler-Historie läuft über den Kern (`merchant_history`) und nur über den eigenen
 * Handle. [RecordingVault] hält Schlüssel/Konto-Id fest und kann eine Antwort zurückhalten, damit
 * eine veraltete Generation oder ein Handwechsel den Test wirklich prüft.
 */
@RunWith(AndroidJUnit4::class)
class AppViewModelMerchantHistoryTest {

    private class RecordingVault(
        private val historyFor: (String) -> MerchantHistory = { MerchantHistory() },
        private val failure: Exception? = null,
        private val gate: Pair<CountDownLatch, CountDownLatch>? = null,
        private val gateOnCall: Int = 1,
    ) : OwnVault {
        val historyCalls = mutableListOf<Pair<String, Long>>()
        private val historyCallCount = AtomicInteger(0)
        private var stored = VaultSnapshot()

        override fun listVaults(): List<de.girocrab.app.security.ManagedVault> = emptyList()
        override fun createVault(name: String): de.girocrab.app.security.ManagedVault =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")
        override fun deleteVault(id: String): Unit =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")

        override val accountCount: Int get() = 0
        override val accountNames: List<String> get() = emptyList()
        override fun writeBackup(destPath: String, password: String) = Unit
        override fun restoreBackup(backupPath: String, password: String) = Unit
        override fun createOfflineAccount(name: String, kind: String, currency: String, openingCents: Long) = 0L
        override fun beginTransfer(request: TransferRequest, secret: String, demo: Boolean): TransferRun = notWired()
        override fun listTransferTemplates(): List<TransferTemplate> = emptyList()
        override fun saveTransferTemplate(template: TransferTemplate): Long = notWired()
        override fun deleteTransferTemplate(id: Long) = notWired()
        override fun beginStandingOrder(request: StandingOrderRequest, secret: String, demo: Boolean): TransferRun = notWired()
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
        override fun snapshot(): VaultSnapshot = stored

        private fun notWired(): Nothing = throw UnsupportedOperationException("not part of this test")

        override fun saveRule(rule: CoreRule): Long = notWired()
        override fun deleteRule(ruleId: Long) = notWired()
        override fun applyRules(onlyUncategorized: Boolean): Int = notWired()
        override fun applyRule(ruleId: Long, onlyUncategorized: Boolean): Int = notWired()
        override fun ruleSkippedMatches(ruleId: Long, onlyUncategorized: Boolean): CoreRuleSkips =
            CoreRuleSkips(0u, 0u, 0u, 0u, 0u)
        override fun previewRule(rule: CoreRule, limit: Int): List<CoreBooking> = notWired()
        override fun knownRecipients(): List<CoreKnownRecipient> = emptyList()
        override fun markBookingRecurring(
            bookingId: Long,
            interval: RecurrenceInterval,
            customDates: List<String>,
        ) = notWired()

        override fun setMerchantDomain(merchantKey: String, domain: String?): String? = notWired()
        override suspend fun fetchLogo(domain: String): ByteArray? = null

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

        override fun uncategorizedFilteredAmount(
            dateFrom: String?,
            dateTo: String?,
            accountIds: List<Long>,
            checked: Boolean?,
            direction: CoreBookingDirection,
            amountMinCents: Long?,
            amountMaxCents: Long?,
            tagIds: List<Long>,
            untaggedOnly: Boolean,
        ): Long = notWired()

        override fun merchantHistory(merchantKey: String, accountId: Long): MerchantHistory {
            historyCalls += merchantKey to accountId
            val call = historyCallCount.incrementAndGet()
            if (gate != null && call == gateOnCall) {
                gate.first.countDown()
                gate.second.await(5, TimeUnit.SECONDS)
            }
            failure?.let { throw it }
            return historyFor(merchantKey)
        }
    }

    private fun booking(
        id: String = "b1",
        accountId: String = "7",
        merchantKey: String = "rewe",
    ) = Booking(
        id = id,
        accountId = accountId,
        bookingDate = LocalDate.parse("2026-12-18"),
        amountCents = -2_000,
        counterparty = "REWE Markt",
        purpose = "Einkauf",
        merchantName = "REWE Markt",
        merchantKey = merchantKey,
    )

    private fun tally(count: Int, total: Long) = MerchantTally(
        key = "rewe",
        name = "REWE Markt",
        count = count,
        totalCents = total,
        averageCents = if (count > 0) total / count else 0,
        firstDate = "2026-11-02",
        lastDate = "2026-12-18",
    )

    private fun await(job: kotlinx.coroutines.Job?, timeoutMs: Long = 5_000) {
        if (job == null) throw AssertionError("no history load was started")
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (job.isCompleted) return
            Thread.sleep(10)
        }
        throw AssertionError("the history load did not finish within $timeoutMs ms")
    }

    @Test
    fun historyIsLoadedWithTheMerchantKeyAndAccountIdOfTheBooking() {
        val vm = AppViewModel()
        val history = MerchantHistory(all = tally(4, -8_000), account = tally(1, -2_000))
        val vault = RecordingVault(historyFor = { history })
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.loadMerchantHistory(booking(accountId = "7", merchantKey = "rewe"))
        await(vm.merchantHistoryLoad)

        assertEquals(listOf("rewe" to 7L), vault.historyCalls)
        val state = vm.state.value.merchantHistory
        assertNotNull("die Historie gehört zur offenen Buchung", state)
        assertEquals("b1", state?.bookingId)
        assertEquals("rewe", state?.merchantKey)
        assertEquals(4, state?.history?.all?.count)
        assertEquals(-8_000L, state?.history?.all?.totalCents)
        assertEquals(1, state?.history?.account?.count)
        assertNull("kein Fehler", state?.error)
    }

    @Test
    fun aStaleAnswerOfThePreviousBookingIsDropped() {
        val started = CountDownLatch(1)
        val release = CountDownLatch(1)
        val histories = mapOf(
            "rewe" to MerchantHistory(all = tally(4, -8_000), account = tally(1, -2_000)),
            "lidl" to MerchantHistory(all = tally(9, -9_000), account = tally(9, -9_000)),
        )
        val vault = RecordingVault(
            historyFor = { key -> histories.getValue(key) },
            gate = started to release,
        )
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.loadMerchantHistory(booking(id = "b1", merchantKey = "rewe"))
        val first = vm.merchantHistoryLoad
        assertTrue("die erste Abfrage hängt am Gate", started.await(5, TimeUnit.SECONDS))

        vm.loadMerchantHistory(booking(id = "b2", merchantKey = "lidl"))
        await(vm.merchantHistoryLoad)
        release.countDown()
        await(first)

        val state = vm.state.value.merchantHistory
        assertEquals("die späte Antwort der alten Buchung darf nicht gewinnen", "b2", state?.bookingId)
        assertEquals("lidl", state?.merchantKey)
        assertEquals(9, state?.history?.all?.count)
        assertEquals(
            listOf("rewe" to 7L, "lidl" to 7L),
            vault.historyCalls,
        )
    }

    @Test
    fun aStaleAnswerAfterAHandleChangeIsDropped() {
        val started = CountDownLatch(1)
        val release = CountDownLatch(1)
        val oldVault = RecordingVault(
            historyFor = { MerchantHistory(all = tally(4, -8_000), account = tally(1, -2_000)) },
            gate = started to release,
        )
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), oldVault)

        vm.loadMerchantHistory(booking())
        val oldJob = vm.merchantHistoryLoad
        assertTrue("die Abfrage des alten Handles hängt am Gate", started.await(5, TimeUnit.SECONDS))

        // Ein anderer Tresor ersetzt den Handle; die alte Antwort gehört niemandem mehr.
        val newVault = RecordingVault(historyFor = { MerchantHistory(all = tally(9, -9_000), account = tally(9, -9_000)) })
        vm.adoptOwnVault(VaultSnapshot(), newVault)
        release.countDown()
        await(oldJob)

        assertNull("der Handwechsel verwirft die alte Antwort", vm.state.value.merchantHistory)

        vm.loadMerchantHistory(booking())
        await(vm.merchantHistoryLoad)
        assertEquals("nur der neue Handle wird gefragt", listOf("rewe" to 7L), newVault.historyCalls)
        assertEquals(9, vm.state.value.merchantHistory?.history?.all?.count)
    }

    @Test
    fun aCoreFailureIsShownInsteadOfAnEmptyCard() {
        val vm = AppViewModel()
        val vault = RecordingVault(failure = IllegalStateException("Kern nicht erreichbar"))
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.loadMerchantHistory(booking())
        await(vm.merchantHistoryLoad)

        val state = vm.state.value.merchantHistory
        assertNull("keine stillen Nulldaten", state?.history)
        assertNotNull("der Fehler wird sichtbar gemeldet", state?.error)
        assertTrue(
            "die Meldung nennt den Vorgang",
            state?.error?.contains("Händler-Historie") == true,
        )
    }

    @Test
    fun withoutAnOwnVaultTheCoreIsNeverAsked() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)
        vm.lock()

        vm.loadMerchantHistory(booking())
        assertTrue("im Demo-Modus bleibt die Abfrage aus", vault.historyCalls.isEmpty())
        assertNull("keine erfundene Karte in der Demo", vm.state.value.merchantHistory?.history)
        assertNull("kein Fehler in der Demo", vm.state.value.merchantHistory?.error)
    }
}
