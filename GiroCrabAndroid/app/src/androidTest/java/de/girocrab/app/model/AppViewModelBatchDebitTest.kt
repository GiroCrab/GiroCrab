package de.girocrab.app.model

import android.os.Looper
import de.girocrab.app.security.BatchPayment
import de.girocrab.app.security.BatchTransferRequest
import de.girocrab.app.security.ChallengeKind
import de.girocrab.app.security.CollectionItem
import de.girocrab.app.security.DebitFile
import de.girocrab.app.security.DirectDebitRequest
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.PayeeCheck
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.TransferCancel
import de.girocrab.app.security.TransferChallenge
import de.girocrab.app.security.TransferOutcome
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import de.girocrab.app.security.TransferStep
import de.girocrab.app.ui.screens.BatchRowDraft
import de.girocrab.app.ui.screens.BatchTransferDraft
import java.time.LocalDate
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.girocrab_core.Booking as CoreBooking
import uniffi.girocrab_core.BookingDirection as CoreBookingDirection
import uniffi.girocrab_core.BookingFilter as CoreBookingFilter
import uniffi.girocrab_core.Category as CoreCategory
import uniffi.girocrab_core.KnownRecipient as CoreKnownRecipient
import uniffi.girocrab_core.PeriodCashflow as CorePeriodCashflow
import uniffi.girocrab_core.PeriodGranularity as CorePeriodGranularity
import uniffi.girocrab_core.Rule as CoreRule
import uniffi.girocrab_core.RuleSkips as CoreRuleSkips

/**
 * Block 4.4: batch transfer and direct-debit submission on the shared TAN rail. The ViewModel only
 * walks the core's state machine; these tests pin the guards (generation, vault, privacy), the
 * multi-file loop with one TAN per file, and the endings that must not look like success.
 */
class AppViewModelBatchDebitTest {

    private val accountIban = "DE89370400440532013000"
    private val debtorIban = "DE44500105175407324931"

    @Test
    fun aBatchTransferRunsThroughTheSharedTanRail() {
        val vm = AppViewModel()
        val vault = PaymentVault(
            current = snapshot(),
            batchSteps = listOf(
                TransferStep.NeedsChallenge(challenge(ChallengeKind.CODE)),
                TransferStep.Finished(TransferOutcome(instant = false, endToEndId = "GC1", recordError = null)),
            ),
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }
        val draft = BatchTransferDraft(
            accountId = "1",
            rows = listOf(
                BatchRowDraft(name = "Anna Becker", iban = accountIban, amountText = "12,50", purpose = "Beitrag"),
                BatchRowDraft(name = "Jonas Fischer", iban = debtorIban, amountText = "30,00", purpose = "Beitrag 2"),
            ),
            batchBooking = false,
            executionDate = LocalDate.parse("2026-12-30"),
        )

        vm.startBatchTransfer(draft, "1234")
        await(vm)

        assertEquals("one batch request reached the core", 1, vault.batchBegins.size)
        val request = vault.batchBegins.single()
        assertEquals(1L, request.accountId)
        assertEquals(2, request.payments.size)
        assertEquals("Anna Becker", request.payments[0].name)
        assertEquals(accountIban, request.payments[0].iban)
        assertEquals(1250L, request.payments[0].amountCents)
        assertNull("an empty BIC stays optional", request.payments[0].bic)
        assertEquals("Beitrag 2", request.payments[1].purpose)
        assertFalse("separate bookings were chosen", request.batchBooking)
        assertEquals("2026-12-30", request.executionDate)
        assertEquals(listOf("1234"), vault.batchSecrets)
        assertEquals(ChallengeKind.CODE, vm.state.value.transferChallenge?.kind)
        assertFalse("waiting for the code is not busy", vm.state.value.transferBusy)

        vm.submitTransferCode("654321")
        await(vm)

        assertEquals(listOf("654321"), vault.codes)
        assertEquals("Sammelüberweisung freigegeben und vorgemerkt", vm.state.value.transferDone)
        assertNull(vm.state.value.error)
        assertTrue("the booking list was reloaded from the core", vault.reloads >= 1)
        assertTrue("the finished session was closed", vault.closes >= 1)
    }

    @Test
    fun theCoresBatchRefusalIsShownAndNoRunStaysOpen() {
        val vm = AppViewModel()
        val vault = PaymentVault(
            current = snapshot(),
            batchError = IllegalStateException("Zahlung 2: Die Empfänger-IBAN ist ungültig."),
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }

        vm.startBatchTransfer(draft(), "1234")
        await(vm)

        val error = vm.state.value.error
        assertNotNull(error)
        assertTrue("unexpected message: $error", error!!.contains("Zahlung 2: Die Empfänger-IBAN ist ungültig."))
        assertFalse(vm.state.value.transferBusy)
        assertNull(vm.state.value.transferChallenge)
        assertNull(vm.state.value.transferDone)
    }

    @Test
    fun aBatchDraftProblemNeverReachesTheBank() {
        val vm = AppViewModel()
        val vault = PaymentVault(current = snapshot())
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }

        vm.startBatchTransfer(
            draft(rows = listOf(BatchRowDraft(name = "Anna", iban = "DE00370400440532013000", amountText = "12,50"))),
            "1234",
        )

        val error = vm.state.value.error
        assertNotNull(error)
        assertTrue("unexpected message: $error", error!!.contains("Zeile 1"))
        assertTrue(error.contains("IBAN"))
        assertTrue("the core was never asked", vault.batchBegins.isEmpty())
    }

    @Test
    fun batchInDemoIsRefusedVisibly() {
        val vm = AppViewModel()
        vm.adoptOwnVault(snapshot(), vault = null)

        vm.startBatchTransfer(draft(), "1234")

        val error = vm.state.value.error
        assertNotNull(error)
        assertTrue("unexpected message: $error", error!!.contains("Demo-Tresor"))
    }

    @Test
    fun privacyModeBlocksBatchStart() {
        val vm = AppViewModel()
        val vault = PaymentVault(current = snapshot())
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }
        vm.togglePrivacy()

        vm.startBatchTransfer(draft(), "1234")

        assertTrue(vm.state.value.error!!.contains("Datenschutzmodus"))
        assertTrue(vault.batchBegins.isEmpty())
        assertFalse(vm.state.value.transferBusy)
    }

    @Test
    fun aPrivacySwitchDuringBeginClosesThePendingBatchSession() {
        val vm = AppViewModel()
        val gate = CountDownLatch(1)
        val vault = PaymentVault(
            current = snapshot(),
            beginGate = gate,
            batchSteps = listOf(TransferStep.Finished(TransferOutcome(false, "GC1", null))),
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }

        vm.startBatchTransfer(draft(), "1234")
        awaitCondition { vault.batchBegins.isNotEmpty() }
        // `togglePrivacy()` retires the run and clears `lastTransfer`; retain the original job
        // and wait for its cancellation cleanup after the gate opens. `await(vm)` would return
        // immediately because it only looks at the cleared `lastTransfer`.
        val job = vm.lastTransfer
        assertNotNull("the begin job must be running", job)
        val finished = CountDownLatch(1)
        job!!.invokeOnCompletion { finished.countDown() }
        vm.togglePrivacy()
        gate.countDown()
        assertTrue("the retired run must finish after its pending session returns", finished.await(5, TimeUnit.SECONDS))

        assertEquals("the session was closed instead of becoming active", 1, vault.closes)
        assertTrue(vm.state.value.error!!.contains("Datenschutzmodus"))
        assertFalse(vm.state.value.transferBusy)
        assertNull(vm.state.value.transferChallenge)
    }

    @Test
    fun aLockDuringBeginClosesThePendingBatchSession() {
        val vm = AppViewModel()
        val gate = CountDownLatch(1)
        val vault = PaymentVault(
            current = snapshot(),
            beginGate = gate,
            batchSteps = listOf(TransferStep.Finished(TransferOutcome(false, "GC1", null))),
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }

        vm.startBatchTransfer(draft(), "1234")
        awaitCondition { vault.batchBegins.isNotEmpty() }
        // `lock()` retires the run and clears `lastTransfer`; retain the original job and wait
        // for it to finish its cancellation cleanup after the gate opens. `await(vm)` would
        // return immediately because it only looks at the cleared `lastTransfer`.
        val job = vm.lastTransfer
        assertNotNull("the begin job must be running", job)
        val finished = CountDownLatch(1)
        job!!.invokeOnCompletion { finished.countDown() }
        vm.lock()
        gate.countDown()
        assertTrue("the retired run must finish after its pending session returns", finished.await(5, TimeUnit.SECONDS))

        assertEquals("the pending session was closed with the vault", 1, vault.closes)
        assertEquals(VaultState.Locked, vm.state.value.vaultState)
        assertNull("nothing of the old run leaks into the locked state", vm.state.value.error)
        assertNull(vm.state.value.transferChallenge)
    }

    @Test
    fun collectionBuildAndSingleFileSubmissionUseTheCore() {
        val vm = AppViewModel()
        val vault = PaymentVault(
            current = snapshot(),
            buildResult = listOf(file("lastschrift-CORE-FRST-2026-12-28.xml", MandateScheme.Core, "FRST", 11L)),
            debitRuns = mutableListOf(
                listOf(
                    TransferStep.NeedsChallenge(challenge(ChallengeKind.CODE)),
                    TransferStep.Finished(TransferOutcome(false, "GC2", null)),
                ),
            ),
            creditorIdValue = "DE98ZZZ09999999999",
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }

        vm.openCollection("1")
        awaitCondition { vm.state.value.creditorId != null }
        assertEquals("DE98ZZZ09999999999", vm.state.value.creditorId)
        assertTrue(vm.state.value.collectionOpen)

        val items = listOf(CollectionItem(11L, 1250L, "Beitrag", false))
        vm.buildCollectionFiles(1L, items, "2026-12-28")
        awaitCondition { !vm.state.value.collectionBusy && vm.state.value.collectionFiles.isNotEmpty() }
        assertEquals(listOf("lastschrift-CORE-FRST-2026-12-28.xml"), vm.state.value.collectionFiles.map { it.fileName })
        assertNull(vm.state.value.collectionError)

        vm.submitCollection(b2bConfirmed = false, pin = "9999")
        await(vm)

        assertEquals(1, vault.debitBegins.size)
        val request = vault.debitBegins.single()
        assertEquals(1L, request.accountId)
        assertEquals(items, request.items)
        assertEquals("2026-12-28", request.collectionDate)
        assertEquals("FRST", request.sequence)
        assertFalse(request.b2bConfirmed)
        assertTrue("collection runs use batch booking", request.batchBooking)
        assertEquals(listOf("9999"), vault.debitSecrets)
        assertEquals(ChallengeKind.CODE, vm.state.value.transferChallenge?.kind)
        assertEquals(DebitProgress(0, 1), vm.state.value.debitProgress)
        assertFalse("the collection sheet hides behind the TAN rail", vm.state.value.collectionOpen)

        vm.submitTransferCode("111222")
        await(vm)

        assertEquals("Lastschriften eingereicht und unter „Geplant“ vorgemerkt", vm.state.value.transferDone)
        assertNull(vm.state.value.error)
        assertNull(vm.state.value.debitProgress)
        assertFalse(vm.state.value.collectionOpen)
        assertTrue(vm.state.value.collectionFiles.isEmpty())
        assertTrue("the mandates were reloaded from the core", vault.reloads >= 1)
    }

    @Test
    fun collectionRunsEachFileWithItsOwnTan() {
        val vm = AppViewModel()
        val vault = PaymentVault(
            current = snapshot(),
            buildResult = listOf(
                file("lastschrift-CORE-FRST-2026-12-28.xml", MandateScheme.Core, "FRST", 11L),
                file("lastschrift-CORE-RCUR-2026-12-28.xml", MandateScheme.Core, "RCUR", 12L),
            ),
            debitRuns = mutableListOf(
                listOf(
                    TransferStep.NeedsChallenge(challenge(ChallengeKind.CODE)),
                    TransferStep.Finished(TransferOutcome(false, "GC3", null)),
                ),
                listOf(
                    TransferStep.NeedsChallenge(challenge(ChallengeKind.CODE)),
                    TransferStep.Finished(TransferOutcome(false, "GC4", null)),
                ),
            ),
            creditorIdValue = "DE98ZZZ09999999999",
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }
        vm.openCollection("1")
        awaitCondition { vm.state.value.creditorId != null }

        val items = listOf(
            CollectionItem(11L, 1250L, "Beitrag A", false),
            CollectionItem(12L, 2500L, "Beitrag B", false),
        )
        vm.buildCollectionFiles(1L, items, "2026-12-28")
        awaitCondition { !vm.state.value.collectionBusy && vm.state.value.collectionFiles.size == 2 }

        vm.submitCollection(b2bConfirmed = false, pin = "7777")
        await(vm)

        assertEquals(1, vault.debitBegins.size)
        assertEquals("FRST", vault.debitBegins[0].sequence)
        assertEquals(listOf(11L), vault.debitBegins[0].items.map { it.mandateId })
        assertEquals(ChallengeKind.CODE, vm.state.value.transferChallenge?.kind)

        vm.submitTransferCode("100001")
        await(vm)

        assertEquals("the next group started its own session", 2, vault.debitBegins.size)
        assertEquals("RCUR", vault.debitBegins[1].sequence)
        assertEquals(listOf(12L), vault.debitBegins[1].items.map { it.mandateId })
        assertEquals(DebitProgress(1, 2), vm.state.value.debitProgress)
        assertNull("only the last file ends the run", vm.state.value.transferDone)
        assertEquals(ChallengeKind.CODE, vm.state.value.transferChallenge?.kind)

        vm.submitTransferCode("100002")
        await(vm)

        assertEquals(listOf("100001", "100002"), vault.codes)
        assertEquals(listOf("7777", "7777"), vault.debitSecrets)
        assertEquals("Lastschriften eingereicht und unter „Geplant“ vorgemerkt", vm.state.value.transferDone)
        assertTrue(vm.state.value.collectionFiles.isEmpty())
        assertTrue("only the finished run reloads the mandates", vault.reloads == 1)
    }

    @Test
    fun aFailingDirectDebitKeepsTheCollectionSheetOpenWithTheCoreMessage() {
        val vm = AppViewModel()
        val vault = PaymentVault(
            current = snapshot(),
            buildResult = listOf(file("lastschrift-B2B-FRST-2026-12-28.xml", MandateScheme.B2b, "FRST", 11L)),
            debitError = IllegalStateException(
                "Bei Firmen-Lastschriften (B2B) muss bestätigt werden, dass die Mandate bei den Banken der Zahlungspflichtigen hinterlegt sind.",
            ),
            creditorIdValue = "DE98ZZZ09999999999",
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }
        vm.openCollection("1")
        awaitCondition { vm.state.value.creditorId != null }
        vm.buildCollectionFiles(1L, listOf(CollectionItem(11L, 1250L, "Beitrag", false)), "2026-12-28")
        awaitCondition { vm.state.value.collectionFiles.isNotEmpty() }

        vm.submitCollection(b2bConfirmed = false, pin = "9999")
        await(vm)

        assertTrue("the sheet returns with the files", vm.state.value.collectionOpen)
        assertTrue(vm.state.value.collectionError!!.contains("Firmen-Lastschriften"))
        assertFalse(vm.state.value.transferBusy)
        assertNull(vm.state.value.transferDone)
        assertNull(vm.state.value.debitProgress)
        assertEquals(1, vm.state.value.collectionFiles.size)
    }

    @Test
    fun anUnknownDebitOutcomeNeverLooksLikeSuccess() {
        val vm = AppViewModel()
        val vault = PaymentVault(
            current = snapshot(),
            buildResult = listOf(file("lastschrift-CORE-FRST-2026-12-28.xml", MandateScheme.Core, "FRST", 11L)),
            debitRuns = mutableListOf(
                listOf(TransferStep.OutcomeUnknown("keine Antwort nach der Freigabe", "GC9")),
            ),
            creditorIdValue = "DE98ZZZ09999999999",
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }
        vm.openCollection("1")
        awaitCondition { vm.state.value.creditorId != null }
        vm.buildCollectionFiles(1L, listOf(CollectionItem(11L, 1250L, "Beitrag", false)), "2026-12-28")
        awaitCondition { vm.state.value.collectionFiles.isNotEmpty() }

        vm.submitCollection(b2bConfirmed = false, pin = "9999")
        await(vm)

        assertTrue(vm.state.value.collectionOpen)
        assertTrue(vm.state.value.collectionError!!.contains("unklar"))
        assertTrue(vm.state.value.collectionError!!.contains("nicht erneut einreichen"))
        assertTrue("the files cannot be resubmitted blindly", vm.state.value.collectionFiles.isEmpty())
        assertNull(vm.state.value.transferDone)
        assertFalse(vm.state.value.transferBusy)
        assertTrue("the vault was reloaded for the core's 'unklar' state", vault.reloads >= 1)
        assertTrue("the affected account stays blocked", "1" in vm.state.value.collectionUncertainAccountIds)

        vm.buildCollectionFiles(1L, listOf(CollectionItem(11L, 1250L, "Beitrag", false)), "2026-12-28")
        assertTrue(vm.state.value.collectionError!!.contains("ungeklärt"))
        assertEquals("no default lines may be rebuilt", 1, vault.buildCalls.size)

        vm.acknowledgeCollectionUnknown()
        awaitCondition {
            "1" !in vm.state.value.collectionUncertainAccountIds &&
                vm.state.value.collectionError == null
        }
        assertFalse("1" in vm.state.value.collectionUncertainAccountIds)
        assertNull(vm.state.value.collectionError)
    }

    @Test
    fun anUnknownBatchOutcomeClearsTheDraft() {
        val vm = AppViewModel()
        val vault = PaymentVault(
            current = snapshot(),
            batchSteps = listOf(TransferStep.OutcomeUnknown("keine Antwort nach der Freigabe", "GC8")),
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }

        vm.startBatchTransfer(draft(), "1234")
        await(vm)

        assertNotNull(vm.state.value.transferUnknown)
        assertNull("a possibly accepted batch must not be ready to resend", vm.state.value.batchDraft)
        assertFalse(vm.state.value.transferBusy)
    }

    @Test
    fun showDemoIsRefusedWhileAPaymentIsWaitingForItsTan() {
        val vm = AppViewModel()
        val vault = PaymentVault(
            current = snapshot(),
            batchSteps = listOf(
                TransferStep.NeedsChallenge(challenge(ChallengeKind.CODE)),
                TransferStep.Finished(TransferOutcome(false, "GC1", null)),
            ),
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }
        vm.startBatchTransfer(draft(), "1234")
        await(vm)

        vm.showDemo()

        assertEquals(VaultState.Own, vm.state.value.vaultState)
        assertTrue(vm.state.value.error!!.contains("laufenden Zahlung"))
        assertEquals(ChallengeKind.CODE, vm.state.value.transferChallenge?.kind)
    }

    @Test
    fun markCollectedUsesTheCoreAndClosesTheSheet() {
        val vm = AppViewModel()
        val vault = PaymentVault(
            current = snapshot(),
            buildResult = listOf(file("lastschrift-CORE-FRST-2026-12-28.xml", MandateScheme.Core, "FRST", 11L, 12L)),
            creditorIdValue = "DE98ZZZ09999999999",
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }
        vm.openCollection("1")
        awaitCondition { vm.state.value.creditorId != null }
        vm.buildCollectionFiles(1L, listOf(CollectionItem(11L, 1250L, "Beitrag", false)), "2026-12-28")
        awaitCondition { vm.state.value.collectionFiles.isNotEmpty() }

        vm.markCollectedFiles("2026-12-28")
        awaitWrite(vm)

        assertEquals(listOf(vault.buildResult to "2026-12-28"), vault.marked)
        assertEquals("Mandate als eingezogen markiert", vm.state.value.notice)
        assertFalse(vm.state.value.collectionOpen)
        assertTrue(vm.state.value.collectionFiles.isEmpty())
        assertTrue(vault.reloads >= 1)
    }

    /** Nothing was stored (e.g. a mandate is gone): the form stays with its files and says why. */
    @Test
    fun aRefusedMarkingKeepsTheSheetAndSaysWhy() {
        val vm = AppViewModel()
        val vault = PaymentVault(
            current = snapshot(),
            buildResult = listOf(file("lastschrift-CORE-FNAL-2026-12-28.xml", MandateScheme.Core, "FNAL", 11L)),
            markError = IllegalStateException("Das Mandat gibt es nicht mehr."),
            creditorIdValue = "DE98ZZZ09999999999",
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }
        vm.openCollection("1")
        awaitCondition { vm.state.value.creditorId != null }
        vm.buildCollectionFiles(1L, listOf(CollectionItem(11L, 1250L, "Beitrag", true)), "2026-12-28")
        awaitCondition { vm.state.value.collectionFiles.isNotEmpty() }

        vm.markCollectedFiles("2026-12-28")
        awaitWrite(vm)

        assertTrue(vm.state.value.collectionError!!.contains("Das Mandat gibt es nicht mehr."))
        assertTrue(vm.state.value.collectionOpen)
        assertFalse(vm.state.value.collectionBusy)
        assertEquals(vault.buildResult, vm.state.value.collectionFiles)
        assertNull(vm.state.value.notice)
    }

    @Test
    fun privacyModeBlocksCollectionSubmissionsAndWrites() {
        val vm = AppViewModel()
        val vault = PaymentVault(
            current = snapshot(),
            buildResult = listOf(file("lastschrift-CORE-FRST-2026-12-28.xml", MandateScheme.Core, "FRST", 11L)),
            creditorIdValue = "DE98ZZZ09999999999",
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }
        vm.openCollection("1")
        awaitCondition { vm.state.value.creditorId != null }
        vm.buildCollectionFiles(1L, listOf(CollectionItem(11L, 1250L, "Beitrag", false)), "2026-12-28")
        awaitCondition { vm.state.value.collectionFiles.isNotEmpty() }

        vm.togglePrivacy()

        vm.submitCollection(b2bConfirmed = false, pin = "9999")
        assertTrue(vm.state.value.collectionError!!.contains("Datenschutzmodus"))
        assertTrue("no bank session in privacy mode", vault.debitBegins.isEmpty())

        vm.markCollectedFiles("2026-12-28")
        assertTrue(vm.state.value.collectionError!!.contains("Datenschutzmodus"))
        assertTrue("no mandate write in privacy mode", vault.marked.isEmpty())

        vm.saveCreditorId("DE98ZZZ09999999999")
        assertTrue(vm.state.value.collectionError!!.contains("Datenschutzmodus"))
        assertTrue("no creditor write in privacy mode", vault.setCreditorCalls.isEmpty())
    }

    @Test
    fun closingTheSheetDropsALateBuildResult() {
        val vm = AppViewModel()
        val gate = CountDownLatch(1)
        val vault = PaymentVault(
            current = snapshot(),
            buildResult = listOf(file("lastschrift-CORE-FRST-2026-12-28.xml", MandateScheme.Core, "FRST", 11L)),
            buildGate = gate,
            creditorIdValue = "DE98ZZZ09999999999",
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }
        vm.openCollection("1")
        awaitCondition { vm.state.value.creditorId != null }

        vm.buildCollectionFiles(1L, listOf(CollectionItem(11L, 1250L, "Beitrag", false)), "2026-12-28")
        awaitCondition { vault.buildCalls.isNotEmpty() }
        vm.closeCollection()
        gate.countDown()
        assertTrue("the gated build must finish", vault.buildFinished.await(5, TimeUnit.SECONDS))
        awaitCondition { vm.lastCollectionBuild?.isCompleted == true }

        assertFalse(vm.state.value.collectionOpen)
        assertTrue("the late result must not land after closing", vm.state.value.collectionFiles.isEmpty())
        assertNull(vm.state.value.collectionError)
    }

    @Test
    fun anOpenRunBlocksASecondCollectionSubmission() {
        val vm = AppViewModel()
        val vault = PaymentVault(
            current = snapshot(),
            buildResult = listOf(file("lastschrift-CORE-FRST-2026-12-28.xml", MandateScheme.Core, "FRST", 11L)),
            debitRuns = mutableListOf(
                listOf(
                    TransferStep.NeedsChallenge(challenge(ChallengeKind.CODE)),
                    TransferStep.Finished(TransferOutcome(false, "GC5", null)),
                ),
            ),
            creditorIdValue = "DE98ZZZ09999999999",
        )
        vm.adoptOwnVault(snapshot(), vault)
        awaitCondition { vm.state.value.collectionLocksLoaded }
        vm.openCollection("1")
        awaitCondition { vm.state.value.creditorId != null }
        vm.buildCollectionFiles(1L, listOf(CollectionItem(11L, 1250L, "Beitrag", false)), "2026-12-28")
        awaitCondition { vm.state.value.collectionFiles.isNotEmpty() }

        vm.submitCollection(b2bConfirmed = false, pin = "9999")
        await(vm)
        assertFalse("waiting for the TAN is not busy", vm.state.value.transferBusy)

        vm.submitCollection(b2bConfirmed = false, pin = "9999")
        assertTrue(vm.state.value.collectionError!!.contains("bereits eine Zahlung"))
        assertEquals(1, vault.debitBegins.size)
    }

    // ---- fixtures --------------------------------------------------------------------------

    private fun draft(rows: List<BatchRowDraft> = listOf(validRow())) = BatchTransferDraft(
        accountId = "1",
        rows = rows,
    )

    private fun validRow() = BatchRowDraft(
        name = "Anna Becker",
        iban = accountIban,
        amountText = "12,50",
        purpose = "Beitrag",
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

    private fun file(
        name: String,
        scheme: MandateScheme,
        sequence: String,
        vararg mandates: Long,
    ) = DebitFile(
        fileName = name,
        scheme = scheme,
        sequence = sequence,
        count = mandates.size,
        totalCents = 1250L * mandates.size,
        xml = "<Document/>",
        mandateIds = mandates.toList(),
    )

    private fun snapshot() = VaultSnapshot(
        accounts = listOf(
            Account(
                id = "1",
                groupId = "g1",
                bankName = "Musterbank",
                name = "Girokonto",
                iban = accountIban,
                kind = AccountKind.Giro,
                balanceCents = 100_000,
                connector = ConnectorKind.FinTS,
                connectionId = 7L,
            ),
        ),
        mandates = listOf(
            DirectDebitMandate(
                id = "11",
                accountId = "1",
                debtorName = "Anna Becker",
                debtorIban = debtorIban,
                reference = "M-1",
                signedDate = LocalDate.parse("2026-01-02"),
                scheme = MandateScheme.Core,
                oneOff = false,
                defaultAmountCents = 1250,
                defaultPurpose = "Beitrag",
                note = "",
                active = true,
                lastCollected = null,
                nextSequence = "FRST",
            ),
            DirectDebitMandate(
                id = "12",
                accountId = "1",
                debtorName = "Jonas Fischer",
                debtorIban = "DE89370400440532013000",
                reference = "M-2",
                signedDate = LocalDate.parse("2026-02-02"),
                scheme = MandateScheme.Core,
                oneOff = false,
                defaultAmountCents = 2500,
                defaultPurpose = "Beitrag B",
                note = "",
                active = true,
                lastCollected = null,
                nextSequence = "RCUR",
            ),
        ),
    )

    private fun await(vm: AppViewModel, timeoutMs: Long = 5_000) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (vm.lastTransfer?.isCompleted != false) return
            Thread.sleep(10)
        }
        throw AssertionError("the transfer did not finish within $timeoutMs ms")
    }

    private fun awaitWrite(vm: AppViewModel, timeoutMs: Long = 5_000) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (vm.lastWrite?.isCompleted != false) return
            Thread.sleep(10)
        }
        throw AssertionError("the write did not finish within $timeoutMs ms")
    }

    private fun awaitCondition(timeoutMs: Long = 5_000, condition: () -> Boolean) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (condition()) return
            Thread.sleep(10)
        }
        throw AssertionError("condition not reached within $timeoutMs ms")
    }

    /**
     * Fake vault with scripted transfer sessions. The production handle is a typed adapter over
     * UniFFI; here every step list is handed out per session, so a multi-file collection run can
     * have its own TAN dialogue per file.
     */
    private class PaymentVault(
        var current: VaultSnapshot,
        private val batchSteps: List<TransferStep> = listOf(TransferStep.Finished(TransferOutcome(false, "GC", null))),
        val debitRuns: MutableList<List<TransferStep>> = mutableListOf(),
        private val batchError: Exception? = null,
        private val debitError: Exception? = null,
        val buildResult: List<DebitFile> = emptyList(),
        private val buildError: Exception? = null,
        private val markError: Exception? = null,
        private val beginGate: CountDownLatch? = null,
        private val buildGate: CountDownLatch? = null,
        var creditorIdValue: String = "",
        private val creditorError: Exception? = null,
    ) : OwnVault {

        val batchBegins = mutableListOf<BatchTransferRequest>()
        val batchSecrets = mutableListOf<String>()
        val debitBegins = mutableListOf<DirectDebitRequest>()
        val debitSecrets = mutableListOf<String>()
        val buildCalls = mutableListOf<Pair<Long, String>>()
        val buildFinished = CountDownLatch(1)
        val marked = mutableListOf<Pair<List<DebitFile>, String>>()
        val setCreditorCalls = mutableListOf<Pair<Long, String>>()
        val codes = mutableListOf<String>()
        val stepLoopers = mutableListOf<Looper?>()
        var reloads = 0
        var closes = 0

        override fun listVaults(): List<de.girocrab.app.security.ManagedVault> = emptyList()
        override fun createVault(name: String): de.girocrab.app.security.ManagedVault =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")
        override fun deleteVault(id: String): Unit =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")

        override fun beginBatchTransfer(request: BatchTransferRequest, secret: String, demo: Boolean): TransferRun {
            batchBegins += request
            batchSecrets += secret
            beginGate?.await(5, TimeUnit.SECONDS)
            batchError?.let { throw it }
            return ScriptedRun(batchSteps)
        }

        override fun buildCollectionFiles(
            accountId: Long,
            items: List<CollectionItem>,
            collectionDate: String,
        ): List<DebitFile> {
            try {
                buildCalls += accountId to collectionDate
                buildGate?.await(5, TimeUnit.SECONDS)
                buildError?.let { throw it }
                return buildResult
            } finally {
                buildFinished.countDown()
            }
        }

        override fun beginDirectDebit(request: DirectDebitRequest, secret: String, demo: Boolean): TransferRun {
            debitBegins += request
            debitSecrets += secret
            debitError?.let { throw it }
            val steps = if (debitRuns.isNotEmpty()) {
                debitRuns.removeAt(0)
            } else {
                listOf(
                    TransferStep.NeedsChallenge(
                        TransferChallenge(ChallengeKind.CODE, "TAN", "M", "pushTAN", null, null, null, 1),
                    ),
                    TransferStep.Finished(TransferOutcome(false, "GC", null)),
                )
            }
            return ScriptedRun(steps)
        }

        override fun creditorId(accountId: Long): String {
            creditorError?.let { throw it }
            return creditorIdValue
        }

        override fun setCreditorId(accountId: Long, creditorId: String) {
            setCreditorCalls += accountId to creditorId
            creditorIdValue = creditorId
        }

        override fun markFilesCollected(files: List<DebitFile>, dueDate: String) {
            markError?.let { throw it }
            marked += files to dueDate
        }

        override fun snapshot(): VaultSnapshot {
            reloads++
            return current
        }

        private inner class ScriptedRun(private val steps: List<TransferStep>) : TransferRun {
            private var index = 0
            private fun next(): TransferStep {
                stepLoopers += Looper.myLooper()
                return steps.getOrElse(index++) { throw IllegalStateException("kein Schritt mehr") }
            }

            override fun awaitsOrderApproval(): Boolean = false
            override suspend fun start(): TransferStep = next()
            override suspend fun submitCode(code: String): TransferStep {
                codes += code
                return next()
            }
            override suspend fun poll(): TransferStep = next()
            override suspend fun confirmPayee(): TransferStep = next()
            override suspend fun cancel(): TransferCancel = TransferCancel.Cancelled
            override fun close() {
                closes++
            }
        }

        // ---- everything the payment paths do not use -----------------------------------------

        private fun unused(what: String): Nothing =
            throw UnsupportedOperationException("$what wird im Zahlungstest nicht gebraucht")

        override val accountCount: Int get() = 1
        override val accountNames: List<String> get() = listOf("Girokonto")
        override fun writeBackup(destPath: String, password: String) = unused("writeBackup")
        override fun createOfflineAccount(name: String, kind: String, currency: String, openingCents: Long): Long =
            unused("createOfflineAccount")
        override fun checkpoint() = Unit
        override fun saveRule(rule: CoreRule): Long = unused("saveRule")
        override fun deleteRule(ruleId: Long) = unused("deleteRule")
        override fun applyRules(onlyUncategorized: Boolean): Int = unused("applyRules")
        override fun applyRule(ruleId: Long, onlyUncategorized: Boolean): Int = unused("applyRule")
        override fun previewRule(rule: CoreRule, limit: Int): List<CoreBooking> = unused("previewRule")
        override fun knownRecipients(): List<CoreKnownRecipient> = emptyList()
        override fun seedDemoData(): Int = unused("seedDemoData")
        override fun setTransactionCategory(bookingId: Long, categoryId: Long?) = unused("setTransactionCategory")
        override fun updateTransactionNote(bookingId: Long, note: String) = unused("updateTransactionNote")
        override fun setTransactionChecked(bookingId: Long, checked: Boolean) = unused("setTransactionChecked")
        override fun updateTransactionText(bookingId: Long, counterparty: String, purpose: String) =
            unused("updateTransactionText")
        override fun setCheckedForIds(ids: List<Long>, checked: Boolean) = unused("setCheckedForIds")
        override fun setCheckedForFilter(filter: CoreBookingFilter, checked: Boolean): List<Long> =
            unused("setCheckedForFilter")
        override fun setBookingTags(bookingId: Long, tagIds: List<Long>) = unused("setBookingTags")
        override fun createTag(name: String, colorHex: String) = unused("createTag")
        override fun deleteTag(tagId: Long) = unused("deleteTag")
        override fun createCategory(name: String, parentId: Long?, sfSymbol: String, colorHex: String): Long =
            unused("createCategory")
        override fun deleteCategory(categoryId: Long) = unused("deleteCategory")
        override fun setTransactionSplits(
            bookingId: Long,
            splits: List<uniffi.girocrab_core.TransactionSplitInput>,
        ): Unit = unused("setTransactionSplits")
        override fun listTransactionSplits(bookingId: Long): List<uniffi.girocrab_core.TransactionSplit> =
            unused("listTransactionSplits")

        override fun beginTransfer(request: TransferRequest, secret: String, demo: Boolean): TransferRun =
            unused("beginTransfer")

        override fun beginSync(connectionId: Long, secret: String, demo: Boolean): SyncRun =
            unused("beginSync")
        override fun beginQuietSync(connectionId: Long, secret: String, demo: Boolean): SyncRun =
            unused("beginQuietSync")
        override fun beginAccountSync(accountId: Long, secret: String, demo: Boolean): SyncRun =
            unused("beginAccountSync")

        override fun listBankConnections(): List<uniffi.girocrab_core.BankConnection> = emptyList()
        override fun listSettings(): List<uniffi.girocrab_core.SettingEntry> = emptyList()
        override fun getSetting(key: String): String? = null
        override fun setSetting(key: String, value: String) = Unit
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
}
