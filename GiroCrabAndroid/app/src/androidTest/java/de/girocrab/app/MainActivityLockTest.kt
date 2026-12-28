package de.girocrab.app

import android.content.Intent
import android.view.WindowManager
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.lifecycle.ViewModelProvider
import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.AppViewModel
import de.girocrab.app.model.Booking
import de.girocrab.app.model.VaultSnapshot
import de.girocrab.app.security.ChallengeKind
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.StandingOrderRequest
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.TransferCancel
import de.girocrab.app.security.TransferChallenge
import de.girocrab.app.security.TransferOutcome
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import de.girocrab.app.security.TransferStep
import de.girocrab.app.security.TransferTemplate
import de.girocrab.app.ui.screens.SepaTransferDraft
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.time.LocalDate
import kotlinx.coroutines.Job
import uniffi.girocrab_core.BookingDirection as CoreBookingDirection
import uniffi.girocrab_core.Category as CoreCategory
import uniffi.girocrab_core.KnownRecipient as CoreKnownRecipient
import uniffi.girocrab_core.PeriodCashflow as CorePeriodCashflow
import uniffi.girocrab_core.PeriodGranularity as CorePeriodGranularity
import uniffi.girocrab_core.Rule as CoreRule

/**
 * The lock overlay (#2886, review of PR #2993): the Scaffold stays composed under the lock, so the
 * state the screens read must survive the lock untouched and the real window must hide the app.
 */
@RunWith(AndroidJUnit4::class)
class MainActivityLockTest {

    /** The bank's TAN step is ViewModel state: the lock must not drop it, the unlock shows the sheet again. */
    @Test
    fun aPendingTanStepSurvivesTheBackgroundLock() {
        val vm = AppViewModel()
        val vault = LockVault(
            steps = listOf(
                TransferStep.NeedsChallenge(challenge(ChallengeKind.CODE)),
                TransferStep.Finished(TransferOutcome(instant = false, endToEndId = "GC1", recordError = null)),
            ),
        )
        vm.adoptOwnVault(snapshotWithAccountAndBooking(), vault)

        vm.startTransfer(draft(), pin = "1234")
        awaitJob(vm, { it.lastTransfer })

        assertNotNull("the bank asked for a code", vm.state.value.transferChallenge)

        vm.lockForBackground()
        assertTrue(vm.state.value.backgroundLocked)

        assertNotNull("the TAN step must come back after the unlock", vm.state.value.transferChallenge)
        assertFalse("waiting for the user is not busy", vm.state.value.transferBusy)
        assertEquals(0, vault.codes.size)
    }

    /** #1430: a write rejected behind the lock must still be visible on the unlocked screen. */
    @Test
    fun aWriteRejectedWhileLockedStaysVisibleAfterTheUnlock() {
        val vm = AppViewModel()
        val vault = LockVault(snapshot = snapshotWithAccountAndBooking(), categoryError = IllegalStateException("Schreibfehler im Test"))
        vm.adoptOwnVault(snapshotWithAccountAndBooking(), vault)

        vm.lockForBackground()
        assertTrue(vm.state.value.backgroundLocked)

        vm.setCategory("7", "3")
        awaitJob(vm, { it.lastWrite })

        val error = vm.state.value.error
        assertNotNull("the rejection must not be dropped silently", error)
        assertTrue("unexpected message: $error", error!!.contains("Kategorie speichern fehlgeschlagen"))
        assertTrue(error.contains("Schreibfehler im Test"))

        vm.clearBackgroundLock()
        assertFalse(vm.state.value.backgroundLocked)
        assertNotNull("the message must survive the unlock (#1430)", vm.state.value.error)
    }

    /** The content stays composed under the lock, so FLAG_SECURE has to cover the locked window. */
    @Test
    fun theLockedWindowIsFlagSecureUntilTheLockCleares() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val intent = Intent(app, MainActivity::class.java).putExtra("skip_intro", true)
        ActivityScenario.launch<MainActivity>(intent).use { scenario ->
            scenario.onActivity { activity ->
                val vm = ViewModelProvider(activity)[AppViewModel::class.java]
                // lockForBackground is a no-op without an own vault (a running import only
                // remembers the lock), so the flag test runs against a real own snapshot.
                vm.adoptOwnVault(snapshotWithAccountAndBooking())
                vm.lockForBackground()
            }
            awaitFlagSecure(scenario, expectSet = true)

            scenario.onActivity { activity ->
                ViewModelProvider(activity)[AppViewModel::class.java].clearBackgroundLock()
            }
            awaitFlagSecure(scenario, expectSet = false)
        }
    }

    private fun secureFlagSet(scenario: ActivityScenario<MainActivity>): Boolean {
        var set = false
        scenario.onActivity { activity ->
            set = activity.window.attributes.flags and WindowManager.LayoutParams.FLAG_SECURE != 0
        }
        return set
    }

    private fun awaitFlagSecure(scenario: ActivityScenario<MainActivity>, expectSet: Boolean) {
        val deadline = System.currentTimeMillis() + 5_000
        while (System.currentTimeMillis() < deadline) {
            if (secureFlagSet(scenario) == expectSet) return
            Thread.sleep(50)
        }
        throw AssertionError("FLAG_SECURE did not become ${if (expectSet) "set" else "cleared"} within 5 s")
    }

    private fun awaitJob(vm: AppViewModel, jobOf: (AppViewModel) -> Job?, timeoutMs: Long = 5_000) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (jobOf(vm)?.isCompleted != false) return
            Thread.sleep(10)
        }
        throw AssertionError("the job did not finish within $timeoutMs ms")
    }

    private fun snapshotWithAccountAndBooking() = VaultSnapshot(
        accounts = listOf(
            Account(
                id = "1",
                groupId = "g1",
                bankName = "Musterbank",
                name = "Girokonto",
                iban = "DE89370400440532013000",
                kind = AccountKind.Giro,
                balanceCents = 100_000,
            ),
        ),
        bookings = listOf(
            Booking(
                id = "7",
                accountId = "1",
                bookingDate = LocalDate.parse("2026-11-02"),
                amountCents = -1_234L,
                counterparty = "Kiosk",
                purpose = "",
                categoryId = null,
                checked = true,
                splits = emptyList(),
            ),
        ),
    )

    private fun draft() = SepaTransferDraft(
        accountId = "1",
        recipient = "Testfirma GmbH",
        iban = "DE89370400440532013000",
        amountCents = 1250,
        purpose = "Rechnung 42",
        instant = false,
        executionDate = null,
    )

    private fun challenge(kind: ChallengeKind) = TransferChallenge(
        kind = kind,
        title = "TAN eingeben",
        message = "Die Bank erwartet eine Freigabe.",
        methodName = "pushTAN",
        redirectUrl = null,
        image = null,
        expiresInSeconds = null,
        pollIntervalSeconds = 1,
    )
}

/** One fake that serves the transfer run, the write path and the reads the state setup asks for. */
private class LockVault(
    private val steps: List<TransferStep> = emptyList(),
    private val snapshot: VaultSnapshot = VaultSnapshot(),
    private val categoryError: Exception? = null,
) : OwnVault {

    val codes = mutableListOf<String>()
    private var index = 0

    override fun listVaults(): List<de.girocrab.app.security.ManagedVault> = emptyList()
    override fun createVault(name: String): de.girocrab.app.security.ManagedVault =
        throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")
    override fun deleteVault(id: String): Unit =
        throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")

    override fun beginTransfer(request: TransferRequest, secret: String, demo: Boolean): TransferRun = Run()

    override fun listTransferTemplates(): List<TransferTemplate> = emptyList()
    override fun saveTransferTemplate(template: TransferTemplate): Long =
        throw UnsupportedOperationException("Vorlagen laufen hier nicht über den Kern")
    override fun deleteTransferTemplate(id: Long) =
        throw UnsupportedOperationException("Vorlagen laufen hier nicht über den Kern")
    override fun beginStandingOrder(request: StandingOrderRequest, secret: String, demo: Boolean): TransferRun = Run()

    override fun beginSync(connectionId: Long, secret: String, demo: Boolean): SyncRun =
        throw UnsupportedOperationException("Abrufe laufen hier nicht über den Kern")
    override fun beginQuietSync(connectionId: Long, secret: String, demo: Boolean): SyncRun =
        throw UnsupportedOperationException("Stillabgleich läuft hier nicht über den Kern")
    override fun beginAccountSync(accountId: Long, secret: String, demo: Boolean): SyncRun =
        throw UnsupportedOperationException("Konto-Abruf läuft hier nicht über den Kern")

    override fun snapshot(): VaultSnapshot = snapshot
    private inner class Run : TransferRun {
        private fun next(): TransferStep =
            steps.getOrElse(index++) { throw IllegalStateException("der Test hat keinen Schritt mehr") }

        override fun awaitsOrderApproval(): Boolean = false
        override suspend fun start(): TransferStep = next()
        override suspend fun submitCode(code: String): TransferStep {
            codes += code
            return next()
        }
        override suspend fun poll(): TransferStep = next()
        override suspend fun confirmPayee(): TransferStep = next()
        override suspend fun cancel(): TransferCancel = TransferCancel.Cancelled
        override fun close() = Unit
    }

    // --- everything this test does not use --------------------------------------------------

    private fun unused(what: String): Nothing =
        throw UnsupportedOperationException("$what wird im Sperrbildschirm-Test nicht gebraucht")

    override val accountCount: Int get() = 1
    override val accountNames: List<String> get() = listOf("Girokonto")
    override fun writeBackup(destPath: String, password: String) = unused("writeBackup")
    override fun setSetting(key: String, value: String) = unused("setSetting")
    override fun setFintsProductIdMode(mode: String) = unused("setFintsProductIdMode")
    override fun listSettings(): List<uniffi.girocrab_core.SettingEntry> = emptyList()
    override fun getSetting(key: String): String? = null
    override fun fintsProductIdMode(): String = ""
    override fun fintsProductIdSource(): String = ""
    override fun restoreBackup(backupPath: String, password: String) = unused("restoreBackup")
    override fun createOfflineAccount(name: String, kind: String, currency: String, openingCents: Long): Long =
        unused("createOfflineAccount")
    override fun checkpoint() = Unit
    override fun saveRule(rule: CoreRule): Long = unused("saveRule")
    override fun deleteRule(ruleId: Long) = unused("deleteRule")
    override fun applyRules(onlyUncategorized: Boolean): Int = unused("applyRules")
    override fun applyRule(ruleId: Long, onlyUncategorized: Boolean): Int = unused("applyRule")
    override fun previewRule(rule: CoreRule, limit: Int): List<uniffi.girocrab_core.Booking> = unused("previewRule")
    override fun knownRecipients(): List<CoreKnownRecipient> = emptyList()
    override fun setMerchantDomain(merchantKey: String, domain: String?): String? = unused("setMerchantDomain")
    override suspend fun fetchLogo(domain: String): ByteArray? = null
    override fun listBankConnections(): List<uniffi.girocrab_core.BankConnection> = emptyList()
    // setCategory liest den Split-Status im Kern (#3148); dieser Fake hat keine Teile.
    override fun listTransactionSplits(bookingId: Long): List<uniffi.girocrab_core.TransactionSplit> =
        emptyList()
    override fun setTransactionSplits(
        bookingId: Long,
        splits: List<uniffi.girocrab_core.TransactionSplitInput>,
    ): Unit = throw UnsupportedOperationException("Splits laufen hier nicht über den Kern")
    override fun seedDemoData(): Int = unused("seedDemoData")
    override fun markBookingRecurring(
        bookingId: Long,
        interval: de.girocrab.app.model.RecurrenceInterval,
        customDates: List<String>,
    ) = unused("markBookingRecurring")
    override fun setTransactionCategory(bookingId: Long, categoryId: Long?) {
        categoryError?.let { throw it }
    }
    override fun updateTransactionNote(bookingId: Long, note: String) = unused("updateTransactionNote")
    override fun setTransactionChecked(bookingId: Long, checked: Boolean) = unused("setTransactionChecked")
    override fun updateTransactionText(bookingId: Long, counterparty: String, purpose: String) =
        unused("updateTransactionText")
    override fun setCheckedForIds(ids: List<Long>, checked: Boolean) = unused("setCheckedForIds")
    override fun setCheckedForFilter(
        filter: uniffi.girocrab_core.BookingFilter,
        checked: Boolean,
    ): List<Long> = unused("setCheckedForFilter")
    override fun setBookingTags(bookingId: Long, tagIds: List<Long>) = unused("setBookingTags")
    override fun createTag(name: String, colorHex: String) = unused("createTag")
    override fun deleteTag(tagId: Long) = unused("deleteTag")
    override fun createCategory(name: String, parentId: Long?, sfSymbol: String, colorHex: String): Long =
        unused("createCategory")
    override fun deleteCategory(categoryId: Long) = unused("deleteCategory")

    // 3.4 (#3148): die Auswertung hat ihren eigenen Test (`AppViewModelWriteTest`).
    override fun cashflowByPeriod(
        granularity: CorePeriodGranularity,
        count: Int,
        accountIds: List<Long>?,
        respectInTotal: Boolean,
    ): List<CorePeriodCashflow> = unused("cashflowByPeriod")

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
    ): List<CoreCategory> = unused("listCategoriesFilteredAmount")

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
    ): Long = unused("uncategorizedFilteredAmount")

    override fun setCategoryBudget(categoryId: Long, budgetCents: Long?) = unused("setCategoryBudget")

    // 3.4 (#3148): Budgetfortschritt und KPI-Shares haben ihren Test in AppViewModelWriteTest.
    override fun listCategoryBudgetProgress(
        year: Int,
        month: Int,
    ): List<de.girocrab.app.model.CoreCategoryBudgetProgress> = emptyList()

    override fun bookingKpiShares(ids: List<Long>): List<de.girocrab.app.model.CoreKpiShare> = emptyList()

    override fun close() = Unit
}
