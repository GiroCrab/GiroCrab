package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.security.ChallengeKind
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.StandingOrderRequest
import de.girocrab.app.security.SyncChallenge
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.SyncStep
import de.girocrab.app.security.SyncSummary
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import de.girocrab.app.security.TransferTemplate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.girocrab_core.BookingDirection as CoreBookingDirection
import uniffi.girocrab_core.Category as CoreCategory
import uniffi.girocrab_core.CoreException
import uniffi.girocrab_core.PeriodCashflow as CorePeriodCashflow
import uniffi.girocrab_core.PeriodGranularity as CorePeriodGranularity

/**
 * Ein Netzfehler beim Warten auf die Freigabe beendet den Abruf nicht: der Kern beantwortet nur
 * eine Frage, der Weg zur Bank kann im Funkloch kurz weg sein. Der Lauf fragt im nächsten Takt
 * weiter, zeigt das an ([AppUiState.syncRetrying]) und endet erst mit der Frist der Bank.
 */
@RunWith(AndroidJUnit4::class)
class AppViewModelSyncRetryTest {

    /**
     * Scripted steps in the order the ViewModel calls them (`start`, then `poll`). A [Throwable]
     * entry is thrown from the call instead of returning a step.
     */
    private class ScriptedRun(
        private val steps: List<Any>,
        private val onPoll: (Int) -> Unit = {},
        private val fetching: Boolean = false,
    ) : SyncRun {
        private var index = 0
        private var polls = 0

        override fun isFetching(): Boolean = fetching

        override suspend fun start(): SyncStep = next()
        override suspend fun submitCode(code: String): SyncStep = next()

        override suspend fun poll(): SyncStep {
            polls++
            onPoll(polls)
            return next()
        }

        override suspend fun skip(): SyncStep = next()
        override suspend fun cancel() {}
        override fun close() {}

        private fun next(): SyncStep = when (val step = steps[index++]) {
            is Throwable -> throw step
            else -> step as SyncStep
        }
    }

    private fun challenge(expiresSeconds: Int? = 300) = SyncChallenge(
        kind = ChallengeKind.PUSH,
        title = "Bitte in der Banking-App freigeben",
        message = "Die Bank wartet auf die Freigabe.",
        methodName = "pushTAN",
        redirectUrl = null,
        image = null,
        expiresInSeconds = expiresSeconds,
        pollIntervalSeconds = 1,
    )

    private fun awaitSync(vm: AppViewModel, timeoutMs: Long = 20_000) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            val s = vm.state.value
            if (!s.syncBusy && (s.syncNotice != null || s.error != null)) return
            Thread.sleep(20)
        }
        throw AssertionError("Abruf endete nicht innerhalb von $timeoutMs ms")
    }

    @Test
    fun aNetworkErrorWhilePollingKeepsTheApprovalAlive() {
        val vm = AppViewModel()
        val retryingSeen = mutableListOf<Boolean>()
        val run = ScriptedRun(
            steps = listOf(
                SyncStep.NeedsChallenge(challenge()),
                CoreException.Network("error sending request: tcp connect error: deadline has elapsed"),
                SyncStep.StillWaiting(challenge()),
                SyncStep.Finished(SyncSummary(transactionsImported = 3)),
            ),
            onPoll = { retryingSeen += vm.state.value.syncRetrying },
        )
        vm.adoptOwnVault(VaultSnapshot(), SyncVault(run))

        vm.startSync(1, "1234")
        awaitSync(vm)

        assertNull("ein Netzfehler im Poll darf keine Fehlermeldung setzen: ${vm.state.value.error}", vm.state.value.error)
        assertEquals("3 neue Buchungen", vm.state.value.syncNotice)
        assertEquals(
            "zwischen Fehler und nächstem Poll ist der Retry sichtbar, danach nicht mehr",
            listOf(false, true, false),
            retryingSeen,
        )
        assertEquals(false, vm.state.value.syncRetrying)
    }

    @Test
    fun anExpiredApprovalAfterNetworkErrorsEndsWithTheKnownMessage() {
        val vm = AppViewModel()
        val run = ScriptedRun(
            steps = listOf(
                SyncStep.NeedsChallenge(challenge(expiresSeconds = 0)),
                CoreException.Network("tcp connect error: deadline has elapsed"),
            ),
        )
        vm.adoptOwnVault(VaultSnapshot(), SyncVault(run))

        vm.startSync(1, "1234")
        awaitSync(vm)

        val error = vm.state.value.error
        assertNotNull("nach Ablauf der Frist endet der Lauf mit einer Meldung", error)
        assertEquals(
            "unerwartete Meldung: $error",
            true,
            error!!.contains("Die Freigabe ist abgelaufen"),
        )
        assertEquals("kein Retry-Zustand nach dem Abbruch", false, vm.state.value.syncRetrying)
    }

    /**
     * Der Kern hält die Sitzung nur beim Warten auf die Freigabe offen. Scheitert der Abruf
     * selbst am Netz, ist sie zu: der Lauf endet mit dem Netzfehler, statt auf einer
     * geschlossenen Sitzung weiterzupollen (#3308 Review).
     */
    @Test
    fun aNetworkErrorDuringTheFetchEndsTheRunInsteadOfRetryingAClosedSession() {
        val vm = AppViewModel()
        val polls = mutableListOf<Int>()
        val run = ScriptedRun(
            steps = listOf(
                SyncStep.StillWaiting(challenge()),
                CoreException.Network("error sending request: tcp connect error: deadline has elapsed"),
            ),
            onPoll = { polls += it },
            fetching = true,
        )
        vm.adoptOwnVault(VaultSnapshot(), SyncVault(run))

        vm.startSync(1, "1234")
        awaitSync(vm)

        val error = vm.state.value.error
        assertNotNull("ein Netzfehler im Abruf beendet den Lauf", error)
        assertEquals(
            "unerwartete Meldung: $error",
            true,
            error!!.contains("deadline has elapsed"),
        )
        assertEquals("kein zweiter Poll auf einer geschlossenen Sitzung", 1, polls.size)
        assertEquals("kein Retry-Zustand nach dem Abbruch", false, vm.state.value.syncRetrying)
    }

    @Test
    fun aNonNetworkErrorStillEndsTheRun() {
        val vm = AppViewModel()
        val run = ScriptedRun(
            steps = listOf(
                SyncStep.NeedsChallenge(challenge()),
                CoreException.Authentication("PIN falsch"),
            ),
        )
        vm.adoptOwnVault(VaultSnapshot(), SyncVault(run))

        vm.startSync(1, "1234")
        awaitSync(vm)

        val error = vm.state.value.error
        assertNotNull("ein Anmeldefehler ist kein Netzfehler und beendet den Lauf", error)
        assertEquals("unerwartete Meldung: $error", true, error!!.contains("PIN falsch"))
        assertNull(vm.state.value.syncNotice)
    }

    private class SyncVault(private val run: SyncRun) : OwnVault {

        override fun listVaults(): List<de.girocrab.app.security.ManagedVault> = emptyList()
        override fun createVault(name: String): de.girocrab.app.security.ManagedVault =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")
        override fun deleteVault(id: String): Unit =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")

        override val accountCount: Int get() = 0
        override val accountNames: List<String> get() = emptyList()
        override fun writeBackup(destPath: String, password: String) = Unit

        override fun restoreBackup(backupPath: String, password: String) = Unit
        override fun createOfflineAccount(name: String, kind: String, currency: String, openingCents: Long): Long = 0L
        override fun snapshot(): VaultSnapshot = VaultSnapshot()

        override fun setTransactionSplits(
            bookingId: Long,
            splits: List<uniffi.girocrab_core.TransactionSplitInput>,
        ): Unit = throw UnsupportedOperationException("Splits laufen hier nicht über den Kern")

        override fun listTransactionSplits(bookingId: Long): List<uniffi.girocrab_core.TransactionSplit> =
            throw UnsupportedOperationException("Splits laufen hier nicht über den Kern")
        // Bankzugänge führt der Kern; hier ist die Liste leer, damit das Öffnen keinen Fehler setzt.
        override fun listBankConnections(): List<uniffi.girocrab_core.BankConnection> = emptyList()
        // Einstellungen haben ihren eigenen Test (`AppViewModelWriteTest`); hier ist der Katalog
        // leer, damit das Lesen beim Öffnen des Tresors keinen Fehler setzt.
        override fun listSettings(): List<uniffi.girocrab_core.SettingEntry> = emptyList()
        override fun getSetting(key: String): String? = null
        override fun setSetting(key: String, value: String) = Unit
        override fun fintsProductIdMode(): String = ""
        override fun setFintsProductIdMode(mode: String) = Unit
        override fun fintsProductIdSource(): String = ""

        override fun beginTransfer(request: TransferRequest, secret: String, demo: Boolean): TransferRun =
            throw UnsupportedOperationException("Überweisungen laufen hier nicht über den Kern")

        override fun listTransferTemplates(): List<TransferTemplate> = emptyList()
        override fun saveTransferTemplate(template: TransferTemplate): Long =
            throw UnsupportedOperationException("Vorlagen laufen hier nicht über den Kern")
        override fun deleteTransferTemplate(id: Long) =
            throw UnsupportedOperationException("Vorlagen laufen hier nicht über den Kern")
        override fun beginStandingOrder(request: StandingOrderRequest, secret: String, demo: Boolean): TransferRun =
            throw UnsupportedOperationException("Daueraufträge laufen hier nicht über den Kern")

        override fun beginSync(connectionId: Long, secret: String, demo: Boolean): SyncRun = run
        override fun beginQuietSync(connectionId: Long, secret: String, demo: Boolean): SyncRun = run

        override fun beginAccountSync(accountId: Long, secret: String, demo: Boolean): SyncRun = run

        override fun checkpoint() = Unit
        override fun close() = Unit

        // Rules are not part of these tests; a fake that silently "saved" one would make a broken
        // wiring look fine, so every rule call fails loudly here.
        override fun saveRule(rule: uniffi.girocrab_core.Rule): Long = notWired("saveRule")
        override fun deleteRule(ruleId: Long) = notWired("deleteRule")
        override fun applyRules(onlyUncategorized: Boolean): Int = notWired("applyRules")
        override fun applyRule(ruleId: Long, onlyUncategorized: Boolean): Int = notWired("applyRule")
        override fun previewRule(rule: uniffi.girocrab_core.Rule, limit: Int): List<uniffi.girocrab_core.Booking> =
            notWired("previewRule")

        // #2401: kein Empfänger in diesem Test - ein Wurf landete als Fehlermeldung im Zustand.
        override fun knownRecipients(): List<uniffi.girocrab_core.KnownRecipient> = emptyList()

        override fun setMerchantDomain(merchantKey: String, domain: String?): String? =
            notWired("setMerchantDomain")
        override suspend fun fetchLogo(domain: String): ByteArray? = null

        // #1430: this file is about the handle's lifetime, not about writing; the write calls are
        // covered by AppViewModelWriteTest and NativeVaultWriteTest. A fake that silently accepted
        // them would hide a missed re-wiring here.
        override fun seedDemoData(): Int = notWired("seedDemoData")
        override fun setTransactionCategory(bookingId: Long, categoryId: Long?) = notWired("setTransactionCategory")
        override fun updateTransactionNote(bookingId: Long, note: String) = notWired("updateTransactionNote")
        override fun setTransactionChecked(bookingId: Long, checked: Boolean) = notWired("setTransactionChecked")
        override fun updateTransactionText(bookingId: Long, counterparty: String, purpose: String) =
            notWired("updateTransactionText")
        override fun setCheckedForIds(ids: List<Long>, checked: Boolean) = notWired("setCheckedForIds")
        override fun setCheckedForFilter(
            filter: uniffi.girocrab_core.BookingFilter,
            checked: Boolean,
        ): List<Long> = notWired("setCheckedForFilter")
        override fun setBookingTags(bookingId: Long, tagIds: List<Long>) = notWired("setBookingTags")
        override fun createTag(name: String, colorHex: String) = notWired("createTag")
        override fun deleteTag(tagId: Long) = notWired("deleteTag")
        override fun createCategory(name: String, parentId: Long?, sfSymbol: String, colorHex: String): Long =
            notWired("createCategory")
        override fun deleteCategory(categoryId: Long) = notWired("deleteCategory")

        // 3.4 (#3148): die Auswertung hat ihren eigenen Test (`AppViewModelWriteTest`).
        override fun cashflowByPeriod(
            granularity: CorePeriodGranularity,
            count: Int,
            accountIds: List<Long>?,
            respectInTotal: Boolean,
        ): List<CorePeriodCashflow> = notWired("cashflowByPeriod")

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
        ): List<CoreCategory> = notWired("listCategoriesFilteredAmount")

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
        ): Long = notWired("uncategorizedFilteredAmount")

        override fun setCategoryBudget(categoryId: Long, budgetCents: Long?) = notWired("setCategoryBudget")

        // 3.4 (#3148): Budgetfortschritt und KPI-Shares haben ihren Test in AppViewModelWriteTest.
        override fun listCategoryBudgetProgress(
            year: Int,
            month: Int,
        ): List<de.girocrab.app.model.CoreCategoryBudgetProgress> = emptyList()

        override fun bookingKpiShares(ids: List<Long>): List<de.girocrab.app.model.CoreKpiShare> = emptyList()

        override fun markBookingRecurring(
            bookingId: Long,
            interval: RecurrenceInterval,
            customDates: List<String>,
        ) = notWired("markBookingRecurring")

        private fun notWired(member: String): Nothing = throw UnsupportedOperationException(member)
    }

}
