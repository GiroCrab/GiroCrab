package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import java.time.LocalDate
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
 * 4.8b: Händler-Domain (`set_merchant_domain`) und Logo (`fetch_logo`) über den offenen
 * Kern-Handle. Der RecordingVault hält Schlüssel, Domain, Aufrufe und eine Antwort zurück, damit
 * Generation, Handle-Wechsel, Cache, Null-Ergebnis und sichtbare Fehler wirklich geprüft werden.
 */
@RunWith(AndroidJUnit4::class)
class AppViewModelMerchantDomainLogoTest {

    private class RecordingVault(
        private val domainResult: (String?) -> String? = { d ->
            d?.trim()?.lowercase()?.removePrefix("www.")?.trimEnd('.')
        },
        private val domainFailure: Exception? = null,
        private val logoFor: (String) -> ByteArray? = { null },
        private val logoFailure: Exception? = null,
        private val gate: Pair<CountDownLatch, CountDownLatch>? = null,
        private val gateOnCall: Int = 1,
    ) : OwnVault {
        val domainWrites = mutableListOf<Pair<String, String?>>()
        val logoCalls = mutableListOf<String>()
        private val logoCallCount = AtomicInteger(0)
        private var stored = VaultSnapshot()
        @Volatile var snapshotAfterWrite: VaultSnapshot? = null

        fun seed(snapshot: VaultSnapshot) {
            stored = snapshot
        }

        override val accountCount: Int get() = 0
        override val accountNames: List<String> get() = emptyList()
        override fun listVaults(): List<de.girocrab.app.security.ManagedVault> = emptyList()
        override fun createVault(name: String): de.girocrab.app.security.ManagedVault =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")
        override fun deleteVault(id: String): Unit =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")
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
        override fun snapshot(): VaultSnapshot = stored

        private fun notWired(): Nothing = throw UnsupportedOperationException("not part of this test")

        override fun setMerchantDomain(merchantKey: String, domain: String?): String? {
            domainWrites += merchantKey to domain
            domainFailure?.let { throw it }
            snapshotAfterWrite?.let { stored = it }
            return domainResult(domain)
        }

        override suspend fun fetchLogo(domain: String): ByteArray? {
            logoCalls += domain
            val call = logoCallCount.incrementAndGet()
            if (gate != null && call == gateOnCall) {
                gate.first.countDown()
                gate.second.await(5, TimeUnit.SECONDS)
            }
            logoFailure?.let { throw it }
            return logoFor(domain)
        }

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

    }

    private fun booking(
        id: String = "b1",
        merchantKey: String = "rewe",
        merchantDomain: String = "",
        domainSource: String = "",
    ) = Booking(
        id = id,
        accountId = "7",
        bookingDate = LocalDate.parse("2026-12-18"),
        amountCents = -2_000,
        counterparty = "REWE Markt",
        purpose = "Einkauf",
        merchantName = "REWE Markt",
        merchantKey = merchantKey,
        merchantDomain = merchantDomain,
        merchantDomainSource = domainSource,
    )

    private fun await(job: kotlinx.coroutines.Job?, timeoutMs: Long = 5_000) {
        if (job == null) throw AssertionError("no load was started")
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (job.isCompleted) return
            Thread.sleep(10)
        }
        throw AssertionError("the load did not finish within $timeoutMs ms")
    }

    @Test
    fun domainIsWrittenThroughTheCoreAndReloadsTheSnapshot() {
        val before = booking()
        val after = before.copy(merchantDomain = "enbw.com", merchantDomainSource = "override")
        val vault = RecordingVault()
        vault.snapshotAfterWrite = VaultSnapshot(bookings = listOf(after))
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(before)), vault)

        vm.setMerchantDomain("rewe", "  EnBw.com  ")
        await(vm.lastWrite)

        assertEquals(listOf("rewe" to "EnBw.com"), vault.domainWrites)
        assertEquals("die Domain kommt aus dem neu gelesenen Snapshot", "enbw.com", vm.state.value.data.bookings.single().merchantDomain)
        assertEquals("override", vm.state.value.data.bookings.single().merchantDomainSource)
        assertEquals(1, vm.state.value.merchantSettingsRevision)
        assertTrue(vm.state.value.notice?.contains("enbw.com") == true)
        assertTrue("der Hinweis nennt das Logo", vm.state.value.notice?.contains("Logo wird geladen") == true)
        assertNull(vm.state.value.error)
    }

    @Test
    fun aFailedDomainWriteShowsTheErrorAndLeavesTheBookingUntouched() {
        val vault = RecordingVault(domainFailure = IllegalStateException("Kern nicht erreichbar"))
        val before = booking()
        // Der Kern-Snapshot bleibt nach dem fehlgeschlagenen Schreiben unverändert; der
        // Reload nach Teilschreiben darf die Buchung nicht aus dem State verlieren.
        vault.snapshotAfterWrite = VaultSnapshot(bookings = listOf(before))
        vault.seed(VaultSnapshot(bookings = listOf(before)))
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(before)), vault)

        vm.setMerchantDomain("rewe", "rewe.de")
        await(vm.lastWrite)

        assertEquals(1, vault.domainWrites.size)
        assertNull("keine stillen Ersatzdaten", vm.state.value.data.bookings.single().merchantDomain.ifBlank { null })
        assertNotNull("der Fehler wird sichtbar gemeldet", vm.state.value.error)
        assertTrue(vm.state.value.error?.contains("Händler-Domain speichern") == true)
    }

    @Test
    fun clearingTheOverrideWritesNullAndNamesTheRemoval() {
        val before = booking(merchantDomain = "rewe.de", domainSource = "override")
        val after = before.copy(merchantDomain = "rewe.de", merchantDomainSource = "dictionary")
        val vault = RecordingVault()
        vault.snapshotAfterWrite = VaultSnapshot(bookings = listOf(after))
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(before)), vault)

        vm.setMerchantDomain("rewe", null)
        await(vm.lastWrite)

        assertEquals(listOf("rewe" to null), vault.domainWrites)
        assertEquals("Domain-Zuordnung entfernt", vm.state.value.notice)
        assertEquals("dictionary", vm.state.value.data.bookings.single().merchantDomainSource)
    }

    @Test
    fun aLogoIsFetchedForTheDomainAndServedFromTheSessionCacheAfterwards() {
        val bytes = byteArrayOf(1, 2, 3, 4)
        val vault = RecordingVault(logoFor = { bytes })
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.loadMerchantLogo("rewe.de")
        await(vm.merchantLogoLoad)

        assertEquals(listOf("rewe.de"), vault.logoCalls)
        val logo = vm.state.value.merchantLogo
        assertEquals("rewe.de", logo?.domain)
        assertArrayEquals(bytes, logo?.bytes)
        assertFalse(logo?.loading == true)
        assertNull(logo?.error)

        vm.loadMerchantLogo("rewe.de")
        assertEquals("die zweite Abfrage kommt aus dem Cache", 1, vault.logoCalls.size)
        assertArrayEquals(bytes, vm.state.value.merchantLogo?.bytes)
        assertNull("ein Cache-Treffer startet keinen Job", vm.merchantLogoLoad?.takeIf { !it.isCompleted })
    }

    @Test
    fun aNullFromTheCoreMeansNoLogoAndIsNotAnError() {
        val vault = RecordingVault(logoFor = { null })
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.loadMerchantLogo("rewe.de")
        await(vm.merchantLogoLoad)

        val logo = vm.state.value.merchantLogo
        assertEquals(listOf("rewe.de"), vault.logoCalls)
        assertEquals("rewe.de", logo?.domain)
        assertNull("kein erfundenes Logo", logo?.bytes)
        assertNull("null ist kein Fehler", logo?.error)
        assertFalse(logo?.loading == true)
    }

    @Test
    fun aFailedLogoFetchIsVisibleInsteadOfAnEmptyResult() {
        val vault = RecordingVault(logoFailure = IllegalStateException("Kern nicht erreichbar"))
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.loadMerchantLogo("rewe.de")
        await(vm.merchantLogoLoad)

        val logo = vm.state.value.merchantLogo
        assertNull(logo?.bytes)
        assertNotNull("der Fehler wird nicht verschluckt", logo?.error)
        assertTrue(logo?.error?.contains("Logo laden") == true)
    }

    @Test
    fun aStaleLogoAnswerForThePreviousDomainIsDropped() {
        val started = CountDownLatch(1)
        val release = CountDownLatch(1)
        val oldBytes = byteArrayOf(1)
        val newBytes = byteArrayOf(2)
        val logos = mapOf("rewe.de" to oldBytes, "lidl.de" to newBytes)
        val vault = RecordingVault(
            logoFor = { logos[it] },
            gate = started to release,
            gateOnCall = 1,
        )
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.loadMerchantLogo("rewe.de")
        val first = vm.merchantLogoLoad
        assertTrue("die erste Abfrage hängt am Gate", started.await(5, TimeUnit.SECONDS))

        vm.loadMerchantLogo("lidl.de")
        await(vm.merchantLogoLoad)
        release.countDown()
        await(first)

        val logo = vm.state.value.merchantLogo
        assertEquals("die späte Antwort der alten Domain darf nicht gewinnen", "lidl.de", logo?.domain)
        assertArrayEquals(newBytes, logo?.bytes)
        assertEquals(listOf("rewe.de", "lidl.de"), vault.logoCalls)
    }

    @Test
    fun aStaleLogoAnswerAfterAHandleChangeIsDropped() {
        val started = CountDownLatch(1)
        val release = CountDownLatch(1)
        val oldVault = RecordingVault(
            logoFor = { byteArrayOf(1) },
            gate = started to release,
        )
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), oldVault)

        vm.loadMerchantLogo("rewe.de")
        val oldJob = vm.merchantLogoLoad
        assertTrue("die Abfrage des alten Handles hängt am Gate", started.await(5, TimeUnit.SECONDS))

        val newBytes = byteArrayOf(2)
        val newVault = RecordingVault(logoFor = { newBytes })
        vm.adoptOwnVault(VaultSnapshot(), newVault)
        release.countDown()
        await(oldJob)

        assertNull("der Handwechsel verwirft die alte Antwort", vm.state.value.merchantLogo)

        vm.loadMerchantLogo("rewe.de")
        await(vm.merchantLogoLoad)
        assertEquals("nur der neue Handle wird gefragt", listOf("rewe.de"), newVault.logoCalls)
        assertArrayEquals(newBytes, vm.state.value.merchantLogo?.bytes)
    }

    @Test
    fun changingTheDomainDropsTheSessionLogoCache() {
        val bytes = byteArrayOf(9)
        val vault = RecordingVault(
            logoFor = { bytes },
            domainResult = { "neu.de" },
        )
        val initial = VaultSnapshot(bookings = listOf(booking()))
        vault.snapshotAfterWrite = initial
        val vm = AppViewModel()
        vm.adoptOwnVault(initial, vault)

        vm.loadMerchantLogo("alt.de")
        await(vm.merchantLogoLoad)
        assertArrayEquals(bytes, vm.state.value.merchantLogo?.bytes)

        vm.setMerchantDomain("rewe", "neu.de")
        await(vm.lastWrite)
        assertNull("eine geänderte Domain verwirft das bisherige Logo", vm.state.value.merchantLogo)

        vm.loadMerchantLogo("alt.de")
        await(vm.merchantLogoLoad)
        assertEquals("der Cache wurde geleert, also wird neu gefragt", listOf("alt.de", "alt.de"), vault.logoCalls)
    }

    @Test
    fun withoutAnOwnVaultTheCoreIsNeverAskedForALogo() {
        val vault = RecordingVault(logoFor = { byteArrayOf(1) })
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), vault)
        vm.lock()

        vm.loadMerchantLogo("rewe.de")

        assertTrue("im Demo-/Sperrzustand bleibt die Abfrage aus", vault.logoCalls.isEmpty())
        assertNull(vm.state.value.merchantLogo)
    }
}
