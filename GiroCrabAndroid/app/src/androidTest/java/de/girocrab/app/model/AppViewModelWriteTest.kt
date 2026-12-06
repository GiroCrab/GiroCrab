package de.girocrab.app.model

import android.content.Intent
import android.net.Uri
import androidx.lifecycle.ViewModelProvider
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.girocrab.app.MainActivity
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import java.io.File
import java.time.LocalDate
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The write path of #1430: the editor's calls go to the core, and what the screen shows afterwards
 * is the vault's own answer, not an optimistic copy — the Apple client does the same and reloads
 * after every edit (`AppModel+Editing.swift`, `reloadAll`).
 *
 * The fake answers every write with a snapshot that differs from what the ViewModel would have
 * shown on its own, so a test can tell "the reload was adopted" from "the local edit stayed".
 */
@RunWith(AndroidJUnit4::class)
class AppViewModelWriteTest {

    /** Records the calls, applies [answer] to the stored snapshot and reports a failure on [failOn]. */
    private class RecordingVault(
        private val answer: (String) -> VaultSnapshot = { VaultSnapshot() },
        private val failOn: String? = null,
        private val beforeWriteBackup: () -> Unit = {},
    ) : OwnVault {
        val calls = mutableListOf<String>()
        var reloads = 0
            private set
        private var stored = VaultSnapshot()

        override val accountCount: Int get() = 0
        override val accountNames: List<String> get() = emptyList()
        var backupPath: String? = null
        var backupPassword: String? = null
        var restorePath: String? = null
        var restorePassword: String? = null

        override fun writeBackup(destPath: String, password: String) {
            if (failOn == "writeBackup") throw IllegalStateException("Schreibfehler im Test")
            backupPath = destPath
            backupPassword = password
            beforeWriteBackup()
            File(destPath).writeText("Test-Sicherung")
        }

        override fun restoreBackup(backupPath: String, password: String) {
            if (failOn == "restoreBackup") throw IllegalArgumentException("falsches Passwort")
            restorePath = backupPath
            restorePassword = password
        }
        override fun createOfflineAccount(name: String, kind: String, currency: String, openingCents: Long) = 0L
        override fun beginTransfer(request: TransferRequest, secret: String, demo: Boolean): TransferRun =
            throw UnsupportedOperationException("Überweisungen laufen hier nicht über den Kern")

        override fun checkpoint() = Unit
        override fun close() = Unit

        override fun snapshot(): VaultSnapshot {
            reloads++
            return stored
        }

        private fun write(call: String) {
            calls += call
            if (failOn != null && call.startsWith(failOn)) throw IllegalStateException("Schreibfehler im Test")
            stored = answer(call)
        }

        override fun seedDemoData(): Int = 0
        override fun setTransactionCategory(bookingId: Long, categoryId: Long?) =
            write("setTransactionCategory($bookingId, ${categoryId ?: "null"})")
        override fun updateTransactionNote(bookingId: Long, note: String) =
            write("updateTransactionNote($bookingId, $note)")
        override fun setTransactionChecked(bookingId: Long, checked: Boolean) =
            write("setTransactionChecked($bookingId, $checked)")
        override fun setBookingTags(bookingId: Long, tagIds: List<Long>) =
            write("setBookingTags($bookingId, ${tagIds.joinToString()})")
        override fun createTag(name: String, colorHex: String) = write("createTag($name, $colorHex)")
        override fun deleteTag(tagId: Long) = write("deleteTag($tagId)")
        override fun createCategory(name: String, parentId: Long?, sfSymbol: String, colorHex: String) =
            write("createCategory($name, ${parentId ?: "null"}, $sfSymbol, $colorHex)").let { 1L }
        override fun deleteCategory(categoryId: Long) = write("deleteCategory($categoryId)")

        // The rules belong to their own test; a fake that silently accepted them would hide wiring.
        override fun saveRule(rule: uniffi.girocrab_core.Rule): Long = notWired()
        override fun deleteRule(ruleId: Long) = notWired()
        override fun applyRules(onlyUncategorized: Boolean): Int = notWired()
        override fun applyRule(ruleId: Long, onlyUncategorized: Boolean): Int = notWired()
        override fun previewRule(rule: uniffi.girocrab_core.Rule, limit: Int): List<uniffi.girocrab_core.Booking> =
            notWired()

        // #2401: der Tresor dieses Tests kennt keine Empfänger; ein Fehler hier würde als
        // Fehlermeldung im Zustand landen und die Schreibprüfungen darunter stören.
        override fun knownRecipients(): List<uniffi.girocrab_core.KnownRecipient> = emptyList()

        private fun notWired(): Nothing = throw UnsupportedOperationException("not part of this test")
    }

    @Test
    fun aCategoryWriteReachesTheCoreAndTheScreenShowsTheCore() {
        val vm = AppViewModel()
        // The core on the other side of the call stores category 9, not the 3 that was asked for.
        val vault = RecordingVault(answer = { VaultSnapshot(bookings = listOf(booking(categoryId = "9"))) })
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.setCategory("7", "3")
        await(vm)

        assertEquals(listOf("setTransactionCategory(7, 3)"), vault.calls)
        assertEquals("one reload after the write", 1, vault.reloads)
        assertEquals(
            "the reloaded value, not the one the screen would have guessed",
            "9",
            vm.state.value.data.bookings.single().categoryId,
        )
        assertNull(vm.state.value.error)
        assertFalse("nothing is left in flight", vm.state.value.saving)
    }

    @Test
    fun aFailedWriteShowsTheMessageAndKeepsTheStoredData() {
        val vm = AppViewModel()
        val vault = RecordingVault(failOn = "setTransactionCategory")
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.setCategory("7", "3")
        await(vm)

        assertNull(
            "nothing was written, so nothing may be shown either",
            vm.state.value.data.bookings.single().categoryId,
        )
        val error = vm.state.value.error
        assertNotNull("a rejected write must not stay silent", error)
        assertTrue("unexpected message: $error", error!!.contains("Kategorie speichern fehlgeschlagen"))
        assertTrue("the core's reason is part of the message: $error", error.contains("Schreibfehler im Test"))
        assertEquals("no reload after a failed write", 0, vault.reloads)
        assertFalse(vm.state.value.saving)
    }

    /** A demo id must not be coerced into a number: it would write to a different row. */
    @Test
    fun aDemoIdFailsLoudlyInsteadOfWritingSomewhereElse() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking(id = "b_tr_1"))), vault)

        vm.setCategory("b_tr_1", "3")
        await(vm)

        val error = vm.state.value.error
        assertNotNull(error)
        assertTrue("unexpected message: $error", error!!.contains("keine Kern-Id"))
        assertTrue("nothing reached the core", vault.calls.isEmpty())
    }

    /** Without a handle (the demo snapshot) the local edit stays the only truth, as before. */
    @Test
    fun withoutAHandleTheEditStaysLocal() {
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault = null)

        vm.setCategory("7", "3")
        await(vm)

        assertEquals("3", vm.state.value.data.bookings.single().categoryId)
        assertNull(vm.state.value.error)
        assertFalse(vm.state.value.saving)
    }

    /**
     * The sheet saves the note when the field is left (`NoteField`), so the write goes straight
     * through — no delay, nothing to lose on a lock.
     */
    @Test
    fun aNoteGoesStraightThrough() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.setNote("7", "Notiz")
        await(vm)

        assertEquals(listOf("updateTransactionNote(7, Notiz)"), vault.calls)
        assertEquals(1, vault.reloads)
    }

    /**
     * Two quick taps: the second write must see what the first one stored, otherwise it repeats the
     * first value instead of toggling back (review on this PR).
     */
    @Test
    fun twoQuickTapsToggleBackInsteadOfWritingTheSameValueTwice() {
        var stored = true
        val vm = AppViewModel()
        val vault = RecordingVault(answer = { call ->
            if (call.startsWith("setTransactionChecked")) {
                stored = call.substringAfter(", ").removeSuffix(")").toBoolean()
            }
            VaultSnapshot(bookings = listOf(booking(checked = stored)))
        })
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking(checked = true))), vault)

        vm.toggleBookingChecked("7")
        vm.toggleBookingChecked("7")
        await(vm)

        assertEquals(listOf("setTransactionChecked(7, false)", "setTransactionChecked(7, true)"), vault.calls)
        assertTrue("the screen ends on the second tap", vm.state.value.data.bookings.single().checked)
    }

    /** Same for tags: `set_booking_tags` replaces the whole set, so the second tap must include the first. */
    @Test
    fun twoQuickTagTapsKeepBothTags() {
        var stored: Set<String> = emptySet()
        val vm = AppViewModel()
        val vault = RecordingVault(answer = { call ->
            if (call.startsWith("setBookingTags")) {
                stored = call.removePrefix("setBookingTags(7, ").removeSuffix(")")
                    .split(",").map { it.trim() }.filter { it.isNotEmpty() }.toSet()
            }
            VaultSnapshot(bookings = listOf(booking().copy(tagIds = stored)))
        })
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.toggleTag("7", "1")
        vm.toggleTag("7", "2")
        await(vm)

        assertEquals(listOf("setBookingTags(7, 1)", "setBookingTags(7, 1, 2)"), vault.calls)
    }

    @Test
    fun writesKeepTheOrderTheyWereMadeIn() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.setCategory("7", "3")
        vm.addTag("Spende", 0xFF00FF00)

        await(vm)
        assertEquals(
            listOf("setTransactionCategory(7, 3)", "createTag(Spende, #00FF00)"),
            vault.calls,
        )
    }

    @Test
    fun exportSurvivesRecreationBeforeTheResultAndDuringTheWrite() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val destination = File.createTempFile("test-export-", ".girocrab-backup", app.cacheDir)
        val writeStarted = CountDownLatch(1)
        val allowFinish = CountDownLatch(1)
        val vault = RecordingVault(beforeWriteBackup = {
            writeStarted.countDown()
            check(allowFinish.await(15, TimeUnit.SECONDS)) { "Export was not released" }
        })
        val intent = Intent(app, MainActivity::class.java).putExtra("skip_intro", true)
        try {
            ActivityScenario.launch<MainActivity>(intent).use { scenario ->
                try {
                    lateinit var vm: AppViewModel
                    lateinit var job: Job
                    scenario.onActivity { activity ->
                        vm = ViewModelProvider(activity)[AppViewModel::class.java]
                        vm.adoptOwnVault(VaultSnapshot(), vault)
                        assertTrue(vm.prepareBackupExport("geheim1234"))
                    }

                    scenario.recreate()
                    scenario.onActivity { activity ->
                        assertSame(vm, ViewModelProvider(activity)[AppViewModel::class.java])
                        job = checkNotNull(vm.finishBackupExport(Uri.fromFile(destination), app))
                    }
                    assertTrue("the first writer entered the core", writeStarted.await(5, TimeUnit.SECONDS))

                    scenario.recreate()
                    scenario.onActivity { activity ->
                        val retained = ViewModelProvider(activity)[AppViewModel::class.java]
                        assertSame(vm, retained)
                        assertTrue(retained.backup.value.busy)
                        assertFalse(retained.prepareBackupExport("anderes1234"))
                        assertFalse(retained.prepareBackupRestore())
                        assertTrue(retained.backup.value.problem.orEmpty().contains("bereits"))
                    }

                    allowFinish.countDown()
                    runBlocking { job.join() }
                    assertFalse(vm.backup.value.busy)
                    assertTrue(vm.backup.value.problem.orEmpty().contains("bereits"))
                    assertEquals("geheim1234", vault.backupPassword)
                    assertEquals("Test-Sicherung", destination.readText())
                    assertFalse(File(checkNotNull(vault.backupPath)).exists())
                } finally {
                    allowFinish.countDown()
                }
            }
        } finally {
            destination.delete()
        }
    }

    @Test
    fun aFailedBackupReportsTheCoresReason() = runBlocking {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val destination = File.createTempFile("test-export-", ".girocrab-backup", app.cacheDir)
        val vm = AppViewModel()
        val vault = RecordingVault(failOn = "writeBackup")
        try {
            withContext(Dispatchers.Main) {
                vm.adoptOwnVault(VaultSnapshot(), vault)
                assertTrue(vm.prepareBackupExport("geheim1234"))
                checkNotNull(vm.finishBackupExport(Uri.fromFile(destination), app))
            }.join()

            assertFalse(vm.backup.value.busy)
            assertTrue(vm.backup.value.problem.orEmpty().contains("Schreibfehler im Test"))
            assertEquals(0L, destination.length())
        } finally {
            destination.delete()
        }
    }

    @Test
    fun cancellingTheDestinationPickerLetsASecondExportStart() = runBlocking(Dispatchers.Main) {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val vm = AppViewModel()
        assertTrue(vm.prepareBackupExport("geheim1234"))
        assertNull(vm.finishBackupExport(null, app))
        assertFalse(vm.backup.value.busy)
        assertTrue(vm.prepareBackupExport("anderes1234"))
        assertNull(vm.finishBackupExport(null, app))
    }

    @Test
    fun aRestoreHandsThePasswordToTheCoreAndLocksTheVault() = runBlocking {
        val vault = RecordingVault()
        val vm = AppViewModel()
        withContext(Dispatchers.Main) { vm.adoptOwnVault(VaultSnapshot(), vault) }
        stageAndRestore(vm)
        assertNull(vm.backup.value.problem)
        assertEquals("geheim1234", vault.restorePassword)
        assertFalse(File(checkNotNull(vault.restorePath)).exists())
        assertEquals(VaultState.Locked, vm.state.value.vaultState)
    }

    @Test
    fun restoringNeedsAnOpenVaultAndSaysSo() = runBlocking {
        val vm = AppViewModel()
        stageAndRestore(vm)
        assertTrue(vm.backup.value.problem.orEmpty().contains("Kein Tresor geöffnet"))
    }

    private suspend fun stageAndRestore(vm: AppViewModel) {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val source = File.createTempFile("test-restore-", ".girocrab-backup", app.cacheDir)
        try {
            source.writeText("Test-Sicherung")
            withContext(Dispatchers.Main) {
                assertTrue(vm.prepareBackupRestore())
                checkNotNull(vm.stageBackupRestore(Uri.fromFile(source), app))
            }.join()
            assertTrue(vm.backup.value.busy)
            assertEquals(source.name, vm.backup.value.restoreFileName)
            withContext(Dispatchers.Main) {
                checkNotNull(vm.restoreBackup("geheim1234"))
            }.join()
            assertFalse(vm.backup.value.busy)
        } finally {
            source.delete()
        }
    }

    private fun booking(id: String = "7", categoryId: String? = null, checked: Boolean = true) = Booking(
        id = id,
        accountId = "1",
        bookingDate = LocalDate.parse("2026-11-02"),
        amountCents = -12_34,
        counterparty = "Kiosk",
        purpose = "",
        categoryId = categoryId,
        checked = checked,
    )

    /**
     * Waits for the queued write instead of sleeping a fixed time. The ViewModel runs its writes on
     * `Dispatchers.Main`, so polling from the instrumentation thread keeps that looper free.
     */
    private fun await(vm: AppViewModel, timeoutMs: Long = 5_000) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (vm.lastWrite?.isCompleted != false) return
            Thread.sleep(10)
        }
        throw AssertionError("the write did not finish within $timeoutMs ms")
    }
}
