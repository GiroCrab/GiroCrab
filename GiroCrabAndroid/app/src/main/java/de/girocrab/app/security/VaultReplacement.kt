package de.girocrab.app.security

import java.io.File

/**
 * The files of an import that replaces an unusable vault ([VaultImporter]).
 *
 * The old vault waits as `<vault>.replaced` until the import is committed, that is, until the new
 * key is stored. Only then may it go. In doubt nothing is deleted but moved to `<vault>.kept-N`.
 */

/** SQLite keeps committed data in `-wal`: what lies beside a vault file moves with it. */
private val SIDECARS = listOf("-wal", "-shm", "-journal")

private fun beside(file: File, suffix: String) = File(file.path + suffix)

/** Goes on where an earlier move was cut off; never over a file that is already there. */
private fun moveSidecars(from: File, to: File): Boolean = SIDECARS.all { suffix ->
    val file = beside(from, suffix)
    val target = beside(to, suffix)
    !file.exists() || (!target.exists() && file.renameTo(target))
}

internal fun deleteVaultFile(file: File) {
    // the vault itself last: what an interruption leaves is still recognised
    SIDECARS.forEach { beside(file, it).delete() }
    file.delete()
}

internal fun replacedVault(vaultPath: File) = File("${vaultPath.path}.replaced")

/** An empty vault of its own for the question about the keys of an older backup. */
internal fun questionVault(vaultPath: File) = File("${vaultPath.path}.question")

internal fun deleteQuestionVault(vaultPath: File) {
    val name = questionVault(vaultPath).name
    vaultPath.parentFile?.listFiles()?.filter { it.name.startsWith(name) }?.forEach { it.delete() }
}

/** Moves the old vault to [replacedVault]; false if it is still where it was. */
internal fun moveVaultAside(vaultPath: File): Boolean {
    val replaced = replacedVault(vaultPath)
    // left over from an import whose end is unclear: it may be the only copy
    if (replaced.exists() && !keep(replaced, vaultPath)) return false
    SIDECARS.forEach { beside(replaced, it).delete() }
    if (!vaultPath.renameTo(replaced)) return false
    if (moveSidecars(vaultPath, replaced)) return true
    moveVaultBack(vaultPath)
    return false
}

/** Puts the old vault back; there is no file at [vaultPath] any more. */
internal fun moveVaultBack(vaultPath: File) {
    val replaced = replacedVault(vaultPath)
    // the vault itself last, as above
    if (moveSidecars(replaced, vaultPath)) replaced.renameTo(vaultPath)
}

private fun keep(file: File, vaultPath: File): Boolean {
    // Only files beside a name and no vault: this very move was cut off and goes on there. Unless
    // `file` still has the same ones, then they belong to another vault.
    val kept = generateSequence(1) { it + 1 }.map { File("${vaultPath.path}.kept-$it") }
        .first { name -> !name.exists() && SIDECARS.none { beside(name, it).exists() && beside(file, it).exists() } }
    return moveSidecars(file, kept) && file.renameTo(kept)
}

/**
 * Ends an import the process did not survive. Before anything opens, creates or replaces a vault.
 *
 * - No key stored: the import was not committed, the old vault comes back.
 * - A usable key with its vault: it was committed, the old vault goes.
 * - Anything else is unclear: the old vault is kept under a name no import uses, so that a later
 *   one does not take it for its own.
 */
internal fun settleInterruptedImport(vaultPath: File, state: VaultKeyStore.State) {
    deleteQuestionVault(vaultPath)
    val replaced = replacedVault(vaultPath)
    if (!replaced.exists()) return
    if (state == VaultKeyStore.State.Ready && vaultPath.length() > 0L) {
        deleteVaultFile(replaced)
    } else if (state == VaultKeyStore.State.NotSetUp) {
        // not even begun: nothing in it
        if (vaultPath.exists() && vaultPath.length() == 0L) deleteVaultFile(vaultPath)
        if (!vaultPath.exists() || keep(vaultPath, vaultPath)) moveVaultBack(vaultPath)
    } else {
        // without a vault there, what lies at its place is the old one's: a move was cut off
        if (vaultPath.exists() || moveSidecars(vaultPath, replaced)) keep(replaced, vaultPath)
    }
}
