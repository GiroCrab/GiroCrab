package de.girocrab.app.model

import android.net.Uri
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.RestoreOutcome
import de.girocrab.app.security.StandingOrderRequest
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import de.girocrab.app.security.TransferTemplate
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.girocrab_core.BookingDirection as CoreBookingDirection
import uniffi.girocrab_core.Category as CoreCategory
import uniffi.girocrab_core.PeriodCashflow as CorePeriodCashflow
import uniffi.girocrab_core.PeriodGranularity as CorePeriodGranularity

/**
 * The vault handle now lives for the unlocked session (#1880), the way the Apple client keeps it.
 * What has to hold: exactly one handle is open at a time, the lock closes it, the background lock
 * does not (the vault stays unlocked there), and a copy of the vault file is only taken after the
 * WAL was flushed — otherwise the copy misses committed frames.
 */
@RunWith(AndroidJUnit4::class)
class AppViewModelHandleTest {

    /** Stands in for a native handle; records what the ViewModel did to it. */
    private class FakeVault(private val failOn: Set<String> = emptySet()) : OwnVault {
        var closed = false
        var checkpoints = 0
        /** Synthetic prompt/notice: no real key material in tests (GCI-FD-2). */
        var legacyRah10Prompt: String = ""
        var legacyRah10Notice: String = ""
        var lastLegacyRah10Confirm: Boolean? = null

        override fun listVaults(): List<de.girocrab.app.security.ManagedVault> = emptyList()
        override fun createVault(name: String): de.girocrab.app.security.ManagedVault =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")
        override fun deleteVault(id: String): Unit =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")

        override val accountCount: Int get() = 0
        override val accountNames: List<String> get() = emptyList()
        override fun writeBackup(destPath: String, password: String) = Unit

        override fun restorePreview() = RestorePreview(state = "leer")
        override fun restoreConfirmedBackup(backupPath: String, password: String, expectedState: String): Boolean {
            if ("restoreConfirmedBackup" in failOn) throw IllegalStateException("restore: kein Speicherplatz")
            return true
        }

        override fun restoreConfirmedBackupWithLegacyRah10Confirmation(
            backupPath: String,
            password: String,
            expectedState: String,
            confirmLegacyRah10: Boolean,
        ): RestoreOutcome {
            if ("restoreBackup" in failOn) throw IllegalStateException("restore_backup: kein Speicherplatz")
            lastLegacyRah10Confirm = confirmLegacyRah10
            return RestoreOutcome(true, legacyRah10Notice)
        }

        override fun restoreBackupWithLegacyRah10Confirmation(
            backupPath: String,
            password: String,
            confirmLegacyRah10: Boolean,
        ): String {
            if ("restoreBackup" in failOn) throw IllegalStateException("restore_backup: kein Speicherplatz")
            lastLegacyRah10Confirm = confirmLegacyRah10
            return legacyRah10Notice
        }

        override fun legacyRah10ConfirmationMessage(backupPath: String, password: String): String =
            legacyRah10Prompt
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

        override fun beginSync(connectionId: Long, secret: String, demo: Boolean): SyncRun =
            throw UnsupportedOperationException("Abrufe laufen hier nicht über den Kern")
        override fun beginQuietSync(connectionId: Long, secret: String, demo: Boolean): SyncRun =
            throw UnsupportedOperationException("Stillabgleich läuft hier nicht über den Kern")

        override fun beginAccountSync(accountId: Long, secret: String, demo: Boolean): SyncRun =
            throw UnsupportedOperationException("Konto-Abruf läuft hier nicht über den Kern")

        override fun checkpoint() {
            checkpoints++
            if ("checkpoint" in failOn) throw IllegalStateException("wal_checkpoint: database busy")
        }

        override fun close() {
            closed = true
            if ("close" in failOn) throw IllegalStateException("handle already gone")
        }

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

    @Test
    fun lockClosesTheSessionHandle() {
        val vm = AppViewModel()
        val vault = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.lock()

        assertTrue("the locked screen must not leave a native handle behind", vault.closed)
        assertEquals(VaultState.Locked, vm.state.value.vaultState)
    }

    /** #1428 (2.5): the background lock locks the window, not the vault — so the handle stays. */
    @Test
    fun backgroundLockKeepsTheHandle() {
        val vm = AppViewModel()
        val vault = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.lockForBackground()

        assertFalse("a background lock must not close the vault", vault.closed)
        assertTrue(vm.state.value.backgroundLocked)
    }

    /** Import after an unlock adopts a second handle; the first one must not leak. */
    @Test
    fun secondAdoptionClosesThePreviousHandle() {
        val vm = AppViewModel()
        val first = FakeVault()
        val second = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), first)

        vm.adoptOwnVault(VaultSnapshot(), second)

        assertTrue("the replaced handle has to be closed", first.closed)
        assertFalse("the adopted one stays open", second.closed)
    }

    @Test
    fun checkpointRunsOnTheOpenHandle() {
        val vm = AppViewModel()
        val vault = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        assertNull("a clean checkpoint reports nothing", vm.checkpointVault())
        assertEquals(1, vault.checkpoints)
    }

    /** A busy checkpoint means the copy would be incomplete: the caller must get a message. */
    @Test
    fun busyCheckpointIsReported() {
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), FakeVault(failOn = setOf("checkpoint")))

        val problem = vm.checkpointVault()

        assertNotNull("a failed checkpoint has to reach the caller", problem)
        assertTrue("unexpected message: $problem", problem!!.contains("Sicherung nicht erstellt"))
    }

    /**
     * #2690-Review (CodeRabbit, major): der Kern kopiert die Sicherung in die laufende Datenbank,
     * bevor er migriert und die Metadaten schreibt. Bricht einer der letzten Schritte ab, steht die
     * Datenbank schon verändert da — der Tresor muss dann trotzdem gesperrt werden, sonst läuft die
     * Sitzung auf halb getauschten Daten weiter.
     */
    @Test
    fun failedRestoreStillLocksTheVault() {
        val vm = AppViewModel()
        val vault = FakeVault(failOn = setOf("restoreConfirmedBackup"))
        val problem = restore(vm, vault)

        assertNotNull("ein gescheitertes Einspielen muss gemeldet werden", problem)
        assertTrue(
            "der Grund des Kerns gehört in die Meldung: $problem",
            problem!!.contains("kein Speicherplatz"),
        )
        assertTrue("nach einem Fehlschlag darf kein Handle offen bleiben", vault.closed)
        assertEquals(VaultState.Locked, vm.state.value.vaultState)
    }

    /** Der Erfolgsfall sperrt weiterhin — der nächste Entsperren liest die neue Datei. */
    @Test
    fun successfulRestoreLocksTheVault() {
        val vm = AppViewModel()
        val vault = FakeVault()
        val problem = restore(vm, vault)

        assertNull("ein sauberes Einspielen meldet nichts: $problem", problem)
        assertTrue("der neue Inhalt wird erst beim nächsten Entsperren gelesen", vault.closed)
        assertEquals(VaultState.Locked, vm.state.value.vaultState)
    }

    /** GCI-FD-2: a non-empty prompt must be explicitly rejected or confirmed; nothing adopts silently. */
    @Test
    fun legacyRah10PromptGatesTheRestoreAndShowsTheNoticeOnRejection() = runBlocking {
        val vm = AppViewModel()
        val vault = FakeVault().apply {
            legacyRah10Prompt = "Synthetischer Bestätigungstext"
            legacyRah10Notice = "Synthetischer Hinweis: Schlüssel nicht übernommen"
        }
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val source = File.createTempFile("test-restore-", ".girocrab-backup", app.cacheDir)
        try {
            source.writeText("Test-Sicherung")
            withContext(Dispatchers.Main) {
                vm.adoptOwnVault(VaultSnapshot(), vault)
                assertTrue(vm.prepareBackupRestore())
                checkNotNull(vm.stageBackupRestore(Uri.fromFile(source), app))
            }.join()
            withContext(Dispatchers.Main) { checkNotNull(vm.restoreBackup("geheim1234")) }.join()

            assertEquals("Synthetischer Bestätigungstext", vm.backup.value.legacyRah10Prompt)
            assertNull("ohne Entscheidung darf nicht wiederhergestellt werden", vault.lastLegacyRah10Confirm)

            withContext(Dispatchers.Main) { checkNotNull(vm.confirmLegacyRah10Restore(false)) }.join()
            assertEquals(false, vault.lastLegacyRah10Confirm)
            assertNull(vm.backup.value.problem)
            assertEquals("Synthetischer Hinweis: Schlüssel nicht übernommen", vm.backup.value.notice)
            assertTrue(vault.closed)
        } finally {
            source.delete()
        }
    }

    /** Without a prompt, restore proceeds with default-deny and without a dialog. */
    @Test
    fun emptyLegacyRah10PromptRestoresWithDefaultDeny() = runBlocking {
        val vm = AppViewModel()
        val vault = FakeVault()
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val source = File.createTempFile("test-restore-", ".girocrab-backup", app.cacheDir)
        try {
            source.writeText("Test-Sicherung")
            withContext(Dispatchers.Main) {
                vm.adoptOwnVault(VaultSnapshot(), vault)
                assertTrue(vm.prepareBackupRestore())
                checkNotNull(vm.stageBackupRestore(Uri.fromFile(source), app))
            }.join()
            withContext(Dispatchers.Main) { checkNotNull(vm.restoreBackup("geheim1234")) }.join()

            assertNull(vm.backup.value.legacyRah10Prompt)
            assertNull(vm.backup.value.problem)
            assertEquals(false, vault.lastLegacyRah10Confirm)
            assertTrue(vault.closed)
        } finally {
            source.delete()
        }
    }

    private fun restore(vm: AppViewModel, vault: FakeVault): String? = runBlocking {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val source = File.createTempFile("test-restore-", ".girocrab-backup", app.cacheDir)
        try {
            source.writeText("Test-Sicherung")
            withContext(Dispatchers.Main) {
                vm.adoptOwnVault(VaultSnapshot(), vault)
                assertTrue(vm.prepareBackupRestore())
                checkNotNull(vm.stageBackupRestore(Uri.fromFile(source), app))
            }.join()
            withContext(Dispatchers.Main) {
                checkNotNull(vm.restoreBackup("geheim1234"))
            }.join()
            vm.backup.value.problem
        } finally {
            source.delete()
        }
    }

    /** Without a handle there is nothing to flush, and no copy may be presented as a backup. */
    @Test
    fun checkpointWithoutHandleIsReported() {
        val vm = AppViewModel()

        assertNotNull("no vault open means no backup", vm.checkpointVault())
    }

    /** A close that fails must not keep the data on screen. */
    @Test
    fun failingCloseStillLocks() {
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), FakeVault(failOn = setOf("close")))

        vm.lock()

        assertEquals("the state has to be locked even if closing the handle fails", VaultState.Locked, vm.state.value.vaultState)
        assertTrue("and no snapshot may stay behind", vm.state.value.data.bookings.isEmpty())
    }

    /**
     * The import runs on an executor and posts its result later, with no lifecycle check. If the
     * activity is gone by then, `onCleared` already closed the previous handle — the incoming one
     * must not be stored, or it would hold the master key with nobody left to close it (review on
     * #2213).
     */
    @Test
    fun anImportThatArrivesAfterTeardownIsClosedInsteadOfStored() {
        val store = androidx.lifecycle.ViewModelStore()
        val vm = androidx.lifecycle.ViewModelProvider(
            store,
            androidx.lifecycle.ViewModelProvider.NewInstanceFactory(),
        )[AppViewModel::class.java]
        store.clear() // what the activity does on finish: onCleared()

        val late = FakeVault()
        vm.adoptOwnVault(VaultSnapshot(), late)

        assertTrue("the handle of a dead owner has to be closed", late.closed)
        assertTrue("nothing may be adopted anymore", vm.state.value.data.bookings.isEmpty())
        assertEquals(
            "and the state must not claim an open vault",
            VaultState.Locked,
            vm.state.value.vaultState,
        )
    }
}
