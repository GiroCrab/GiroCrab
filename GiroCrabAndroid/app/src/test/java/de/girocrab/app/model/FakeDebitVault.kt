package de.girocrab.app.model

import de.girocrab.app.security.BatchTransferRequest
import de.girocrab.app.security.ChallengeKind
import de.girocrab.app.security.CollectionItem
import de.girocrab.app.security.DebitFile
import de.girocrab.app.security.DirectDebitRequest
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.TransferCancel
import de.girocrab.app.security.TransferChallenge
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import de.girocrab.app.security.TransferStep
import uniffi.girocrab_core.Booking as CoreBooking
import uniffi.girocrab_core.BookingDirection as CoreBookingDirection
import uniffi.girocrab_core.Category as CoreCategory
import uniffi.girocrab_core.KnownRecipient as CoreKnownRecipient
import uniffi.girocrab_core.PeriodCashflow as CorePeriodCashflow
import uniffi.girocrab_core.PeriodGranularity as CorePeriodGranularity
import uniffi.girocrab_core.Rule as CoreRule

/**
 * Synthetic OwnVault for JVM tests of the collection flow (#4080). Only the payment and snapshot
 * paths are implemented; the rest fails loudly so an unexpected call cannot pass silently.
 */
internal open class FakeDebitVault(
    var current: VaultSnapshot,
    var buildResult: List<DebitFile> = emptyList(),
    private val startStep: (Int) -> TransferStep = {
        TransferStep.NeedsChallenge(
            TransferChallenge(ChallengeKind.PUSH, "Freigabe", "Bitte in der App freigeben", "pushTAN", null, null, 0, 1),
        )
    },
    private val pollStep: (Int) -> TransferStep = {
        TransferStep.StillWaiting(
            TransferChallenge(ChallengeKind.PUSH, "Freigabe", "Bitte in der App freigeben", "pushTAN", null, null, 0, 1),
        )
    },
    var cancelOutcome: TransferCancel? = TransferCancel.Cancelled,
    var cancelError: Exception? = null,
    var awaitsOrderApproval: Boolean = true,
    var snapshotError: Exception? = null,
) : OwnVault {

    val debitBegins = mutableListOf<DirectDebitRequest>()
    val buildCalls = mutableListOf<Pair<Long, String>>()
    val marked = mutableListOf<Pair<List<Long>, String>>()
    var reloads = 0
    var closes = 0
    var cancels = 0
    var lastRun: ScriptedRun? = null

    override fun buildCollectionFiles(
        accountId: Long,
        items: List<CollectionItem>,
        collectionDate: String,
    ): List<DebitFile> {
        buildCalls += accountId to collectionDate
        return buildResult
    }

    override fun beginDirectDebit(request: DirectDebitRequest, secret: String, demo: Boolean): TransferRun =
        ScriptedRun(debitBegins.size).also {
            debitBegins += request
            lastRun = it
        }

    override fun markCollected(mandateIds: List<Long>, dueDate: String) {
        marked += mandateIds to dueDate
    }

    override fun creditorId(accountId: Long): String = "DE98ZZZ09999999999"

    override fun snapshot(): VaultSnapshot {
        reloads++
        snapshotError?.let { throw it }
        return current
    }

    inner class ScriptedRun(private val fileIndex: Int) : TransferRun {
        private var started = false

        override fun awaitsOrderApproval(): Boolean = awaitsOrderApproval
        override suspend fun start(): TransferStep {
            started = true
            return startStep(fileIndex)
        }
        override suspend fun submitCode(code: String): TransferStep = pollStep(fileIndex)
        override suspend fun poll(): TransferStep = pollStep(fileIndex)
        override suspend fun confirmPayee(): TransferStep = pollStep(fileIndex)
        override suspend fun cancel(): TransferCancel {
            cancels++
            cancelError?.let { throw it }
            return cancelOutcome ?: TransferCancel.Cancelled
        }
        override fun close() {
            closes++
        }
    }

    private fun unused(what: String): Nothing =
        throw UnsupportedOperationException("$what wird im Lastschrift-Test nicht gebraucht")

    override fun listVaults(): List<de.girocrab.app.security.ManagedVault> = emptyList()
    override fun createVault(name: String): de.girocrab.app.security.ManagedVault = unused("createVault")
    override fun deleteVault(id: String): Unit = unused("deleteVault")
    override val accountCount: Int get() = 1
    override val accountNames: List<String> get() = listOf("Girokonto")
    override fun writeBackup(destPath: String, password: String): Unit = unused("writeBackup")
    override fun restoreBackup(backupPath: String, password: String): Unit = unused("restoreBackup")
    override fun createOfflineAccount(name: String, kind: String, currency: String, openingCents: Long): Long =
        unused("createOfflineAccount")
    override fun checkpoint() = Unit
    override fun saveRule(rule: CoreRule): Long = unused("saveRule")
    override fun deleteRule(ruleId: Long): Unit = unused("deleteRule")
    override fun applyRules(onlyUncategorized: Boolean): Int = unused("applyRules")
    override fun applyRule(ruleId: Long, onlyUncategorized: Boolean): Int = unused("applyRule")
    override fun previewRule(rule: CoreRule, limit: Int): List<CoreBooking> = unused("previewRule")
    override fun knownRecipients(): List<CoreKnownRecipient> = emptyList()
    override fun seedDemoData(): Int = unused("seedDemoData")
    override fun setTransactionCategory(bookingId: Long, categoryId: Long?): Unit = unused("setTransactionCategory")
    override fun updateTransactionNote(bookingId: Long, note: String): Unit = unused("updateTransactionNote")
    override fun setTransactionChecked(bookingId: Long, checked: Boolean): Unit = unused("setTransactionChecked")
    override fun setCheckedForIds(ids: List<Long>, checked: Boolean): Unit = unused("setCheckedForIds")
    override fun setBookingTags(bookingId: Long, tagIds: List<Long>): Unit = unused("setBookingTags")
    override fun createTag(name: String, colorHex: String): Unit = unused("createTag")
    override fun deleteTag(tagId: Long): Unit = unused("deleteTag")
    override fun createCategory(name: String, parentId: Long?, sfSymbol: String, colorHex: String): Long =
        unused("createCategory")
    override fun deleteCategory(categoryId: Long): Unit = unused("deleteCategory")
    override fun setTransactionSplits(bookingId: Long, splits: List<uniffi.girocrab_core.TransactionSplitInput>) =
        unused("setTransactionSplits")
    override fun listTransactionSplits(bookingId: Long): List<uniffi.girocrab_core.TransactionSplit> =
        unused("listTransactionSplits")
    override fun beginTransfer(request: TransferRequest, secret: String, demo: Boolean): TransferRun =
        unused("beginTransfer")
    override fun beginBatchTransfer(request: BatchTransferRequest, secret: String, demo: Boolean): TransferRun =
        unused("beginBatchTransfer")
    override fun beginSync(connectionId: Long, secret: String, demo: Boolean): SyncRun = unused("beginSync")
    override fun beginQuietSync(connectionId: Long, secret: String, demo: Boolean): SyncRun = unused("beginQuietSync")
    override fun beginAccountSync(accountId: Long, secret: String, demo: Boolean): SyncRun = unused("beginAccountSync")
    override fun listBankConnections(): List<uniffi.girocrab_core.BankConnection> = emptyList()
    val settings = mutableMapOf<String, String>()

    override fun listSettings(): List<uniffi.girocrab_core.SettingEntry> =
        settings.map { (key, value) ->
            uniffi.girocrab_core.SettingEntry(
                key = key,
                label = key,
                help = "",
                group = "test",
                groupTitle = "Test",
                value = value,
                isSecret = false,
                hasValue = value.isNotEmpty(),
            )
        }

    override fun getSetting(key: String): String? = settings[key]

    override fun setSetting(key: String, value: String) {
        if (value.isEmpty()) settings.remove(key) else settings[key] = value
    }
    override fun fintsProductIdMode(): String = ""
    override fun setFintsProductIdMode(mode: String) = Unit
    override fun fintsProductIdSource(): String = ""
    override fun cashflowByPeriod(
        granularity: CorePeriodGranularity,
        count: Int,
        accountIds: List<Long>?,
        respectInTotal: Boolean,
    ): List<CorePeriodCashflow> = emptyList()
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
    ): List<CoreCategory> = emptyList()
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
    ): Long = 0L
    override fun setCategoryBudget(categoryId: Long, budgetCents: Long?) = Unit
    override fun listCategoryBudgetProgress(year: Int, month: Int): List<CoreCategoryBudgetProgress> = emptyList()
    override fun bookingKpiShares(ids: List<Long>): List<CoreKpiShare> = emptyList()
    override fun close() = Unit
}
