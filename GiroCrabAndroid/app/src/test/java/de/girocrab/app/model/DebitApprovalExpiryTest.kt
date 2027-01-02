package de.girocrab.app.model

import de.girocrab.app.security.ChallengeKind
import de.girocrab.app.security.CollectionItem
import de.girocrab.app.security.CoreMergeStats
import de.girocrab.app.security.DebitFile
import de.girocrab.app.security.TransferCancel
import de.girocrab.app.security.TransferChallenge
import de.girocrab.app.security.TransferOutcome
import de.girocrab.app.security.TransferStep
import de.girocrab.app.ui.screens.collectionLines
import de.girocrab.app.ui.screens.dateFmt
import java.io.File
import java.time.LocalDate
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Synthetic regression tests for the collection approval expiry and abort paths (#4080). */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class DebitApprovalExpiryTest {

    private val today = LocalDate.now()
    private val due = today.plusDays(5)
    private val item = CollectionItem(mandateId = 11L, amountCents = 1_250, purpose = "Beitrag", lastCollection = false)
    private val file = DebitFile("pain008.xml", MandateScheme.Core, "FRST", 1, 1_250, "<pain/>", listOf(11L))
    private val unclearReason = "Der Einzug kann bei der Bank schon freigegeben sein."

    @org.junit.Before
    fun setUp() {
        Dispatchers.setMain(Dispatchers.Unconfined)
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    @Test
    fun expiredApprovalTreatsTheDebitAsUnclearAndDoesNotOfferTheFilesAgain() {
        val reloadSnapshot = snapshot(unclearDue = due)
        val vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = 0) },
            pollStep = { waiting(expiresInSeconds = 0) },
            cancelOutcome = TransferCancel.Unknown(unclearReason),
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        // Simulate the core having recorded `unclear_due` when cancel() answered the expired approval.
        vault.current = reloadSnapshot
        submit(vm, vault)

        vm.lastTransfer?.let { awaitUntil { it.isCompleted } }
        awaitUntil { vault.reloads >= 1 }

        val st = vm.state.value
        assertTrue("the core marks the submitted mandates as unclear: ${vault.cancels}", vault.cancels == 1)
        assertFalse("the collection sheet must not reopen", st.collectionOpen)
        assertTrue("the built files are dropped", st.collectionFiles.isEmpty())
        assertNull(st.collectionDue)
        assertNull(st.collectionLines)
        assertNull("no 'check again' cancel dialog for a debit", st.transferCancelNotice)
        st.collectionError?.let { assertDebitNotice(it) }
        st.transferDone?.let { assertDebitNotice(it) }
        assertTrue("a debit-specific notice is shown", st.transferDone != null || st.collectionError != null)
        assertTrue(st.transferDone!!.contains("Freigabe des Einzugs ist abgelaufen"))

        val lines = collectionLines(st.data.mandates, "1", today)
        assertFalse("unclear mandates are not preselected on reopen", lines.single().included)
        assertEquals(
            "Status unklar, bitte bei der Bank prüfen (fällig am ${dateFmt.format(due)})",
            lines.single().holdReason,
        )
    }

    @Test
    fun refusalWithEarlierUnclearDueDoesNotLockWhenLaterDateIsLatest() {
        val later = due.plusDays(2)
        val bankHint = "Die Bank kann den Einzug trotzdem angenommen haben. Bitte dort prüfen, " +
            "bevor Sie ihn erneut einreichen."
        lateinit var vault: FakeDebitVault
        vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = {
                vault.current = snapshot(unclearDue = later, unclearDues = listOf(due, later))
                throw IllegalStateException(bankHint)
            },
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        submit(vm, vault)
        vm.lastTransfer?.let { awaitUntil { it.isCompleted } }

        val st = vm.state.value
        assertFalse(
            "the saved earlier marker satisfies the check: ${st.collectionError}",
            "1" in st.collectionUncertainAccountIds,
        )
        assertFalse(
            "no fallback lock warning: ${st.collectionError}",
            st.collectionError?.contains("Der vorige Einzug ist beim Abgleich mit der Bank noch ungeklärt") == true,
        )
    }

    @Test
    fun refusalWithMissingEarlierUnclearDueLocksAccountEvenWhenLaterDateExists() {
        val later = due.plusDays(2)
        val bankHint = "Die Bank kann den Einzug trotzdem angenommen haben. Bitte dort prüfen, " +
            "bevor Sie ihn erneut einreichen."
        lateinit var vault: FakeDebitVault
        vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = {
                vault.current = snapshot(unclearDue = later, unclearDues = listOf(later))
                throw IllegalStateException(bankHint)
            },
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        submit(vm, vault)
        awaitUntil { "1" in vm.state.value.collectionUncertainAccountIds }

        val st = vm.state.value
        assertTrue("account is locked: ${st.collectionError}", "1" in st.collectionUncertainAccountIds)
        assertTrue(
            "fallback lock warning is visible: ${st.collectionError}",
            st.collectionError?.contains("Der vorige Einzug ist beim Abgleich mit der Bank noch ungeklärt") == true,
        )
    }

    @Test
    fun noSecondCollectionStartsWhileTerminalResultIsReconciling() {
        val accounts = listOf("1", "2")
        val first = snapshot(
            accountIds = accounts,
            mandateIds = listOf("21"),
            mandateAccountId = "2",
        )
        val twoItems = listOf(CollectionItem(21L, 1_250, "Beitrag", false))
        val twoFile = DebitFile(
            "pain008-21.xml", MandateScheme.Core, "FRST", 1, 1_250, "<pain/>", listOf(21L),
        )
        val vault = FakeDebitVault(
            current = first,
            buildResult = listOf(twoFile),
            startStep = { push(expiresInSeconds = 0) },
            pollStep = { waiting(expiresInSeconds = 0) },
            cancelOutcome = TransferCancel.Unknown(unclearReason),
        )
        vault.settings[AppViewModel.COLLECTION_UNCERTAIN_KEY] = "1"
        val vm = AppViewModel(ioDispatcher = Dispatchers.IO)
        vm.adoptOwnVault(first, vault)
        awaitUntil { vm.state.value.collectionLocksLoaded }
        vm.openCollection("1")

        val settingEntered = CountDownLatch(1)
        val releaseSetting = CountDownLatch(1)
        vault.onSetSetting = { key, value ->
            if (key == AppViewModel.COLLECTION_UNCERTAIN_KEY && value.isEmpty()) {
                settingEntered.countDown()
                releaseSetting.await(5, TimeUnit.SECONDS)
            }
        }
        vm.acknowledgeCollectionUnknown()
        assertTrue("acknowledgement holds the write lock", settingEntered.await(2, TimeUnit.SECONDS))

        vault.current = snapshot(
            accountIds = accounts,
            unclearDue = due,
            mandateIds = listOf("21"),
            mandateAccountId = "2",
        )
        submit(vm, vault, items = twoItems, files = listOf(twoFile), accountId = "2")
        awaitUntil(5_000) { "2" in vm.state.value.collectionReconcilingAccountIds }
        assertEquals(1, vault.debitBegins.size)

        val buildsBefore = vault.buildCalls.size
        vm.openCollection("2")
        vm.buildCollectionFiles(2L, twoItems, due.toString())
        runBlocking { vm.lastCollectionBuild?.join() }
        assertEquals("no build while reconciliation is queued", buildsBefore, vault.buildCalls.size)
        vm.submitCollection(b2bConfirmed = false, pin = "")
        assertEquals("no second run while reconciliation is queued", 1, vault.debitBegins.size)
        assertTrue(
            "reconciling message is visible: ${vm.state.value.collectionError}",
            vm.state.value.collectionError?.contains("abgeglichen") == true,
        )

        releaseSetting.countDown()
        awaitUntil(5_000) { "2" !in vm.state.value.collectionReconcilingAccountIds }
        assertEquals(1, vault.debitBegins.size)
    }

    @Test
    fun privacyModeCancellationStillCompletesPostDebitReconciliation() {
        val enteredSnapshot = CountDownLatch(1)
        val releaseSnapshot = CountDownLatch(1)
        val fresh = snapshot(unclearDue = due)
        val vault = object : FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = 0) },
            pollStep = { waiting(expiresInSeconds = 0) },
            cancelOutcome = TransferCancel.Unknown(unclearReason),
        ) {
            var blockSnapshot = false
            override fun snapshot(): VaultSnapshot {
                if (blockSnapshot) {
                    enteredSnapshot.countDown()
                    releaseSnapshot.await(5, TimeUnit.SECONDS)
                }
                return super.snapshot()
            }
        }
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        awaitUntil { vm.state.value.collectionLocksLoaded }
        vault.current = fresh
        vault.blockSnapshot = true
        vm.openCollection("1")
        vm.buildCollectionFiles(1L, listOf(item), due.toString())
        vm.lastCollectionBuild?.let { awaitUntil { it.isCompleted } }
        assertEquals(listOf(file), vm.state.value.collectionFiles)
        vm.submitCollection(b2bConfirmed = false, pin = "")
        assertTrue("reload reached snapshot()", enteredSnapshot.await(3, TimeUnit.SECONDS))
        awaitUntil(5_000) { "1" in vm.state.value.collectionReconcilingAccountIds }
        val cancelled = vm.lastTransfer
        vm.togglePrivacy()
        releaseSnapshot.countDown()
        awaitUntil(5_000) { "1" !in vm.state.value.collectionReconcilingAccountIds }
        runBlocking { cancelled?.join() }
        assertTrue(
            "the completed reload stored its fresh snapshot despite cancellation",
            vm.state.value.data === fresh,
        )
    }

    @Test
    fun loadingMessageGivesWayToPersistedUncertaintyOnceLocksArrive() {
        val enteredSettings = CountDownLatch(1)
        val releaseSettings = CountDownLatch(1)
        val vault = object : FakeDebitVault(current = snapshot()) {
            var blockSetting = true
            override fun getSetting(key: String): String? {
                if (blockSetting && key == AppViewModel.COLLECTION_UNCERTAIN_KEY) {
                    enteredSettings.countDown()
                    releaseSettings.await(5, TimeUnit.SECONDS)
                }
                return super.getSetting(key)
            }
        }
        vault.settings[AppViewModel.COLLECTION_UNCERTAIN_KEY] = "1"
        val vm = AppViewModel(ioDispatcher = Dispatchers.IO)
        try {
            vm.adoptOwnVault(snapshot(), vault)
            assertTrue("settings read reached the lock key", enteredSettings.await(3, TimeUnit.SECONDS))
            vm.openCollection("1")
            assertTrue(
                "the loading message is shown while locks are pending: ${vm.state.value.collectionError}",
                vm.state.value.collectionError?.contains("werden noch geladen") == true,
            )
        } finally {
            releaseSettings.countDown()
        }
        awaitUntil(5_000) { vm.state.value.collectionLocksLoaded }
        awaitUntil(5_000) {
            vm.state.value.collectionError?.contains("beim Abgleich mit der Bank noch ungeklärt") == true
        }
    }

    @Test
    fun expiredApprovalOnSecondFileSeparatesSubmittedUnclearAndUnsentFiles() {
        val items = listOf(
            CollectionItem(11L, 1_250, "Beitrag", false),
            CollectionItem(12L, 2_000, "Beitrag", false),
            CollectionItem(13L, 3_000, "Beitrag", false),
        )
        val files = listOf(
            DebitFile("1.xml", MandateScheme.Core, "FRST", 1, 1_250, "<p1/>", listOf(11L)),
            DebitFile("2.xml", MandateScheme.Core, "FRST", 1, 2_000, "<p2/>", listOf(12L)),
            DebitFile("3.xml", MandateScheme.Core, "FRST", 1, 3_000, "<p3/>", listOf(13L)),
        )
        val vault = FakeDebitVault(
            current = snapshot(mandateIds = listOf("11", "12", "13")),
            buildResult = files,
            startStep = { index ->
                if (index == 0) {
                    TransferStep.Finished(TransferOutcome(instant = false, endToEndId = "e2e-1", recordError = null))
                } else push(expiresInSeconds = 0)
            },
            pollStep = { waiting(expiresInSeconds = 0) },
            cancelOutcome = TransferCancel.Unknown(unclearReason),
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(vault.current, vault)
        vault.current = snapshot(unclearDue = due, mandateIds = listOf("11", "12", "13"))
        submit(vm, vault, items = items, files = files)

        awaitUntil { vault.debitBegins.size >= 2 }
        vm.lastTransfer?.let { awaitUntil { it.isCompleted } }
        awaitUntil { vault.reloads >= 1 }

        val st = vm.state.value
        assertEquals("file 3 must never be sent", 2, vault.debitBegins.size)
        assertEquals(listOf(12L), vault.debitBegins[1].items.map { it.mandateId })
        assertEquals(1, vault.cancels)
        assertFalse(st.collectionOpen)
        assertTrue(st.collectionFiles.isEmpty())
        val notice = st.transferDone!!
        assertDebitNotice(notice)
        assertTrue(notice.contains("Freigabe des Einzugs ist abgelaufen"))
        assertTrue("first file is named as submitted: $notice", notice.contains("1 von 3 Dateien wurden bereits eingereicht"))
        assertTrue("file 2 is named as unclear, not unsent: $notice",
            notice.contains("Datei 2 von 3 wurde eingereicht, ihr Status ist unklar"))
        assertTrue("file 3 is named as unsent: $notice", notice.contains("Die letzte Datei wurde nicht gesendet"))
        assertFalse("must not lump file 2 in with unsent files: $notice",
            notice.contains("die übrigen Dateien dieses Einzugs wurden nicht gesendet"))
    }

    @Test
    fun unconfirmedCancelDuringSecondApprovalKeepsPartialProgress() {
        val items = listOf(
            CollectionItem(11L, 1_250, "Beitrag", false),
            CollectionItem(12L, 2_000, "Beitrag", false),
            CollectionItem(13L, 3_000, "Beitrag", false),
        )
        val files = listOf(
            DebitFile("1.xml", MandateScheme.Core, "FRST", 1, 1_250, "<p1/>", listOf(11L)),
            DebitFile("2.xml", MandateScheme.Core, "FRST", 1, 2_000, "<p2/>", listOf(12L)),
            DebitFile("3.xml", MandateScheme.Core, "FRST", 1, 3_000, "<p3/>", listOf(13L)),
        )
        val vault = FakeDebitVault(
            current = snapshot(mandateIds = listOf("11", "12", "13")),
            buildResult = files,
            startStep = { index ->
                if (index == 0) {
                    TransferStep.Finished(TransferOutcome(instant = false, endToEndId = "e2e-1", recordError = null))
                } else push(expiresInSeconds = null)
            },
            cancelOutcome = TransferCancel.Unknown(unclearReason),
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(vault.current, vault)
        vault.current = snapshot(unclearDue = due, mandateIds = listOf("11", "12", "13"))
        submit(vm, vault, items, files)
        awaitUntil { vault.debitBegins.size >= 2 && vm.state.value.transferChallenge != null }

        vm.cancelTransfer()
        awaitUntil { vm.state.value.transferDone?.contains("Datei 2 von 3") == true }

        val notice = vm.state.value.transferDone!!
        assertDebitNotice(notice)
        assertTrue("progress from before closeTransfer is kept: $notice",
            notice.contains("1 von 3 Dateien wurden bereits eingereicht"))
        assertTrue(notice.contains("Datei 2 von 3 wurde eingereicht, ihr Status ist unklar"))
        assertTrue(notice.contains("Die letzte Datei wurde nicht gesendet"))
        assertEquals(2, vault.debitBegins.size)
    }

    @Test
    fun rejectionWithUnclearDueReloadsMandatesEvenWhenNoFileWasSubmitted() {
        lateinit var vault: FakeDebitVault
        val bankHint = "Die Bank kann den Einzug trotzdem angenommen haben. Bitte dort prüfen, " +
            "bevor Sie ihn erneut einreichen."
        vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = {
                // The core sets `unclear_due` on this refusal (refused_debit_may_be_open).
                vault.current = snapshot(unclearDue = due)
                throw IllegalStateException(bankHint)
            },
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        submit(vm, vault)

        awaitUntil { vault.reloads >= 1 && vm.state.value.data.mandates.single().unclearDue == due }
        val st = vm.state.value
        assertTrue("the bank hint is shown: ${st.collectionError}", st.collectionError?.contains(bankHint) == true)
        assertFalse("the form must not reopen with the same files", st.collectionOpen)
        assertTrue(st.collectionFiles.isEmpty())
        assertNull(st.collectionDue)
        assertNull(st.collectionLines)
        assertNull(st.collectionDraftDue)
        val notice = st.transferDone!!
        assertTrue("the refused file is counted as unclear: $notice",
            notice.contains("Datei 1 von 1 wurde eingereicht, ihr Status ist unklar"))
        assertFalse("the refused file is not called unsent: $notice", notice.contains("nicht gesendet"))
        val lines = collectionLines(st.data.mandates, "1", today)
        assertFalse("the unclear mandate is not preselected", lines.single().included)
        assertEquals(
            "Status unklar, bitte bei der Bank prüfen (fällig am ${dateFmt.format(due)})",
            lines.single().holdReason,
        )
    }

    @Test
    fun refusalWithUnclearDueOnSecondFileCountsItAsUnclearAndSafeguardIgnoresFirstFile() {
        val files = listOf(
            DebitFile("1.xml", MandateScheme.Core, "FRST", 1, 1_250, "<p1/>", listOf(11L)),
            DebitFile("2.xml", MandateScheme.Core, "FRST", 1, 2_000, "<p2/>", listOf(12L)),
        )
        val bankHint = "Die Bank kann den Einzug trotzdem angenommen haben. Bitte dort prüfen, " +
            "bevor Sie ihn erneut einreichen."
        lateinit var vault: FakeDebitVault
        vault = FakeDebitVault(
            current = snapshot(mandateIds = listOf("11", "12")),
            buildResult = files,
            startStep = { index ->
                if (index == 0) {
                    TransferStep.Finished(TransferOutcome(instant = false, endToEndId = "e2e-1", recordError = null))
                } else {
                    // Only file 1 is marked collected; the refused file's marker is missing.
                    throw IllegalStateException(bankHint)
                }
            },
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(vault.current, vault)
        vault.current = snapshot(collectedIds = setOf("11"), mandateIds = listOf("11", "12"))
        submit(
            vm, vault,
            items = listOf(
                CollectionItem(11L, 1_250, "Beitrag", false),
                CollectionItem(12L, 2_000, "Beitrag", false),
            ),
            files = files,
        )

        awaitUntil { "1" in vm.state.value.collectionUncertainAccountIds }
        val st = vm.state.value
        assertEquals(2, vault.debitBegins.size)
        assertFalse(st.collectionOpen)
        assertTrue(st.collectionFiles.isEmpty())
        assertNull(st.collectionLines)
        val notice = st.transferDone!!
        assertTrue("completed file is named: $notice",
            notice.contains("1 von 2 Dateien wurden bereits eingereicht"))
        assertTrue("refused file is unclear, not unsent: $notice",
            notice.contains("Datei 2 von 2 wurde eingereicht, ihr Status ist unklar"))
        assertFalse("no unsent-file line: $notice", notice.contains("nicht gesendet"))
        assertTrue("missing marker on the refused file locks the account: ${st.collectionError}",
            st.collectionError!!.contains("Der vorige Einzug ist beim Abgleich mit der Bank noch ungeklärt"))
    }

    @Test
    fun failedUnclearSaveOnRejectionLocksAccountAndWarns() {
        val bankHint = "Die Bank kann den Einzug trotzdem angenommen haben. Bitte dort prüfen, " +
            "bevor Sie ihn erneut einreichen."
        val vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { throw IllegalStateException(bankHint) },
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        submit(vm, vault)

        awaitUntil { "1" in vm.state.value.collectionUncertainAccountIds }
        val st = vm.state.value
        assertTrue("the bank hint is shown: ${st.collectionError}", st.collectionError?.contains(bankHint) == true)
        assertTrue("warning is surfaced: ${st.collectionError}",
            st.collectionError!!.contains("Der vorige Einzug ist beim Abgleich mit der Bank noch ungeklärt"))
        assertTrue("account is locked", "1" in st.collectionUncertainAccountIds)
    }

    @Test
    fun expiredLoginApprovalCancelledByCoreSaysNothingWasSent() {
        val vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = 0) },
            pollStep = { waiting(expiresInSeconds = 0) },
            cancelOutcome = TransferCancel.Cancelled,
            awaitsOrderApproval = false,
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        submit(vm, vault)

        vm.lastTransfer?.let { awaitUntil { it.isCompleted } }
        val st = vm.state.value
        assertEquals("cancel() was evaluated", 1, vault.cancels)
        assertDebitNotice(st.collectionError!!)
        assertTrue("nothing sent is stated: ${st.collectionError}", st.collectionError!!.contains("es wurde nichts gesendet"))
        assertFalse("no unclear warning when core cancelled: ${st.collectionError}", st.collectionError!!.contains("unklar"))
        assertTrue("the form can be reopened", st.collectionOpen)
        assertEquals(listOf(file), st.collectionFiles)
        assertNull(st.transferDone)
        assertTrue("account is not locked", st.collectionUncertainAccountIds.isEmpty())
    }

    @Test
    fun expiredLoginApprovalCancelledOnSecondFileNamesCompletedAndUnsentWithoutUnclear() {
        val files = listOf(
            DebitFile("1.xml", MandateScheme.Core, "FRST", 1, 1_250, "<p1/>", listOf(11L)),
            DebitFile("2.xml", MandateScheme.Core, "FRST", 1, 2_000, "<p2/>", listOf(12L)),
            DebitFile("3.xml", MandateScheme.Core, "FRST", 1, 3_000, "<p3/>", listOf(13L)),
        )
        val vault = FakeDebitVault(
            current = snapshot(mandateIds = listOf("11", "12", "13")),
            buildResult = files,
            startStep = { index ->
                if (index == 0) {
                    TransferStep.Finished(TransferOutcome(instant = false, endToEndId = "e2e-1", recordError = null))
                } else push(expiresInSeconds = 0)
            },
            pollStep = { waiting(expiresInSeconds = 0) },
            cancelOutcome = TransferCancel.Cancelled,
            awaitsOrderApproval = false,
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(vault.current, vault)
        submit(
            vm, vault,
            items = listOf(
                CollectionItem(11L, 1_250, "Beitrag", false),
                CollectionItem(12L, 2_000, "Beitrag", false),
                CollectionItem(13L, 3_000, "Beitrag", false),
            ),
            files = files,
        )

        awaitUntil { vault.debitBegins.size >= 2 }
        vm.lastTransfer?.let { awaitUntil { it.isCompleted } }
        val st = vm.state.value
        assertEquals("cancel() was evaluated", 1, vault.cancels)
        assertEquals("file 3 must never be sent", 2, vault.debitBegins.size)
        assertFalse(st.collectionOpen)
        assertTrue(st.collectionFiles.isEmpty())
        assertNull(st.collectionError)
        val notice = st.transferDone!!
        assertDebitNotice(notice)
        assertTrue("completed file is named: $notice", notice.contains("1 von 3 Dateien wurden bereits eingereicht"))
        assertTrue("unsent files are reported: $notice", notice.contains("Die übrigen 2 Dateien wurden nicht gesendet"))
        assertFalse("Cancelled is not 'unclear': $notice", notice.contains("Status ist unklar"))
        assertTrue("account is not locked", st.collectionUncertainAccountIds.isEmpty())
    }

    @Test
    fun expiredApprovalWithoutCancelAnswerLocksAccountAndWarns() {
        val vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = 0) },
            pollStep = { waiting(expiresInSeconds = 0) },
            cancelError = IllegalStateException("cancel() timed out"),
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        submit(vm, vault)

        awaitUntil { "1" in vm.state.value.collectionUncertainAccountIds }
        val st = vm.state.value
        assertEquals("cancel() was attempted", 1, vault.cancels)
        assertTrue("warning is surfaced: ${st.collectionError}",
            st.collectionError!!.contains("Der vorige Einzug ist beim Abgleich mit der Bank noch ungeklärt"))
        assertTrue("account is locked", "1" in st.collectionUncertainAccountIds)
        assertFalse(st.collectionOpen)
    }

    @Test
    fun failedSaveOfUnclearMarkerLocksAccountAndWarns() {
        val saveWarning = "GiroCrab konnte sich diesen Einzug nicht merken: " +
            "„Einzug vorbereiten“ warnt vor diesen Mandaten nicht."
        val vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = null) },
            cancelOutcome = TransferCancel.Unknown("$unclearReason $saveWarning"),
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        submit(vm, vault)
        awaitUntil { vm.state.value.transferChallenge != null }

        vm.cancelTransfer()
        awaitUntil { "1" in vm.state.value.collectionUncertainAccountIds }

        val st = vm.state.value
        assertTrue(st.transferDone!!.contains(saveWarning))
        assertTrue("warning is surfaced: ${st.collectionError}",
            st.collectionError!!.contains("Der vorige Einzug ist beim Abgleich mit der Bank noch ungeklärt"))
        assertTrue("account is locked", "1" in st.collectionUncertainAccountIds)
    }

    @Test
    fun failedReloadAfterExpiredApprovalLocksAccountAndWarns() {
        val vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = 0) },
            pollStep = { waiting(expiresInSeconds = 0) },
            cancelOutcome = TransferCancel.Unknown(unclearReason),
            snapshotError = IllegalStateException("Tresor konnte nicht gelesen werden"),
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        submit(vm, vault)

        awaitUntil { "1" in vm.state.value.collectionUncertainAccountIds }
        val st = vm.state.value
        assertTrue("reload error is surfaced: ${st.error}", st.error?.contains("Lastschriften laden") == true)
        assertTrue("warning is surfaced: ${st.collectionError}",
            st.collectionError!!.contains("Der vorige Einzug ist beim Abgleich mit der Bank noch ungeklärt"))
        assertTrue("account is locked", "1" in st.collectionUncertainAccountIds)
    }

    @Test
    fun staleDebitReloadAfterVaultReplacementDoesNotLockTheReplacementVault() {
        val enteredSnapshot = CountDownLatch(1)
        val releaseSnapshot = CountDownLatch(1)
        val saveWarning = "GiroCrab konnte sich diesen Einzug nicht merken: " +
            "„Einzug vorbereiten“ warnt vor diesen Mandaten nicht."
        val oldVault = object : FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = null) },
            cancelOutcome = TransferCancel.Unknown("$unclearReason $saveWarning"),
        ) {
            override fun snapshot(): VaultSnapshot {
                enteredSnapshot.countDown()
                releaseSnapshot.await()
                return super.snapshot()
            }
        }
        val replacementSnapshot = snapshot()
        val replacementVault = FakeDebitVault(current = replacementSnapshot)
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(oldVault.current, oldVault)

        val jobCaptured = CountDownLatch(1)
        var cancelJob: kotlinx.coroutines.Job? = null
        val worker = Thread {
            submit(vm, oldVault)
            awaitUntil { vm.state.value.transferChallenge != null }
            vm.cancelTransfer()
            cancelJob = vm.lastTransfer
            if (cancelJob != null) jobCaptured.countDown()
        }
        worker.start()
        try {
            assertTrue("old reload reached snapshot()", enteredSnapshot.await(3, TimeUnit.SECONDS))
            // Capture the running cancellation job before the replacement retires the old
            // transfer, then replace the vault while its reload is paused in snapshot().
            assertTrue("cancel job captured", jobCaptured.await(3, TimeUnit.SECONDS))
            vm.adoptOwnVault(replacementSnapshot, replacementVault)
        } finally {
            releaseSnapshot.countDown()
        }
        worker.join(3_000)
        assertFalse("cancel thread finished", worker.isAlive)
        kotlinx.coroutines.runBlocking { cancelJob?.join() }
        assertTrue("cancellation job captured", cancelJob != null)

        val st = vm.state.value
        assertTrue("replacement snapshot intact", st.data === replacementSnapshot)
        assertTrue("no old account lock: ${st.collectionUncertainAccountIds}",
            st.collectionUncertainAccountIds.isEmpty())
        assertNull("no old collection error: ${st.collectionError}", st.collectionError)
    }

    @Test
    fun uncertainAccountLockSurvivesProcessRestart() {
        val vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = 0) },
            pollStep = { waiting(expiresInSeconds = 0) },
            cancelError = IllegalStateException("cancel() timed out"),
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        submit(vm, vault)
        awaitUntil(10_000) { "1" in vm.state.value.collectionUncertainAccountIds }
        awaitUntil(10_000) { vault.getSetting(AppViewModel.COLLECTION_UNCERTAIN_KEY)?.split(",")?.contains("1") == true }

        val next = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        next.adoptOwnVault(vault.current, vault)
        awaitUntil(10_000) { "1" in next.state.value.collectionUncertainAccountIds }
    }

    @Test
    fun earlierSaveFailureSurvivesUnconfirmedSecondFileCancel() {
        val items = listOf(
            CollectionItem(11L, 1_250, "Beitrag", false),
            CollectionItem(12L, 2_000, "Beitrag", false),
        )
        val files = listOf(
            DebitFile("1.xml", MandateScheme.Core, "FRST", 1, 1_250, "<p1/>", listOf(11L)),
            DebitFile("2.xml", MandateScheme.Core, "FRST", 1, 2_000, "<p2/>", listOf(12L)),
        )
        val vault = FakeDebitVault(
            current = snapshot(mandateIds = listOf("11", "12")),
            buildResult = files,
            startStep = { index ->
                if (index == 0) {
                    TransferStep.Finished(
                        TransferOutcome(
                            instant = false,
                            endToEndId = "e2e-1",
                            recordError = "connte Buchung nicht speichern",
                        ),
                    )
                } else push(expiresInSeconds = 0)
            },
            pollStep = { waiting(expiresInSeconds = 0) },
            cancelOutcome = TransferCancel.Unknown(unclearReason),
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(vault.current, vault)
        submit(vm, vault, items = items, files = files)

        awaitUntil(10_000) { "1" in vm.state.value.collectionUncertainAccountIds }
        val st = vm.state.value
        assertFalse("sheet must not reopen after an unconfirmed cancel", st.collectionOpen)
        assertTrue("account is locked", "1" in st.collectionUncertainAccountIds)
        assertTrue(
            "missing marker warning is surfaced: ${st.collectionError}",
            st.collectionError?.contains("Der vorige Einzug ist beim Abgleich mit der Bank noch ungeklärt") == true,
        )
    }

    @Test
    fun abortDuringApprovalTreatsTheDebitAsUnclearAndDoesNotReofferFiles() {
        val reloadSnapshot = snapshot(unclearDue = due)
        val vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = null) },
            cancelOutcome = TransferCancel.Unknown(unclearReason),
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        submit(vm, vault)
        awaitUntil { vm.state.value.transferChallenge != null || vm.lastTransfer?.isCompleted == true }
        assertEquals(ChallengeKind.PUSH, vm.state.value.transferChallenge?.kind)

        // The core remembers the unclear collection when cancel() answers during the open approval.
        vault.current = reloadSnapshot
        vm.cancelTransfer()

        awaitUntil { vm.state.value.data.mandates.single().unclearDue == due }
        val st = vm.state.value
        assertEquals(1L, vault.cancels.toLong())
        assertFalse(st.collectionOpen)
        assertTrue(st.collectionFiles.isEmpty())
        assertNull(st.transferCancelNotice)
        assertDebitNotice(st.transferDone!!)
        assertTrue(st.transferDone!!.contains(unclearReason))
        assertFalse("no approval dialog remains", st.transferBusy)

        val lines = collectionLines(st.data.mandates, "1", today)
        assertFalse(lines.single().included)
        assertEquals(
            "Status unklar, bitte bei der Bank prüfen (fällig am ${dateFmt.format(due)})",
            lines.single().holdReason,
        )
    }

    @Test
    fun latePollAnswerAfterCancelledDebitDoesNotReopenTheApproval() {
        val pollEntered = CountDownLatch(1)
        val releasePoll = CountDownLatch(1)
        val vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = null) },
            pollStep = {
                pollEntered.countDown()
                releasePoll.await()
                waiting(expiresInSeconds = null)
            },
            cancelOutcome = TransferCancel.Unknown(unclearReason),
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        try {
            submit(vm, vault)
            assertTrue("poll was reached", pollEntered.await(3, TimeUnit.SECONDS))
            val pollDriver = requireNotNull(vm.lastTransfer) { "transfer driver missing" }
            vm.cancelTransfer()
            awaitUntil { vm.state.value.transferDone != null }
            assertNull("the approval closes on cancellation", vm.state.value.transferChallenge)
            releasePoll.countDown()
            // The retired driver must finish; waiting for it is the deterministic proof that the
            // late poll ran before the assertions (no fixed sleep).
            kotlinx.coroutines.runBlocking {
                kotlinx.coroutines.withTimeout(3_000) { pollDriver.join() }
            }
        } finally {
            releasePoll.countDown()
        }
        val st = vm.state.value
        assertNull("late poll answer must not reopen the approval sheet", st.transferChallenge)
        assertFalse("no approval is busy any more", st.transferBusy)
    }

    @Test
    fun cancellationFailedBecauseTheBankAcceptedTheDebitNamesTheCollection() {
        val vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = null) },
            cancelOutcome = TransferCancel.Failed("Die Bank hat den Einzug bereits angenommen."),
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        submit(vm, vault)
        awaitUntil { vm.state.value.transferChallenge != null || vm.lastTransfer?.isCompleted == true }

        // The core marks it collected only when the cancel lands — never wait on a value already set.
        vault.current = snapshot(lastCollected = due)
        vm.cancelTransfer()
        awaitUntil { vault.reloads >= 1 && vm.state.value.data.mandates.single().lastCollected == due && vm.state.value.transferDone != null }

        val st = vm.state.value
        assertDebitNotice(st.transferDone!!)
        assertTrue(st.transferDone!!.contains("Die Bank hat den Einzug bereits angenommen."))
        assertTrue(st.transferDone!!.contains("nicht erneut einreichen"))
        assertFalse(st.collectionOpen)
        assertTrue(st.collectionFiles.isEmpty())
        val lines = collectionLines(st.data.mandates, "1", today)
        assertFalse(lines.single().included)
        assertEquals("bereits eingereicht, fällig am ${dateFmt.format(due)}", lines.single().holdReason)
    }

    @Test
    fun debitApprovalNoticeIsDebitSpecificForEveryOutcome() {
        val expired = debitApprovalNotice(expired = true, outcome = null)
        assertDebitNotice(expired)
        assertTrue(expired.contains("Freigabe des Einzugs ist abgelaufen"))
        assertTrue(expired.contains("unklar"))

        for (outcome in listOf(
            TransferCancel.Unknown(unclearReason),
            TransferCancel.Pending("Die Bank zeigt den Auftrag noch offen."),
        )) {
            val text = debitApprovalNotice(expired = false, outcome = outcome, done = 1, total = 3)
            assertDebitNotice(text)
            assertTrue(text.contains("1 von 3 Dateien wurden bereits eingereicht"))
            assertTrue(text.contains("Datei 2 von 3 wurde eingereicht, ihr Status ist unklar"))
            assertTrue(text.contains("Die letzte Datei wurde nicht gesendet"))
            assertFalse(text.contains("übrigen Dateien dieses Einzugs wurden nicht gesendet"))
        }
        // An accepted debit has a definite status: never say both "bereits angenommen" and "unklar".
        val accepted = "Die Bank hat den Einzug bereits angenommen."
        for (text in listOf(
            debitApprovalNotice(expired = false, outcome = TransferCancel.Failed(accepted), done = 1, total = 3),
            debitApprovalNotice(expired = true, outcome = TransferCancel.Failed(accepted), done = 1, total = 3),
        )) {
            assertDebitNotice(text)
            assertTrue(text.contains(accepted))
            assertTrue("accepted file is named: $text",
                text.contains("Datei 2 von 3 wurde eingereicht und von der Bank angenommen"))
            assertFalse("no contradictory 'Status ist unklar': $text", text.contains("unklar"))
            assertTrue(text.contains("Die letzte Datei wurde nicht gesendet"))
        }
        val refusal = debitApprovalNotice(
            expired = false,
            outcome = null,
            done = 1,
            total = 2,
            refusalMessage = "Die Bank kann den Einzug trotzdem angenommen haben.",
        )
        assertDebitNotice(refusal)
        assertTrue(refusal.contains("Datei 2 von 2 wurde eingereicht, ihr Status ist unklar"))
        assertFalse("no unsent line for the refused file: $refusal", refusal.contains("nicht gesendet"))
        val moreUnsent = debitApprovalNotice(expired = false, outcome = null, done = 1, total = 4)
        assertTrue(moreUnsent.contains("Die übrigen 2 Dateien wurden nicht gesendet"))
        val partialExpired = debitApprovalNotice(expired = true, outcome = null, done = 1, total = 2)
        assertTrue(partialExpired.contains("1 von 2 Dateien wurden bereits eingereicht"))
        assertTrue(partialExpired.contains("Datei 2 von 2 wurde eingereicht, ihr Status ist unklar"))
        assertFalse("no file left unsent: $partialExpired", partialExpired.contains("nicht gesendet"))
    }

    @Test
    fun openCollectionRetriesSettingsAfterTheLoadExhaustedItsAttempts() {
        var calls = 0
        val firstCallEntered = CountDownLatch(1)
        val releaseFirstCall = CountDownLatch(1)
        val vault = object : FakeDebitVault(current = snapshot()) {
            override fun listSettings(): List<uniffi.girocrab_core.SettingEntry> {
                calls++
                if (calls == 1) {
                    firstCallEntered.countDown()
                    releaseFirstCall.await(5, TimeUnit.SECONDS)
                }
                // Three failures exhaust the initial load's retry loop (1s + 2s backoff).
                if (calls <= 3) throw IllegalStateException("Tresor vorübergehend unlesbar")
                return super.listSettings()
            }
        }
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        assertTrue("initial settings load started", firstCallEntered.await(3, TimeUnit.SECONDS))

        // While a load is active, reopening must not start a duplicate reload.
        vm.openCollection("1")
        assertEquals("no duplicate reload while the load is active", 1, calls)
        assertTrue(
            "the pending message is kept: ${vm.state.value.collectionError}",
            vm.state.value.collectionError?.contains("werden noch geladen") == true,
        )

        releaseFirstCall.countDown()
        awaitUntil(10_000) { calls >= 3 }
        awaitUntil(3_000) { vm.settingsLoad?.isActive != true }
        vm.openCollection("1")
        awaitUntil(10_000) { vm.state.value.collectionLocksLoaded }
        assertEquals("the reopened sheet loaded the locks", 4, calls)
    }

    @Test
    fun savedMergeWithFailedReloadDoesNotSubmitFilesFromBefore() {
        val vault = mergeVault()
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        awaitUntil { vm.state.value.collectionLocksLoaded }
        vm.openCollection("1")
        vm.buildCollectionFiles(1L, listOf(item), due.toString())
        vm.lastCollectionBuild?.let { awaitUntil { it.isCompleted } }
        assertEquals(listOf(file), vm.state.value.collectionFiles)

        mergeWithFailedReload(vm, vault)
        awaitUntil(10_000) { vm.settingsLoad?.isActive != true }

        vm.submitCollection(b2bConfirmed = false, pin = "")
        assertFalse("files from before the merge are not submitted", vm.state.value.transferBusy)
        assertNull(vm.lastTransfer)
    }

    @Test
    fun afterAFailedMergeReloadTheCollectionWaitsForFreshMandates() {
        val vault = mergeVault()
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        awaitUntil { vm.state.value.collectionLocksLoaded }
        mergeWithFailedReload(vm, vault)
        awaitUntil(10_000) { vm.settingsLoad?.isActive != true }

        vm.openCollection("1")
        vm.buildCollectionFiles(1L, listOf(item), due.toString())
        runBlocking { vm.lastCollectionBuild?.join() }
        assertEquals("no files from the outdated mandates", 0, vault.buildCalls.size)

        vault.snapshotError = null
        vm.openCollection("1")
        awaitUntil(10_000) { vm.state.value.collectionLocksLoaded }

        val line = collectionLines(vm.state.value.data.mandates, "1", today).single()
        assertFalse("the unclear mandate of the other device is not preselected", line.included)
        assertNull("the loading message is gone", vm.state.value.collectionError)
        vm.buildCollectionFiles(1L, listOf(item), due.toString())
        vm.lastCollectionBuild?.let { awaitUntil { it.isCompleted } }
        assertEquals("a deliberate collection is possible again", listOf(file), vm.state.value.collectionFiles)
    }

    @Test
    fun privacyModeDuringAnOpenApprovalLocksTheAccountAndReloadsTheMandates() {
        val noted = snapshot(unclearDue = due)
        val vault = object : FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = null) },
            pollStep = { waiting(expiresInSeconds = null) },
        ) {
            // The core notes the unclear collection when the session ends.
            override fun snapshot(): VaultSnapshot {
                if (closes > 0) current = noted
                return super.snapshot()
            }
        }
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        submit(vm, vault)
        awaitUntil { vm.state.value.transferChallenge != null }

        vm.togglePrivacy()

        val st = vm.state.value
        assertTrue("the account is locked at once", "1" in st.collectionUncertainAccountIds)
        assertTrue("the message names the unclear outcome: ${st.error}", st.error?.contains("unklar") == true)
        listOf("Girokonto", "Vattenfall", "DE", "12,50").forEach {
            assertFalse("no account data or amount in privacy mode: ${st.error}", st.error!!.contains(it))
        }
        awaitUntil(5_000) { vm.state.value.data === noted }
        awaitUntil { vault.settings[AppViewModel.COLLECTION_UNCERTAIN_KEY] == "1" }

        vm.togglePrivacy()
        vm.openCollection("1")
        vm.buildCollectionFiles(1L, listOf(item), due.toString())
        runBlocking { vm.lastCollectionBuild?.join() }
        assertEquals("the same mandates cannot be prepared again", 1, vault.buildCalls.size)
    }

    @Test
    fun interruptedCollectionStaysBlockedUntilItsSessionEndsAndThenUnlocksAfterTheCheck() {
        val pollEntered = CountDownLatch(1)
        val releasePoll = CountDownLatch(1)
        val noted = snapshot(unclearDue = due)
        val vault = openPollVault(pollEntered, releasePoll, noted)
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        try {
            submit(vm, vault)
            assertTrue("poll was reached", pollEntered.await(3, TimeUnit.SECONDS))
            vm.togglePrivacy()
            vm.togglePrivacy()
            vm.openCollection("1")
            assertTrue("1" in vm.state.value.collectionUncertainAccountIds)
            assertFalse("the mandates wait for the end of the session", vm.state.value.collectionLocksLoaded)
        } finally {
            releasePoll.countDown()
        }
        awaitUntil(5_000) { vm.state.value.collectionLocksLoaded }
        assertTrue("the mandates were read after the session ended", vm.state.value.data === noted)
        assertTrue("1" in vm.state.value.collectionUncertainAccountIds)

        vm.acknowledgeCollectionUnknown()
        awaitUntil { "1" !in vm.state.value.collectionUncertainAccountIds }
        assertFalse(collectionLines(vm.state.value.data.mandates, "1", today).single().included)
        vm.buildCollectionFiles(1L, listOf(item), due.toString())
        vm.lastCollectionBuild?.let { awaitUntil { it.isCompleted } }
        assertEquals("a checked account can collect again", listOf(file), vm.state.value.collectionFiles)
    }

    @Test
    fun returningFromTheDemoWaitsForTheInterruptedBankCallToo() {
        val pollEntered = CountDownLatch(1)
        val releasePoll = CountDownLatch(1)
        val noted = snapshot(unclearDue = due)
        val vault = openPollVault(pollEntered, releasePoll, noted)
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        try {
            submit(vm, vault)
            assertTrue("poll was reached", pollEntered.await(3, TimeUnit.SECONDS))
            vm.togglePrivacy()
            vm.togglePrivacy()
            vm.showDemo()
            awaitUntil { vm.state.value.vaultState == VaultState.Demo }
            vm.showOwnVault()
            // Without the wait this read ends at once and releases the collection.
            runBlocking { withTimeoutOrNull(1_000) { vm.settingsLoad?.join() } }

            vm.openCollection("1")
            vm.acknowledgeCollectionUnknown()
            awaitUntil { "1" !in vm.state.value.collectionUncertainAccountIds }
            vm.buildCollectionFiles(1L, listOf(item), due.toString())
            runBlocking { vm.lastCollectionBuild?.join() }
            assertEquals("no files while the bank call is open", 1, vault.buildCalls.size)
        } finally {
            releasePoll.countDown()
        }
        awaitUntil(5_000) { vm.state.value.collectionLocksLoaded }
        assertTrue("the mandates were read after the session ended", vm.state.value.data === noted)
        assertFalse(collectionLines(vm.state.value.data.mandates, "1", today).single().included)
        vm.buildCollectionFiles(1L, listOf(item), due.toString())
        runBlocking { vm.lastCollectionBuild?.join() }
        assertEquals("a deliberate collection is possible again", 2, vault.buildCalls.size)
    }

    @Test
    fun anotherVaultDoesNotWaitForTheInterruptedBankCall() {
        val pollEntered = CountDownLatch(1)
        val releasePoll = CountDownLatch(1)
        val vault = openPollVault(pollEntered, releasePoll, snapshot())
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        try {
            submit(vm, vault)
            assertTrue("poll was reached", pollEntered.await(3, TimeUnit.SECONDS))
            vm.togglePrivacy()
            vm.adoptOwnVault(snapshot(), FakeDebitVault(current = snapshot()))
            awaitUntil { vm.state.value.collectionLocksLoaded }
        } finally {
            releasePoll.countDown()
        }
    }

    @Test
    fun privacyModeBeforeAnythingWasSentDoesNotLockTheAccount() {
        val code = TransferStep.NeedsChallenge(
            TransferChallenge(ChallengeKind.CODE, "TAN", "TAN eingeben", "smsTAN", null, null, null, 1),
        )
        // The login approval in the bank's app, and a TAN of the order nobody has typed yet.
        listOf(push(expiresInSeconds = null) to false, code to true).forEach { (step, orderApproval) ->
            val vault = FakeDebitVault(
                current = snapshot(),
                buildResult = listOf(file),
                startStep = { step },
                pollStep = { waiting(expiresInSeconds = null) },
                awaitsOrderApproval = orderApproval,
            )
            val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
            vm.adoptOwnVault(snapshot(), vault)
            submit(vm, vault)
            awaitUntil { vm.state.value.transferChallenge != null }

            vm.togglePrivacy()

            assertTrue("nothing was sent", vm.state.value.collectionUncertainAccountIds.isEmpty())
            assertTrue(vm.state.value.collectionLocksLoaded)
            assertEquals("Im Datenschutzmodus lassen sich keine Zahlungen senden.", vm.state.value.error)
        }
    }

    @Test
    fun privacyModeAfterAnAcceptedFileReloadsTheMandatesWithoutLock() {
        val files = listOf(
            file,
            DebitFile("2.xml", MandateScheme.Core, "FRST", 1, 2_000, "<p2/>", listOf(12L)),
        )
        val ids = listOf("11", "12")
        val collected = snapshot(mandateIds = ids, collectedIds = setOf("11"))
        val vault = FakeDebitVault(
            current = snapshot(mandateIds = ids),
            buildResult = files,
            startStep = { index ->
                if (index == 0) {
                    TransferStep.Finished(TransferOutcome(instant = false, endToEndId = "e2e-1", recordError = null))
                } else push(expiresInSeconds = null)
            },
            pollStep = { waiting(expiresInSeconds = null) },
            awaitsOrderApproval = false,
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(vault.current, vault)
        submit(vm, vault, items = listOf(item, CollectionItem(12L, 2_000, "Beitrag", false)), files = files)
        awaitUntil { vault.debitBegins.size == 2 && vm.state.value.transferChallenge != null }
        vault.current = collected

        vm.togglePrivacy()

        assertTrue(
            "the accepted file is named: ${vm.state.value.error}",
            vm.state.value.error?.contains("1 von 2") == true,
        )
        assertTrue(vm.state.value.collectionUncertainAccountIds.isEmpty())
        awaitUntil(5_000) { vm.state.value.data === collected && vm.state.value.collectionLocksLoaded }
    }

    @Test
    fun demoReplacingARunningCollectionKeepsTheAccountLocked() {
        val demoEntered = CountDownLatch(1)
        val releaseDemo = CountDownLatch(1)
        val core = object : CoreBridge by DefaultCoreBridge() {
            override fun demoSnapshot(): VaultSnapshot {
                demoEntered.countDown()
                releaseDemo.await(10, TimeUnit.SECONDS)
                return VaultSnapshot()
            }
        }
        val noted = snapshot(unclearDue = due)
        val vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = null) },
            pollStep = { waiting(expiresInSeconds = null) },
        )
        val vm = AppViewModel(core = core, ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        awaitUntil { vm.state.value.collectionLocksLoaded }
        vm.showDemo()
        assertTrue(demoEntered.await(3, TimeUnit.SECONDS))
        submit(vm, vault)
        awaitUntil { vm.state.value.transferChallenge != null }
        vault.current = noted
        releaseDemo.countDown()
        awaitUntil { vm.state.value.vaultState == VaultState.Demo }

        vm.showOwnVault()
        assertTrue("1" in vm.state.value.collectionUncertainAccountIds)
        awaitUntil(5_000) { vm.state.value.collectionLocksLoaded }
        assertTrue("the own vault shows fresh mandates", vm.state.value.data === noted)
    }

    @Test
    fun refusedFileWithOneUnmarkedMandateLocksTheAccount() {
        val items = listOf(item, CollectionItem(12L, 2_000, "Beitrag", false))
        val both = DebitFile("pain008.xml", MandateScheme.Core, "FRST", 2, 3_250, "<pain/>", listOf(11L, 12L))
        val all = snapshot(mandateIds = listOf("11", "12"))
        // 11 was unclear before and ticked again on purpose; the core could not save the marker for 12.
        val onlyOld = all.copy(
            mandates = all.mandates.map {
                if (it.id == "11") it.copy(unclearDue = due, unclearDues = listOf(due)) else it
            },
        )
        val vault = FakeDebitVault(
            current = onlyOld,
            buildResult = listOf(both),
            startStep = {
                throw IllegalStateException("Abgelehnt. Die Bank kann den Einzug trotzdem angenommen haben.")
            },
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(onlyOld, vault)
        submit(vm, vault, items = items, files = listOf(both))
        runBlocking { vm.lastTransfer?.join() }

        assertTrue("mandate 12 would be preselected again", "1" in vm.state.value.collectionUncertainAccountIds)
    }

    @Test
    fun reconcilingHintGivesWayToTheCurrentStateAndOtherErrorsStay() {
        val notSaved = "GiroCrab konnte sich diesen Einzug nicht merken."
        // reason of the unconfirmed cancellation, creditor id readable, what the sheet says in the end
        listOf(
            Triple(unclearReason, true, null),
            Triple(notSaved, true, "noch ungeklärt"),
            Triple(unclearReason, false, "Gläubiger-ID nicht lesbar"),
        ).forEach { (reason, creditorReadable, expected) ->
            val enteredSnapshot = CountDownLatch(1)
            val releaseSnapshot = CountDownLatch(1)
            val vault = object : FakeDebitVault(
                current = snapshot(),
                buildResult = listOf(file),
                startStep = { push(expiresInSeconds = 0) },
                pollStep = { waiting(expiresInSeconds = 0) },
                cancelOutcome = TransferCancel.Unknown(reason),
            ) {
                override fun snapshot(): VaultSnapshot {
                    enteredSnapshot.countDown()
                    releaseSnapshot.await(5, TimeUnit.SECONDS)
                    return super.snapshot()
                }
                override fun creditorId(accountId: Long): String =
                    if (creditorReadable || enteredSnapshot.count > 0) super.creditorId(accountId)
                    else throw IllegalStateException("Gläubiger-ID nicht lesbar")
            }
            val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
            vm.adoptOwnVault(snapshot(), vault)
            try {
                submit(vm, vault)
                assertTrue("reload reached snapshot()", enteredSnapshot.await(3, TimeUnit.SECONDS))
                vm.openCollection("1")
                if (creditorReadable) {
                    assertTrue(vm.state.value.collectionError?.contains("wird noch mit dem Tresor abgeglichen") == true)
                }
            } finally {
                releaseSnapshot.countDown()
            }
            runBlocking { vm.lastTransfer?.join() }
            val shown = vm.state.value.collectionError
            assertFalse("the hint is gone: $shown", shown?.contains("abgeglichen") == true)
            if (expected == null) assertNull(shown) else assertTrue("$expected: $shown", shown?.contains(expected) == true)
        }
    }

    @Test
    fun privacyModeDoesNotStopTheReloadAfterAnUnknownOutcome() {
        val enteredSnapshot = CountDownLatch(1)
        val releaseSnapshot = CountDownLatch(1)
        val noted = snapshot(unclearDue = due)
        val vault = object : FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { TransferStep.OutcomeUnknown("Keine Antwort der Bank.", "GC1") },
        ) {
            override fun snapshot(): VaultSnapshot {
                enteredSnapshot.countDown()
                releaseSnapshot.await(5, TimeUnit.SECONDS)
                current = noted
                return super.snapshot()
            }
        }
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        try {
            submit(vm, vault)
            assertTrue("reload reached snapshot()", enteredSnapshot.await(3, TimeUnit.SECONDS))
            val driver = vm.lastTransfer
            vm.togglePrivacy()
            releaseSnapshot.countDown()
            runBlocking { driver?.join() }
        } finally {
            releaseSnapshot.countDown()
        }
        assertTrue("the unclear mandate is shown", vm.state.value.data === noted)
        assertTrue("1" in vm.state.value.collectionUncertainAccountIds)
    }

    @Test
    fun afterAFailedReloadAReleasedAccountStillWaitsForFreshMandates() {
        val vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = 0) },
            pollStep = { waiting(expiresInSeconds = 0) },
            cancelOutcome = TransferCancel.Unknown(unclearReason),
            snapshotError = IllegalStateException("Tresor konnte nicht gelesen werden"),
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        submit(vm, vault)
        runBlocking { vm.lastTransfer?.join() }
        vault.current = snapshot(unclearDue = due)
        vm.acknowledgeCollectionUnknown()
        awaitUntil { "1" !in vm.state.value.collectionUncertainAccountIds }

        vm.buildCollectionFiles(1L, listOf(item), due.toString())
        runBlocking { vm.lastCollectionBuild?.join() }
        assertEquals("no files from the outdated mandates", 1, vault.buildCalls.size)

        // The refused attempt has started a new read: it succeeds without reopening the sheet.
        vault.snapshotError = null
        awaitUntil(10_000) { vm.state.value.collectionLocksLoaded }
        assertFalse(collectionLines(vm.state.value.data.mandates, "1", today).single().included)
        vm.buildCollectionFiles(1L, listOf(item), due.toString())
        runBlocking { vm.lastCollectionBuild?.join() }
        assertEquals("a deliberate collection is possible again", 2, vault.buildCalls.size)
    }

    @Test
    fun fallbackLockIsKeptWhenTheReloadEndsBehindTheDemo() {
        val enteredSnapshot = CountDownLatch(1)
        val releaseSnapshot = CountDownLatch(1)
        val vault = object : FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = 0) },
            pollStep = { waiting(expiresInSeconds = 0) },
            cancelOutcome = TransferCancel.Unknown("GiroCrab konnte sich diesen Einzug nicht merken."),
        ) {
            override fun snapshot(): VaultSnapshot {
                enteredSnapshot.countDown()
                releaseSnapshot.await(5, TimeUnit.SECONDS)
                return super.snapshot()
            }
        }
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        try {
            submit(vm, vault)
            assertTrue("reload reached snapshot()", enteredSnapshot.await(3, TimeUnit.SECONDS))
            val driver = vm.lastTransfer
            vm.showDemo()
            awaitUntil { vm.state.value.vaultState == VaultState.Demo }
            releaseSnapshot.countDown()
            runBlocking { driver?.join() }
        } finally {
            releaseSnapshot.countDown()
        }
        assertEquals("stored behind the demo", "1", vault.settings[AppViewModel.COLLECTION_UNCERTAIN_KEY])
        // Android ends the app before the return: a new one only knows what the vault holds.
        val restarted = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        restarted.adoptOwnVault(snapshot(), vault)
        awaitUntil(5_000) { restarted.state.value.collectionLocksLoaded }
        assertTrue("1" in restarted.state.value.collectionUncertainAccountIds)

        vm.showOwnVault()
        awaitUntil(5_000) { vm.state.value.collectionLocksLoaded }
        assertTrue("the mandate has no marker, only the lock", "1" in vm.state.value.collectionUncertainAccountIds)
    }

    @Test
    fun interruptedCollectionStoresItsLockBehindTheDemoWhenAnotherWriteWasFirst() {
        val demoEntered = CountDownLatch(1)
        val releaseDemo = CountDownLatch(1)
        val mergeEntered = CountDownLatch(1)
        val releaseMerge = CountDownLatch(1)
        val core = object : CoreBridge by DefaultCoreBridge() {
            override fun demoSnapshot(): VaultSnapshot {
                demoEntered.countDown()
                releaseDemo.await(10, TimeUnit.SECONDS)
                return VaultSnapshot()
            }
        }
        val vault = object : FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = null) },
            pollStep = { waiting(expiresInSeconds = null) },
        ) {
            override fun mergePeerSnapshot(otherPath: String): CoreMergeStats {
                mergeEntered.countDown()
                releaseMerge.await(10, TimeUnit.SECONDS)
                throw IllegalStateException("Datei beschädigt")
            }
        }
        val vm = AppViewModel(core = core, ioDispatcher = Dispatchers.IO)
        vm.adoptOwnVault(snapshot(), vault)
        awaitUntil { vm.state.value.collectionLocksLoaded }
        try {
            vm.showDemo()
            assertTrue(demoEntered.await(3, TimeUnit.SECONDS))
            submit(vm, vault)
            awaitUntil { vm.state.value.transferChallenge != null }
            stageMerge(vm)
            vm.confirmMerge()
            assertTrue("the merge holds the write lock", mergeEntered.await(3, TimeUnit.SECONDS))
            releaseDemo.countDown()
            awaitUntil { vm.state.value.vaultState == VaultState.Demo }
            assertNull(vault.settings[AppViewModel.COLLECTION_UNCERTAIN_KEY])
        } finally {
            releaseDemo.countDown()
            releaseMerge.countDown()
        }
        awaitUntil { vault.settings[AppViewModel.COLLECTION_UNCERTAIN_KEY] == "1" }
    }

    @Test
    fun aFailedMergeDoesNotReleaseACollectionInterruptedMeanwhile() {
        val mergeEntered = CountDownLatch(1)
        val releaseMerge = CountDownLatch(1)
        val releaseSettings = CountDownLatch(1)
        val vault = object : FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = null) },
            pollStep = { waiting(expiresInSeconds = null) },
        ) {
            override fun mergePeerSnapshot(otherPath: String): CoreMergeStats {
                mergeEntered.countDown()
                releaseMerge.await(5, TimeUnit.SECONDS)
                throw IllegalStateException("Datei beschädigt")
            }
            override fun listSettings(): List<uniffi.girocrab_core.SettingEntry> {
                if (mergeEntered.count == 0L) releaseSettings.await(5, TimeUnit.SECONDS)
                return super.listSettings()
            }
        }
        val vm = AppViewModel(ioDispatcher = Dispatchers.IO)
        vm.adoptOwnVault(snapshot(), vault)
        try {
            submit(vm, vault)
            awaitUntil { vm.state.value.transferChallenge != null }
            stageMerge(vm)
            vm.confirmMerge()
            assertTrue("merge is running", mergeEntered.await(3, TimeUnit.SECONDS))
            vm.togglePrivacy()
            releaseMerge.countDown()
            awaitUntil { vm.merge.value.error != null }
            assertFalse("the interrupted collection waits for fresh mandates", vm.state.value.collectionLocksLoaded)
        } finally {
            releaseMerge.countDown()
            releaseSettings.countDown()
        }
        awaitUntil(5_000) { vm.state.value.collectionLocksLoaded }
    }

    /** A bank call that stays open until [release]; only then does the vault hold [noted]. */
    private fun openPollVault(entered: CountDownLatch, release: CountDownLatch, noted: VaultSnapshot) =
        object : FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = null) },
            pollStep = {
                entered.countDown()
                release.await(10, TimeUnit.SECONDS)
                waiting(expiresInSeconds = null)
            },
            // Like the core: no approval is reported while a step is under way.
            awaitsOrderApproval = false,
        ) {
            override fun snapshot(): VaultSnapshot {
                if (release.count == 0L) current = noted
                return super.snapshot()
            }
        }

    /** The other device brings an unclear collection; the merge is saved, reading it back fails. */
    private fun mergeVault() = object : FakeDebitVault(current = snapshot(), buildResult = listOf(file)) {
        override fun mergePeerSnapshot(otherPath: String): CoreMergeStats {
            current = snapshot(unclearDue = due)
            return CoreMergeStats(changes = 1)
        }
    }

    /** Choosing the file needs an Android context: start with the staged copy. */
    private fun stageMerge(vm: AppViewModel) {
        val staged = File.createTempFile("girocrab-merge-", ".girocrab").apply { writeText("anderer-tresor") }
        AppViewModel::class.java.getDeclaredField("pendingMergeFile").apply { isAccessible = true }.set(vm, staged)
    }

    private fun mergeWithFailedReload(vm: AppViewModel, vault: FakeDebitVault) {
        stageMerge(vm)
        vault.snapshotError = IllegalStateException("Anzeige kaputt")
        vm.confirmMerge()
        awaitUntil { vm.mergeJob?.isCompleted == true }
        assertTrue(vm.merge.value.error?.contains("Anzeige ließ sich nicht neu laden") == true)
    }

    private fun assertDebitNotice(text: String) {
        assertTrue("notice must speak of a collection: $text", text.contains("Einzug"))
        assertFalse("notice must not mention a transfer: $text", text.contains("Überweisung"))
        assertFalse("notice must not ask to restart: $text", text.contains("neu starten"))
    }

    private fun submit(
        vm: AppViewModel,
        vault: FakeDebitVault,
        items: List<CollectionItem> = listOf(item),
        files: List<DebitFile> = listOf(file),
        accountId: String = "1",
    ) {
        awaitUntil { vm.state.value.collectionLocksLoaded }
        vm.openCollection(accountId)
        vm.buildCollectionFiles(accountId.toLong(), items, due.toString())
        vm.lastCollectionBuild?.let { awaitUntil { it.isCompleted } }
        assertEquals(files, vm.state.value.collectionFiles)
        vm.submitCollection(b2bConfirmed = false, pin = "")
        awaitUntil { vault.debitBegins.isNotEmpty() || vm.lastTransfer?.isCompleted == true }
    }

    private fun push(expiresInSeconds: Int?) = TransferStep.NeedsChallenge(
        TransferChallenge(ChallengeKind.PUSH, "Freigabe", "App-Freigabe", "pushTAN", null, null, expiresInSeconds, 1),
    )

    private fun waiting(expiresInSeconds: Int?) = TransferStep.StillWaiting(
        TransferChallenge(ChallengeKind.PUSH, "Freigabe", "App-Freigabe", "pushTAN", null, null, expiresInSeconds, 1),
    )

    private fun awaitUntil(timeoutMs: Long = 3_000, condition: () -> Boolean) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (condition()) return
            Thread.sleep(10)
        }
        throw AssertionError("condition not reached within $timeoutMs ms")
    }

    private fun snapshot(
        lastCollected: LocalDate? = null,
        unclearDue: LocalDate? = null,
        unclearDues: List<LocalDate> = if (unclearDue != null) listOf(unclearDue) else emptyList(),
        mandateIds: List<String> = listOf("11"),
        collectedIds: Set<String> = emptySet(),
        accountIds: List<String> = listOf("1"),
        mandateAccountId: String = "1",
    ) = VaultSnapshot(
        accounts = accountIds.map { id ->
            Account(
                id = id,
                groupId = "g",
                bankName = "Musterbank",
                name = "Girokonto $id",
                iban = "DE89370400440532013000",
                kind = AccountKind.Giro,
                balanceCents = 0,
                connector = ConnectorKind.FinTS,
            )
        },
        mandates = mandateIds.map { id ->
            DirectDebitMandate(
                id = id,
                accountId = mandateAccountId,
                debtorName = "Vattenfall",
                debtorIban = "DE44500105175407324931",
                reference = "M-$id",
                signedDate = today.minusYears(1),
                scheme = MandateScheme.Core,
                oneOff = false,
                defaultAmountCents = 1_250,
                defaultPurpose = "Beitrag",
                note = "",
                active = true,
                lastCollected = if (id in collectedIds) due else lastCollected,
                nextSequence = "FRST",
                unclearDue = unclearDue,
                unclearDues = unclearDues,
            )
        },
    )
}
