package de.girocrab.app.model

import de.girocrab.app.security.ChallengeKind
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.PayeeCheck
import de.girocrab.app.security.PayeeMatch
import de.girocrab.app.security.TransferCancel
import de.girocrab.app.security.TransferChallenge
import de.girocrab.app.security.TransferOutcome
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import de.girocrab.app.security.TransferStep
import de.girocrab.app.ui.screens.SepaTransferDraft
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.girocrab_core.Booking as CoreBooking
import uniffi.girocrab_core.KnownRecipient as CoreKnownRecipient
import uniffi.girocrab_core.Rule as CoreRule

/**
 * The transfer half of #1430: the core owns the state machine, the ViewModel only walks it and tells
 * the UI what the bank wants. Every case here is one branch of `TransferStep` — including the two that
 * must never look like a success (SEPA Instant declined, outcome unknown).
 */
class AppViewModelTransferTest {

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
    ) : OwnVault {

        val begins = mutableListOf<TransferRequest>()
        val secrets = mutableListOf<String>()
        val codes = mutableListOf<String>()
        var reloads = 0
        var polls = 0
        var confirms = 0
        var cancelCalls = 0
        var closes = 0
        private var index = 0

        override fun beginTransfer(request: TransferRequest, secret: String, demo: Boolean): TransferRun {
            begins += request
            secrets += secret
            beginError?.let { throw it }
            return Run()
        }

        override fun snapshot(): VaultSnapshot {
            reloads++
            return VaultSnapshot()
        }

        private inner class Run : TransferRun {
            private fun next(): TransferStep =
                steps.getOrElse(index++) { throw IllegalStateException("der Test hat keinen Schritt mehr") }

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
        override fun knownRecipients(): List<CoreKnownRecipient> = recipients
        override fun seedDemoData(): Int = unused("seedDemoData")
        override fun setTransactionCategory(bookingId: Long, categoryId: Long?) = unused("setTransactionCategory")
        override fun updateTransactionNote(bookingId: Long, note: String) = unused("updateTransactionNote")
        override fun setTransactionChecked(bookingId: Long, checked: Boolean) = unused("setTransactionChecked")
        override fun setBookingTags(bookingId: Long, tagIds: List<Long>) = unused("setBookingTags")
        override fun createTag(name: String, colorHex: String) = unused("createTag")
        override fun deleteTag(tagId: Long) = unused("deleteTag")
        override fun createCategory(name: String, parentId: Long?, sfSymbol: String, colorHex: String): Long =
            unused("createCategory")
        override fun deleteCategory(categoryId: Long) = unused("deleteCategory")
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

    private fun awaitRecipients(vm: AppViewModel, timeoutMs: Long = 5_000) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (vm.state.value.knownRecipients.isNotEmpty()) return
            Thread.sleep(10)
        }
        throw AssertionError("the core's recipients did not reach the state within $timeoutMs ms")
    }
}
