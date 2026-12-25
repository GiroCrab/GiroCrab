package de.girocrab.app.model

import android.content.Context
import java.util.UUID

/**
 * Persisted identity of the own-vault file instance on this device. It is combined with the
 * SHA-256 of the canonical vault path in [OfflineAccountDraftScope.instanceKey]: the same vault
 * keeps its identity across process death, while a replacement vault — which `VaultImporter` can
 * create at the exact same canonical path when the device key was invalidated — gets a new
 * identity, so retained offline-account drafts from the previous vault can never be submitted:
 * `VaultImporter` rotates it **before** committing the replacement wrapped key, so a process death
 * during or after the import can never expose the replacement vault under the previous identity.
 * A failed import may leave the old draft invalidated (recoverable by retyping), which is safer
 * than letting that draft be submitted to a different vault.
 */
object OfflineAccountVaultIdentity {
    private const val PREFS = "offline_account_vault_identity"
    private const val KEY = "instance_id"

    /** Stable for the current vault instance; created once and kept across process death. */
    fun current(context: Context): String {
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        prefs.getString(KEY, null)?.let { return it }
        return synchronized(this) {
            prefs.getString(KEY, null) ?: UUID.randomUUID().toString().also {
                check(prefs.edit().putString(KEY, it).commit()) { "vault instance id not persisted" }
            }
        }
    }

    /** Call before committing a replacement vault, not in the post-import callback. */
    fun rotateOnReplacement(context: Context): String = synchronized(this) {
        val id = UUID.randomUUID().toString()
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        check(prefs.edit().putString(KEY, id).commit()) { "vault instance id not persisted" }
        id
    }
}
