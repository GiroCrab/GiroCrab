package de.girocrab.app.model

import de.girocrab.app.security.NativeVaultOpener
import de.girocrab.app.security.VaultKeyStore
import de.girocrab.app.security.VaultUnlocker
import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AppViewModelBootstrapTest {

    @Test
    fun hasLocalVaultIsFalseWhenFilesDirEmpty() {
        val dir = Files.createTempDirectory("gc-bootstrap-empty").toFile()
        try {
            assertFalse(VaultUnlocker.hasLocalVault(dir))
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun hasLocalVaultIsFalseForZeroByteFiles() {
        val dir = Files.createTempDirectory("gc-bootstrap-zero").toFile()
        try {
            val keyFile = VaultKeyStore.defaultFile(dir)
            keyFile.parentFile?.mkdirs()
            keyFile.createNewFile()
            val vaultFile = File(NativeVaultOpener().defaultVaultPath(dir))
            vaultFile.parentFile?.mkdirs()
            vaultFile.createNewFile()
            assertFalse(VaultUnlocker.hasLocalVault(dir))
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun hasLocalVaultIsTrueWhenKeyOrVaultExists() {
        val dirWithKey = Files.createTempDirectory("gc-bootstrap-key").toFile()
        val dirWithVault = Files.createTempDirectory("gc-bootstrap-vault").toFile()
        try {
            val keyFile = VaultKeyStore.defaultFile(dirWithKey)
            keyFile.parentFile?.mkdirs()
            keyFile.writeBytes(byteArrayOf(1, 2, 3))
            assertTrue(VaultUnlocker.hasLocalVault(dirWithKey))

            val vaultFile = File(NativeVaultOpener().defaultVaultPath(dirWithVault))
            vaultFile.parentFile?.mkdirs()
            vaultFile.writeBytes(byteArrayOf(4, 5, 6))
            assertTrue(VaultUnlocker.hasLocalVault(dirWithVault))
        } finally {
            dirWithKey.deleteRecursively()
            dirWithVault.deleteRecursively()
        }
    }

    @Test
    fun bootstrapWithLocalVaultStartsLockedWithoutLoadingDemo() {
        val vm = AppViewModel(hasLocalVault = true)
        assertNull("demoLoad must not start when a local vault exists", vm.demoLoad)
        assertEquals(VaultState.Locked, vm.state.value.vaultState)
        assertTrue(vm.state.value.vaultMayHoldRealData)
        assertFalse(vm.state.value.loading)
    }

    @Test
    fun storedLanguageChoiceIsAdoptedOnStart() {
        assertEquals("en", AppViewModel(hasLocalVault = true, initialLanguage = "en").state.value.language)
        assertEquals("system", AppViewModel(hasLocalVault = true, initialLanguage = "garbage").state.value.language)
    }
}
