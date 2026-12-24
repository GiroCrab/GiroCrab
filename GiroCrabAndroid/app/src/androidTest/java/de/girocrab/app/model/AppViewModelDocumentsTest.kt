package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import java.time.LocalDate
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
 * 4.1a: Die Dokumentliste läuft über den Kern (`list_all_documents`) und nur über den eigenen
 * Handle. [RecordingVault] hält die Filterargumente und die Gelesen-Schreibwege fest.
 */
@RunWith(AndroidJUnit4::class)
class AppViewModelDocumentsTest {

    private class RecordingVault(
        private val docs: List<DocumentInfo> = emptyList(),
        private val unseen: Int = 0,
        private val accountIds: List<Long> = emptyList(),
        private val connectionIds: List<Long> = emptyList(),
        var failure: Exception? = null,
    ) : OwnVault {
        val filterCalls = mutableListOf<DocumentFilter>()
        val markCalls = mutableListOf<Pair<List<Long>, Boolean>>()
        val markAllCalls = mutableListOf<Long?>()
        private var stored = VaultSnapshot()

        override val accountCount: Int get() = 0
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

        override fun listAllDocuments(filter: DocumentFilter): List<DocumentInfo> {
            filterCalls += filter
            failure?.let { throw it }
            return docs
        }

        override fun getDocumentBytes(docId: Long): ByteArray = ByteArray(0)

        override fun markDocumentsSeen(docIds: List<Long>, seen: Boolean): Int {
            markCalls += docIds to seen
            failure?.let { throw it }
            return docIds.size
        }

        override fun markAllDocumentsSeen(accountId: Long?): Int {
            markAllCalls += accountId
            failure?.let { throw it }
            return docs.count { !it.seen }
        }

        override fun unseenDocumentCount(): Int {
            failure?.let { throw it }
            return unseen
        }

        override fun documentAccountIds(): List<Long> = accountIds
        override fun documentConnectionAccountIds(connectionId: Long): List<Long> = connectionIds
    }

    private fun doc(id: Long, title: String, seen: Boolean = false) = DocumentInfo(
        id = id,
        title = title,
        fileName = "$title.pdf",
        mimeType = "application/pdf",
        sizeBytes = 128L,
        docType = "beleg",
        docDate = "2026-12-18",
        seen = seen,
    )

    private fun await(job: Job?, timeoutMs: Long = 5_000) = runBlocking {
        withTimeout(timeoutMs) {
            val target = job ?: throw AssertionError("no job was started")
            target.join()
        }
    }

    @Test
    fun loadDocumentsPassesTheFilterToTheCoreAndPublishesTheCounts() {
        val vm = AppViewModel()
        val docs = listOf(doc(1, "Kassenbeleg"), doc(2, "Kontoauszug"))
        val vault = RecordingVault(
            docs = docs,
            unseen = 4,
            accountIds = listOf(7L, 8L),
            connectionIds = listOf(7L),
        )
        vm.adoptOwnVault(VaultSnapshot(), vault)
        val filter = DocumentFilter(
            accountId = 7L,
            docType = "beleg",
            search = "rewe",
            unlinkedOnly = true,
            connectionId = 3L,
        )

        vm.loadDocuments(filter)
        await(vm.documentsLoad)

        assertEquals(listOf(filter), vault.filterCalls)
        val state = vm.state.value
        assertEquals(docs, state.documents)
        assertEquals(4, state.unseenDocuments)
        assertEquals(listOf(7L, 8L), state.documentAccountIds)
        assertEquals(listOf(7L), state.documentConnectionAccountIds)
        assertEquals(3L, state.documentConnectionAccountIdsFor)
        assertTrue("der erfolgreiche Lauf hat eine Generation", state.documentsLoadedGen > 0L)
        assertNull(state.documentsError)
        assertEquals(false, state.documentsLoading)
    }

    @Test
    fun markSeenWritesThroughTheCoreAndReloadsWithTheSameFilter() {
        val vm = AppViewModel()
        val vault = RecordingVault(docs = listOf(doc(11, "Beleg"), doc(12, "Rechnung")), unseen = 2)
        vm.adoptOwnVault(VaultSnapshot(), vault)
        val filter = DocumentFilter(search = "beleg", unlinkedOnly = false)
        vm.loadDocuments(filter)
        await(vm.documentsLoad)

        vm.markDocumentsSeen(listOf(11L, 12L), true)
        await(vm.lastWrite)
        await(vm.documentsLoad)

        assertEquals(listOf(listOf(11L, 12L) to true), vault.markCalls)
        assertEquals("der Reload nutzt denselben Filter", listOf(filter, filter), vault.filterCalls)
    }

    @Test
    fun markAllSeenPassesNoAccountAndReloads() {
        val vm = AppViewModel()
        val vault = RecordingVault(docs = listOf(doc(1, "Beleg", seen = true)), unseen = 1)
        vm.adoptOwnVault(VaultSnapshot(), vault)
        vm.loadDocuments(DocumentFilter(unlinkedOnly = true))
        await(vm.documentsLoad)

        vm.markAllDocumentsSeen()
        await(vm.lastWrite)
        await(vm.documentsLoad)

        assertEquals(listOf<Long?>(null), vault.markAllCalls)
        assertEquals(2, vault.filterCalls.size)
        assertTrue(vault.filterCalls.all { it.unlinkedOnly })
    }

    @Test
    fun withoutAnOwnVaultTheCoreIsNeverAsked() {
        val vm = AppViewModel()
        val vault = RecordingVault(docs = listOf(doc(1, "Beleg")), unseen = 1)
        vm.adoptOwnVault(VaultSnapshot(), vault)
        vm.lock()

        vm.loadDocuments(DocumentFilter(search = "x"))

        assertTrue("im Demo-Modus bleibt die Abfrage aus", vault.filterCalls.isEmpty())
        assertTrue(vm.state.value.documents.isEmpty())
        assertEquals(0, vm.state.value.unseenDocuments)
    }

    @Test
    fun aCoreFailureIsShownInsteadOfAnEmptyList() {
        val vm = AppViewModel()
        val vault = RecordingVault(failure = IllegalStateException("Kern nicht erreichbar"))
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.loadDocuments()
        await(vm.documentsLoad)

        val state = vm.state.value
        assertTrue("keine stillen Nulldaten", state.documents.isEmpty())
        assertNotNull("der Fehler wird sichtbar gemeldet", state.documentsError)
        assertTrue(
            "die Meldung nennt den Vorgang",
            state.documentsError?.contains("Dokumente") == true,
        )
        assertEquals(false, state.documentsLoading)
    }

    @Test
    fun aFailedLoadDoesNotAdvanceTheSuccessfulConnectionProof() {
        val vm = AppViewModel()
        val vault = RecordingVault(
            docs = listOf(doc(1, "Beleg")),
            accountIds = listOf(7L),
            connectionIds = listOf(7L),
        )
        vm.adoptOwnVault(VaultSnapshot(), vault)
        vm.loadDocuments(DocumentFilter(connectionId = 3L))
        await(vm.documentsLoad)
        val loaded = vm.state.value

        vault.failure = IllegalStateException("Kern nicht erreichbar")
        vm.loadDocuments(DocumentFilter(connectionId = 4L))
        await(vm.documentsLoad)
        val failed = vm.state.value

        assertEquals(3L, failed.documentConnectionAccountIdsFor)
        assertEquals(loaded.documentsLoadedGen, failed.documentsLoadedGen)
        assertEquals(listOf(7L), failed.documentConnectionAccountIds)
        assertNotNull("der Fehler wird sichtbar gemeldet", failed.documentsError)
        assertEquals(false, failed.documentsLoading)
    }

    @Test
    fun linkReceiptsHaveNoPreview() {
        val link = DocumentInfo(id = -5L, title = "Link", linkUrl = "https://example.invalid/a", sizeBytes = 0L)
        assertEquals(false, link.canPreview)
        assertEquals(true, link.isLinkReceipt)
        assertEquals(false, doc(1, "Beleg").isLinkReceipt)
        assertEquals(true, doc(1, "Beleg").canPreview)
    }
}
