package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.girocrab_core.MatchKind as CoreMatchKind
import uniffi.girocrab_core.Rule as CoreRule
import uniffi.girocrab_core.RuleField as CoreRuleField

/**
 * The rule calls of #1880 (Teil 2) against the real core. Every call is resolved on the generated
 * binding by name and argument count, so a renamed function, a changed parameter order or a
 * value-class parameter that must be passed unboxed only shows up here — `assembleDebug` compiles
 * without the core at all.
 *
 * The vault is empty, so the counts are 0. What is proven is that each call really reaches the
 * core (`save_rule` answers with its own `CoreException` instead of a reflection error) and that the
 * `u32` results come back as numbers.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultRulesTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-native-rules")
    private val opener = NativeVaultOpener()

    @Before
    fun clean() {
        dir.deleteRecursively()
        dir.mkdirs()
    }

    @After
    fun tearDown() {
        dir.deleteRecursively()
    }

    @Test
    fun ruleCallsReachTheCore() {
        val vault = open()
        try {
            // No rules stored yet, no bookings: every count has to be 0 rather than an error.
            assertEquals("apply_rules(only_uncategorized = true)", 0, vault.applyRules(true))
            assertEquals("apply_rules(only_uncategorized = false)", 0, vault.applyRules(false))
            // An id that does not exist is a no-op in the core, not a failure.
            assertEquals("apply_rule on an unknown id", 0, vault.applyRule(4711L, true))
            vault.deleteRule(4711L)
            assertTrue(
                "preview_rule on an empty vault must return an empty list",
                vault.previewRule(rule(categoryId = 1L, tagIds = emptyList()), 20).isEmpty(),
            )
        } finally {
            vault.close()
        }
    }

    /**
     * An invalid rule must fail with the core's own message. That is the difference between "the
     * binding is gone" and "the core refused the rule", and a test asserting only "throws" would
     * pass for both.
     */
    @Test
    fun savingAnEmptyRuleAnswersWithTheCoreValidation() {
        val vault = open()
        try {
            // UniFFI wraps the core's `CoreError` in its own exception, so the type is part of the
            // contract: a reflection failure would be an `IllegalStateException` instead.
            val refused = assertThrows(uniffi.girocrab_core.CoreException.InvalidInput::class.java) {
                // No category, no tags and a blank pattern: the core refuses this before writing.
                vault.saveRule(rule(categoryId = 0L, tagIds = emptyList(), pattern = "  "))
            }
            assertTrue(
                "expected the core's own message, got: ${refused.message}",
                refused.message.orEmpty().contains("Suchmuster", ignoreCase = true),
            )
        } finally {
            vault.close()
        }
    }

    private fun open(): OwnVault {
        val path = File(dir, "rules.sqlcipher").path
        val key = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES).also { SecureRandom().nextBytes(it) }
        return opener.open(path, key)
            ?: throw AssertionError("opener returned no handle (core not linked?)")
    }

    /** A rule the way the core stores it; named arguments keep this readable next to `models.rs`. */
    private fun rule(
        categoryId: Long,
        tagIds: List<Long>,
        pattern: String = "REWE",
    ): CoreRule = CoreRule(
        id = 0L,
        name = "",
        categoryId = categoryId,
        field = CoreRuleField.COUNTERPARTY,
        matchKind = CoreMatchKind.KEYWORD,
        pattern = pattern,
        caseSensitive = false,
        minAmountCents = null,
        maxAmountCents = null,
        accountIds = emptyList(),
        priority = 0,
        enabled = true,
        matchCount = 0u,
        tagIds = tagIds,
    )
}
