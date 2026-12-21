package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.girocrab.app.model.CategoryRole
import java.io.File
import java.security.SecureRandom
import java.time.LocalDate
import java.time.YearMonth
import org.junit.After
import de.girocrab.app.model.VaultSnapshotMapper
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.girocrab_core.AccountKind as CoreAccountKind
import uniffi.girocrab_core.ManualBookingSetup as CoreManualBookingSetup
import uniffi.girocrab_core.TransactionSplitInput as CoreSplitInput
import uniffi.girocrab_core.Vault as CoreVault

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

    /**
     * #1430, letzter Schreibpfad außer den Einstellungen: die Teile gehen an den Kern. Vorher lagen
     * sie nur im Speicherabzug, und der nächste Kern-Schreibzugriff hat sie überschrieben — genau das
     * prüft dieser Test an einer Buchung aus dem Demo-Seed.
     */
    @Test
    fun splitsSurviveTheNextCoreWrite() {
        val bookingId = open { vault ->
            vault.seedDemoData()
            val split = vault.snapshot().bookings.first { it.splits.size >= 2 }
            val id = split.id.toLong()
            // Denselben Split neu speichern, mit den vorhandenen Identitäten — so speichert die App.
            vault.setTransactionSplits(
                id,
                split.splits.map { part ->
                    CoreSplitInput(
                        uuid = part.uuid.takeIf(String::isNotEmpty),
                        categoryId = part.categoryId?.toLong(),
                        amountCents = part.amountCents,
                        note = part.note + " (neu)",
                    )
                },
            )
            // Der Schreibzugriff, der die Teile vorher aus dem Speicherabzug verdrängt hätte.
            vault.updateTransactionNote(id, "danach")
            id
        }

        open { vault ->
            val parts = vault.listTransactionSplits(bookingId)
            assertEquals("die Teile überleben den nächsten Kern-Schreibzugriff", 2, parts.size)
            assertTrue("mit der neuen Notiz", parts.all { it.note.endsWith(" (neu)") })
            assertTrue("jeder Teil behält seine Identität", parts.all { it.uuid.isNotEmpty() })
            val mapped = vault.snapshot().bookings.single { it.id == bookingId.toString() }
            assertEquals("und die App liest sie wieder", parts.size, mapped.splits.size)
        }
    }

    /** Der Snapshot trägt die Teile samt Identität — ohne sie ginge jede Verknüpfung beim Speichern verloren. */
    @Test
    fun theSnapshotCarriesTheCoresSplitParts() {
        val withParts = open { vault ->
            vault.seedDemoData()
            vault.snapshot().bookings.filter { it.splits.isNotEmpty() }
        }

        assertTrue("der Demo-Seed enthält Splitbuchungen", withParts.isNotEmpty())
        withParts.forEach { booking ->
            assertEquals(
                "die Teile ergeben den Buchungsbetrag",
                booking.amountCents,
                booking.splits.sumOf { it.amountCents },
            )
            assertTrue("jeder Teil hat eine Identität", booking.splits.all { it.uuid.isNotEmpty() })
        }
    }

    /** Budgetfortschritt über die Reflection-Brücke: `month` als Int, typisierte Zeilen. */
    @Test
    fun budgetProgressComesFromTheCoreWithMonthAsInt() {
        val month = YearMonth.now()
        val categoryId = open { vault ->
            vault.seedDemoData()
            val id = vault.createCategory("Budgettest", null, "", "#123456")
            vault.setCategoryBudget(id, 10_000L)
            id
        }
        // Eine echte Ausgabe im aktuellen Monat in der Budgetkategorie, keinen Demo-Zufall.
        seedManualBooking(month.atDay(1), -4_000L, categoryId)

        open { vault ->
            val rows = vault.listCategoryBudgetProgress(month.year, month.monthValue)
            val row = rows.firstOrNull { it.categoryId == categoryId }
            assertTrue("die Kategorie mit Budget erscheint im Fortschritt: $rows", row != null)
            assertEquals("Budgettest", row!!.name)
            assertEquals(10_000L, row.budgetCents)
            assertEquals("die echte Ausgabe zählt im aktuellen Monat", 4_000L, row.spentCents)
            assertEquals("Prozent aus den Kernwerten", 40.0, row.percent, 0.0)
        }
    }

    /** KPI-Shares über die Reflection-Brücke: typisierte Zeilen mit den exakten Kernwerten. */
    @Test
    fun kpiSharesReadThroughTheHandle() {
        val categoryId = open { vault ->
            vault.seedDemoData()
            val id = vault.createCategory("KPI-Test", null, "", "#654321")
            vault.setCategoryRole(id, CategoryRole.Consumption)
            id
        }
        // Die Rolle entscheidet über die Seite, nicht das Vorzeichen: eine Ausgabe aus einer
        // Consumption-Kategorie steht als negativer expenseCents im Anteil (PageSums::add).
        val bookingId = seedManualBooking(LocalDate.now(), -4_000L, categoryId)

        open { vault ->
            val shares = vault.bookingKpiShares(listOf(bookingId))
            assertEquals("eine Zeile für die angefragte Buchung", 1, shares.size)
            val share = shares.single()
            assertEquals(bookingId, share.bookingId)
            assertEquals("EUR", share.currency)
            assertEquals("Ausgabe in der Consumption-Rolle: keine Einnahme", 0L, share.incomeCents)
            assertEquals("die Ausgabe trägt das Kernvorzeichen", -4_000L, share.expenseCents)
            assertTrue(
                "eine unbekannte Id liefert keine Zeile statt eines Fehlers",
                vault.bookingKpiShares(listOf(999_999_999L)).isEmpty(),
            )
        }
    }

    /** 4.5a: Gegenpartei und Verwendungszweck korrigiert der Kern; der Buchungstext bleibt unberührt. */
    @Test
    fun correctedTextSurvivesClosingAndReopening() {
        val target = open { vault ->
            vault.seedDemoData()
            val booking = vault.snapshot().bookings.first()
            vault.updateTransactionText(booking.id.toLong(), "Korrigierte Gegenpartei", "Korrigierter Zweck")
            booking.id.toLong() to booking.bookingText
        }

        open { vault ->
            val booking = vault.snapshot().bookings.single { it.id == target.first.toString() }
            assertEquals("Korrigierte Gegenpartei", booking.counterparty)
            assertEquals("Korrigierter Zweck", booking.purpose)
            assertEquals("der Buchungstext bleibt unberührt", target.second, booking.bookingText)
        }
    }

    /**
     * 4.5a: `set_checked_for_filter` über die Reflection-Brücke liefert die geänderten Ids, und
     * `set_checked_for_ids` nimmt genau diese Markierung zurück (Rücknahme von „Alle als gelesen“).
     */
    @Test
    fun markedCheckedForFilterCanBeUndoneForTheSameIds() {
        val marked = open { vault ->
            vault.seedDemoData()
            val ids = vault.snapshot().bookings.take(2).map { it.id.toLong() }
            ids.forEach { vault.setTransactionChecked(it, false) }
            val before = vault.snapshot().bookings
            assertTrue(
                "vorher ungeprüft",
                ids.all { id -> !before.single { it.id == id.toString() }.checked },
            )
            val changed = vault.setCheckedForFilter(VaultSnapshotMapper.firstPageFilter(0, 0u), true)
            assertTrue("die beiden Ids wurden geändert: $changed", changed.containsAll(ids))
            changed
        }

        open { vault ->
            val after = vault.snapshot().bookings
            assertTrue(
                "nach dem Markieren geprüft",
                marked.all { id -> after.single { it.id == id.toString() }.checked },
            )
            vault.setCheckedForIds(marked, false)
            val restored = vault.snapshot().bookings
            assertTrue(
                "die Rücknahme setzt genau diese Ids zurück",
                marked.all { id -> !restored.single { it.id == id.toString() }.checked },
            )
        }
    }

    /** 4.6a: `reorder_tags` schreibt die vollständige Reihenfolge; ein frischer Handle liest sie. */
    @Test
    fun tagOrderIsTheCoresAndSurvivesReopening() {
        val expected = open { vault ->
            vault.seedDemoData()
            listOf("Erster", "Zweiter", "Dritter").forEachIndexed { i, name ->
                vault.createTag(name, "#00000$i")
            }
            val ids = vault.snapshot().tags.map { it.id.toLong() }
            val reversed = ids.reversed()
            vault.reorderTags(reversed)
            assertEquals(
                "der Snapshot liest die neue Reihenfolge",
                reversed.map(Long::toString),
                vault.snapshot().tags.map { it.id },
            )
            vault.snapshot().tags.map { it.id }
        }

        open { vault ->
            assertEquals(expected, vault.snapshot().tags.map { it.id })
        }
    }

    /** 4.6a: `reorder_categories` tauscht nur Geschwister; Parent und Reihenfolge überleben das Neuladen. */
    @Test
    fun categoryOrderSwapsSiblingsAndSurvivesReopening() {
        val expected = open { vault ->
            vault.seedDemoData()
            val parent = vault.createCategory("Reise", null, "", "#111111")
            val first = vault.createCategory("Flug", parent, "", "#222222")
            val second = vault.createCategory("Hotel", parent, "", "#333333")
            vault.createCategory("Freizeit", null, "", "#444444")

            val children = vault.snapshot().categories
                .filter { it.parentId == parent.toString() }
                .map { it.id.toLong() }
            assertEquals(listOf(first, second), children)
            vault.reorderCategories(parent, children.reversed())
            val reorderedChildren = vault.snapshot().categories
                .filter { it.parentId == parent.toString() }
            assertEquals(
                "Geschwister in neuer Reihenfolge",
                listOf(second, first),
                reorderedChildren.map { it.id.toLong() },
            )
            assertEquals(
                "der Parent bleibt unverändert",
                listOf(parent.toString(), parent.toString()),
                reorderedChildren.map { it.parentId },
            )

            val roots = vault.snapshot().categories
                .filter { it.parentId == null }
                .map { it.id.toLong() }
            vault.reorderCategories(null, roots.reversed())
            assertEquals(
                "Oberkategorien in neuer Reihenfolge",
                roots.reversed(),
                vault.snapshot().categories.filter { it.parentId == null }.map { it.id.toLong() },
            )
            vault.snapshot().categories.map { it.id }
        }

        open { vault ->
            assertEquals(expected, vault.snapshot().categories.map { it.id })
        }
    }

    private data class Written(val bookingId: Long, val categoryId: Long, val tagId: Long)

    /** Legt über den echten Kern ein Offline-Konto und eine Buchung an — echte Daten, kein Fake. */
    private fun seedManualBooking(date: LocalDate, amountCents: Long, categoryId: Long): Long =
        CoreVault.open(path, key).use { core ->
            val accountId = core.createOfflineAccount("Testkonto", CoreAccountKind.CHECKING, "EUR", 0L)
            core.saveManualBooking(
                accountId,
                null,
                CoreManualBookingSetup(
                    bookingDate = date.toString(),
                    amountCents = amountCents,
                    counterparty = "Testhandlung",
                    purpose = "Testbuchung",
                    categoryId = categoryId,
                    note = "",
                ),
            )
        }

    private fun <T> open(block: (OwnVault) -> T): T {
        val vault = opener.open(path, key)
            ?: throw AssertionError("opener returned no handle (core not linked?)")
        return vault.use(block)
    }
}
