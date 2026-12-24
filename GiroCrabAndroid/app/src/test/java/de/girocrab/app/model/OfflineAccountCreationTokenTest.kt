package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * The creation completion has to live in the ViewModel so an Activity recreation (which throws
 * away the submitting composition's callbacks) still lets the current composition close the sheet.
 */
class OfflineAccountCreationTokenTest {

    @Test
    fun publishesCompletionOnlyForTheCurrentSubmission() {
        val vm = AppViewModel(hasLocalVault = true)
        val first = vm.beginOfflineAccountCreation()
        val second = vm.beginOfflineAccountCreation()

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
        val first = vm.beginOfflineAccountCreation()
        vm.finishOfflineAccountCreation(first, success = true)
        vm.cancelOfflineAccountCreation()
        assertNull(vm.offlineAccountCreation.value)
        vm.finishOfflineAccountCreation(first, success = true)
        assertNull("a cancelled submission must stay ignored", vm.offlineAccountCreation.value)

        val second = vm.beginOfflineAccountCreation()
        vm.lock()
        assertNull(vm.offlineAccountCreation.value)
        vm.finishOfflineAccountCreation(second, success = true)
        assertNull("a lock/vault switch must invalidate the old submission", vm.offlineAccountCreation.value)
    }
}
