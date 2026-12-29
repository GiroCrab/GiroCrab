package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The creation completion has to live in the ViewModel so an Activity recreation (which throws
 * away the submitting composition's callbacks) still lets the current composition close the sheet.
 */
class OfflineAccountCreationTokenTest {

    @Test
    fun publishesCompletionOnlyForTheCurrentSubmission() {
        val vm = AppViewModel(hasLocalVault = true)
        val first = vm.beginOfflineAccountCreation()!!
        vm.finishOfflineAccountCreation(first, success = true)
        vm.consumeOfflineAccountCreation(first)
        val second = vm.beginOfflineAccountCreation()!!

        vm.finishOfflineAccountCreation(first, success = true)
        assertNull("a superseded submission must not report completion", vm.offlineAccountCreation.value)

        vm.finishOfflineAccountCreation(second, success = true)
        assertEquals(OfflineAccountCreation(second, true), vm.offlineAccountCreation.value)

        vm.consumeOfflineAccountCreation(second)
        assertNull(vm.offlineAccountCreation.value)
    }

    @Test
    fun cancelAndLockInvalidatePendingSubmissions() {
        val vm = AppViewModel(hasLocalVault = true)
        val first = vm.beginOfflineAccountCreation()!!
        vm.finishOfflineAccountCreation(first, success = true)
        vm.cancelOfflineAccountCreation()
        assertNull(vm.offlineAccountCreation.value)
        vm.finishOfflineAccountCreation(first, success = true)
        assertNull("a cancelled submission must stay ignored", vm.offlineAccountCreation.value)

        val second = vm.beginOfflineAccountCreation()!!
        vm.lock()
        assertNull(vm.offlineAccountCreation.value)
        vm.finishOfflineAccountCreation(second, success = true)
        assertNull("a lock/vault switch must invalidate the old submission", vm.offlineAccountCreation.value)
    }

    @Test
    fun liveSubmissionOwnershipSurvivesActivityRecreationAndResetsOnProcessDeath() {
        val vm = AppViewModel(hasLocalVault = true)
        assertFalse("a fresh process starts with no live submission", vm.offlineAccountSubmitting.value)

        val token = vm.beginOfflineAccountCreation()!!
        assertTrue(vm.offlineAccountSubmitting.value)

        // Activity recreation keeps the same ViewModel: a new composition reads the same live flag.
        val recreatedCompositionSees = vm.offlineAccountSubmitting.value
        assertTrue("rotation must not lose live-submission ownership", recreatedCompositionSees)

        vm.finishOfflineAccountCreation(token, success = true)
        assertTrue(
            "ownership stays until the completion is consumed, so reconciliation cannot fire early",
            vm.offlineAccountSubmitting.value,
        )
        vm.consumeOfflineAccountCreation(token)
        assertFalse(vm.offlineAccountSubmitting.value)

        val second = vm.beginOfflineAccountCreation()!!
        vm.cancelOfflineAccountCreation()
        assertFalse("dismissal or vault switch releases ownership", vm.offlineAccountSubmitting.value)
        vm.finishOfflineAccountCreation(second, success = true)
        assertFalse(vm.offlineAccountSubmitting.value)
    }

    @Test
    fun secondSubmissionIsRejectedSynchronouslyWhileFirstIsLive() {
        val vm = AppViewModel(hasLocalVault = true)
        val first = vm.beginOfflineAccountCreation()!!
        assertNull(
            "a second tap must not invalidate the first token or queue another create call",
            vm.beginOfflineAccountCreation(),
        )
        assertTrue(vm.offlineAccountSubmitting.value)

        vm.finishOfflineAccountCreation(first, success = false)
        vm.consumeOfflineAccountCreation(first)
        assertFalse(vm.offlineAccountSubmitting.value)

        val retry = vm.beginOfflineAccountCreation()!!
        vm.cancelOfflineAccountCreation()
        val afterCancel = vm.beginOfflineAccountCreation()!!
        assertTrue("retries remain possible after failure or dismissal", afterCancel > retry)
    }
}
