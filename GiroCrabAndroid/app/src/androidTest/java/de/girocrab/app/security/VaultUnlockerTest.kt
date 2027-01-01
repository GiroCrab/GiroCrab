package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Covers the rule this step is about: a biometric prompt that does not authenticate yields no
 * cipher, and therefore no vault. The prompt is replaced by a fake — an emulator has no enrolled
 * biometric to hand a real `CryptoObject` to — but the Keystore, the wrapped key and the core are
 * the real thing.
 */
@RunWith(AndroidJUnit4::class)
class VaultUnlockerTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    /**
     * The app's data directory is the production vault location. Both `@Before` and `@After` wipe
     * state, so the test gets its own directory and never touches a real vault.
     */
    private val testDir = File(context.filesDir, "test-unlock")
    private val alias = "girocrab.test.unlock"
    private val wrappedFile = File(testDir, "device-key.bin")
    private val vaultFile = File(File(testDir, "vaults"), "girocrab.sqlcipher")
    private val opener = NativeVaultOpener()

    private fun keyStore() = VaultKeyStore(wrappedFile, alias, requireUserAuthentication = false)

    @Before
    fun clean() {
        deleteAlias()
        testDir.deleteRecursively()
        testDir.mkdirs()
    }

    @After
    fun tearDown() {
        testDir.deleteRecursively()
        deleteAlias()
    }

    @Test
    fun nothingStoredMeansNoVaultOnDevice() {
        var prompted = false
        val unlocker = unlocker { cipher, _, _, onResult ->
            prompted = true
            onResult(PromptResult.Succeeded(cipher))
        }

        var result: UnlockResult? = null
        unlocker.unlock { result = it }

        assertEquals(UnlockResult.NoVaultOnDevice, result)
        assertFalse("no prompt without a wrapped key", prompted)
        assertFalse("no vault may be created", vaultFile.exists())
    }

    @Test
    fun cancelledPromptUnlocksNothing() {
        storeWrappedKey()
        val sizeBefore = vaultBytes()
        var prompted = false
        val unlocker = unlocker { _, _, _, onResult ->
            prompted = true
            onResult(PromptResult.Cancelled)
        }

        var result: UnlockResult? = null
        unlocker.unlock { result = it }

        assertTrue("the prompt has to be shown", prompted)
        assertTrue("cancellation must not open anything, was $result", result is UnlockResult.Refused)
        assertEquals("a cancelled prompt must not write to the vault", sizeBefore, vaultBytes())
    }

    @Test
    fun failedPromptUnlocksNothing() {
        storeWrappedKey()
        val sizeBefore = vaultBytes()
        val unlocker = unlocker { _, _, _, onResult ->
            onResult(PromptResult.Failed("zu viele Versuche"))
        }

        var result: UnlockResult? = null
        unlocker.unlock { result = it }

        assertEquals(UnlockResult.Refused("zu viele Versuche"), result)
        assertEquals("a failed prompt must not write to the vault", sizeBefore, vaultBytes())
    }

    /**
     * A cipher that was not handed to the prompt must never be able to unwrap the key — otherwise
     * a caller could pass an unauthenticated cipher through the prompt result.
     */
    @Test
    fun foreignCipherIsRefused() {
        storeWrappedKey()
        val sizeBefore = vaultBytes()
        // An *initialized* cipher from the same key: only the identity check can refuse it, so the
        // test cannot pass just because an uninitialized cipher would fail anyway.
        val foreign = keyStore().unlockCipher()
        val unlocker = unlocker { _, _, _, onResult ->
            onResult(PromptResult.Succeeded(foreign))
        }

        var result: UnlockResult? = null
        unlocker.unlock { result = it }

        assertTrue("a foreign cipher must be refused, was $result", result is UnlockResult.Refused)
        assertEquals("a foreign cipher must not write to the vault", sizeBefore, vaultBytes())
    }

    /**
     * Android never creates a vault (#1459, Import-only). With a key but no file, opening would
     * create an empty vault and make "the data is gone" look like "there was never data".
     */
    @Test
    fun missingVaultFileIsReportedWithoutPrompt() {
        storeWrappedKey(createVault = false)
        var prompted = false
        val unlocker = unlocker { cipher, _, _, onResult ->
            prompted = true
            onResult(PromptResult.Succeeded(cipher))
        }

        var result: UnlockResult? = null
        unlocker.unlock { result = it }

        assertEquals(UnlockResult.VaultMissing, result)
        assertFalse("a missing vault must not prompt", prompted)
        assertFalse("an empty vault must not be created", vaultFile.exists())
    }

    @Test
    fun authenticatedPromptOpensTheVault() {
        val key = storeWrappedKey()
        createVaultFile(key)
        val unlocker = unlocker { cipher, _, _, onResult ->
            onResult(PromptResult.Succeeded(cipher))
        }

        var result: UnlockResult? = null
        unlocker.unlock { result = it }

        val opened = result as? UnlockResult.Opened
        assertTrue("expected an opened vault, was $result", opened != null)
        assertNull("an existing vault has no fresh recovery key", opened!!.recoveryKey)
        try {
            assertEquals(0, opened.vault.accountCount)
        } finally {
            opened!!.vault.close()
        }
        assertTrue("the vault file has to exist now", vaultFile.length() > 0)
    }

    @Test
    fun invalidatedKeystoreKeyIsReportedWithoutPrompt() {
        storeWrappedKey()
        deleteAlias()
        var prompted = false
        val unlocker = unlocker { cipher, _, _, onResult ->
            prompted = true
            onResult(PromptResult.Succeeded(cipher))
        }

        var result: UnlockResult? = null
        unlocker.unlock { result = it }

        assertEquals(UnlockResult.KeyInvalidated, result)
        assertFalse("an invalidated key must not prompt", prompted)
    }

    /**
     * The catch that guards a prompt which never calls back must not answer on top of an answer:
     * a caller that throws while handling the result would otherwise receive a refusal instead of
     * the opened vault, and the lock screen would show the wrong reason.
     */
    @Test
    fun throwingCallerIsAnsweredOnlyOnce() {
        val key = storeWrappedKey()
        createVaultFile(key)
        val unlocker = unlocker { cipher, _, _, onResult ->
            onResult(PromptResult.Succeeded(cipher))
        }

        val results = mutableListOf<UnlockResult>()
        unlocker.unlock { result ->
            results += result
            throw IllegalStateException("Oberfläche scheitert beim Lesen der Kontozahl")
        }

        assertEquals("exactly one answer, was $results", 1, results.size)
        val opened = results.single() as? UnlockResult.Opened
        assertTrue("expected the opened vault, was ${results.single()}", opened != null)
        opened!!.vault.close()
    }

    /**
     * #1428 (2.5): the soft lock only takes the window away — the vault is still open. Releasing it
     * has to prove the key without opening a second vault and without writing anything.
     */
    @Test
    fun softReleaseProvesTheKeyWithoutOpeningTheVault() {
        storeWrappedKey(createVault = false)
        var prompted = false
        val unlocker = unlocker { cipher, _, _, onResult ->
            prompted = true
            onResult(PromptResult.Succeeded(cipher))
        }

        var result: UnlockResult? = null
        unlocker.releaseSoftLock { result = it }

        assertTrue("the prompt has to be shown", prompted)
        assertEquals("expected the window to open again, was $result", UnlockResult.SoftReleased, result)
        assertEquals("the soft lock must not create a vault", 0L, vaultBytes())
    }

    /** A refused prompt leaves the window locked — the vault stays untouched either way. */
    @Test
    fun cancelledSoftReleaseKeepsTheWindowLocked() {
        storeWrappedKey(createVault = true)
        val before = vaultBytes()
        val unlocker = unlocker { _, _, _, onResult -> onResult(PromptResult.Cancelled) }

        var result: UnlockResult? = null
        unlocker.releaseSoftLock { result = it }

        assertTrue("a cancelled prompt is a refusal, was $result", result is UnlockResult.Refused)
        assertEquals("the vault file must stay as it was", before, vaultBytes())
    }

    /**
     * A stored key without its vault is not a vault: nothing may be created behind the prompt.
     * The answer is `VaultMissing`, not `NoVaultOnDevice` — the key exists, only the file is gone,
     * and that is exactly the situation the import path from 2.4 is for.
     */
    @Test
    fun storedKeyWithoutVaultFileReportsAMissingVault() {
        storeWrappedKey(createVault = false)
        val unlocker = unlocker { cipher, _, _, onResult -> onResult(PromptResult.Succeeded(cipher)) }

        var result: UnlockResult? = null
        unlocker.unlock { result = it }

        assertEquals(UnlockResult.VaultMissing, result)
        assertFalse("no vault may be created", vaultFile.exists())
    }

    // -------------------------------------------------------------------------------------------
    // Tresor anlegen (Review zum Setup-Weg, iOS-Nachbau): erster Unlock mit leerer Datei erzeugt
    // Schlüssel und Tresor. Die allowCreate-Regel: anlegen nur, wenn nichts zu zerstören ist.
    // -------------------------------------------------------------------------------------------

    /** Erfolgsfall: Schlüssel im Keystore, Tresordatei angelegt, geöffnet mit 0 Konten. */
    @Test
    fun setupCreatesKeyAndVault() {
        var result: UnlockResult? = null
        val unlocker = unlocker { cipher, _, _, onResult -> onResult(PromptResult.Succeeded(cipher)) }
        unlocker.setup { result = it }

        val opened = result as? UnlockResult.Opened
        assertTrue("expected a created vault, was $result", opened != null)
        val recovery = opened!!.recoveryKey
        assertNotNull("a newly created key must be offered for the recovery dialog once", recovery)
        assertEquals("the offered recovery key has to be the 32-byte master key", 32, Base64.getDecoder().decode(recovery).size)
        try {
            assertEquals(0, opened.vault.accountCount)
        } finally {
            opened!!.vault.close()
        }
        assertTrue("the vault file has to exist now", vaultFile.length() > 0)
        assertEquals("the wrapped key has to be stored", VaultKeyStore.State.Ready, keyStore().state())
        // Und der so angelegte Tresor öffnet wieder: dieselbe Regel, mit der iOS fortbesteht.
        var again: UnlockResult? = null
        unlocker.unlock { again = it }
        val reopened = again as? UnlockResult.Opened
        assertTrue("expected the vault to reopen, was $again", reopened != null)
        assertNull("the key must not be offered a second time", reopened!!.recoveryKey)
        reopened.vault.close()
    }

    /** Ohne bestätigten Prompt entsteht nichts — auch kein Schlüssel im Keystore. */
    @Test
    fun cancelledSetupCreatesNothing() {
        val unlocker = unlocker { _, _, _, onResult -> onResult(PromptResult.Cancelled) }

        var result: UnlockResult? = null
        unlocker.setup { result = it }

        assertTrue("a cancelled setup is a refusal, was $result", result is UnlockResult.Refused)
        assertFalse("no vault file", vaultFile.exists())
        assertEquals("no wrapped key either", VaultKeyStore.State.NotSetUp, keyStore().state())
    }

    /** Ohne eingerichtete Biometrie: ein eigener Hinweis statt „Geräteschlüssel ist ungültig“ (#4403). */
    @Test
    fun setupWithoutBiometricsCreatesNothingAndSaysWhy() {
        var result: UnlockResult? = null
        unlocker(promptWithoutBiometrics()).setup { result = it }

        assertEquals(UnlockResult.BiometricsMissing(canEnroll = true), result)
        assertFalse("no vault file", vaultFile.exists())
        assertEquals("no wrapped key either", VaultKeyStore.State.NotSetUp, keyStore().state())
    }

    /** Auch das Einfügen des Tresor-Schlüssels setzt ohne Biometrie nichts zurück (#4403). */
    @Test
    fun recoveryKeyWithoutBiometricsTouchesNothing() {
        val key = storeWrappedKey(createVault = true)
        val before = wrappedFile.readBytes()
        var result: UnlockResult? = null
        unlocker(promptWithoutBiometrics()).importKey(Base64.getEncoder().encodeToString(key)) { result = it }

        assertEquals(UnlockResult.BiometricsMissing(canEnroll = true), result)
        assertArrayEquals("the wrapped key is untouched", before, wrappedFile.readBytes())
    }

    /** Die allowCreate-Regel: eine existierende Tresordatei wird nie von einem neuen Schlüssel überlagert. */
    @Test
    fun setupRefusesWhenAVaultFileExists() {
        val key = storeWrappedKey(createVault = true)
        var result: UnlockResult? = null
        val unlocker = unlocker { cipher, _, _, onResult -> onResult(PromptResult.Succeeded(cipher)) }
        unlocker.setup { result = it }

        assertTrue("an existing vault must be refused, was $result", result is UnlockResult.Refused)
        assertEquals("the stored data stays intact", vaultBytes(), vaultFile.length())
        val round = keyStore().readWrapped(keyStore().unlockCipher())
        assertArrayEquals("the key is untouched", key, round)
        round.fill(0)
    }

    /** Auch ein vorhandener Geräteschlüssel ohne Tresordatei wird nicht überschrieben. */
    @Test
    fun setupRefusesWhenAKeyExistsWithoutVault() {
        storeWrappedKey(createVault = false)
        val unlocker = unlocker { cipher, _, _, onResult -> onResult(PromptResult.Succeeded(cipher)) }

        var result: UnlockResult? = null
        unlocker.setup { result = it }

        assertTrue("a stored key must be refused, was $result", result is UnlockResult.Refused)
        assertFalse("no vault may appear", vaultFile.exists())
    }

    /** Eine neu erzeugte Biometrie (ungültiger Schlüssel) ist kein Freibrief für ein neues Anlegen. */
    @Test
    fun setupReportsAnInvalidatedKeyInsteadOfOverwriting() {
        storeWrappedKey(createVault = true)
        val vaultBytesBefore = vaultBytes()
        deleteAlias()
        val unlocker = unlocker { cipher, _, _, onResult -> onResult(PromptResult.Succeeded(cipher)) }

        var result: UnlockResult? = null
        unlocker.setup { result = it }

        assertEquals("the vault waits behind a backup, was $result", UnlockResult.KeyInvalidated, result)
        assertEquals(
            "nothing may be changed behind the invalidation",
            vaultBytesBefore,
            vaultBytes(),
        )
    }

    /** Die Base64-Kopie vom Anlegen bringt den Tresor nach Keystore-Verlust zurück (#1472). */
    @Test
    fun importedRecoveryKeyRestoresTheVaultAfterInvalidation() {
        val key = storeWrappedKey(createVault = true)
        deleteAlias()
        val unlocker = unlocker { cipher, _, _, onResult -> onResult(PromptResult.Succeeded(cipher)) }

        var result: UnlockResult? = null
        unlocker.importKey(Base64.getEncoder().encodeToString(key)) { result = it }

        val opened = result as? UnlockResult.Opened
        assertTrue("the pasted key must reopen the vault, was $result", opened != null)
        assertNull("an imported key is not a newly generated one", opened!!.recoveryKey)
        try {
            assertEquals(0, opened.vault.accountCount)
        } finally {
            opened.vault.close()
        }
        assertEquals("the pasted key has to be wrapped again", VaultKeyStore.State.Ready, keyStore().state())
    }

    /** Ein kaputter Text darf weder den Tresor noch den Keystore-Zustand verändern. */
    @Test
    fun invalidRecoveryKeyIsRefusedWithoutTouchingTheVault() {
        storeWrappedKey(createVault = true)
        deleteAlias()
        val before = vaultBytes()
        var prompted = false
        val unlocker = unlocker { cipher, _, _, onResult ->
            prompted = true
            onResult(PromptResult.Succeeded(cipher))
        }

        var result: UnlockResult? = null
        unlocker.importKey("kein-base64!") { result = it }

        assertTrue("a broken key must be refused, was $result", result is UnlockResult.Refused)
        assertFalse("no prompt for an invalid key", prompted)
        assertEquals(before, vaultBytes())
    }

    // --- helpers ---------------------------------------------------------------------------

    /**
     * A zero-byte file is not a vault: the core would initialise an empty database there and the
     * screen would look unlocked with nothing behind it. Same answer as a missing file — and no
     * prompt, because there is nothing worth asking for.
     */
    @Test
    fun emptyVaultFileIsReportedWithoutPrompt() {
        storeWrappedKey(createVault = false)
        vaultFile.parentFile?.mkdirs()
        assertTrue("the empty file has to exist for this case", vaultFile.createNewFile())
        var prompted = false
        val unlocker = unlocker { cipher, _, _, onResult ->
            prompted = true
            onResult(PromptResult.Succeeded(cipher))
        }

        var result: UnlockResult? = null
        unlocker.unlock { result = it }

        assertEquals(UnlockResult.VaultMissing, result)
        assertFalse("a zero-byte file must not reach the prompt", prompted)
        assertEquals("the file must not be initialised", 0L, vaultFile.length())
    }

    /** The file disappears between prompt and open: the guard behind the prompt has to catch it. */
    @Test
    fun vaultFileVanishesDuringThePrompt() {
        storeWrappedKey(createVault = true)
        val unlocker = unlocker { cipher, _, _, onResult ->
            vaultFile.delete()
            onResult(PromptResult.Succeeded(cipher))
        }

        var result: UnlockResult? = null
        unlocker.unlock { result = it }

        assertEquals(UnlockResult.VaultMissing, result)
        assertFalse("no vault may be created behind the prompt", vaultFile.exists())
    }

    /**
     * A key the Keystore rejected after biometrics changed cannot be retried, and the soft-lock
     * screen hides the import — so this has to travel as `KeyInvalidated`, not as "try again".
     */
    @Test
    fun invalidatedKeyDuringSoftReleaseIsReported() {
        storeWrappedKey(createVault = true)
        deleteAlias()
        var prompted = false
        val unlocker = unlocker { cipher, _, _, onResult ->
            prompted = true
            onResult(PromptResult.Succeeded(cipher))
        }

        var result: UnlockResult? = null
        unlocker.releaseSoftLock { result = it }

        assertEquals(UnlockResult.KeyInvalidated, result)
        assertFalse("a dead key must not reach a prompt", prompted)
    }

    private fun createVaultFile(key: ByteArray) {
        val vault = opener.open(opener.defaultVaultPath(testDir), key.copyOf())
        checkNotNull(vault) { "native core not linked" }.close()
    }

    private fun promptWithoutBiometrics() = object : CipherPrompt {
        override fun authenticate(cipher: Cipher, title: String, subtitle: String, onResult: (PromptResult) -> Unit) =
            error("no prompt without biometrics")

        override fun missingBiometrics() = UnlockResult.BiometricsMissing(canEnroll = true)
    }

    private fun unlocker(prompt: CipherPrompt) = VaultUnlocker(
        keyStore = keyStore(),
        opener = opener,
        prompt = prompt,
        filesDir = testDir,
    )

    /**
     * Stores a key and proves the plain round-trip first. If the unlocker test fails afterwards,
     * the defect is in the unlocker, not in the store — otherwise both look identical in the log.
     */
    private fun storeWrappedKey(createVault: Boolean = true): ByteArray {
        val key = ByteArray(VaultKeyStore.VAULT_KEY_BYTES) { (it + 11).toByte() }
        val store = keyStore()
        store.storeWrapped(key, store.setupCipher())
        assertEquals(VaultKeyStore.State.Ready, store.state())
        assertArrayEquals(
            "wrapped key must read back before the unlocker is involved",
            key,
            store.readWrapped(store.unlockCipher()),
        )
        // On a device the import created the file; without it the unlocker reports VaultMissing.
        if (createVault) handleOrFail(opener.open(vaultFile.path, key)).close()
        return key
    }

    private fun vaultBytes(): Long = if (vaultFile.exists()) vaultFile.length() else 0L

    private fun handleOrFail(vault: OwnVault?): OwnVault =
        vault ?: throw AssertionError("core did not return a handle (not linked?)")

    private fun deleteAlias() {
        val keyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        if (keyStore.containsAlias(alias)) keyStore.deleteEntry(alias)
    }
}
