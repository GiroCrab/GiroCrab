package de.girocrab.app.model

import android.net.Uri
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.girocrab.app.security.CoreMergeStats
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import java.io.File
import java.util.Base64
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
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
import uniffi.girocrab_core.CoreException
import uniffi.girocrab_core.KnownRecipient as CoreKnownRecipient
import uniffi.girocrab_core.PeriodCashflow as CorePeriodCashflow
import uniffi.girocrab_core.PeriodGranularity as CorePeriodGranularity
import uniffi.girocrab_core.Rule as CoreRule
import uniffi.girocrab_core.RuleSkips as CoreRuleSkips
import uniffi.girocrab_core.SettingEntry as CoreSettingEntry

/** Works whether UniFFI generated the unit variant as `object` or as a no-arg class. */
private fun wrongKeyException(): CoreException {
    val cls = Class.forName("uniffi.girocrab_core.CoreException\$WrongKey")
    val instance = runCatching { cls.getField("INSTANCE").get(null) }.getOrNull()
        ?: cls.getDeclaredConstructor().newInstance()
    return instance as CoreException
}

/** Block 4.8: Zusammenführen eines anderen Tresors über den Kern (`merge_peer_snapshot`/`merge_other_vault`). */
@RunWith(AndroidJUnit4::class)
class AppViewModelMergeTest {

    private class MergeVault(
        private val stats: CoreMergeStats = CoreMergeStats(accountsAdded = 1, bookingsAdded = 3, bookingsUpdated = 2),
        private val wrongKey: Boolean = false,
        private val peerFailure: Exception? = null,
        private val after: VaultSnapshot = VaultSnapshot(),
    ) : OwnVault {
        val peerPaths = mutableListOf<String>()
        var copiedBytes: String? = null
        var reloads = 0
        var remoteKeys = mutableListOf<List<Byte>>()
        val settings = mutableMapOf<String, String>()
        var snapshotFailure: Exception? = null

        override val accountCount: Int get() = 0
        override val accountNames: List<String> get() = emptyList()
        override fun listVaults(): List<de.girocrab.app.security.ManagedVault> = emptyList()
        override fun createVault(name: String): de.girocrab.app.security.ManagedVault =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")
        override fun deleteVault(id: String): Unit =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")
        override fun writeBackup(destPath: String, password: String) = Unit
        override fun createOfflineAccount(name: String, kind: String, currency: String, openingCents: Long) = 0L
        override fun beginTransfer(request: TransferRequest, secret: String, demo: Boolean): TransferRun = notWired()
        override fun beginSync(connectionId: Long, secret: String, demo: Boolean): SyncRun = notWired()
        override fun beginQuietSync(connectionId: Long, secret: String, demo: Boolean): SyncRun = notWired()
        override fun beginAccountSync(accountId: Long, secret: String, demo: Boolean): SyncRun = notWired()
        override fun checkpoint() = Unit
        override fun close() = Unit
        override fun setSetting(key: String, value: String) { settings[key] = value }
        override fun setFintsProductIdMode(mode: String) = Unit
        override fun getSetting(key: String): String? = settings[key]
        override fun fintsProductIdMode(): String = ""
        override fun fintsProductIdSource(): String = ""
        override fun listSettings(): List<CoreSettingEntry> = emptyList()
        override fun listBankConnections(): List<uniffi.girocrab_core.BankConnection> = emptyList()
        override fun seedDemoData(): Int = 0
        override fun snapshot(): VaultSnapshot {
            reloads++
            snapshotFailure?.let { throw it }
            return after
        }

        override fun mergePeerSnapshot(otherPath: String): CoreMergeStats {
            peerPaths += otherPath
            copiedBytes = File(otherPath).readText()
            peerFailure?.let { throw it }
            if (wrongKey) throw wrongKeyException()
            return stats
        }

        override fun mergeOtherVault(otherPath: String, key: ByteArray): CoreMergeStats {
            remoteKeys += key.map { it }
            copiedBytes = File(otherPath).readText()
            return stats
        }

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
        override fun listTransactionSplits(bookingId: Long): List<uniffi.girocrab_core.TransactionSplit> = notWired()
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
        override fun listCategoryBudgetProgress(year: Int, month: Int): List<CoreCategoryBudgetProgress> = emptyList()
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

        override fun merchantHistory(merchantKey: String, accountId: Long): MerchantHistory = MerchantHistory()
    }

    private fun stageAndConfirm(source: String): Pair<AppViewModel, MergeVault> {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val file = File.createTempFile("test-merge-", ".girocrab", app.cacheDir)
        file.writeText(source)
        val vault = MergeVault(
            after = VaultSnapshot(
                accounts = listOf(
                    Account("9", "g", "Bank", "Neu", null, AccountKind.Giro, 0),
                ),
            ),
        )
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking {
            withContext(Dispatchers.Main) {
                assertTrue("Dateiauswahl muss angebunden sein", vm.prepareMerge())
                checkNotNull(vm.stageMergeDocument(Uri.fromFile(file), app))
            }.join()
            assertEquals("die Datei steht zur Bestätigung bereit", file.name, vm.merge.value.fileName)
            withContext(Dispatchers.Main) { vm.confirmMerge() }
            vm.mergeJob?.join()
        }
        file.delete()
        return vm to vault
    }

    @Test
    fun mergePeerCopiesTheChosenFileAndShowsTheStats() {
        val (vm, vault) = stageAndConfirm("anderer-tresor")

        assertEquals("Zwischenkopie trägt den Inhalt der Auswahl", "anderer-tresor", vault.copiedBytes)
        assertEquals(1, vault.peerPaths.size)
        assertTrue("die Datei wurde im privaten Cache statt an der SAF-Quelle übergeben", vault.peerPaths.single().contains("girocrab-merge-"))
        val state = vm.merge.value
        assertNull("kein Fehler", state.error)
        assertFalse(state.keyNeeded)
        assertTrue("Statistik muss Konten und Buchungen nennen: ${state.result}", state.result!!.contains("1 Konto ergänzt"))
        assertTrue(state.result!!.contains("3 Buchungen ergänzt"))
        assertTrue(state.result!!.contains("2 Buchungen aktualisiert"))
        assertEquals("snapshot must be reloaded after merging", 1, vault.reloads)
        assertEquals("Neu", vm.state.value.data.accounts.single().name)
    }

    @Test
    fun mergeAppliesIncomingFallbackLockWhenSnapshotReloadFails() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val file = File.createTempFile("test-merge-", ".girocrab", app.cacheDir)
        file.writeText("anderer-tresor")
        val vault = MergeVault(after = VaultSnapshot())
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking {
            withTimeout(5_000) {
                while (!vm.state.value.collectionLocksLoaded) delay(10)
            }
        }
        vault.settings[AppViewModel.COLLECTION_UNCERTAIN_KEY] = "1"
        vault.snapshotFailure = IllegalStateException("Anzeige kaputt")
        runBlocking {
            withContext(Dispatchers.Main) {
                assertTrue(vm.prepareMerge())
                checkNotNull(vm.stageMergeDocument(Uri.fromFile(file), app)).join()
            }
            withContext(Dispatchers.Main) { vm.confirmMerge() }
            vm.mergeJob?.join()
        }
        file.delete()
        assertTrue(
            "the stale snapshot error stays visible: ${vm.merge.value.error}",
            vm.merge.value.error?.contains("Anzeige ließ sich nicht neu laden") == true,
        )
        runBlocking {
            withTimeout(5_000) {
                while ("1" !in vm.state.value.collectionUncertainAccountIds) delay(10)
            }
        }
        assertFalse("outdated mandates keep the collection blocked", vm.state.value.collectionLocksLoaded)
        vault.snapshotFailure = null
        runBlocking {
            withTimeout(5_000) {
                while (!vm.state.value.collectionLocksLoaded) delay(10)
            }
        }
        assertTrue(
            "the incoming fallback lock survived the failed snapshot read",
            "1" in vm.state.value.collectionUncertainAccountIds,
        )
    }

    @Test
    fun wrongKeyAsksForTheOtherVaultsKeyAndRetries() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val file = File.createTempFile("test-merge-", ".girocrab", app.cacheDir)
        file.writeText("fremder-tresor")
        val vault = MergeVault(wrongKey = true)
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking {
            withContext(Dispatchers.Main) {
                assertTrue(vm.prepareMerge())
                checkNotNull(vm.stageMergeDocument(Uri.fromFile(file), app))
            }.join()
            withContext(Dispatchers.Main) { vm.confirmMerge() }
            vm.mergeJob?.join()
        }
        val asked = vm.merge.value
        assertTrue("falscher Schlüssel muss die Eingabe anfordern", asked.keyNeeded)
        assertNull("noch kein Ergebnis", asked.result)
        assertTrue(asked.error!!.contains("Base64-Schlüssel"))

        val key = ByteArray(32) { (it + 1).toByte() }
        val b64 = Base64.getEncoder().encodeToString(key)
        runBlocking {
            withContext(Dispatchers.Main) { vm.submitMergeKey(b64) }
            vm.mergeJob?.join()
        }
        file.delete()
        val keyArg = vault.remoteKeys.single()
        assertEquals(32, keyArg.size)
        assertEquals(key.toList(), keyArg)
        assertNotNull(vm.merge.value.result)
        assertFalse(vm.merge.value.keyNeeded)
    }

    @Test
    fun wrongKeyInputIsRejectedBeforeCallingTheCore() {
        val vault = MergeVault(wrongKey = true)
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking {
            withContext(Dispatchers.Main) {
                vm.submitMergeKey("!!!")
            }
        }
        assertTrue(vault.remoteKeys.isEmpty())
        assertEquals("Der Schlüssel ist kein gültiger Base64-Text.", vm.merge.value.error)
    }

    @Test
    fun mergeFailureIsVisibleAndKeepsTheChosenFileForRetry() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val file = File.createTempFile("test-merge-", ".girocrab", app.cacheDir)
        file.writeText("kaputt")
        val vault = MergeVault(peerFailure = IllegalStateException("Tresor ist beschädigt"))
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking {
            withContext(Dispatchers.Main) {
                assertTrue(vm.prepareMerge())
                checkNotNull(vm.stageMergeDocument(Uri.fromFile(file), app))
            }.join()
            withContext(Dispatchers.Main) { vm.confirmMerge() }
            vm.mergeJob?.join()
        }
        val state = vm.merge.value
        assertFalse(state.busy)
        assertTrue("der Kernfehler muss sichtbar sein: ${state.error}", state.error!!.contains("Tresor ist beschädigt"))
        assertEquals("die Datei bleibt für einen zweiten Versuch", file.name, state.fileName)
        file.delete()
    }
}
