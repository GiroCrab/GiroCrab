package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.SecureRandom
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith

/** Marking the files of a collection against the real core (#4405), with the mandates of the demo seed. */
@RunWith(AndroidJUnit4::class)
class NativeVaultMandatesTest {

    @Test
    fun theLastCollectionSwitchesTheMandateOff() {
        val dir = File(InstrumentationRegistry.getInstrumentation().targetContext.filesDir, "test-native-mandates")
        dir.deleteRecursively()
        dir.mkdirs()
        val key = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES).also { SecureRandom().nextBytes(it) }
        try {
            val vault = NativeVaultOpener().open(File(dir, "mandates.sqlcipher").path, key)
                ?: throw AssertionError("opener returned no handle (core not linked?)")
            vault.use {
                it.seedDemoData()
                val active = it.snapshot().mandates.filter { m -> m.active }
                assertEquals("one is due for its first collection", 1, active.count { m -> m.nextSequence == "FRST" })
                val account = active.first().accountId
                val items = active.filter { m -> m.accountId == account }
                    .map { m -> CollectionItem(m.id.toLong(), 1250L, "Beitrag", lastCollection = true) }
                val files = it.buildCollectionFiles(account.toLong(), items, "2026-12-28")
                val last = files.filter { f -> f.sequence == "FNAL" }.flatMap { f -> f.mandateIds }.toSet()

                it.markFilesCollected(files, "2026-12-28")

                val after = it.snapshot().mandates.filter { m -> m.id.toLong() in items.map { i -> i.mandateId } }
                assertEquals(last, after.filter { m -> !m.active }.map { m -> m.id.toLong() }.toSet())
                assertEquals("the first collection only makes the next one a follow-up", 1, after.count { m -> m.active })
            }
        } finally {
            dir.deleteRecursively()
        }
    }
}
