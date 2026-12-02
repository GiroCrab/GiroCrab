package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The write calls of #1430 against the real core, plus the promise behind them: a value written
 * through the handle is what the vault returns after it was closed and opened again (#1878: "read
 * the changed value after a restart").
 *
 * The bookings come from the core's own demo seed — the same `seed_demo_data` the Apple client
 * opens with `--demo-seed` — so the test needs no backup file and no desktop import. Every call is
 * resolved on the generated binding by name and argument count: `assembleDebug` compiles without
 * the core, so a renamed parameter or a value that must be passed unboxed only shows up here.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultWriteTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-native-write")
    private val opener = NativeVaultOpener()
    private val path get() = File(dir, "write.sqlcipher").path

    /** The same key again on the second open — the vault is encrypted with it. */
    private lateinit var key: ByteArray

    @Before
    fun clean() {
        dir.deleteRecursively()
        dir.mkdirs()
        key = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES).also { SecureRandom().nextBytes(it) }
    }

    @After
    fun tearDown() {
        dir.deleteRecursively()
    }

    /**
     * Seeds the vault the way the Apple client does. Seeding a vault that holds data must answer 0
     * instead of duplicating accounts — that is what keeps the call harmless outside tests.
     */
    @Test
    fun theDemoSeedFillsAnEmptyVaultOnce() {
        open { vault ->
            val created = vault.seedDemoData()
            assertTrue("the seed has to create bookings, got $created", created > 0)
            assertEquals("a second seed on a filled vault is a no-op", 0, vault.seedDemoData())
            assertTrue("the seed brings accounts", vault.snapshot().accounts.isNotEmpty())
        }
    }

    /** What the editor writes is what a fresh handle reads back. */
    @Test
    fun categoryTagsNoteAndCheckSurviveClosingAndReopening() {
        val first = open { vault ->
            vault.seedDemoData()
            val categoryId = vault.createCategory("Schreibtest-Kategorie", null, "", "#123456")
            vault.createTag("Schreibtest-Tag", "#654321")
            val tagId = vault.snapshot().tags.single { it.name == "Schreibtest-Tag" }.id.toLong()
            val bookingId = vault.snapshot().bookings.first().id.toLong()

            vault.setTransactionCategory(bookingId, categoryId)
            vault.setBookingTags(bookingId, listOf(tagId))
            vault.updateTransactionNote(bookingId, "Notiz aus dem Schreibtest")
            vault.setTransactionChecked(bookingId, false)

            Written(bookingId, categoryId, tagId)
        }

        open { vault ->
            val snapshot = vault.snapshot()
            val booking = snapshot.bookings.single { it.id == first.bookingId.toString() }
            assertEquals("category", first.categoryId.toString(), booking.categoryId)
            assertFalse("a category set by hand is not a rule's", booking.categoryByRule)
            assertEquals("tags", setOf(first.tagId.toString()), booking.tagIds)
            assertEquals("note", "Notiz aus dem Schreibtest", booking.note)
            assertFalse("the check mark", booking.checked)
            assertTrue(
                "the category keeps its colour",
                snapshot.categories.any { it.id == first.categoryId.toString() && it.name == "Schreibtest-Kategorie" },
            )
        }
    }

    /** Deleting a tag clears it off the bookings; the booking itself stays. */
    @Test
    fun deletingATagLeavesTheBookingWithoutIt() {
        val bookingId = open { vault ->
            vault.seedDemoData()
            vault.createTag("Wegwerf-Tag", "#000000")
            val tagId = vault.snapshot().tags.single { it.name == "Wegwerf-Tag" }.id.toLong()
            val id = vault.snapshot().bookings.first().id.toLong()
            vault.setBookingTags(id, listOf(tagId))
            assertEquals("the tag was set", 1, vault.snapshot().bookings.single { it.id == id.toString() }.tagIds.size)
            vault.deleteTag(tagId)
            id
        }

        open { vault ->
            val snapshot = vault.snapshot()
            assertTrue("no tag with that name is left", snapshot.tags.none { it.name == "Wegwerf-Tag" })
            val booking = snapshot.bookings.single { it.id == bookingId.toString() }
            assertTrue("the booking keeps no reference to it", booking.tagIds.isEmpty())
        }
    }

    /** Clearing the note and the category goes through the same path as setting them. */
    @Test
    fun clearingWritesNullAndAnEmptyNote() {
        val bookingId = open { vault ->
            vault.seedDemoData()
            val categoryId = vault.createCategory("Wieder weg", null, "", "#111111")
            val id = vault.snapshot().bookings.first().id.toLong()
            vault.setTransactionCategory(id, categoryId)
            vault.updateTransactionNote(id, "erst da")
            vault.setTransactionCategory(id, null)
            vault.updateTransactionNote(id, "")
            id
        }

        open { vault ->
            val booking = vault.snapshot().bookings.single { it.id == bookingId.toString() }
            assertNull("no category", booking.categoryId)
            assertEquals("an empty note", "", booking.note)
        }
    }

    private data class Written(val bookingId: Long, val categoryId: Long, val tagId: Long)

    private fun <T> open(block: (OwnVault) -> T): T {
        val vault = opener.open(path, key)
            ?: throw AssertionError("opener returned no handle (core not linked?)")
        return vault.use(block)
    }
}
