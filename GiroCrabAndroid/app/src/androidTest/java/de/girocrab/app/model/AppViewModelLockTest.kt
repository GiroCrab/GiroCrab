package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The window lock (#1428, 2.5) must survive every path that puts data back into the state. Only a
 * successful prompt clears it — everything else would hand out unlocked financial data.
 */
@RunWith(AndroidJUnit4::class)
class AppViewModelLockTest {

    /** `showOwnVault()` restores the cached snapshot; that must not lift the lock. */
    @Test
    fun cachedAdoptionKeepsTheBackgroundLock() {
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot())
        vm.lockForBackground()
        assertTrue("the lock has to be set first", vm.state.value.backgroundLocked)

        vm.showOwnVault()

        assertTrue("the cache must not lift the lock", vm.state.value.backgroundLocked)
        assertFalse("but the vault is still there", vm.state.value.vaultState == VaultState.Locked)
    }

    /** A lock that arrives before the vault does (import in the background) applies to the import. */
    @Test
    fun lockBeforeTheVaultArrivesAppliesToTheImport() {
        val vm = AppViewModel()
        assertFalse(vm.state.value.backgroundLocked)

        vm.lockForBackground()
        vm.adoptOwnVault(VaultSnapshot())

        assertTrue("imported data has to start locked", vm.state.value.backgroundLocked)
    }

    /**
     * Der kurze Wechsel in die Bank-App (Freigabe einer pushTAN) und zurück lässt die Oberfläche
     * offen — wie im Apple-Client, der erst nach 60 s im Hintergrund sperrt.
     */
    @Test
    fun aShortVisitInTheBackgroundKeepsTheWindowOpen() {
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot())

        vm.appWentToBackground(1_000)
        vm.appCameToForeground(1_000 + 30_000)

        assertFalse("nach 30 s bleibt die Oberfläche offen", vm.state.value.backgroundLocked)
    }

    /** Nach der Frist sperrt die Rückkehr das Fenster (weiterhin weich: der Tresor bleibt offen). */
    @Test
    fun aVisitOfAMinuteInTheBackgroundLocksTheWindow() {
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot())

        vm.appWentToBackground(1_000)
        vm.appCameToForeground(1_000 + 60_000)

        assertTrue("nach 60 s kehrt die Sperre zurück", vm.state.value.backgroundLocked)
    }
}
