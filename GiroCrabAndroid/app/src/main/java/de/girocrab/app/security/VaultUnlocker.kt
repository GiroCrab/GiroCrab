package de.girocrab.app.security

import androidx.biometric.BiometricManager
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import java.io.File
import java.util.Base64
import java.util.concurrent.atomic.AtomicBoolean
import javax.crypto.Cipher

/** What the lock screen has to show after asking for the device key. */
sealed interface UnlockResult {
    /** The device key was unwrapped and the vault is open. Caller owns the handle. */
    class Opened(val vault: OwnVault, val recoveryKey: String? = null) : UnlockResult

    /** Nothing is stored on this device yet — the vault has to be restored from a backup (2.6). */
    data object NoVaultOnDevice : UnlockResult

    /** The Keystore key is gone or invalidated; only a restore brings the vault back. */
    data object KeyInvalidated : UnlockResult

    /**
     * A wrapped key exists but its vault file does not. Opening would silently create an empty
     * vault and make "your data is gone" look like "you never had data".
     */
    data object VaultMissing : UnlockResult

    /**
     * Nothing to authenticate with — no biometric hardware, nothing enrolled — or no native core
     * linked. Distinct from [Refused] on purpose: retrying cannot help, importing can.
     */
    data object Unavailable : UnlockResult

    /**
     * No strong biometric to protect a new device key with; nothing was created or reset.
     * [canEnroll] is true when the device has a sensor and only the enrollment is missing.
     */
    data class BiometricsMissing(val canEnroll: Boolean) : UnlockResult

    /**
     * The window is unlocked again while the vault stayed open (#1428, 2.5): the prompt proved who
     * is there, nothing was opened and nothing was read a second time.
     */
    data object SoftReleased : UnlockResult

    /** Aborted, failed, or unusable cipher — nothing was unwrapped. */
    data class Refused(val message: String?) : UnlockResult
}

/** Answer of a biometric prompt. Only [Succeeded] carries a cipher, and only that one may be used. */
sealed interface PromptResult {
    class Succeeded(val cipher: Cipher) : PromptResult
    data object Cancelled : PromptResult
    /** No sensor, no enrollment, hardware temporarily unavailable — retrying will not help. */
    data class Unavailable(val message: String?) : PromptResult
    data class Failed(val message: String?) : PromptResult
}

/** Injection seam: tests replace the system prompt, the app uses [AndroidCipherPrompt]. */
fun interface CipherPrompt {
    fun authenticate(cipher: Cipher, title: String, subtitle: String, onResult: (PromptResult) -> Unit)

    /**
     * Asked before a new device key is created: without strong biometrics the Keystore refuses it
     * with an error that says nothing to the user. `null` means nothing is known to be missing.
     */
    fun missingBiometrics(): UnlockResult.BiometricsMissing? = null
}

/**
 * Turns "the user proved who they are" into "the vault is open", and into nothing else.
 *
 * The order matters: the wrapped key is read **only** with the cipher the prompt authenticated,
 * and only that exact cipher instance is accepted. A cancelled or failed prompt therefore ends
 * with [UnlockResult.Refused] — no key, no vault, no half-open state.
 */
class VaultUnlocker(
    private val keyStore: VaultKeyStore,
    private val opener: NativeVaultOpener,
    private val prompt: CipherPrompt,
    private val filesDir: File,
    private val title: String = "GiroCrab entsperren",
    private val subtitle: String = "Bestätige deine Identität, um den Tresor zu öffnen",
    private val setupTitle: String = "GiroCrab einrichten",
    private val setupSubtitle: String = "Bestätige deine Identität, um den Tresor anzulegen",
) {
    companion object {
        /**
         * Whether a device-wrapped vault key or a non-empty vault database already exists on this
         * device. Checked at cold launch so users who have set up or imported a vault land directly
         * on the biometric lock screen instead of the demo app.
         */
        fun hasLocalVault(filesDir: File, opener: NativeVaultOpener = NativeVaultOpener()): Boolean {
            val keyFile = VaultKeyStore.defaultFile(filesDir)
            val vaultFile = File(opener.defaultVaultPath(filesDir))
            return (keyFile.isFile && keyFile.length() > 0L) || (vaultFile.isFile && vaultFile.length() > 0L)
        }
    }
    /** A second request while a prompt is open must not stack a second prompt. */
    private var prompting = false

    fun unlock(onResult: (UnlockResult) -> Unit) {
        if (prompting) return
        // Answered at most once. A caller lambda that throws — the lock screen reads `accountCount`
        // while composing its message — would otherwise land in the catch below and be answered a
        // second time with a refusal, hiding the real problem behind a plausible one.
        val delivered = AtomicBoolean(false)
        val deliver: (UnlockResult) -> Unit = { result ->
            if (delivered.compareAndSet(false, true)) onResult(result)
        }
        // Reading the wrapped file can fail (I/O). That is not an invalidated key: the user may
        // retry, so it must not travel as `KeyInvalidated`.
        val state = try {
            keyStore.state()
        } catch (e: Exception) {
            return deliver(
                UnlockResult.Refused(
                    "Tresorschlüssel nicht lesbar (${e.javaClass.simpleName}: ${e.message}) — neuer Versuch möglich.",
                ),
            )
        }
        when (state) {
            VaultKeyStore.State.NotSetUp -> return deliver(UnlockResult.NoVaultOnDevice)
            VaultKeyStore.State.Invalidated -> return deliver(UnlockResult.KeyInvalidated)
            VaultKeyStore.State.Ready -> Unit
        }
        // Android never creates a vault on its own (#1459, Import-only): without a file there is
        // nothing to open, and the only way back is a backup from the desktop.
        // A zero-byte file is not a vault: the core would initialise an empty database there and the
        // screen would look unlocked with nothing behind it. Same answer as a missing file.
        val vaultFile = File(opener.defaultVaultPath(filesDir))
        if (!vaultFile.isFile || vaultFile.length() == 0L) {
            return deliver(UnlockResult.VaultMissing)
        }
        val cipher = try {
            keyStore.unlockCipher()
        } catch (e: Exception) {
            // A read error is not an invalid key — only a missing entry is. Calling both invalid
            // would push the user towards importing a backup for a key that still works.
            return deliver(unreadableKey(e))
        }
        prompting = true
        try {
            prompt.authenticate(cipher, title, subtitle) { result ->
                prompting = false
                when (result) {
                    PromptResult.Cancelled -> deliver(UnlockResult.Refused(null))
                    is PromptResult.Unavailable -> deliver(UnlockResult.Unavailable)
                    is PromptResult.Failed -> deliver(UnlockResult.Refused(result.message))
                    is PromptResult.Succeeded -> onAuthenticated(cipher, result.cipher, deliver)
                }
            }
        } catch (e: Exception) {
            // A prompt that never calls back would block every later attempt.
            prompting = false
            deliver(UnlockResult.Refused("Entsperren nicht möglich (${e.javaClass.simpleName}: ${e.message})"))
        }
    }

    /**
     * Takes the lock off a window whose vault is still open (#1428, 2.5).
     *
     * Deliberately not [unlock]: the vault stays open and the loaded snapshot is not read again.
     * The prompt still has to succeed and the wrapped key still has to unwrap — otherwise a
     * placeholder screen would stand in front of readable data without anyone proving anything.
     */
    fun releaseSoftLock(onResult: (UnlockResult) -> Unit) {
        if (prompting) return
        val delivered = AtomicBoolean(false)
        val deliver: (UnlockResult) -> Unit = { result ->
            if (delivered.compareAndSet(false, true)) onResult(result)
        }
        val cipher = try {
            keyStore.unlockCipher()
        } catch (e: Exception) {
            // Biometrics may have changed while the app was in the background — or the Keystore
            // just failed to read. Only the first case is "the key is gone".
            return deliver(unreadableKey(e))
        }
        prompting = true
        try {
            prompt.authenticate(cipher, title, subtitle) { result ->
                prompting = false
                when (result) {
                    PromptResult.Cancelled -> deliver(UnlockResult.Refused(null))
                    is PromptResult.Unavailable -> deliver(UnlockResult.Unavailable)
                    is PromptResult.Failed -> deliver(UnlockResult.Refused(result.message))
                    is PromptResult.Succeeded -> deliver(proveKey(result.cipher, cipher))
                }
            }
        } catch (e: Exception) {
            prompting = false
            deliver(UnlockResult.Refused("Entsperren nicht möglich (${e.javaClass.simpleName}: ${e.message})"))
        }
    }

    /**
     * Legt Tresor und Geräteschlüssel an — der Weg des Apple-Clients (erster Unlock mit leerer
     * Tresordatei erzeugt beides), ohne den Tresor-Manager des Kerns.
     *
     * Die Regel ist die des Vorbilds ([VaultKeyStore] und #1459-Entscheidung): **Anlegen nur,
     * wenn es nichts zu zerstören gibt.** Eine existierende Tresordatei + fehlender Schlüssel
     * ist `VaultMissing` (der echte Tresor wartet hinter einer Sicherung) — ein neuer Schlüssel
     * dürfte die alte Datei nie überlagern, sonst sähe „Daten sind weg“ aus wie „frisch
     * eingerichtet“. Ein bereits vorhandener Geräteschlüssel wird nicht überschrieben.
     */
    fun setup(onResult: (UnlockResult) -> Unit) {
        if (prompting) return
        if (VaultImporter.isRunning) return onResult(UnlockResult.Refused("Es läuft bereits ein Import."))
        val delivered = AtomicBoolean(false)
        val deliver: (UnlockResult) -> Unit = { result ->
            if (delivered.compareAndSet(false, true)) onResult(result)
        }
        // Erst der Schlüsselzustand: „ungültig“ heißt, die Daten warten hinter einer Sicherung —
        // das ist die ehrliche Antwort, auch wenn eine Tresordatei daneben liegt.
        when (val state = try {
            keyStore.state()
        } catch (e: Exception) {
            return deliver(
                UnlockResult.Refused(
                    "Tresorschlüssel nicht lesbar (${e.javaClass.simpleName}: ${e.message}) — neuer Versuch möglich.",
                ),
            )
        }) {
            // Ein vorhandener Schlüssel gehört zu einem Tresor, den nur das Entsperren kennt —
            // still zu überschreiben wäre der falsche Weg, ihn zu verlieren.
            VaultKeyStore.State.Ready -> return deliver(
                UnlockResult.Refused(
                    "Auf diesem Gerät ist bereits ein Schlüssel hinterlegt — bitte entsperren.",
                ),
            )
            VaultKeyStore.State.Invalidated -> return deliver(UnlockResult.KeyInvalidated)
            VaultKeyStore.State.NotSetUp -> Unit
        }
        // Erst nach dem Schlüssel: es gibt nur einen Tresorpfad pro Gerät. Eine Datei dort heißt,
        // es gibt nichts anzulegen — ein neuer Schlüssel dürfte die alte Datei nie überlagern.
        val vaultFile = File(opener.defaultVaultPath(filesDir))
        if (vaultFile.isFile && vaultFile.length() > 0L) {
            return deliver(
                UnlockResult.Refused(
                    "Auf diesem Gerät gibt es schon einen Tresor. Bitte entsperren oder eine Sicherung einspielen.",
                ),
            )
        }
        prompt.missingBiometrics()?.let { return deliver(it) }
        val cipher = try {
            keyStore.setupCipher()
        } catch (e: Exception) {
            // Not `unreadableKey`: having no key yet is the normal case here, not an invalidated one.
            return deliver(UnlockResult.Refused("Einrichten nicht möglich (${e.javaClass.simpleName}: ${e.message})"))
        }
        prompting = true
        try {
            prompt.authenticate(cipher, setupTitle, setupSubtitle) { result ->
                prompting = false
                when (result) {
                    PromptResult.Cancelled -> deliver(UnlockResult.Refused(null))
                    is PromptResult.Unavailable -> deliver(UnlockResult.Unavailable)
                    is PromptResult.Failed -> deliver(UnlockResult.Refused(result.message))
                    is PromptResult.Succeeded -> onSetupAuthenticated(cipher, result.cipher, deliver)
                }
            }
        } catch (e: Exception) {
            prompting = false
            deliver(UnlockResult.Refused("Einrichten nicht möglich (${e.javaClass.simpleName}: ${e.message})"))
        }
    }

    /** Schlüssel erzeugen, umwickeln, Tresor anlegen — und bei jedem Fehler sauber zurück. */
    private fun onSetupAuthenticated(
        expected: Cipher,
        authenticated: Cipher,
        onResult: (UnlockResult) -> Unit,
    ) {
        if (authenticated !== expected) {
            onResult(UnlockResult.Refused("Der Prompt lieferte einen anderen Cipher als angefordert."))
            return
        }
        val key = try {
            opener.generateMasterKey()
        } catch (e: Exception) {
            onResult(UnlockResult.Refused(e.message))
            return
        }
        try {
            keyStore.storeWrapped(key, authenticated)
            val path = opener.defaultVaultPath(filesDir)
            val vault = opener.open(path, key)
            if (vault == null) {
                // Kein Kern geladen: den eben umwickelten Schlüssel wieder weg — sonst wartet
                // der nächste Entsperren-Versuch mit `VaultMissing` auf eine Datei, die das
                // Anlegen nie schreiben durfte, und der Weg wäre nur noch der Import.
                keyStore.clearWrapped()
                onResult(UnlockResult.Unavailable)
                return
            }
            // Wie im Apple-Client (`AppModel.swift`): neuer Tresor bekommt sofort den deutschen
            // Starter-Kategoriebaum samt Starter-Regeln (`seed_starter_categories`, No-Op falls
            // bereits Kategorien existieren).
            runCatching { vault.seedStarterCategories() }
            // Der Schlüssel existiert nur bei diesem einen Anlege-Vorgang roh (#1472). Er wird
            // Base64-kodiert genau einmal an die UI gegeben und danach wie jeder Rohschlüssel
            // überschrieben. Die UI zeigt ihn in einem nicht wegklickbaren Dialog zum Sichern.
            val recovery = Base64.getEncoder().encodeToString(key)
            onResult(UnlockResult.Opened(vault, recoveryKey = recovery))
        } catch (e: Exception) {
            // Der Kern ist daran gescheitert, die Datei anzulegen: ohne ihn ist der neue
            // Schlüssel nutzlos, also zurück auf „nicht eingerichtet“ statt `VaultMissing`.
            keyStore.clearWrapped()
            onResult(UnlockResult.Refused(e.message))
        } finally {
            // Der Kern hat den Schlüssel; die rohen Bytes sterben hier.
            key.fill(0)
        }
    }

    /**
     * Wiederherstellung nach Keystore-Invalidierung (#1472): der Nutzer fügt die Base64-Kopie
     * ein, die er beim Anlegen im Passwort-Safe gespeichert hat. Der alte, tote Geräteschlüssel
     * wird erst nach erfolgreicher Authentifizierung ersetzt; eine bestehende Tresordatei wird
     * nie durch einen neuen, leeren Tresor überschrieben.
     */
    fun importKey(keyBase64: String, onResult: (UnlockResult) -> Unit) {
        if (prompting) return
        if (VaultImporter.isRunning) return onResult(UnlockResult.Refused("Es läuft bereits ein Import."))
        val delivered = AtomicBoolean(false)
        val deliver: (UnlockResult) -> Unit = { result ->
            if (delivered.compareAndSet(false, true)) onResult(result)
        }
        val key = try {
            Base64.getDecoder().decode(keyBase64.trim())
        } catch (e: IllegalArgumentException) {
            deliver(UnlockResult.Refused("Der Schlüssel ist kein gültiger Base64-Text."))
            return
        }
        if (key.size != VaultKeyStore.VAULT_KEY_BYTES) {
            key.fill(0)
            deliver(UnlockResult.Refused("Der Schlüssel muss genau 32 Bytes lang sein."))
            return
        }
        val vaultFile = File(opener.defaultVaultPath(filesDir))
        if (!vaultFile.isFile || vaultFile.length() == 0L) {
            key.fill(0)
            deliver(UnlockResult.VaultMissing)
            return
        }
        prompt.missingBiometrics()?.let {
            key.fill(0)
            deliver(it)
            return
        }
        val cipher = try {
            keyStore.resetForNewSetup()
            keyStore.setupCipher()
        } catch (e: Exception) {
            key.fill(0)
            deliver(UnlockResult.Refused("Schlüssel konnte nicht vorbereitet werden (${e.javaClass.simpleName}: ${e.message})"))
            return
        }
        prompting = true
        try {
            prompt.authenticate(
                cipher,
                "Tresor-Schlüssel wiederherstellen",
                "Mit dem Gerät bestätigen, um den eingegebenen Schlüssel zu speichern.",
            ) { result ->
                prompting = false
                when (result) {
                    PromptResult.Cancelled -> { key.fill(0); deliver(UnlockResult.Refused(null)) }
                    is PromptResult.Unavailable -> { key.fill(0); deliver(UnlockResult.Unavailable) }
                    is PromptResult.Failed -> { key.fill(0); deliver(UnlockResult.Refused(result.message)) }
                    is PromptResult.Succeeded -> {
                        if (result.cipher !== cipher) {
                            key.fill(0)
                            deliver(UnlockResult.Refused("Der Prompt lieferte einen anderen Cipher als angefordert."))
                            return@authenticate
                        }
                        val vault = try {
                            keyStore.storeWrapped(key, result.cipher)
                            opener.open(vaultFile.path, key)
                        } catch (e: Exception) {
                            keyStore.clearWrapped()
                            key.fill(0)
                            deliver(UnlockResult.Refused("Schlüssel konnte nicht gespeichert werden (${e.javaClass.simpleName}: ${e.message})"))
                            return@authenticate
                        } finally {
                            key.fill(0)
                        }
                        if (vault == null) {
                            keyStore.clearWrapped()
                            deliver(UnlockResult.Unavailable)
                        } else {
                            deliver(UnlockResult.Opened(vault))
                        }
                    }
                }
            }
        } catch (e: Exception) {
            prompting = false
            key.fill(0)
            deliver(UnlockResult.Refused("Wiederherstellen nicht möglich (${e.javaClass.simpleName}: ${e.message})"))
        }
    }

    /** Distinguishes a key that cannot come back from a Keystore that merely failed to hand it over. */
    private fun unreadableKey(cause: Exception): UnlockResult =
        when (runCatching { keyStore.state() }.getOrNull()) {
            // Both are final: no entry at all, or one the Keystore rejected after biometrics changed.
            // Telling the user to retry would loop a prompt that cannot succeed — and the soft-lock
            // screen hides the import that is the way out.
            VaultKeyStore.State.NotSetUp, VaultKeyStore.State.Invalidated -> UnlockResult.KeyInvalidated
            // `Ready` or an unreadable state: the file may be fine, so a retry stays honest.
            else -> UnlockResult.Refused(
                "Entsperren nicht möglich (${cause.javaClass.simpleName}: ${cause.message})",
            )
        }

    /** Proves the key is still usable without opening anything: read it, then wipe it. */
    private fun proveKey(authenticated: Cipher, expected: Cipher): UnlockResult {
        if (authenticated !== expected) {
            return UnlockResult.Refused("Der Prompt lieferte einen anderen Cipher als angefordert.")
        }
        return try {
            keyStore.readWrapped(authenticated).fill(0)
            UnlockResult.SoftReleased
        } catch (e: Exception) {
            UnlockResult.Refused("Entsperren fehlgeschlagen (${e.javaClass.simpleName}: ${e.message})")
        }
    }

    private fun onAuthenticated(
        expected: Cipher,
        authenticated: Cipher,
        onResult: (UnlockResult) -> Unit,
    ) {
        if (authenticated !== expected) {
            onResult(UnlockResult.Refused("Der Prompt lieferte einen anderen Cipher als angefordert."))
            return
        }
        val key = try {
            keyStore.readWrapped(authenticated)
        } catch (e: Exception) {
            // A bare `message` hides the cause: GCM tag failures and Keystore errors carry none.
            onResult(UnlockResult.Refused("Entsperren fehlgeschlagen (${e.javaClass.simpleName}: ${e.message})"))
            return
        }
        try {
            val path = opener.defaultVaultPath(filesDir)
            // Opening creates a missing file: without this check an empty vault would appear. A
            // zero-byte leftover counts as missing for the same reason (see `unlock`).
            val file = File(path)
            if (!file.isFile || file.length() == 0L) {
                // Same answer as in `unlock`: the key is fine, the vault file is not there.
                onResult(UnlockResult.VaultMissing)
                return
            }
            val vault = opener.open(path, key)
            onResult(if (vault != null) UnlockResult.Opened(vault) else UnlockResult.Unavailable)
        } catch (e: Exception) {
            onResult(UnlockResult.Refused(e.message))
        } finally {
            // The core has copied what it needs; the plain key does not stay in the heap.
            key.fill(0)
        }
    }
}

/**
 * System prompt with the cipher attached as `CryptoObject`: the Keystore only releases the key
 * for an authenticated cipher, so a prompt that ends without authentication cannot yield one.
 */
class AndroidCipherPrompt(private val activity: FragmentActivity) : CipherPrompt {

    override fun authenticate(
        cipher: Cipher,
        title: String,
        subtitle: String,
        onResult: (PromptResult) -> Unit,
    ) {
        if (!canAuthenticate()) {
            // No sensor or nothing enrolled: retrying cannot help, so this is not a refusal.
            onResult(PromptResult.Unavailable("Auf diesem Gerät ist keine sichere Sperre eingerichtet."))
            return
        }
        val prompt = BiometricPrompt(
            activity,
            ContextCompat.getMainExecutor(activity),
            object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                    val authenticated = result.cryptoObject?.cipher
                    onResult(
                        if (authenticated != null) PromptResult.Succeeded(authenticated)
                        else PromptResult.Failed("Die Biometrie lieferte keinen Cipher zurück."),
                    )
                }

                override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
                    val message = errString.toString()
                    when (errorCode) {
                        BiometricPrompt.ERROR_NEGATIVE_BUTTON,
                        BiometricPrompt.ERROR_USER_CANCELED,
                        BiometricPrompt.ERROR_CANCELED,
                        -> onResult(PromptResult.Cancelled)

                        // Hardware or enrollment gone: a retry cannot succeed, but importing can.
                        BiometricPrompt.ERROR_HW_UNAVAILABLE,
                        BiometricPrompt.ERROR_HW_NOT_PRESENT,
                        BiometricPrompt.ERROR_NO_BIOMETRICS,
                        BiometricPrompt.ERROR_NO_DEVICE_CREDENTIAL,
                        -> onResult(PromptResult.Unavailable(message))

                        else -> onResult(PromptResult.Failed(message))
                    }
                }
            },
        )
        val builder = BiometricPrompt.PromptInfo.Builder()
            .setTitle(title)
            .setSubtitle(subtitle)
            .setAllowedAuthenticators(authenticators())
            // Biometric-only prompts require a negative button on every API level; it is also what
            // makes `Cancelled` reachable instead of ending in an error code.
            .setNegativeButtonText("Abbrechen")
        prompt.authenticate(builder.build(), BiometricPrompt.CryptoObject(cipher))
    }

    override fun missingBiometrics(): UnlockResult.BiometricsMissing? =
        when (BiometricManager.from(activity).canAuthenticate(authenticators())) {
            BiometricManager.BIOMETRIC_ERROR_NONE_ENROLLED -> UnlockResult.BiometricsMissing(canEnroll = true)
            BiometricManager.BIOMETRIC_ERROR_NO_HARDWARE -> UnlockResult.BiometricsMissing(canEnroll = false)
            else -> null
        }

    private fun canAuthenticate(): Boolean =
        BiometricManager.from(activity).canAuthenticate(authenticators()) == BiometricManager.BIOMETRIC_SUCCESS

    companion object {
        /**
         * Biometrics only, on every API level: the Keystore key is created with
         * `AUTH_BIOMETRIC_STRONG`, so a device PIN could never release it. Offering one would end
         * in a successful prompt and an unwrappable key — the worst kind of "it almost worked".
         */
        const val AUTHENTICATORS: Int = BiometricManager.Authenticators.BIOMETRIC_STRONG

        fun authenticators(): Int = AUTHENTICATORS
    }
}
