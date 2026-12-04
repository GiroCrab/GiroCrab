package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.girocrab.app.model.MatchKind
import de.girocrab.app.model.Rule
import de.girocrab.app.model.RuleField
import de.girocrab.app.model.VaultSnapshotMapper
import java.io.File
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Rules against the real core (#1880): the editor's draft goes through `save_rule`, the same
 * closed-and-reopened handle reads it back, and `apply_rule` really categorises what the rule
 * matches. The bookings come from the core's demo seed, so nothing has to be imported.
 *
 * The mapper is part of the proof: it is the only place the app's [Rule] becomes the core's, and a
 * field it forgets would show up here as a rule that came back different.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultRuleWriteTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-native-rules")
    private val opener = NativeVaultOpener()
    private val path get() = File(dir, "rules.sqlcipher").path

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

    @Test
    fun aSavedRuleComesBackAfterClosingAndReopening() {
        val id = open { vault ->
            vault.seedDemoData()
            val categoryId = vault.createCategory("Regeltest", null, "", "#222222")
            val id = vault.saveRule(VaultSnapshotMapper.coreRule(draft(categoryId.toString())))
            assertTrue("the core assigns an id, got $id", id > 0)
            id
        }

        open { vault ->
            val rule = vault.snapshot().rules.single { it.id == id.toString() }
            assertEquals("Testregel", rule.name)
            assertEquals("REWE", rule.pattern)
            assertEquals("priority 0 is a valid value and has to survive", 0, rule.priority)
            assertEquals(RuleField.Counterparty, rule.field)
            assertEquals(MatchKind.Keyword, rule.matchKind)
            assertTrue("the category came back", rule.categoryId != null)
            assertTrue("the rule is enabled", rule.enabled)
        }
    }

    /** A high priority is a normal value too — the editor keeps whatever the vault stored. */
    @Test
    fun thePrioritySurvives() {
        val id = open { vault ->
            vault.seedDemoData()
            // The core refuses a rule without a category or tag, so it needs an action.
            val categoryId = vault.createCategory("Prioritaetstest", null, "", "#444444")
            vault.saveRule(VaultSnapshotMapper.coreRule(draft(categoryId.toString(), priority = 42)))
        }

        open { vault ->
            assertEquals(42, vault.snapshot().rules.single { it.id == id.toString() }.priority)
        }
    }

    @Test
    fun applyingARuleCategorisesWhatItMatches() {
        open { vault ->
            vault.seedDemoData()
            val categoryId = vault.createCategory("Regelanwendung", null, "", "#333333")
            // A counterparty the demo seed really has: the rule has to hit something.
            val counterparty = vault.snapshot().bookings.first().counterparty
            val id = vault.saveRule(VaultSnapshotMapper.coreRule(draft(categoryId.toString(), counterparty)))

            val changed = vault.applyRule(id, onlyUncategorized = false)
            assertTrue("the rule matched at least its own booking, got $changed", changed > 0)

            val booking = vault.snapshot().bookings.first { it.counterparty == counterparty }
            assertEquals(
                "the booking carries the rule's category now",
                categoryId.toString(),
                booking.categoryId,
            )
            assertTrue("and it is marked as set by a rule", booking.categoryByRule)
        }
    }

    @Test
    fun deletingARuleTakesItOutOfTheVault() {
        val id = open { vault ->
            vault.seedDemoData()
            val categoryId = vault.createCategory("Loeschtest", null, "", "#555555")
            val id = vault.saveRule(VaultSnapshotMapper.coreRule(draft(categoryId.toString())))
            assertTrue("the rule exists before it is deleted", vault.snapshot().rules.any { it.id == id.toString() })
            vault.deleteRule(id)
            id
        }

        open { vault ->
            assertFalse(
                "a deleted rule stays gone",
                vault.snapshot().rules.any { it.id == id.toString() },
            )
        }
    }

    /** The editor's preview is the core's answer, and the limit it asks for is honoured. */
    @Test
    fun thePreviewComesFromTheCore() {
        open { vault ->
            vault.seedDemoData()
            val rows = vault.previewRule(VaultSnapshotMapper.coreRule(draft(categoryId = null, pattern = "e")), 5)

            assertFalse("the demo seed has bookings a single letter matches", rows.isEmpty())
            assertTrue("the limit is honoured, got ${rows.size}", rows.size <= 5)
            assertEquals(
                "the rows map to what the list shows",
                rows.size,
                VaultSnapshotMapper.previewRows(rows).size,
            )
        }
    }

    /**
     * The core refuses a rule with neither a category nor a tag (`InvalidInput`). The editor's
     * `valid` needs `Rule.hasAction`, so the app cannot produce this — the test pins the reason.
     *
     * The draft is mapped **before** the call (#2311 review): a broken adapter would otherwise also
     * "fail" and the test would pass without the core ever validating anything.
     */
    @Test
    fun aRuleWithoutAnActionIsRejectedByTheCore() {
        open { vault ->
            vault.seedDemoData()
            val coreRule = VaultSnapshotMapper.coreRule(draft(categoryId = null))

            val refused = assertThrows(uniffi.girocrab_core.CoreException.InvalidInput::class.java) {
                vault.saveRule(coreRule)
            }

            val message = refused.message.orEmpty()
            assertTrue(
                "the core's own reason, got: $message",
                message.contains("Kategorie oder mindestens einen Tag"),
            )
        }
    }

    /**
     * The core refuses a pattern whose `trim()` is empty for **every** kind — also for regex
     * (`vault/rules.rs`). The editor's `hasCondition` checks the same thing (#2311 review).
     */
    @Test
    fun aWhitespaceOnlyPatternIsRejectedByTheCore() {
        open { vault ->
            vault.seedDemoData()
            val coreRule = VaultSnapshotMapper.coreRule(
                draft(categoryId = "1", pattern = "   ").copy(matchKind = MatchKind.Regex),
            )

            val refused = assertThrows(uniffi.girocrab_core.CoreException.InvalidInput::class.java) {
                vault.saveRule(coreRule)
            }

            val message = refused.message.orEmpty()
            assertTrue(
                "the core's own reason, got: $message",
                message.contains("Das Suchmuster ist leer"),
            )
        }
    }

    private fun draft(categoryId: String? = null, pattern: String = "REWE", priority: Int = 0) = Rule(
        id = "0",
        name = "Testregel",
        field = RuleField.Counterparty,
        matchKind = MatchKind.Keyword,
        pattern = pattern,
        categoryId = categoryId,
        priority = priority,
    )

    private fun <T> open(block: (OwnVault) -> T): T {
        val vault = opener.open(path, key)
            ?: throw AssertionError("opener returned no handle (core not linked?)")
        return vault.use(block)
    }
}
