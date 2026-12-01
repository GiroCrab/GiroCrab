package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.LocalDate
import uniffi.girocrab_core.MatchKind as CoreMatchKind
import uniffi.girocrab_core.Rule as CoreRule
import uniffi.girocrab_core.RuleField as CoreRuleField

/**
 * The app has no rule engine of its own (#1880, Teil 3): a real vault is evaluated by the core, and
 * the only place where a rule is evaluated on this side is the demo, which has no handle. These
 * tests hold that stand-in to the core's semantics — same fields, same kinds, same split as
 * `RuleSet::categorise` / `tags_for`, and the same "an empty keyword list never matches".
 */
class RuleMatchingTest {
    private fun booking(
        counterparty: String = "REWE Markt",
        amount: Long = -1_250,
        categoryId: String? = null,
        accountId: String = "a1",
        bookingText: String = "",
    ) = Booking(
        id = "b1", accountId = accountId, bookingDate = LocalDate.of(2026, 3, 1),
        amountCents = amount, counterparty = counterparty, purpose = "", bookingText = bookingText,
        categoryId = categoryId,
    )

    private fun rule(
        id: Long = 1L,
        pattern: String,
        categoryId: Long = 0L,
        tags: List<Long> = emptyList(),
        kind: CoreMatchKind = CoreMatchKind.KEYWORD,
        field: CoreRuleField = CoreRuleField.COUNTERPARTY,
        min: Long? = null,
        max: Long? = null,
        priority: Int = 10,
        enabled: Boolean = true,
        accountIds: List<Long> = emptyList(),
    ) = CoreRule(
        id = id, name = "Regel $id", categoryId = categoryId, field = field, matchKind = kind,
        pattern = pattern, caseSensitive = false, minAmountCents = min, maxAmountCents = max,
        accountIds = accountIds, priority = priority, enabled = enabled, matchCount = 0u, tagIds = tags,
    )

    @Test
    fun tagOnlyRuleFirstDoesNotHideTheCategoryRule() {
        val out = applyRulesTo(
            listOf(rule(1, "REWE", tags = listOf(1)), rule(2, "REWE", categoryId = 3)),
            booking(),
        )
        assertEquals("3", out.categoryId)
        assertTrue(out.categoryByRule)
        assertEquals(setOf("1"), out.tagIds)
    }

    @Test
    fun theLowerPriorityRuleWinsTheCategory() {
        // Two categorising rules match: the core sorts by priority (lower first) and takes the first.
        val out = applyRulesTo(
            listOf(rule(1, "REWE", categoryId = 9, priority = 50), rule(2, "REWE", categoryId = 3, priority = 10)),
            booking(),
        )
        assertEquals("3", out.categoryId)
    }

    @Test
    fun tagsComeFromEveryMatchingRuleAndKeepManualCategory() {
        val b = booking(categoryId = "c_manual")
        val out = applyRulesTo(
            listOf(rule(1, "REWE", categoryId = 3, tags = listOf(3)), rule(2, "Markt", tags = listOf(9))),
            b,
        )
        assertEquals("c_manual", out.categoryId)
        assertFalse(out.categoryByRule)
        assertEquals(setOf("3", "9"), out.tagIds)
    }

    @Test
    fun tagOnlyRuleDoesNotMarkUncategorizedBookingAsRuleCategorized() {
        val out = applyRulesTo(listOf(rule(1, "REWE", tags = listOf(1))), booking())
        assertNull(out.categoryId)
        assertFalse(out.categoryByRule)
        assertEquals(setOf("1"), out.tagIds)
    }

    @Test
    fun unchangedBookingIsReturnedAsIs() {
        val b = booking(categoryId = "c_manual")
        assertSame(b, applyRulesTo(listOf(rule(1, "REWE", categoryId = 3)), b))
        val unmatched = booking(counterparty = "Bäckerei")
        assertSame(unmatched, applyRulesTo(listOf(rule(1, "REWE", tags = listOf(1))), unmatched))
    }

    @Test
    fun disabledRuleIsIgnored() {
        val b = booking()
        assertSame(b, applyRulesTo(listOf(rule(1, "REWE", categoryId = 3, enabled = false)), b))
    }

    @Test
    fun emptyKeywordListNeverMatchesEvenWithRange() {
        val b = booking()
        assertFalse(rule(1, "", min = -5_000, max = 0).matches(b))
        assertFalse(rule(1, " | , ", min = -5_000, max = 0).matches(b))
    }

    @Test
    fun keywordDropsEmptyTermsLikeTheCore() {
        val r = rule(1, "REWE|")
        assertTrue(r.matches(booking(counterparty = "REWE")))
        assertFalse("an empty term must not match everything", r.matches(booking(counterparty = "LIDL")))
    }

    @Test
    fun amountRangeIsSignedLikeTheCore() {
        val r = rule(1, "REWE", min = -2000, max = -500)
        assertTrue(r.matches(booking(amount = -1_200)))
        assertFalse("income is outside a negative range", r.matches(booking(amount = 1_200)))
    }

    @Test
    fun accountScopeIsHonoured() {
        val r = rule(1, "REWE", accountIds = listOf(7))
        assertTrue(r.matches(booking(accountId = "7")))
        assertFalse(r.matches(booking(accountId = "8")))
    }

    @Test
    fun anyFieldAlsoLooksAtTheBookingText() {
        val r = rule(1, "Sammelueberweisung", field = CoreRuleField.ANY)
        assertTrue(r.matches(booking(counterparty = "REWE", bookingText = "Sammelueberweisung 12")))
    }

    @Test
    fun ibanMatchesTheCounterpartyIbanAndIgnoresWhitespace() {
        val r = rule(1, "DE02120300000000202051", field = CoreRuleField.COUNTERPARTY_IBAN)
        val hit = booking().copy(counterpartyIban = "DE02 1203 0000 0000 2020 51")
        val miss = booking().copy(counterpartyIban = "DE02120300000000202052")
        assertTrue("whitespace in the stored IBAN must not matter", r.matches(hit))
        assertFalse(r.matches(miss))
    }

    @Test
    fun whitespaceRegexMatchesALiteralSpace() {
        val r = rule(1, " ", kind = CoreMatchKind.REGEX)
        assertTrue(r.evaluableOutsideCore)
        assertTrue(r.matches(booking(counterparty = "REWE Markt")))
        assertFalse(r.matches(booking(counterparty = "REWE")))
    }

    @Test
    fun rustNamedGroupsMatchAndInvalidPatternsAreReported() {
        val named = rule(1, "(?P<shop>rewe)", kind = CoreMatchKind.REGEX)
        assertTrue(named.evaluableOutsideCore)
        assertTrue(named.matches(booking()))

        val broken = rule(2, "(REWE", kind = CoreMatchKind.REGEX)
        assertFalse(broken.evaluableOutsideCore)
        assertFalse(broken.matches(booking()))

        // Only the core reads its search expression; the demo cannot show a match it did not find.
        assertFalse(rule(3, "betrag > 10", kind = CoreMatchKind.EXPRESSION).evaluableOutsideCore)
        assertTrue(rule(4, "REWE").evaluableOutsideCore)
    }
}
