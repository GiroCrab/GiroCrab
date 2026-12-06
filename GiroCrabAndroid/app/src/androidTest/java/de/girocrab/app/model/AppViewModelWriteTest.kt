package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.Category
import de.girocrab.app.model.CategoryRole
import de.girocrab.app.model.CategoryRoleChoice
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import java.time.LocalDate
import kotlinx.coroutines.runBlocking
import uniffi.girocrab_core.TransactionSplit as CoreSplit
import uniffi.girocrab_core.TransactionSplitInput as CoreSplitInput
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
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
/** Ein Kern-Bankzugang für die Fakes; auf Dateiebene, damit auch die verschachtelte `RecordingVault` ihn nutzt. */
private fun coreBank(id: Long, loginName: String, displayName: String) =
    uniffi.girocrab_core.BankConnection(
        id = id,
        connector = uniffi.girocrab_core.ConnectorKind.FIN_TS_GENERIC,
        displayName = displayName,
        loginName = loginName,
        bankCode = "",
        sfSymbol = "",
        lastSyncUnix = null,
        allAccountsArchived = false,
    )

@RunWith(AndroidJUnit4::class)
class AppViewModelWriteTest {

    /** Records the calls, applies [answer] to the stored snapshot and reports a failure on [failOn]. */
    private class RecordingVault(
        private val answer: (String) -> VaultSnapshot = { VaultSnapshot() },
        private val failOn: String? = null,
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

        override fun setTransactionSplits(bookingId: Long, splits: List<CoreSplitInput>) =
            write(
                "setTransactionSplits($bookingId, " + splits.joinToString {
                    "${it.amountCents}${it.uuid?.let { uuid -> ":$uuid" } ?: ""}"
                } + ")",
            )

        override fun listTransactionSplits(bookingId: Long): List<CoreSplit> = notWired()
        override fun createTag(name: String, colorHex: String) = write("createTag($name, $colorHex)")
        override fun deleteTag(tagId: Long) = write("deleteTag($tagId)")
        override fun createCategory(name: String, parentId: Long?, sfSymbol: String, colorHex: String) =
            write("createCategory($name, ${parentId ?: "null"}, $sfSymbol, $colorHex)").let { 1L }
        override fun deleteCategory(categoryId: Long) = write("deleteCategory($categoryId)")

        // Bankzugänge (Stufe 3): der Kern führt sie; hier hält der Fake eine kleine Liste.
        var banks: MutableList<uniffi.girocrab_core.BankConnection> = mutableListOf()
        var nextBankId = 1L

        override fun listBankConnections(): List<uniffi.girocrab_core.BankConnection> = banks.toList()

        override fun addBankConnection(connector: String, displayName: String, loginName: String): Long {
            write("addBankConnection($connector, $displayName, $loginName)")
            val id = nextBankId++
            banks.add(coreBank(id, loginName, displayName))
            return id
        }

        override fun deleteBankConnection(connectionId: Long) {
            write("deleteBankConnection($connectionId)")
            banks.removeAll { it.id == connectionId }
        }
        /** Was der Kern zu einer Rollenauswahl gefragt wurde, in Reihenfolge. */
        val roleQuestions = mutableListOf<String>()

        /** Die Einträge, die dieser Fake als "vom Kern beschriftet" zurückgibt. */
        var roleChoices: List<CategoryRoleChoice> = emptyList()

        override fun categoryRoleChoices(
            role: CategoryRole?,
            inheritedRole: CategoryRole,
            hasParent: Boolean,
        ): List<CategoryRoleChoice> {
            roleQuestions += "${role ?: "null"}, $inheritedRole, $hasParent"
            return roleChoices
        }

        override fun setCategoryRole(categoryId: Long, role: CategoryRole?) =
            write("setCategoryRole($categoryId, ${role ?: "null"})")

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

    /**
     * Dieselbe Wahl erneut schreibt nichts (#931, ADR 0003): `set_category_role` stempelt `role_ms`,
     * und eine nie gewählte Rolle gilt danach als gewählt — Importe und Updates fassen die
     * Kategorie dann nicht mehr an.
     */
    @Test
    fun choosingTheStoredRoleAgainWritesNothing() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        val stored = Category(id = "7", name = "Wohnen", role = CategoryRole.Investment)
        vm.adoptOwnVault(VaultSnapshot(categories = listOf(stored)), vault)

        vm.setCategoryRole("7", CategoryRole.Investment)
        await(vm)

        assertEquals("gleiche Wahl: kein Schreibzugriff auf den Kern", emptyList<String>(), vault.calls)
        assertEquals("gelesen wird trotzdem", 1, vault.reloads)
    }

    /** Eine andere Wahl geht an den Kern — auch das Zurücksetzen auf „erben" (`null`). */
    @Test
    fun aDifferentRoleReachesTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        val stored = Category(id = "7", name = "Wohnen", role = CategoryRole.Investment)
        vm.adoptOwnVault(VaultSnapshot(categories = listOf(stored)), vault)

        vm.setCategoryRole("7", null)
        await(vm)

        assertEquals(listOf("setCategoryRole(7, null)"), vault.calls)
    }

    @Test
    fun theRoleChoicesComeFromTheCoreUnchanged() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        val choices = listOf(
            CategoryRoleChoice(role = null, label = "Standard (Konsum)", selected = true),
            CategoryRoleChoice(role = CategoryRole.Income, label = "Einkommen (noch ohne Wirkung)", selected = false),
        )
        vault.roleChoices = choices
        val category = Category(id = "7", name = "Wohnen", inheritedRole = CategoryRole.Consumption)
        vm.adoptOwnVault(VaultSnapshot(categories = listOf(category)), vault)

        assertEquals(choices, vm.categoryRoleChoices(category))
        assertEquals(
            "die Frage geht genau so an den Kern, wie die Auswahl sie braucht",
            listOf("null, Consumption, false"),
            vault.roleQuestions,
        )
    }

    /** Ohne Kern-Handle (Demo) gibt es keine Beschriftung: der Kern liefert sie, nicht Kotlin. */
    @Test
    fun withoutAHandleThereAreNoRoleChoices() {
        val vm = AppViewModel()
        val category = Category(id = "c_1", name = "Wohnen")

        assertNull(vm.categoryRoleChoices(category))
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

    /**
     * #1430: die Teile gehen an den Kern (`set_transaction_splits`, vorher nur in den Speicherabzug).
     * Die vorhandene Identität eines Teils muss mit — ohne sie bekäme bei jedem Speichern jeder Teil
     * eine neue, und eine Verknüpfung daran (Erstattung) wäre weg.
     */
    @Test
    fun aSplitWriteReachesTheCoreWithThePartIdentities() {
        val kept = SplitPart(categoryId = "3", amountCents = -4_00, note = "A", uuid = "teil-a")
        val fresh = SplitPart(categoryId = null, amountCents = -8_34, note = "B")
        val vm = AppViewModel()
        val vault = RecordingVault(answer = { VaultSnapshot(bookings = listOf(booking(splits = listOf(kept, fresh)))) })
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.setSplits("7", listOf(kept, fresh))
        await(vm)

        assertEquals(listOf("setTransactionSplits(7, -400:teil-a, -834)"), vault.calls)
        assertEquals("one reload after the write", 1, vault.reloads)
        assertEquals("the core's answer, not the local edit", 2, vm.state.value.data.bookings.single().splits.size)
        assertNull(vm.state.value.error)
    }

    /** Stufe 3, Schritt 1: ein Bankzugang wird im Tresor angelegt, nicht im Zustand der App. */
    @Test
    fun aBankConnectionGoesToTheCoreAndComesBack() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.addBankConnection(ConnectorKind.FinTS, "Testbank", "demo")
        await(vm)

        assertEquals(listOf("addBankConnection(FinTS, Testbank, demo)"), vault.calls)
        assertEquals("die Liste kommt aus dem Kern", 1, vm.state.value.bankConnections.size)
        val row = vm.state.value.bankConnections.single()
        assertEquals("Testbank", row.displayName)
        assertEquals("demo", row.loginName)
        assertEquals(ConnectorKind.FinTS, row.connector)
        assertNull(vm.state.value.error)
    }

    /**
     * Zwei FinTS-Banken mit demselben Login würden im Kern zu einem Zugang verschmelzen
     * (`add_bank_connection` unterscheidet nur am Anmeldenamen). Die App lehnt das sichtbar ab,
     * statt den ersten Zugang still umzubenennen.
     */
    @Test
    fun aSecondBankWithTheSameLoginIsRefused() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(3, "demo", "Alte Bank"))
            nextBankId = 4
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.addBankConnection(ConnectorKind.FinTS, "Neue Bank", "demo")
        await(vm)

        assertEquals("nichts geschrieben", emptyList<String>(), vault.calls)
        val error = vm.state.value.error.orEmpty()
        assertTrue("die Meldung nennt den bestehenden Zugang: $error", error.contains("Alte Bank"))
        assertEquals("die Liste bleibt, wie sie war", 1, vm.state.value.bankConnections.size)
    }

    /** Ein leerer Anmeldename ist ein Eingabefehler und erreicht den Kern nicht. */
    @Test
    fun aBlankLoginNeverReachesTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.addBankConnection(ConnectorKind.FinTS, "Testbank", "   ")
        await(vm)

        assertEquals("kein Schreibzugriff", emptyList<String>(), vault.calls)
        assertNotNull("aber eine Meldung", vm.state.value.error)
    }

    /** Löschen geht über den Kern; die Liste danach ist die des Tresors. */
    @Test
    fun deletingABankConnectionReloadsTheListFromTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(7, "demo", "Testbank"))
            nextBankId = 8
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        runBlocking { vm.banksLoad?.join() }
        assertEquals("gelesen beim Öffnen", 1, vm.state.value.bankConnections.size)

        vm.deleteBankConnection(7)
        await(vm)

        assertEquals(listOf("deleteBankConnection(7)"), vault.calls)
        assertEquals("die Liste ist leer", 0, vm.state.value.bankConnections.size)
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

    /** #2687: the password has to reach the core, otherwise the file is not protected by it. */
    @Test
    fun aBackupGoesThroughTheCoreWithThePassword() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        var done = false
        var message: String? = "not called"
        runBlocking {
            vm.writeBackup("/tmp/sicherung.girocrab-backup", "geheim1234") { m -> done = true; message = m }?.join()
        }

        assertTrue("the callback must arrive", done)
        assertNull("a successful write reports no problem", message)
        assertEquals("/tmp/sicherung.girocrab-backup", vault.backupPath)
        assertEquals("geheim1234", vault.backupPassword)
    }

    @Test
    fun aFailedBackupReportsTheCoresReason() {
        val vm = AppViewModel()
        val vault = RecordingVault(failOn = "writeBackup")
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        var message: String? = null
        runBlocking { vm.writeBackup("/tmp/x", "geheim1234") { message = it }?.join() }

        // A local val: `message` is assigned inside the callback, so it cannot be smart-cast.
        val text = message
        assertNotNull("a failed backup must not stay silent", text)
        assertTrue("unexpected message: $text", text!!.contains("Sicherung nicht erstellt"))
        assertTrue("the core's reason belongs in the message: $text", text.contains("Schreibfehler im Test"))
    }

    @Test
    fun restoringNeedsAnOpenVaultAndSaysSo() {
        val vm = AppViewModel()

        var message: String? = null
        val job = vm.restoreBackup("/tmp/x", "geheim1234") { message = it }

        assertNull("nothing to run without a vault", job)
        assertTrue("unexpected message: $message", message!!.contains("Kein Tresor geöffnet"))
    }

    @Test
    fun aRestoreHandsThePasswordToTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        var message: String? = "not called"
        runBlocking { vm.restoreBackup("/tmp/sicherung.girocrab-backup", "geheim1234") { message = it }?.join() }

        assertNull("a successful restore reports no problem", message)
        assertEquals("/tmp/sicherung.girocrab-backup", vault.restorePath)
        assertEquals("geheim1234", vault.restorePassword)
    }

    private fun booking(
        id: String = "7",
        categoryId: String? = null,
        checked: Boolean = true,
        splits: List<SplitPart> = emptyList(),
    ) = Booking(
        id = id,
        accountId = "1",
        bookingDate = LocalDate.parse("2026-11-02"),
        amountCents = -12_34,
        counterparty = "Kiosk",
        purpose = "",
        categoryId = categoryId,
        checked = checked,
        splits = splits,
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
