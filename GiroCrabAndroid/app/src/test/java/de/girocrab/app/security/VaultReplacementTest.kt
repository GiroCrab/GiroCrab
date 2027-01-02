package de.girocrab.app.security

import de.girocrab.app.model.RestorePreview
import java.io.File
import java.lang.reflect.Proxy
import java.nio.file.Files
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** An import must never cost the vault it replaces, whenever it ends. Invented contents only. */
class VaultReplacementTest {

    private val dir = Files.createTempDirectory("vault-replacement").toFile()
    private val vault = File(dir, "vault")
    private val key = File(dir, "device-key")

    @After
    fun tearDown() {
        dir.deleteRecursively()
    }

    /** Every file but the key, by name. */
    private fun files(): Map<String, String> =
        dir.listFiles()!!.filter { it != key }.associate { it.name to it.readText() }

    private fun put(vararg files: Pair<String, String>) = files.forEach { (name, text) -> File(dir, name).writeText(text) }

    private val old = arrayOf("vault" to "alt", "vault-wal" to "alt, noch nicht übertragen")

    private fun restore(ask: (String) -> Boolean, restored: () -> RestoreOutcome): ImportResult {
        val opener = NativeVaultOpener()
        val importer = VaultImporter(
            keyStore = VaultKeyStore(key, keyStore = KeyStore.getInstance(KeyStore.getDefaultType()).apply { load(null) }),
            opener = opener,
            prompt = { _, _, _, _ -> error("not asked here") },
            filesDir = dir,
        )
        val cipher = Cipher.getInstance(VaultKeyStore.TRANSFORMATION)
            .apply { init(Cipher.ENCRYPT_MODE, KeyGenerator.getInstance("AES").generateKey()) }
        var result: ImportResult? = null
        importer.restore(
            cipher, ByteArray(32) { 1 }, vault, "backup", "password",
            open = { path, _ ->
                File(path).writeText("neu")
                File("$path-wal").writeText("neu")
                fakeVault(path, restored)
            },
            ask = ask,
        ) { result = it }
        return result!!
    }

    /** What each restore was told about the keys. */
    private val takenOver = mutableListOf<Boolean>()

    private fun fakeVault(path: String, restored: () -> RestoreOutcome): OwnVault =
        Proxy.newProxyInstance(OwnVault::class.java.classLoader, arrayOf(OwnVault::class.java)) { _, method, args ->
            when (method.name) {
                "legacyRah10ConfirmationMessage" -> "Schlüssel übernehmen?"
                "restorePreview" -> RestorePreview(false, 0, 0, 0, 0, 0, 0, false, "leer")
                "restoreConfirmedBackupWithLegacyRah10Confirmation" -> {
                    takenOver += args[3] as Boolean
                    restored()
                }
                "close" -> File("$path-wal").delete().let { }
                else -> error(method.name)
            }
        } as OwnVault

    @Test
    fun theOldVaultIsInPlaceWhileTheQuestionIsOpen() {
        put(*old)
        var asked = 0
        val result = restore(
            ask = {
                asked++
                val now = files().filterKeys { !it.startsWith("vault.question") }
                assertEquals(mapOf(*old), now)
                true
            },
            restored = { RestoreOutcome(true, "") },
        )
        assertTrue("$result", result is ImportResult.Imported)
        assertEquals(1, asked)
        assertEquals(setOf("vault", "vault-wal"), files().keys)
        assertEquals("neu", vault.readText())
    }

    @Test
    fun theAnswerReachesTheRestoreAndANoStillRestoresTheData() {
        for (answer in listOf(true, false)) {
            takenOver.clear()
            put(*old)
            val result = restore(ask = { answer }, restored = { RestoreOutcome(true, "Hinweis") })
            assertEquals(listOf(answer), takenOver)
            assertEquals("Hinweis", (result as ImportResult.Imported).notice)
            assertEquals("neu", vault.readText())
        }
    }

    @Test
    fun noAnswerOrAFailedRestoreLeavesTheOldVault() {
        for (answer in listOf<(String) -> Boolean>({ error("keine Antwort") }, { true })) {
            put(*old)
            val result = restore(ask = answer, restored = { error("kaputt") })
            assertTrue("$result", result is ImportResult.Failed)
            assertEquals(mapOf(*old), files())
        }
    }

    @Test
    fun anImportThatWasCutOffBringsTheOldVaultBack() {
        put(
            "vault" to "halb", "vault-wal" to "halb", "vault.question" to "leer", "vault.question-wal" to "leer",
            "vault.replaced" to "alt", "vault.replaced-wal" to "alt, noch nicht übertragen",
        )
        settleInterruptedImport(vault, VaultKeyStore.State.NotSetUp)
        // what was at its place is not thrown away either
        assertEquals(mapOf(*old, "vault.kept-1" to "halb", "vault.kept-1-wal" to "halb"), files())
    }

    @Test
    fun cutOffBeforeTheNewVaultExisted() {
        put("vault.replaced" to "alt", "vault-wal" to "alt, noch nicht übertragen")
        settleInterruptedImport(vault, VaultKeyStore.State.NotSetUp)
        assertEquals(mapOf(*old), files())
    }

    @Test
    fun aMoveCutOffAfterTheWalGoesOnUnderTheSameName() {
        put("vault" to "halb", "vault.kept-1-wal" to "halb", "vault.replaced" to "alt", "vault.replaced-wal" to "alt, noch nicht übertragen")
        settleInterruptedImport(vault, VaultKeyStore.State.NotSetUp)
        assertEquals(mapOf(*old, "vault.kept-1" to "halb", "vault.kept-1-wal" to "halb"), files())

        dir.listFiles()!!.forEach { it.delete() }
        put("vault" to "neu", "vault.replaced" to "alt", "vault.kept-1-wal" to "alt")
        settleInterruptedImport(vault, VaultKeyStore.State.Invalidated)
        assertEquals(mapOf("vault" to "neu", "vault.kept-1" to "alt", "vault.kept-1-wal" to "alt"), files())
    }

    @Test
    fun aMoveAsideCutOffBeforeTheWalKeepsBothTogether() {
        put("vault.replaced" to "alt", "vault-wal" to "alt")
        settleInterruptedImport(vault, VaultKeyStore.State.Invalidated)
        assertEquals(mapOf("vault.kept-1" to "alt", "vault.kept-1-wal" to "alt"), files())
    }

    @Test
    fun filesOfAnotherVaultAreNotOverwritten() {
        put("vault" to "neu", "vault.replaced" to "alt", "vault.replaced-wal" to "alt", "vault.kept-1-wal" to "fremd")
        settleInterruptedImport(vault, VaultKeyStore.State.Invalidated)
        assertEquals(
            mapOf("vault" to "neu", "vault.kept-2" to "alt", "vault.kept-2-wal" to "alt", "vault.kept-1-wal" to "fremd"),
            files(),
        )
    }

    @Test
    fun aCommittedImportDropsTheOldVault() {
        put("vault" to "neu", "vault-wal" to "neu", "vault.replaced" to "alt", "vault.replaced-wal" to "alt")
        settleInterruptedImport(vault, VaultKeyStore.State.Ready)
        assertEquals(mapOf("vault" to "neu", "vault-wal" to "neu"), files())
    }

    @Test
    fun inDoubtNothingIsDeleted() {
        // a stored key that no longer works says nothing about whose vault this is; or its vault is missing
        for ((state, active) in listOf(VaultKeyStore.State.Invalidated to "neu", VaultKeyStore.State.Ready to "")) {
            put("vault" to active, "vault.replaced" to "alt")
            settleInterruptedImport(vault, state)
            // later, with a usable key: still there
            settleInterruptedImport(vault.apply { writeText("neu") }, VaultKeyStore.State.Ready)
            assertEquals(mapOf("vault" to "neu", "vault.kept-1" to "alt"), files())
            File(dir, "vault.kept-1").delete()
        }
        // should the name be taken after all, the earlier vault stays under another one
        put("vault" to "neu", "vault.replaced" to "alt")
        assertTrue(moveVaultAside(vault))
        assertEquals(mapOf("vault.replaced" to "neu", "vault.kept-1" to "alt"), files())
    }
}
