package de.girocrab.app.security

import android.os.Handler
import android.os.Looper
import java.io.File
import java.security.SecureRandom
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException
import java.util.concurrent.atomic.AtomicBoolean
import javax.crypto.Cipher

/** Outcome of importing a backup. */
sealed interface ImportResult {
    /** The backup was written into a fresh local vault; caller owns the handle. */
    class Imported(val vault: OwnVault, val notice: String = "") : ImportResult

    /** The user aborted the prompt — nothing was written. */
    data object RefusedByUser : ImportResult

    /** No biometric hardware, no enrollment or no native core — importing cannot work here. */
    data object Unavailable : ImportResult

    /** See [UnlockResult.BiometricsMissing]; key and vault file are untouched. */
    data class BiometricsMissing(val canEnroll: Boolean) : ImportResult

    /** Anything that ends without a usable vault; the message is meant for the lock screen. */
    data class Failed(val message: String) : ImportResult
}

/**
 * Brings a desktop backup onto the device (#1428, 2.6).
 *
 * Android never learns the desktop's vault key: the backup is password-encrypted and this device
 * creates its own key, wraps it with the Keystore and then lets the core replace the vault's
 * contents (`Vault::restore_confirmed_backup`). The password therefore has to be right, and the device key
 * still needs a biometric prompt before it is stored.
 *
 * Order matters. The wrapped key is written **last**, only after the restore succeeded: if the
 * process dies in between, `state()` still reports `NotSetUp`, so the next attempt starts clean
 * instead of refusing because a half-restored vault claims to be ready.
 *
 * An import only replaces something that is already unusable: a dead Keystore key (invalidated by
 * new biometrics or a reset screen lock) or a vault file without a key to open it. A usable key
 * **with** its vault file is never touched — that would be data loss dressed up as recovery.
 */
class VaultImporter(
    private val keyStore: VaultKeyStore,
    private val opener: NativeVaultOpener,
    private val prompt: CipherPrompt,
    private val filesDir: File,
    private val title: String = "Tresor einspielen",
    private val subtitle: String = "Bestätige deine Identität, damit der Geräteschlüssel geschützt wird",
    /** Native restore and file work must not run on the prompt's callback thread (Main). */
    private val io: Executor = Executors.newSingleThreadExecutor(),
    /**
     * Called on [io] after a successful restore, before the wrapped key is published. Used to
     * rotate the offline-account draft identity so a process death right after the commit cannot
     * leave a replacement vault sharing the previous vault's draft scope. A failure aborts the
     * import cleanly through [restore]'s rollback.
     */
    private val onBeforeCommit: () -> Unit = {},
    /**
     * Called on Main when a legacy backup holds adoptable device-bound RAH-10 keys (GCI-FD-2).
     * The UI must answer via [decide]; answering false restores the remaining data without the
     * keys and passes the core's localized re-setup notice through [ImportResult.Imported].
     * Default-deny when no UI is wired.
     */
    private val confirmLegacyRah10: (prompt: String, decide: (Boolean) -> Unit) -> Unit =
        { _, decide -> decide(false) },
) {
    /** One import at a time: two overlapping runs would fight over the same vault file. */
    private var running = false

    companion object {
        /**
         * One import at a time across instances: a rotation or a language change rebuilds the
         * Activity and with it the importer, whose own `running` would be false again (#1429).
         */
        private val busy = AtomicBoolean(false)

        /** No other way may create or open a vault meanwhile: the import replaces the file. */
        internal val isRunning: Boolean get() = busy.get()

        /** At the start of the app, before it looks for a vault ([settleInterruptedImport]). */
        fun settleInterrupted(filesDir: File) {
            if (!busy.compareAndSet(false, true)) return
            try {
                val vaultPath = File(NativeVaultOpener().defaultVaultPath(filesDir))
                settleInterruptedImport(vaultPath, VaultKeyStore(VaultKeyStore.defaultFile(filesDir)).state())
            } catch (_: Exception) {
                // the key state cannot be read: nothing is touched, the next start tries again
            } finally {
                busy.set(false)
            }
        }
    }
    private val mainHandler: Handler by lazy { Handler(Looper.getMainLooper()) }

    fun import(backupPath: String, password: String, onResult: (ImportResult) -> Unit) {
        if (running) {
            return onResult(ImportResult.Failed("Es läuft bereits ein Import."))
        }
        // Claimed before anything is read or reset: a second importer that loses the race would
        // otherwise reset the key and delete the vault file the running import depends on.
        if (!busy.compareAndSet(false, true)) {
            return onResult(ImportResult.Failed("Es läuft bereits ein Import."))
        }
        // Gives the claim back on every exit that never reaches the prompt.
        fun giveUp(result: ImportResult) {
            busy.set(false)
            onResult(result)
        }
        if (!File(backupPath).isFile) {
            return giveUp(ImportResult.Failed("Sicherungsdatei wurde nicht gefunden."))
        }
        if (!opener.available) return giveUp(ImportResult.Unavailable)

        val vaultPath = File(opener.defaultVaultPath(filesDir))
        val state = try {
            keyStore.state()
        } catch (e: Exception) {
            return giveUp(
                ImportResult.Failed("Geräteschlüssel nicht lesbar (${e.javaClass.simpleName}: ${e.message})."),
            )
        }
        settleInterruptedImport(vaultPath, state)
        // Something is only worth protecting when both parts are usable: a key that still unwraps
        // **and** a vault with content. A zero-byte leftover is not a vault — `unlock` sends the
        // user here for exactly that case, so refusing to replace it would close the only way out.
        if (state == VaultKeyStore.State.Ready && vaultPath.length() > 0L) {
            return giveUp(
                ImportResult.Failed(
                    "Auf diesem Gerät liegt schon ein Tresor. Ein Import würde ihn ersetzen — " +
                        "erst den vorhandenen Tresor entfernen.",
                ),
            )
        }
        prompt.missingBiometrics()?.let { return giveUp(ImportResult.BiometricsMissing(it.canEnroll)) }
        // Anything else is unusable: a key the Keystore no longer honours, a vault file nobody can
        // open — or an alias left behind by a cancelled setup. Resetting discards nothing as long
        // as no wrapped key exists.
        try {
            keyStore.resetForNewSetup()
        } catch (e: Exception) {
            // The Keystore deletion throws by contract; without a result the caller waits forever.
            return giveUp(
                ImportResult.Failed(
                    "Geräteschlüssel ließ sich nicht zurücksetzen (${e.javaClass.simpleName}: ${e.message}).",
                ),
            )
        }
        // The old vault file is **not** touched here: a cancelled prompt or a wrong backup password
        // must leave it where it is. `restore` moves it aside and puts it back on failure.

        val key = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES)
        SecureRandom().nextBytes(key)

        val cipher = try {
            keyStore.setupCipher()
        } catch (e: Exception) {
            key.fill(0)
            return giveUp(
                ImportResult.Failed("Geräteschlüssel ließ sich nicht anlegen (${e.javaClass.simpleName}: ${e.message})."),
            )
        }

        // The claim from the top now covers the prompt-and-write phase; `finish` releases it.
        running = true
        val finished = AtomicBoolean(false)
        // Delivered on Main: the prompt callback runs there and callers update UI state.
        fun finish(result: ImportResult) {
            if (!finished.compareAndSet(false, true)) return
            mainHandler.post {
                running = false
                busy.set(false)
                onResult(result)
            }
        }

        try {
            prompt.authenticate(cipher, title, subtitle) { result ->
                when (result) {
                    PromptResult.Cancelled -> {
                        key.fill(0)
                        finish(ImportResult.RefusedByUser)
                    }
                    is PromptResult.Unavailable -> {
                        key.fill(0)
                        finish(ImportResult.Unavailable)
                    }
                    is PromptResult.Failed -> {
                        key.fill(0)
                        finish(ImportResult.Failed(result.message ?: "Authentifizierung fehlgeschlagen."))
                    }
                    is PromptResult.Succeeded -> {
                        if (result.cipher !== cipher) {
                            key.fill(0)
                            finish(ImportResult.Failed("Der Prompt lieferte einen anderen Cipher als angefordert."))
                            return@authenticate
                        }
                        // The prompt answers on Main; the native work below is blocking.
                        io.execute {
                            try {
                                restore(result.cipher, key, vaultPath, backupPath, password) { finish(it) }
                            } catch (t: Throwable) {
                                // A failing executor thread would leave `running` true forever.
                                key.fill(0)
                                finish(ImportResult.Failed("Import abgebrochen (${t.javaClass.simpleName})."))
                            }
                        }
                    }
                }
            }
        } catch (e: Throwable) {
            key.fill(0)
            finish(ImportResult.Failed("Import nicht möglich (${e.javaClass.simpleName}: ${e.message})."))
        }
    }

    /**
     * Whether the user takes over the device-bound keys of an older backup (GCI-FD-2). Asked with
     * an empty vault of its own while the old one is still in place: the answer can take minutes,
     * and the process may not survive them.
     */
    private fun askAboutKeys(
        key: ByteArray,
        vaultPath: File,
        backupPath: String,
        password: String,
        open: (String, ByteArray) -> OwnVault?,
        ask: (String) -> Boolean,
    ): Boolean? {
        deleteQuestionVault(vaultPath)
        try {
            val empty = open(questionVault(vaultPath).path, key) ?: return null
            val prompt = try {
                empty.legacyRah10ConfirmationMessage(backupPath, password)
            } catch (e: Throwable) {
                throw ImportFailed(
                    "RAH-10-Bestätigung nicht lesbar (${e.javaClass.simpleName}: ${e.message})",
                )
            } finally {
                empty.close()
            }
            return prompt.isNotEmpty() && ask(prompt)
        } finally {
            deleteQuestionVault(vaultPath)
        }
    }

    /** The decision arrives on Main; the io thread waits for it before restoring. */
    private fun waitForDecision(prompt: String): Boolean {
        val decision = java.util.concurrent.CompletableFuture<Boolean>()
        mainHandler.post {
            confirmLegacyRah10(prompt) { accepted -> decision.complete(accepted) }
        }
        return try {
            decision.get(2, TimeUnit.MINUTES)
        } catch (e: TimeoutException) {
            // Rotation/recreation loses the Compose decision state; never leave the
            // static `running` busy flag set forever.
            throw ImportFailed("Import abgebrochen: RAH-10-Bestätigung nicht erhalten.")
        } catch (e: InterruptedException) {
            Thread.currentThread().interrupt()
            throw ImportFailed("Import abgebrochen.")
        }
    }

    internal fun restore(
        authenticated: Cipher,
        key: ByteArray,
        vaultPath: File,
        backupPath: String,
        password: String,
        open: (String, ByteArray) -> OwnVault? = opener::open,
        ask: (String) -> Boolean = ::waitForDecision,
        finish: (ImportResult) -> Unit,
    ) {
        var vault: OwnVault? = null
        // The new key cannot open the old file, but the old file must survive a failed attempt:
        // it is moved aside first and only dropped once the restore worked.
        val previous = if (vaultPath.exists()) replacedVault(vaultPath) else null
        // Only a file that was really moved may be deleted during the rollback: if the move failed,
        // `vaultPath` still holds the original.
        var moved = false
        var commitNotice = ""
        val outcome: ImportResult = try {
            val confirm = askAboutKeys(key, vaultPath, backupPath, password, open, ask)
                ?: return finish(ImportResult.Unavailable)
            if (previous != null) {
                if (!moveVaultAside(vaultPath)) {
                    throw ImportFailed("Vorhandene Tresordatei ließ sich nicht beiseitelegen.")
                }
                moved = true
            }
            val opened = open(vaultPath.path, key)
            if (opened == null) {
                restorePrevious(previous, vaultPath)
                return finish(ImportResult.Unavailable)
            }
            vault = opened

            try {
                // The vault is new: there is nothing to ask about.
                val outcome = opened.restoreConfirmedBackupWithLegacyRah10Confirmation(
                    backupPath,
                    password,
                    opened.restorePreview().state,
                    confirm,
                )
                check(outcome.replaced) { "der neue Tresor ist nicht leer" }
                commitNotice = outcome.notice
            } catch (e: Throwable) {
                // Includes `UnsatisfiedLinkError`: the core would otherwise leave no result behind.
                throw ImportFailed(
                    "Sicherung ließ sich nicht einspielen (${e.javaClass.simpleName}: ${e.message})",
                )
            }

            // Rotate the draft identity BEFORE publishing the wrapped key: if the process dies
            // after storeWrapped but before the caller adopts the handle, the replacement vault
            // must never derive the previous vault's draft scope. A rotation failure aborts the
            // whole import here (rollback below closes the handle and clears the wrapped key)
            // instead of escaping into the main-thread callback with an unadopted vault.
            commitReplacementVault(onBeforeCommit) { keyStore.storeWrapped(key, authenticated) }
            vault = null // ownership moves to the caller
            previous?.let(::deleteVaultFile)
            ImportResult.Imported(opened, commitNotice)
        } catch (e: Throwable) {
            runCatching { vault?.close() }
            keyStore.clearWrapped()
            // Delete only what this attempt created: the moved-away original is restored below, and
            // a file that could not be moved is still the user's data.
            if (previous == null || moved) deleteVaultFile(vaultPath)
            restorePrevious(if (moved) previous else null, vaultPath)
            val reason = if (e is ImportFailed) {
                e.message
            } else {
                "Import abgebrochen (${e.javaClass.simpleName}: ${e.message})"
            }
            ImportResult.Failed(reason ?: "Import abgebrochen.")
        } finally {
            key.fill(0)
        }
        // Outside the rollback scope: a caller that throws must not undo a committed import.
        finish(outcome)
    }

    /** Puts a vault file that was moved aside back in place; leaves the target alone otherwise. */
    private fun restorePrevious(previous: File?, vaultPath: File) {
        if (previous == null || !previous.exists()) return
        deleteVaultFile(vaultPath)
        runCatching { moveVaultBack(vaultPath) }
    }

    /** Marks a failure that is already phrased for the lock screen. */
    private class ImportFailed(override val message: String) : Exception(message)
}

/**
 * Commits a replacement vault: [beforeCommit] (draft identity rotation) must succeed before the
 * wrapped key is published. A failure leaves nothing committed and propagates into the importer's
 * rollback, which reports a clean `ImportResult.Failed` instead of crashing the callback.
 */
internal fun commitReplacementVault(beforeCommit: () -> Unit, storeWrapped: () -> Unit) {
    beforeCommit()
    storeWrapped()
}
