package de.girocrab.app.model

import de.girocrab.app.security.ChallengeKind
import de.girocrab.app.security.CollectionItem
import de.girocrab.app.security.DebitFile
import de.girocrab.app.security.TransferCancel
import de.girocrab.app.security.TransferChallenge
import de.girocrab.app.security.TransferStep
import de.girocrab.app.ui.screens.collectionLines
import de.girocrab.app.ui.screens.dateFmt
import java.time.LocalDate
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Synthetic regression tests for the collection approval expiry and abort paths (#4080). */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class DebitApprovalExpiryTest {

    private val today = LocalDate.parse("2026-12-27")
    private val due = today.plusDays(5)
    private val item = CollectionItem(mandateId = 11L, amountCents = 1_250, purpose = "Beitrag", lastCollection = false)
    private val file = DebitFile("pain008.xml", MandateScheme.Core, "FRST", 1, 1_250, "<pain/>", listOf(11L))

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
            cancelOutcome = TransferCancel.Unknown("Der Einzug kann bei der Bank schon freigegeben sein."),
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
    fun abortDuringApprovalTreatsTheDebitAsUnclearAndDoesNotReofferFiles() {
        val reloadSnapshot = snapshot(unclearDue = due)
        val vault = FakeDebitVault(
            current = snapshot(),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = null) },
            cancelOutcome = TransferCancel.Unknown("Der Einzug kann bei der Bank schon freigegeben sein."),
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
        assertTrue(st.transferDone!!.contains("Der Einzug kann bei der Bank schon freigegeben sein."))
        assertFalse("no approval dialog remains", st.transferBusy)

        val lines = collectionLines(st.data.mandates, "1", today)
        assertFalse(lines.single().included)
        assertEquals(
            "Status unklar, bitte bei der Bank prüfen (fällig am ${dateFmt.format(due)})",
            lines.single().holdReason,
        )
    }

    @Test
    fun cancellationFailedBecauseTheBankAcceptedTheDebitNamesTheCollection() {
        val vault = FakeDebitVault(
            current = snapshot(lastCollected = due),
            buildResult = listOf(file),
            startStep = { push(expiresInSeconds = null) },
            cancelOutcome = TransferCancel.Failed("Die Bank hat den Einzug bereits angenommen."),
        )
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(snapshot(), vault)
        submit(vm, vault)
        awaitUntil { vm.state.value.transferChallenge != null || vm.lastTransfer?.isCompleted == true }

        vm.cancelTransfer()
        awaitUntil { vm.state.value.data.mandates.single().lastCollected == due }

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
            TransferCancel.Unknown("Der Einzug kann bei der Bank schon freigegeben sein."),
            TransferCancel.Pending("Die Bank zeigt den Auftrag noch offen."),
            TransferCancel.Failed("Die Bank hat den Einzug bereits angenommen."),
        )) {
            val text = debitApprovalNotice(expired = false, outcome = outcome, done = 1, total = 2)
            assertDebitNotice(text)
            assertTrue(text.contains("Die ersten 1 von 2 Dateien wurden bereits eingereicht"))
            assertTrue(text.contains("übrigen Dateien dieses Einzugs wurden nicht gesendet"))
        }
        assertTrue(debitApprovalNotice(expired = true, outcome = null, done = 1, total = 2)
            .contains("Die ersten 1 von 2 Dateien wurden bereits eingereicht"))
    }

    private fun assertDebitNotice(text: String) {
        assertTrue("notice must speak of a collection: $text", text.contains("Einzug"))
        assertFalse("notice must not mention a transfer: $text", text.contains("Überweisung"))
        assertFalse("notice must not ask to restart: $text", text.contains("neu starten"))
    }

    private fun submit(vm: AppViewModel, vault: FakeDebitVault) {
        vm.openCollection("1")
        vm.buildCollectionFiles(1L, listOf(item), due.toString())
        vm.lastCollectionBuild?.let { awaitUntil { it.isCompleted } }
        assertEquals(listOf(file), vm.state.value.collectionFiles)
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
    ) = VaultSnapshot(
        accounts = listOf(
            Account(
                id = "1",
                groupId = "g",
                bankName = "Musterbank",
                name = "Girokonto",
                iban = "DE89370400440532013000",
                kind = AccountKind.Giro,
                balanceCents = 0,
                connector = ConnectorKind.FinTS,
            ),
        ),
        mandates = listOf(
            DirectDebitMandate(
                id = "11",
                accountId = "1",
                debtorName = "Vattenfall",
                debtorIban = "DE44500105175407324931",
                reference = "M-11",
                signedDate = today.minusYears(1),
                scheme = MandateScheme.Core,
                oneOff = false,
                defaultAmountCents = 1_250,
                defaultPurpose = "Beitrag",
                note = "",
                active = true,
                lastCollected = lastCollected,
                nextSequence = "FRST",
                unclearDue = unclearDue,
            ),
        ),
    )
}
