package de.girocrab.app.model

import android.os.Looper
import de.girocrab.app.security.ChallengeKind
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.PayeeCheck
import de.girocrab.app.security.PayeeMatch
import de.girocrab.app.security.StandingOrderAction
import de.girocrab.app.security.StandingOrderRequest
import de.girocrab.app.security.TransferCancel
import de.girocrab.app.security.TransferChallenge
import de.girocrab.app.security.TransferOutcome
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import de.girocrab.app.security.TransferStep
import de.girocrab.app.security.TransferTemplate
import de.girocrab.app.ui.screens.SepaTransferDraft
import de.girocrab.app.ui.screens.StandingOrderDraft
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.time.LocalDate
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.ExecutorCoroutineDispatcher
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.runBlocking
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import uniffi.girocrab_core.Booking as CoreBooking
import uniffi.girocrab_core.BookingDirection as CoreBookingDirection
import uniffi.girocrab_core.Category as CoreCategory
import uniffi.girocrab_core.KnownRecipient as CoreKnownRecipient
import uniffi.girocrab_core.PeriodCashflow as CorePeriodCashflow
import uniffi.girocrab_core.PeriodGranularity as CorePeriodGranularity
import uniffi.girocrab_core.Rule as CoreRule

/**
 * The transfer half of #1430: the core owns the state machine, the ViewModel only walks it and tells
 * the UI what the bank wants. Every case here is one branch of `TransferStep` — including the two that
 * must never look like a success (SEPA Instant declined, outcome unknown).
 */
class AppViewModelTransferTest {

    /** Der Brücken-Schritt läuft fern vom Main-Thread: der Verifier holt CRLs über HTTP (#3075). */
    @Test
    fun transferBridgeStepsRunOffTheMainThread() {
        val vm = AppViewModel()
        val vault = TransferVault(
            steps = listOf(
                TransferStep.Finished(TransferOutcome(instant = false, endToEndId = "GC1234", recordError = null)),
            ),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startTransfer(draft(), pin = "1234")
        await(vm)

        assertEquals("der Fake hat den Schritt gefahren", 1, vault.stepLoopers.size)
        assertTrue(
            "die Brücke lief auf dem Main-Thread: ${vault.stepLoopers.single()}",
            vault.stepLoopers.single() != Looper.getMainLooper(),
        )
        assertEquals("die Überweisung endete sauber", "Überweisung freigegeben und vorgemerkt", vm.state.value.transferDone)
    }

    /** Ein blockierender Brücken-Schritt hält nur den IO-Thread: Zustand lebt weiter, Freigabe endet sauber. */
    @Test
    fun aGatedTransferStepBlocksTheRunNotTheApp() {
        val vm = AppViewModel()
        val vault = TransferVault(
            steps = listOf(
                TransferStep.Finished(TransferOutcome(instant = false, endToEndId = "GC1234", recordError = null)),
            ),
        )
        vault.stepGate = CountDownLatch(1)
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startTransfer(draft(), pin = "1234")
        val deadline = System.currentTimeMillis() + 5_000
        while (vault.stepLoopers.isEmpty() && System.currentTimeMillis() < deadline) Thread.sleep(10)
        assertEquals("der Schritt wurde erreicht, obwohl er blockiert", 1, vault.stepLoopers.size)
        assertTrue("der Lauf ist offen, solange die Brücke blockiert", vm.state.value.transferBusy)
        assertTrue(
            "die Brücke lief auf dem Main-Thread: ${vault.stepLoopers.single()}",
            vault.stepLoopers.single() != Looper.getMainLooper(),
        )

        vault.stepGate?.countDown()
        await(vm)

        assertEquals("nach der Freigabe endet der Lauf sauber", "Überweisung freigegeben und vorgemerkt", vm.state.value.transferDone)
        assertFalse(vm.state.value.transferBusy)
    }

    @Test
    fun aTransferRunsThroughTheBankAndReloadsTheBooking() {
        val vm = AppViewModel()
        val vault = TransferVault(
            steps = listOf(
                TransferStep.NeedsChallenge(challenge(ChallengeKind.CODE)),
                TransferStep.Finished(TransferOutcome(instant = false, endToEndId = "GC1234", recordError = null)),
            ),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startTransfer(draft(), pin = "1234")
        await(vm)

        assertEquals("the request reached the core as the form wrote it", 1, vault.begins.size)
        val request = vault.begins.single()
        assertEquals(1L, request.accountId)
        assertEquals("Testfirma GmbH", request.recipientName)
        assertEquals("DE89370400440532013000", request.recipientIban)
        assertEquals(1250L, request.amountCents)
        assertEquals("1234", vault.secrets.single())

        val challenge = vm.state.value.transferChallenge
        assertNotNull("the bank asked for a code", challenge)
        assertEquals(ChallengeKind.CODE, challenge!!.kind)
        assertFalse("waiting for the user is not busy", vm.state.value.transferBusy)

        vm.submitTransferCode("654321")
        await(vm)

        assertEquals("the code went to the core", listOf("654321"), vault.codes)
        assertEquals("Überweisung freigegeben und vorgemerkt", vm.state.value.transferDone)
        assertNull("no error on a clean transfer", vm.state.value.error)
        assertNull("the session is closed", vm.state.value.transferChallenge)
        assertEquals("the booking is loaded from the vault, not invented", 1, vault.reloads)
    }

    /** A push approval has nobody to type anything: the app polls until the bank answers. */
    @Test
    fun aPushApprovalIsPolledUntilTheBankAnswers() {
        val vm = AppViewModel()
        val vault = TransferVault(
            steps = listOf(
                TransferStep.NeedsChallenge(challenge(ChallengeKind.PUSH, pollSeconds = 1u)),
                TransferStep.StillWaiting(challenge(ChallengeKind.PUSH, pollSeconds = 1u)),
                TransferStep.Finished(TransferOutcome(instant = true, endToEndId = "GC99", recordError = null)),
            ),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startTransfer(draft(instant = true))
        await(vm, timeoutMs = 15_000)

        assertEquals("polled until the answer came", 2, vault.polls)
        assertEquals("Echtzeitüberweisung freigegeben und vorgemerkt", vm.state.value.transferDone)
        assertEquals(1, vault.reloads)
    }

    /** Name check said "no match": nothing is sent before the user confirms. */
    @Test
    fun aNameMismatchAsksBeforeSending() {
        val vm = AppViewModel()
        val check = PayeeCheck(
            result = PayeeMatch.CLOSE_MATCH,
            enteredName = "Testfirma GmbH",
            iban = "DE89370400440532013000",
            bankName = "Testfirma GmbH & Co. KG",
            reason = null,
            notice = "Bitte prüfen Sie den Namen.",
        )
        val vault = TransferVault(
            steps = listOf(
                TransferStep.NeedsPayeeConfirmation(check),
                TransferStep.NeedsChallenge(challenge(ChallengeKind.CODE)),
                TransferStep.Finished(TransferOutcome(instant = false, endToEndId = "GC7", recordError = null)),
            ),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startTransfer(draft())
        await(vm)

        assertEquals("the check is shown, not swallowed", "Testfirma GmbH & Co. KG", vm.state.value.transferPayee?.bankName)
        assertNull("nothing to type yet", vm.state.value.transferChallenge)
        assertFalse(vm.state.value.transferBusy)

        vm.confirmTransferPayee()
        await(vm)
        assertEquals("the user's decision reached the core", 1, vault.confirms)
        assertNotNull("the bank then asks for the approval", vm.state.value.transferChallenge)
    }

    /** The order may be at the bank: no retry, a clear notice, and a reload (the core stores "unklar"). */
    @Test
    fun anUnknownOutcomeNeverOffersARetry() {
        val vm = AppViewModel()
        val vault = TransferVault(
            steps = listOf(TransferStep.OutcomeUnknown("keine Antwort nach der Freigabe", "GC55")),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startTransfer(draft())
        await(vm)

        val unknown = vm.state.value.transferUnknown
        assertNotNull("the unclear status is shown", unknown)
        assertEquals("GC55", unknown!!.endToEndId)
        assertNull("and it is not reported as done", vm.state.value.transferDone)
        assertFalse("no busy spinner is left", vm.state.value.transferBusy)
        assertEquals("the booking marked 'unklar' is loaded", 1, vault.reloads)
    }

    /** Instant declined: nothing was sent, the form keeps the draft, no reload of a booking that isn't there. */
    @Test
    fun aDeclinedInstantTransferIsNotASuccess() {
        val vm = AppViewModel()
        val vault = TransferVault(steps = listOf(TransferStep.InstantDeclined("Bank bietet Echtzeit nicht an")))
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startTransfer(draft(instant = true))
        await(vm)

        assertEquals("Bank bietet Echtzeit nicht an", vm.state.value.transferInstantDeclined)
        assertNull("no success line", vm.state.value.transferDone)
        assertEquals("nothing to reload", 0, vault.reloads)
    }

    /** Only a confirmed cancellation means "nothing was sent"; everything else says "ask again". */
    @Test
    fun aCancelIsOnlyDoneWhenTheBankConfirms() {
        val vm = AppViewModel()
        val vault = TransferVault(
            steps = listOf(TransferStep.NeedsChallenge(challenge(ChallengeKind.CODE))),
            cancels = listOf(
                TransferCancel.Pending("Auftrag noch offen"),
                TransferCancel.Cancelled,
            ),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startTransfer(draft())
        await(vm)

        vm.cancelTransfer()
        await(vm)
        val notice = vm.state.value.transferCancelNotice
        assertNotNull("the unconfirmed cancel is shown", notice)
        assertNull("and not as a done deal", vm.state.value.transferDone)

        vm.cancelTransfer()
        await(vm)
        assertNull("the second, confirmed cancel clears the notice", vm.state.value.transferCancelNotice)
        assertTrue(
            "and says plainly that nothing was sent",
            vm.state.value.transferDone!!.startsWith("Überweisung abgebrochen"),
        )
        assertEquals(2, vault.cancelCalls)
    }

    /**
     * The name check with the approval already open in the bank's app (#4464): the order may be out.
     * It ends like an unknown outcome, and the next payment can start.
     */
    @Test
    fun anUnclearCancelOfTheNameCheckEndsTheRun() {
        val vm = AppViewModel()
        val vault = TransferVault(
            steps = listOf(
                TransferStep.NeedsPayeeConfirmation(
                    PayeeCheck(PayeeMatch.NO_MATCH, "Max Muster", "DE02120300000000202051", null, null, null),
                ),
                TransferStep.NeedsChallenge(challenge(ChallengeKind.CODE)),
            ),
            cancels = listOf(TransferCancel.Unknown("Ausgang unklar")),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startTransfer(draft())
        await(vm)
        assertNotNull("control: the name is asked", vm.state.value.transferPayee)
        vm.cancelTransfer()
        await(vm)

        assertEquals("Ausgang unklar", vm.state.value.transferUnknown?.reason)
        assertNull("no question left to send it after all", vm.state.value.transferPayee)
        assertNull("asking again tells no more", vm.state.value.transferCancelNotice)
        assertNull("and it is not a done deal", vm.state.value.transferDone)
        assertEquals("the session is released", 1, vault.closes)

        vm.dismissTransfer()
        vm.startTransfer(draft())
        await(vm)
        assertNull("the next payment starts", vm.state.value.error)
        assertEquals(2, vault.begins.size)
    }

    /** A refusal from the core is the message the user sees — IBAN, amount, purpose, date. */
    @Test
    fun theCoresOwnRefusalIsShown() {
        val vm = AppViewModel()
        val vault = TransferVault(steps = emptyList(), beginError = IllegalStateException("Die Empfänger-IBAN ist ungültig."))
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startTransfer(draft(iban = "DE00370400440532013000"))
        await(vm)

        val error = vm.state.value.error
        assertNotNull(error)
        assertTrue("unexpected message: $error", error!!.contains("Die Empfänger-IBAN ist ungültig."))
        assertFalse("no spinner is left", vm.state.value.transferBusy)
    }

    /** The demo vault has no core: the booking stays local and the line says so. */
    @Test
    fun theDemoVaultBooksLocallyAndSaysSo() {
        val vm = AppViewModel()
        vm.adoptOwnVault(snapshotWithAccount(), vault = null)

        vm.startTransfer(draft())
        awaitWrite(vm)

        val demo = vm.state.value.data
        assertTrue("a booking was added", demo.bookings.any { it.counterparty == "Testfirma GmbH" })
        assertTrue(
            "and the line does not pretend a bank was involved",
            vm.state.value.transferDone!!.contains("nichts gesendet"),
        )
    }

    /**
     * #2311 review: `transferBusy` is false while a code or the name check waits for the user, but the
     * run is open. A second start would replace its handle and leave the bank's order unreachable.
     */
    @Test
    fun anOpenRunBlocksASecondStart() {
        val vm = AppViewModel()
        val vault = TransferVault(
            steps = listOf(
                TransferStep.NeedsChallenge(challenge(ChallengeKind.CODE)),
                TransferStep.Finished(TransferOutcome(instant = false, endToEndId = "GC1", recordError = null)),
            ),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startTransfer(draft())
        await(vm)
        assertFalse("waiting for the code is not busy", vm.state.value.transferBusy)

        vm.startTransfer(draft())
        await(vm)

        assertEquals("only the first run reached the core", 1, vault.begins.size)
        assertEquals("Es läuft bereits eine Überweisung.", vm.state.value.error)

        // The open run stays reachable: the same session still takes the code.
        vm.submitTransferCode("123456")
        await(vm)
        assertEquals("the code went to the running session", listOf("123456"), vault.codes)
        assertEquals("Überweisung freigegeben und vorgemerkt", vm.state.value.transferDone)
    }

    /**
     * #2311 review: the deadline must not fire before the last poll. The core's final poll is where an
     * approval turns into Finished — expiring first told the user to restart a transfer the bank had
     * already taken.
     */
    @Test
    fun theLastPollCountsEvenAfterTheLocalDeadline() {
        val vm = AppViewModel()
        val vault = TransferVault(
            steps = listOf(
                TransferStep.NeedsChallenge(challenge(ChallengeKind.PUSH, expiresSeconds = 0)),
                TransferStep.Finished(TransferOutcome(instant = false, endToEndId = "GC2", recordError = null)),
            ),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startTransfer(draft())
        await(vm, timeoutMs = 15_000)

        assertEquals("polled once, as the last word", 1, vault.polls)
        assertNull("no expiry message although the deadline had passed", vm.state.value.error)
        assertEquals("Überweisung freigegeben und vorgemerkt", vm.state.value.transferDone)
    }

    /**
     * #2311 review: "sent, but not booked" must survive the reload behind the transfer — it used to sit
     * in `error`, and the reload cleared it, so a payment without a booking looked like a clean one.
     */
    @Test
    fun aSentButUnbookedTransferKeepsItsNoticeAcrossTheReload() {
        val vm = AppViewModel()
        val vault = TransferVault(
            steps = listOf(
                TransferStep.Finished(
                    TransferOutcome(instant = false, endToEndId = "GC3", recordError = "Tresor gesperrt"),
                ),
            ),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startTransfer(draft())
        await(vm)

        assertEquals("the reload ran", 1, vault.reloads)
        assertNull("the success line would hide the missing booking", vm.state.value.transferDone)
        val notice = vm.state.value.transferSentNotBooked
        assertNotNull("the missing booking is still shown after the reload", notice)
        assertTrue("unexpected notice: $notice", notice!!.contains("Gesendet, aber nicht gebucht: Tresor gesperrt"))
    }

    /** #2311 review: a lock drops the session instead of leaving it open behind a closed vault. */
    @Test
    fun aLockRetiresTheOpenTransfer() {
        val vm = AppViewModel()
        val vault = TransferVault(steps = listOf(TransferStep.NeedsChallenge(challenge(ChallengeKind.CODE))))
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startTransfer(draft())
        await(vm)
        assertNotNull("the bank waits for the code", vm.state.value.transferChallenge)

        vm.lock()

        assertEquals("the session was closed with the vault", 1, vault.closes)
        assertNull("and nothing of it is left in the state", vm.state.value.transferChallenge)

        // A late code belongs to nobody: without an open run there is nothing to send to.
        vm.submitTransferCode("999999")
        assertEquals("no code reached the core", emptyList<String>(), vault.codes)
    }

    @Test
    fun transferTemplatesSaveListAndDeleteThroughTheCore() {
        val vm = AppViewModel()
        val vault = TransferVault(steps = emptyList())
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.saveTransferTemplate(
            TransferTemplate(
                id = 0,
                name = "Miete",
                recipientName = "Vermieter GmbH",
                recipientIban = "DE89370400440532013000",
                recipientBic = "",
                defaultAmountCents = 85000,
                defaultPurpose = "Miete",
            ),
        )
        awaitWrite(vm)

        assertEquals("die Vorlage ging an den Kern", 1, vault.templateSaves.size)
        val saved = vm.state.value.transferTemplates.single()
        assertEquals("Miete", saved.name)
        assertEquals(1L, saved.id)

        vm.loadTransferTemplates()
        awaitTemplates(vm)
        assertEquals(listOf("Miete"), vm.state.value.transferTemplates.map { it.name })

        vm.deleteTransferTemplate(saved.id)
        awaitWrite(vm)
        assertEquals(listOf(1L), vault.templateDeletes)
        assertTrue("die Liste ist nach dem Löschen leer", vm.state.value.transferTemplates.isEmpty())
    }

    @Test
    fun aTemplateWriteErrorIsVisibleAndLeavesTheListUntouched() {
        val vm = AppViewModel()
        val vault = TransferVault(
            steps = emptyList(),
            templateError = IllegalStateException("Die Empfänger-IBAN ist ungültig."),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.saveTransferTemplate(
            TransferTemplate(0, "Kaputt", "Niemand", "DE00370400440532013000", "", null, ""),
        )
        awaitWrite(vm)

        val error = vm.state.value.error
        assertNotNull("der Kernfehler muss sichtbar sein", error)
        assertTrue("unerwartet: $error", error!!.contains("Die Empfänger-IBAN ist ungültig."))
        assertTrue("nichts wurde in die Liste übernommen", vm.state.value.transferTemplates.isEmpty())
    }

    @Test
    fun privacyModeKeepsTemplatesAndStandingOrdersReadOnly() {
        val vm = AppViewModel()
        val vault = TransferVault(steps = emptyList())
        vm.adoptOwnVault(snapshotWithAccount(), vault)
        vm.togglePrivacy()

        vm.saveTransferTemplate(TransferTemplate(0, "Miete", "Vermieter", "DE89370400440532013000", "", null, ""))
        vm.deleteTransferTemplate(1)
        vm.startStandingOrder(standingDraft(), "1234")

        assertTrue("keine Vorlage geschrieben", vault.templateSaves.isEmpty())
        assertTrue("keine Vorlage gelöscht", vault.templateDeletes.isEmpty())
        assertTrue("kein Dauerauftrag gestartet", vault.standingBegins.isEmpty())
        val error = vm.state.value.error
        assertNotNull("der Datenschutzmodus muss sich erklären", error)
        assertTrue("unerwartet: $error", error!!.contains("Datenschutzmodus"))
    }

    @Test
    fun aStandingOrderRunsThroughTheSameTanRail() {
        val vm = AppViewModel()
        val vault = TransferVault(
            steps = listOf(
                TransferStep.NeedsChallenge(challenge(ChallengeKind.CODE)),
                TransferStep.Finished(TransferOutcome(instant = false, endToEndId = "GC-SO", recordError = null)),
            ),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startStandingOrder(standingDraft(), "1234")
        await(vm)

        val request = vault.standingBegins.single()
        assertEquals(1L, request.accountId)
        assertEquals(StandingOrderAction.CREATE, request.action)
        assertNull(request.orderRowId)
        assertEquals("Vermieter GmbH", request.recipientName)
        assertEquals("DE89370400440532013000", request.recipientIban)
        assertEquals("COBADEFFXXX", request.recipientBic)
        assertEquals(85000L, request.amountCents)
        assertEquals("Miete", request.purpose)
        assertEquals("2026-12-15", request.firstDate)
        assertNull(request.lastDate)
        assertEquals("M", request.timeUnit)
        assertEquals(1, request.interval)
        assertEquals(15, request.execDay)
        assertEquals("1234", vault.standingSecrets.single())
        assertTrue("der Lauf ist als Dauerauftrag markiert", vm.state.value.transferIsStanding)
        assertNotNull("die Bank fragt nach dem Code", vm.state.value.transferChallenge)

        vm.submitTransferCode("654321")
        await(vm)
        assertEquals(listOf("654321"), vault.codes)
        assertEquals("Dauerauftrag angelegt", vm.state.value.transferDone)
        assertFalse("die Kennzeichnung endet mit dem Lauf", vm.state.value.transferIsStanding)
    }

    @Test
    fun aRefusedStandingOrderKeepsTheCoreMessage() {
        val vm = AppViewModel()
        val vault = TransferVault(
            steps = emptyList(),
            standingError = IllegalStateException("Die Empfänger-IBAN ist ungültig."),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)

        vm.startStandingOrder(standingDraft(), "1234")
        await(vm)

        assertFalse(vm.state.value.transferIsStanding)
        assertEquals(
            "Dauerauftrag fehlgeschlagen: Die Empfänger-IBAN ist ungültig.",
            vm.state.value.error,
        )
    }

    @Test
    fun aStandingOrderIsRefusedWithoutTheOwnVault() {
        val vm = AppViewModel()
        vm.startStandingOrder(standingDraft(), "1234")

        assertEquals(
            "Daueraufträge lassen sich nur im eigenen Tresor anlegen.",
            vm.state.value.error,
        )
    }

    // ---- fixtures --------------------------------------------------------------------------

    private fun snapshotWithAccount() = VaultSnapshot(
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
    )

    private fun draft(
        iban: String = "DE89370400440532013000",
        instant: Boolean = false,
    ) = SepaTransferDraft(
        accountId = "1",
        recipient = "Testfirma GmbH",
        iban = iban,
        amountCents = 1250,
        purpose = "Rechnung 42",
        instant = instant,
        executionDate = null,
    )

    private fun standingDraft() = StandingOrderDraft(
        accountId = "1",
        recipient = "Vermieter GmbH",
        iban = "DE89370400440532013000",
        bic = "COBADEFFXXX",
        amountCents = 85000,
        purpose = "Miete",
        firstDate = LocalDate.of(2026, 12, 15),
        lastDate = null,
        unit = "M",
        interval = 1,
        execDay = 15,
    )

    private fun challenge(
        kind: ChallengeKind,
        pollSeconds: UInt = 1u,
        expiresSeconds: Int? = null,
    ) = TransferChallenge(
        kind = kind,
        title = if (kind == ChallengeKind.PUSH) "Freigabe in der App" else "TAN eingeben",
        message = "Die Bank erwartet eine Freigabe.",
        methodName = "pushTAN",
        redirectUrl = null,
        image = null,
        expiresInSeconds = expiresSeconds,
        pollIntervalSeconds = pollSeconds.toInt(),
    )

    /**
     * A vault that answers with a scripted list of steps: one entry per call, in the order the
     * ViewModel makes them (`start`, then `submitCode`/`poll`/`confirmPayee`).
     */
    private class TransferVault(
        private val steps: List<TransferStep>,
        private val cancels: List<TransferCancel> = emptyList(),
        private val beginError: Exception? = null,
        private val recipients: List<CoreKnownRecipient> = emptyList(),
        private val recipientGate: CountDownLatch? = null,
        private val recipientError: Exception? = null,
        private val templateError: Exception? = null,
        private val standingError: Exception? = null,
    ) : OwnVault {

        val begins = mutableListOf<TransferRequest>()
        val secrets = mutableListOf<String>()
        val standingBegins = mutableListOf<StandingOrderRequest>()
        val standingSecrets = mutableListOf<String>()
        val templates = mutableListOf<TransferTemplate>()
        val templateSaves = mutableListOf<TransferTemplate>()
        val templateDeletes = mutableListOf<Long>()
        private var nextTemplateId = 1L
        val codes = mutableListOf<String>()
        var reloads = 0
        /** #2536 review: der Test hält den Lesevorgang an, um Modiwechsel und Lock dazwischen zu legen. */
        var recipientReads = 0
        var polls = 0
        var confirms = 0
        var cancelCalls = 0

        /** The Looper every fake bridge step ran on — the dispatcher rule is part of the contract (#3075). */
        var stepLoopers = mutableListOf<Looper?>()

        /** When set, the next bridge step blocks until it is released (completion-while-blocked). */
        var stepGate: CountDownLatch? = null
        var closes = 0
        private var index = 0

        override fun listVaults(): List<de.girocrab.app.security.ManagedVault> = emptyList()
        override fun createVault(name: String): de.girocrab.app.security.ManagedVault =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")
        override fun deleteVault(id: String): Unit =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")

        override fun beginTransfer(request: TransferRequest, secret: String, demo: Boolean): TransferRun {
            begins += request
            secrets += secret
            beginError?.let { throw it }
            return Run()
        }

        override fun beginStandingOrder(
            request: StandingOrderRequest,
            secret: String,
            demo: Boolean,
        ): TransferRun {
            standingBegins += request
            standingSecrets += secret
            standingError?.let { throw it }
            return Run()
        }

        override fun listTransferTemplates(): List<TransferTemplate> = templates.toList()

        override fun saveTransferTemplate(template: TransferTemplate): Long {
            templateSaves += template
            templateError?.let { throw it }
            val id = if (template.id == 0L) nextTemplateId++ else template.id
            val saved = template.copy(id = id)
            templates.removeAll { it.id == id }
            templates += saved
            return id
        }

        override fun deleteTransferTemplate(id: Long) {
            templateDeletes += id
            templates.removeAll { it.id == id }
        }

        override fun beginSync(connectionId: Long, secret: String, demo: Boolean): SyncRun =
            throw UnsupportedOperationException("Abrufe laufen hier nicht über den Kern")
        override fun beginQuietSync(connectionId: Long, secret: String, demo: Boolean): SyncRun =
            throw UnsupportedOperationException("Stillabgleich läuft hier nicht über den Kern")

        override fun beginAccountSync(accountId: Long, secret: String, demo: Boolean): SyncRun =
            throw UnsupportedOperationException("Konto-Abruf läuft hier nicht über den Kern")

        override fun snapshot(): VaultSnapshot {
            reloads++
            return VaultSnapshot()
        }

        // 4.8b: Händler-Domain und Logo sind nicht Teil der Transfertests.
        override fun setMerchantDomain(merchantKey: String, domain: String?): String? = null
        override suspend fun fetchLogo(domain: String): ByteArray? = null

        // Splits haben ihren eigenen Test (`AppViewModelWriteTest`).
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

        private inner class Run : TransferRun {
            private fun next(): TransferStep {
                stepLoopers.add(Looper.myLooper())
                stepGate?.await()
                return steps.getOrElse(index++) { throw IllegalStateException("der Test hat keinen Schritt mehr") }
            }

            override fun awaitsOrderApproval(): Boolean = false
            override suspend fun start(): TransferStep = next()
            override suspend fun submitCode(code: String): TransferStep {
                codes += code
                return next()
            }
            override suspend fun poll(): TransferStep {
                polls++
                return next()
            }
            override suspend fun confirmPayee(): TransferStep {
                confirms++
                return next()
            }
            override suspend fun cancel(): TransferCancel {
                cancelCalls++
                return cancels.getOrElse(cancelCalls - 1) { TransferCancel.Cancelled }
            }
            override fun close() {
                closes++
            }
        }

        // --- everything the transfer path does not use ---------------------------------------

        private fun unused(what: String): Nothing =
            throw UnsupportedOperationException("$what wird im Überweisungstest nicht gebraucht")

        override val accountCount: Int get() = 1
        override val accountNames: List<String> get() = listOf("Girokonto")
        override fun writeBackup(destPath: String, password: String) = unused("writeBackup")

        override fun restoreBackup(backupPath: String, password: String) = unused("restoreBackup")
        override fun createOfflineAccount(name: String, kind: String, currency: String, openingCents: Long): Long =
            unused("createOfflineAccount")
        override fun checkpoint() = Unit
        override fun saveRule(rule: CoreRule): Long = unused("saveRule")
        override fun deleteRule(ruleId: Long) = unused("deleteRule")
        override fun applyRules(onlyUncategorized: Boolean): Int = unused("applyRules")
        override fun applyRule(ruleId: Long, onlyUncategorized: Boolean): Int = unused("applyRule")
        override fun previewRule(rule: CoreRule, limit: Int): List<CoreBooking> = unused("previewRule")
        override fun knownRecipients(): List<CoreKnownRecipient> {
            recipientReads++
            recipientGate?.await(10, TimeUnit.SECONDS)
            recipientError?.let { throw it }
            return recipients
        }
        override fun seedDemoData(): Int = unused("seedDemoData")
        override fun markBookingRecurring(
            bookingId: Long,
            interval: RecurrenceInterval,
            customDates: List<String>,
        ) = unused("markBookingRecurring")
        override fun setTransactionCategory(bookingId: Long, categoryId: Long?) = unused("setTransactionCategory")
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
        // Die Tresorübernahme lädt jedoch auch Monatskopf/Top-Kategorien; harmlos leer statt
        // Exception, damit der Test nicht vom Abfangen einer nicht verdrahteten Methode abhängt.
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

        override fun setCategoryBudget(categoryId: Long, budgetCents: Long?) = unused("setCategoryBudget")

        // 3.4 (#3148): Budgetfortschritt und KPI-Shares haben ihren Test in AppViewModelWriteTest;
        // der Screen-Effekt liest den Fortschritt beim Öffnen, deshalb hier harmlos leer.
        override fun listCategoryBudgetProgress(
            year: Int,
            month: Int,
        ): List<de.girocrab.app.model.CoreCategoryBudgetProgress> = emptyList()

        override fun bookingKpiShares(ids: List<Long>): List<de.girocrab.app.model.CoreKpiShare> = emptyList()

        override fun close() = Unit
    }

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

    private fun awaitTemplates(vm: AppViewModel, timeoutMs: Long = 5_000) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (vm.lastTemplates?.isCompleted == true) return
            Thread.sleep(10)
        }
        throw AssertionError("the template read did not finish within $timeoutMs ms")
    }
    /**
     * #2401: die Empfängerliste kommt aus dem Kern (Buchungen **und** Daueraufträge), nicht mehr aus
     * den Buchungen der App. Der Tresor hier liefert einen Empfänger, der in der Momentaufnahme nicht
     * vorkommt — stünde er trotzdem im Zustand, wäre er aus der App gerechnet worden.
     */
    @Test
    fun theRecipientsComeFromTheCore() {
        val vm = AppViewModel()
        val vault = TransferVault(
            steps = emptyList(),
            recipients = listOf(
                CoreKnownRecipient(
                    name = "Stadtwerke Spandau",
                    iban = "DE44500105175407324931",
                    timesUsed = 0u,
                    lastUsed = "2026-12-01",
                    hidden = false,
                ),
            ),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)
        awaitRecipients(vm)

        assertEquals(listOf("Stadtwerke Spandau"), vm.state.value.knownRecipients.map { it.name })
    }

    /**
     * Review #2536: der Demo-Modus hält das eigene Handle offen, damit das Umschalten nichts neu
     * liest — die Handle-Identität sagt also nichts über den gezeigten Modus. Ein Lesefehler des
     * eigenen Tresors darf deshalb nicht in den Demo-Modus lecken: dort kommen die Empfänger aus
     * den Demodaten, eine Fehlermeldung über den Tresor hätte keinen Bezug mehr. Der Lesevorgang
     * wird angehalten, auf Demo geschaltet und erst dann scheitern gelassen.
     */
    @Test
    fun aFailingRecipientReadStaysOutOfDemoMode() = VaultThread().use { io ->
        val gate = CountDownLatch(1)
        val vm = AppViewModel(ioDispatcher = io.dispatcher)
        val vault = TransferVault(
            steps = emptyList(),
            recipientGate = gate,
            recipientError = IllegalStateException("der Tresor antwortet nicht"),
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)
        awaitRecipientRead(vault)

        vm.showDemo()
        awaitDemo(vm)

        gate.countDown()
        io.settle()

        assertNull("kein Tresor-Fehler im Demo-Modus", vm.state.value.error)
        assertTrue("die Demodaten bleiben die Quelle", vm.state.value.knownRecipients.isEmpty())
        assertEquals(VaultState.Demo, vm.state.value.vaultState)
    }

    /**
     * Review #2536: eine Liste, die erst nach dem Lock eintrifft, gehört zu einem geschlossenen
     * Tresor. Prüfung und Veröffentlichung sind deshalb derselbe Schritt.
     */
    @Test
    fun aLateRecipientReadDoesNotSurviveTheLock() = VaultThread().use { io ->
        val gate = CountDownLatch(1)
        val vm = AppViewModel(ioDispatcher = io.dispatcher)
        // Mit einem echten Empfänger: eine leere Liste würde nicht zeigen, ob eine späte Liste
        // veröffentlicht wurde (#2536 review).
        val vault = TransferVault(
            steps = emptyList(),
            recipients = listOf(recipient("Stadtwerke Spandau")),
            recipientGate = gate,
        )
        vm.adoptOwnVault(snapshotWithAccount(), vault)
        awaitRecipientRead(vault)

        vm.lock()
        gate.countDown()
        io.settle()

        assertTrue("kein Empfänger im gesperrten Zustand", vm.state.value.knownRecipients.isEmpty())
        assertNull(vm.state.value.error)
        assertEquals(VaultState.Locked, vm.state.value.vaultState)
    }

    /**
     * Review #2536: ein Tresorwechsel hält den Modus auf `Own`. Ein später Fehler von Tresor A darf
     * deshalb die Empfängerliste von Tresor B weder leeren noch eine Fehlermeldung darüber setzen —
     * Modus und Identität entscheiden zusammen, im selben Schritt wie das Schreiben.
     */
    @Test
    fun aLateErrorFromTheOldVaultLeavesTheNewVaultAlone() = VaultThread().use { io ->
        val gate = CountDownLatch(1)
        val vm = AppViewModel(ioDispatcher = io.dispatcher)
        val old = TransferVault(
            steps = emptyList(),
            recipientGate = gate,
            recipientError = IllegalStateException("Tresor A antwortet nicht mehr"),
        )
        vm.adoptOwnVault(snapshotWithAccount(), old)
        awaitRecipientRead(old)

        val next = TransferVault(steps = emptyList(), recipients = listOf(recipient("Stadtwerke Spandau")))
        vm.adoptOwnVault(snapshotWithAccount(), next)

        // Erst Tresor A scheitern lassen, dann B lesen: derselbe Thread arbeitet die Aufträge der
        // Reihe nach ab, A ist also vor B dran. `settle` wartet auf beide (#2536 review).
        gate.countDown()
        io.settle()

        assertEquals(
            "die Liste gehört weiter zu Tresor B",
            listOf("Stadtwerke Spandau"),
            vm.state.value.knownRecipients.map { it.name },
        )
        assertNull("kein Fehler von Tresor A über Tresor B", vm.state.value.error)
    }

    /**
     * Review #2536, der enge Fall: wechselt der Tresor auf einen mit **gleicher** Momentaufnahme und
     * ohne Empfänger, sieht `AppUiState` danach genauso aus wie vorher. Ein `_state.update` kann den
     * Wechsel dann nicht bemerken — deshalb entscheidet der gemeinsame Halter, nicht der Zustandswert.
     */
    @Test
    fun aLateErrorFromTheOldVaultIsNotPublishedWhenTheStateLooksTheSame() = VaultThread().use { io ->
        val gate = CountDownLatch(1)
        val vm = AppViewModel(ioDispatcher = io.dispatcher)
        val old = TransferVault(
            steps = emptyList(),
            recipientGate = gate,
            recipientError = IllegalStateException("Tresor A antwortet nicht mehr"),
        )
        vm.adoptOwnVault(snapshotWithAccount(), old)
        awaitRecipientRead(old)
        // Der Kaltstart lädt noch Demo-Daten (`loading = true`); erst danach steht der Zustand fest.
        runBlocking { vm.demoLoad?.join() }

        val before = vm.state.value
        val next = TransferVault(steps = emptyList())
        vm.adoptOwnVault(snapshotWithAccount(), next)
        // Der Tresorwechsel erhöht `analyticsEpoch` (#3189) und `recurringEpoch` (#3440) —
        // Auswertung und Vertragsliste laden danach neu. Alles andere muss unverändert aussehen:
        // genau das ist die Prämisse dieses Tests.
        assertEquals(
            "der Zustand sieht nach dem Wechsel bis auf die Lade-Zähler gleich aus",
            before.copy(
                analyticsEpoch = before.analyticsEpoch + 1,
                recurringEpoch = before.recurringEpoch + 1,
                vaultSession = before.vaultSession + 1,
                flowTotalsLoading = true,
                // #3148: die Übernahme startet auch die Kernabfrage für Monatskopf/Top-Kategorien.
                // Sie ist noch nicht abgeschlossen (der Empfänger-Read blockiert den einen
                // IO-Thread), deshalb ist das alte Ergebnis geleert und das Lade-Flag gesetzt.
                streamCoreTotals = null,
                streamCoreTotalsLoading = true,
            ),
            vm.state.value,
        )

        gate.countDown()
        io.settle()

        assertNull("kein Fehler von Tresor A über Tresor B", vm.state.value.error)
        assertEquals(VaultState.Own, vm.state.value.vaultState)
        assertTrue(vm.state.value.knownRecipients.isEmpty())
    }

    /**
     * Ein eigener Thread für die Empfängerlesevorgänge (#2536 review): [settle] wartet darauf, dass
     * der Lesevorgang **samt Veröffentlichung** fertig ist, statt eine Wartezeit zu raten. Das ist
     * deterministisch, weil der Thread seine Aufgaben der Reihe nach abarbeitet: die Veröffentlichung
     * gehört zum laufenden Lesevorgang, der nächste Auftrag kommt erst danach dran.
     */
    private class VaultThread : AutoCloseable {
        private val executor: ExecutorService = Executors.newSingleThreadExecutor()
        val dispatcher: CoroutineDispatcher = executor.asCoroutineDispatcher()

        fun settle() {
            executor.submit {}.get(5, TimeUnit.SECONDS)
        }

        override fun close() {
            (dispatcher as ExecutorCoroutineDispatcher).close()
        }
    }

    private fun recipient(name: String) = CoreKnownRecipient(
        name = name,
        iban = "DE44500105175407324931",
        timesUsed = 0u,
        lastUsed = "2026-12-01",
        hidden = false,
    )

    private fun awaitRecipientRead(vault: TransferVault, timeoutMs: Long = 5_000) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (vault.recipientReads >= 1) return
            Thread.sleep(10)
        }
        throw AssertionError("der Leselauf der Empfänger begann nicht innerhalb von $timeoutMs ms")
    }

    private fun awaitDemo(vm: AppViewModel, timeoutMs: Long = 5_000) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (vm.state.value.vaultState == VaultState.Demo) return
            Thread.sleep(10)
        }
        throw AssertionError("der Demo-Modus wurde nicht gezeigt")
    }

    private fun awaitRecipients(vm: AppViewModel, timeoutMs: Long = 5_000) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (vm.state.value.knownRecipients.isNotEmpty()) return
            Thread.sleep(10)
        }
        throw AssertionError("the core's recipients did not reach the state within $timeoutMs ms")
    }
}
