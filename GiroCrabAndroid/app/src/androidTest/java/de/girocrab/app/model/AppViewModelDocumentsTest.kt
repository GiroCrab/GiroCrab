package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import java.io.File
import java.time.LocalDate
import kotlinx.coroutines.Job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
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

private data class AttachBookingCall(val bookingId: Long, val fileName: String, val bytes: ByteArray)
private data class AttachAccountCall(
    val accountId: Long,
    val title: String,
    val fileName: String,
    val bytes: ByteArray,
    val docType: String,
)
private data class AutoMatchCall(
    val fileName: String,
    val bytes: ByteArray,
    val textHint: String?,
    val accountId: Long?,
)
private data class ExportCall(
    val destDir: String,
    val docIds: List<Long>,
    val subfolder: String,
)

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
        private val failure: Exception? = null,
        private val writeFailure: Exception? = null,
        private val matchSummary: String? = null,
        private val failDeleteOnId: Long? = null,
        private val exportResult: Int = 0,
        private val exportFailure: Exception? = null,
    ) : OwnVault {
        val filterCalls = mutableListOf<DocumentFilter>()
        val markCalls = mutableListOf<Pair<List<Long>, Boolean>>()
        val markAllCalls = mutableListOf<Long?>()
        val attachBookingCalls = mutableListOf<AttachBookingCall>()
        val attachAccountCalls = mutableListOf<AttachAccountCall>()
        val linkCalls = mutableListOf<Pair<Long, Long?>>()
        val setAccountCalls = mutableListOf<Pair<Long, Long?>>()
        val deleteCalls = mutableListOf<Long>()
        val autoMatchCalls = mutableListOf<AutoMatchCall>()
        val exportCalls = mutableListOf<ExportCall>()
        @Volatile var snapshotValue: VaultSnapshot = VaultSnapshot()
        private var nextId = 100L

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
        override fun snapshot(): VaultSnapshot = snapshotValue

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

        override fun attachDocumentToBooking(bookingId: Long, fileName: String, bytes: ByteArray): Long {
            attachBookingCalls += AttachBookingCall(bookingId, fileName, bytes)
            writeFailure?.let { throw it }
            return nextId++
        }

        override fun attachDocumentToAccount(
            accountId: Long,
            title: String,
            fileName: String,
            bytes: ByteArray,
            docType: String,
        ): Long {
            attachAccountCalls += AttachAccountCall(accountId, title, fileName, bytes, docType)
            writeFailure?.let { throw it }
            return nextId++
        }

        override fun linkDocument(docId: Long, bookingId: Long?) {
            linkCalls += docId to bookingId
            writeFailure?.let { throw it }
        }

        override fun setDocumentAccount(docId: Long, accountId: Long?) {
            setAccountCalls += docId to accountId
            writeFailure?.let { throw it }
        }

        override fun deleteDocument(docId: Long) {
            deleteCalls += docId
            writeFailure?.let { throw it }
            if (docId == failDeleteOnId) throw IllegalStateException("Dokument nicht lesbar")
        }

        override fun autoMatchDocumentForAccount(
            fileName: String,
            bytes: ByteArray,
            textHint: String?,
            accountId: Long?,
        ): String? {
            autoMatchCalls += AutoMatchCall(fileName, bytes, textHint, accountId)
            writeFailure?.let { throw it }
            return            matchSummary
        }

        override fun exportDocuments(destDir: String, docIds: List<Long>, subfolder: String): Int {
            exportCalls += ExportCall(destDir, docIds, subfolder)
            exportFailure?.let { throw it }
            return exportResult
        }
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
    fun linkReceiptsHaveNoPreview() {
        val link = DocumentInfo(id = -5L, title = "Link", linkUrl = "https://example.invalid/a", sizeBytes = 0L)
        assertEquals(false, link.canPreview)
        assertEquals(true, link.isLinkReceipt)
        assertEquals(false, doc(1, "Beleg").isLinkReceipt)
        assertEquals(true, doc(1, "Beleg").canPreview)
    }

    @Test
    fun attachToBookingAndAccountPassAllArgumentsIncludingBytes() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)
        val bookingBytes = byteArrayOf(1, 2, 3, 4)
        val accountBytes = byteArrayOf(9, 8, 7)

        vm.attachDocumentToBooking(42L, "beleg.pdf", bookingBytes)
        await(vm.lastWrite)
        await(vm.documentsLoad)

        vm.attachDocumentToAccount(7L, "Kontoauszug", "auszug.pdf", accountBytes, "kontoauszug")
        await(vm.lastWrite)
        await(vm.documentsLoad)

        val bookingCall = vault.attachBookingCalls.single()
        assertEquals(42L, bookingCall.bookingId)
        assertEquals("beleg.pdf", bookingCall.fileName)
        assertArrayEquals(bookingBytes, bookingCall.bytes)
        val accountCall = vault.attachAccountCalls.single()
        assertEquals(7L, accountCall.accountId)
        assertEquals("Kontoauszug", accountCall.title)
        assertEquals("auszug.pdf", accountCall.fileName)
        assertArrayEquals(accountBytes, accountCall.bytes)
        assertEquals("kontoauszug", accountCall.docType)
        assertEquals("jeder Schreibzugriff liest neu", 2, vault.filterCalls.size)
    }

    @Test
    fun multiSelectionLinksUnlinksAssignsAccountsAndDeletesInOrder() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.linkDocuments(listOf(1L, 2L), 99L)
        await(vm.lastWrite)
        await(vm.documentsLoad)
        assertEquals(listOf(1L to 99L, 2L to 99L), vault.linkCalls)

        vm.unlinkDocuments(listOf(1L, 2L))
        await(vm.lastWrite)
        await(vm.documentsLoad)
        assertEquals(
            listOf(1L to 99L, 2L to 99L, 1L to null, 2L to null),
            vault.linkCalls,
        )

        vm.setDocumentsAccount(listOf(1L, 2L), 7L)
        await(vm.lastWrite)
        await(vm.documentsLoad)
        assertEquals(listOf(1L to 7L, 2L to 7L), vault.setAccountCalls)

        vm.setDocumentsAccount(listOf(1L), null)
        await(vm.lastWrite)
        await(vm.documentsLoad)
        assertEquals(listOf(1L to 7L, 2L to 7L, 1L to null), vault.setAccountCalls)

        vm.deleteDocuments(listOf(1L, 2L))
        await(vm.lastWrite)
        await(vm.documentsLoad)
        assertEquals(listOf(1L, 2L), vault.deleteCalls)
        assertEquals("jede Aktion liest mit demselben Filter neu", 5, vault.filterCalls.size)
    }

    @Test
    fun batchDeletionContinuesAfterOneFailureAndReportsIt() {
        val vm = AppViewModel()
        val vault = RecordingVault(docs = listOf(doc(1, "Beleg")), failDeleteOnId = 1L)
        vm.adoptOwnVault(VaultSnapshot(), vault)
        vm.loadDocuments(DocumentFilter(search = "beleg"))
        await(vm.documentsLoad)

        vm.deleteDocuments(listOf(1L, 2L))
        await(vm.lastWrite)
        await(vm.documentsLoad)

        assertEquals("auch nach dem Fehler wird das zweite Dokument versucht", listOf(1L, 2L), vault.deleteCalls)
        val state = vm.state.value
        assertNotNull("der Fehler wird gemeldet", state.error)
        assertTrue(state.error?.contains("Dokumente löschen") == true)
        assertEquals(listOf(doc(1, "Beleg")), state.documents)
    }

    @Test
    fun failedLinkKeepsTheVisibleListAndReportsTheError() {
        val vm = AppViewModel()
        val docs = listOf(doc(1, "Beleg"))
        val vault = RecordingVault(docs = docs, writeFailure = IllegalStateException("Kern nicht erreichbar"))
        vm.adoptOwnVault(VaultSnapshot(), vault)
        vm.loadDocuments(DocumentFilter(accountId = 7L))
        await(vm.documentsLoad)

        vm.linkDocument(1L, 99L)
        await(vm.lastWrite)
        await(vm.documentsLoad)

        assertEquals(listOf(1L to 99L), vault.linkCalls)
        assertEquals(docs, vm.state.value.documents)
        assertNotNull(vm.state.value.error)
        assertTrue(vm.state.value.error?.contains("Dokument zuordnen") == true)
    }

    @Test
    fun importReadsStagedBytesAutoMatchesAndDeletesTheCacheFile() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val file = File.createTempFile("beleg-", ".import", context.cacheDir)
        val bytes = "%PDF-1.4\n".toByteArray()
        file.writeBytes(bytes)
        val vm = AppViewModel()
        val vault = RecordingVault(matchSummary = "REWE · −2,00 EUR")
        vm.adoptOwnVault(VaultSnapshot(), vault)
        vm.loadDocuments(DocumentFilter(accountId = 7L))
        await(vm.documentsLoad)

        vm.importDocument("beleg.pdf", file.path)
        await(vm.lastWrite)
        await(vm.documentsLoad)

        val call = vault.autoMatchCalls.single()
        assertEquals("beleg.pdf", call.fileName)
        assertArrayEquals(bytes, call.bytes)
        assertNull(call.textHint)
        assertEquals("das Filterkonto ist der Konto-Vorschlag", 7L, call.accountId)
        assertFalse("der Zwischenspeicher ist aufgeräumt", file.exists())
        assertEquals("Beleg zugeordnet: REWE · −2,00 EUR", vm.state.value.notice)
        assertEquals(2, vault.filterCalls.size)
    }

    @Test
    fun importWithoutMatchStoresInPostboxWithAHint() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val file = File.createTempFile("beleg-", ".import", context.cacheDir)
        file.writeBytes(byteArrayOf(1, 2, 3))
        val vm = AppViewModel()
        val vault = RecordingVault(matchSummary = null)
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.importDocument("unbekannt.pdf", file.path)
        await(vm.lastWrite)
        await(vm.documentsLoad)

        assertNull(vault.autoMatchCalls.single().accountId)
        assertEquals("Kein passender Umsatz gefunden – in „Belege & Postbox“ abgelegt", vm.state.value.notice)
        assertFalse(file.exists())
    }

    @Test
    fun exportPassesTheChosenIdsAndAccountSubfolderAndReportsTheCount() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val vm = AppViewModel()
        val vault = RecordingVault(exportResult = 2)
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.exportDocuments(context, null, listOf(4L, 5L), "Girokonto")
        await(vm.documentExportJob)

        val call = vault.exportCalls.single()
        assertTrue("der Export nutzt den Zwischenspeicher", call.destDir.endsWith("documents-export"))
        assertEquals(listOf(4L, 5L), call.docIds)
        assertEquals("Girokonto", call.subfolder)
        val state = vm.state.value
        assertEquals("2 Belege exportiert.", state.documentsExportMessage)
        assertFalse(state.documentsExporting)
        assertNull(state.error)
        assertFalse("der Zwischenspeicher ist aufgeräumt", File(call.destDir).exists())
    }

    @Test
    fun exportWithoutSelectionWritesNothing() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val vm = AppViewModel()
        val vault = RecordingVault(exportResult = 3)
        vm.adoptOwnVault(VaultSnapshot(), vault)

        val job = vm.exportDocuments(context, null, emptyList(), "Girokonto")

        assertNull("ohne Auswahl startet kein Auftrag", job)
        assertTrue("der Kern wird nicht gefragt", vault.exportCalls.isEmpty())
        assertEquals("Keine Belege zum Exportieren.", vm.state.value.documentsExportMessage)
        assertFalse(vm.state.value.documentsExporting)
        assertNull(vm.state.value.error)
    }

    @Test
    fun aFailedExportShowsTheErrorInsteadOfASuccessMessage() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val vm = AppViewModel()
        val vault = RecordingVault(exportFailure = IllegalStateException("Ziel nicht beschreibbar"))
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.exportDocuments(context, null, listOf(1L), null)
        await(vm.documentExportJob)

        val state = vm.state.value
        assertNull("kein stiller Erfolg", state.documentsExportMessage)
        assertNotNull("der Fehler wird sichtbar", state.error)
        assertTrue("die Meldung nennt den Vorgang", state.error?.contains("Belege exportieren") == true)
        assertTrue("die Kernursache steht darin", state.error?.contains("Ziel nicht beschreibbar") == true)
        assertFalse(state.documentsExporting)
    }

    @Test
    fun pendingDocumentExportRequestLivesInTheViewModelUntilConsumed() {
        val vm = AppViewModel()
        vm.beginDocumentExport(listOf(4L, 5L), "Girokonto")
        assertEquals(listOf(4L, 5L) to "Girokonto", vm.consumeDocumentExportRequest())
        assertNull("ein zweites Picker-Result darf nicht erneut exportieren", vm.consumeDocumentExportRequest())

        vm.beginDocumentExport(listOf(7L), null)
        vm.cancelDocumentExportRequest()
        assertNull(vm.consumeDocumentExportRequest())
    }

    @Test
    fun showDemoClearsTheOwnVaultDocumentStateAndBadge() {
        val core = object : CoreBridge {
            override val nativeAvailable: Boolean get() = false
            override fun openOwnVault(path: String, key: ByteArray): OwnVault? = null
            override fun demoSnapshot(): VaultSnapshot = VaultSnapshot()
        }
        val vm = AppViewModel(core = core)
        val vault = RecordingVault(
            docs = listOf(doc(1, "Beleg")),
            unseen = 4,
            accountIds = listOf(7L),
            connectionIds = listOf(7L),
        )
        vm.adoptOwnVault(VaultSnapshot(), vault)
        vm.loadDocuments(DocumentFilter())
        await(vm.documentsLoad)
        assertEquals(4, vm.state.value.unseenDocuments)

        vm.showDemo()
        val deadline = System.currentTimeMillis() + 5_000
        while (vm.state.value.vaultState != VaultState.Demo && System.currentTimeMillis() < deadline) {
            Thread.sleep(20)
        }
        val state = vm.state.value
        assertEquals(VaultState.Demo, state.vaultState)
        assertTrue("die eigenen Dokumente verschwinden aus der Demo", state.documents.isEmpty())
        assertNull(state.documentsFilter)
        assertEquals("das eigene Ungelesen-Abzeichen darf nicht in der Demo stehen", 0, state.unseenDocuments)
        assertFalse(state.documentsLoading)
        assertNull(state.documentsError)
        assertTrue(state.documentAccountIds.isEmpty())
        assertTrue(state.documentConnectionAccountIds.isEmpty())
    }

    @Test
    fun partialBatchFailureRefreshesTheBookingSnapshotAndKeepsTheError() {
        val vm = AppViewModel()
        val vault = RecordingVault(docs = listOf(doc(1, "Beleg")), failDeleteOnId = 1L)
        vault.snapshotValue = VaultSnapshot(
            bookings = listOf(
                Booking(
                    id = "99",
                    accountId = "7",
                    bookingDate = LocalDate.of(2026, 12, 18),
                    amountCents = -500L,
                    counterparty = "REWE",
                    purpose = "Einkauf",
                    documentCount = 1,
                ),
            ),
        )
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.deleteDocuments(listOf(1L, 2L))
        await(vm.lastWrite)
        await(vm.documentsLoad)

        assertEquals("der Snapshot wird trotz des Batch-Fehlers neu gelesen", 1, vm.state.value.data.bookings.size)
        assertEquals(1, vm.state.value.data.bookings.single().documentCount)
        assertTrue(vm.state.value.error?.contains("Dokumente löschen") == true)
    }
}
