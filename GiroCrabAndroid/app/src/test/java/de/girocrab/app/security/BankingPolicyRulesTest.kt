package de.girocrab.app.security

import de.girocrab.app.security.BankingPolicyRules.Block
import de.girocrab.app.security.BankingPolicyRules.Rule
import de.girocrab.app.security.BankingPolicyRules.Verdict
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The rules of the banking lock (docs/banking-policy.md), as on the other platforms. */
class BankingPolicyRulesTest {
    @Test
    fun versionOrder() {
        assertTrue(BankingPolicyRules.versionLess("0.7.2", "0.7.10"))
        assertFalse(BankingPolicyRules.versionLess("0.7.5", "0.7.5"))
        assertTrue(BankingPolicyRules.versionLess("0.7", "0.7.1"))
        assertFalse(BankingPolicyRules.versionLess("0.7.3-nightly.5", "0.7.3"))
    }

    @Test
    fun onlyRulesForAndroidAndItsChannelApply() {
        val rules = listOf(
            Rule(listOf("windows"), null, "99.0", null),
            Rule(listOf("android"), listOf("nightly"), "99.0", null),
            Rule(listOf("android"), null, "0.9.0", listOf("fints")),
        )
        assertEquals(Block(false, listOf("fints")), BankingPolicyRules.block(rules, "0.8.4"))
        assertEquals(Block(), BankingPolicyRules.block(rules, "0.9.0"))
        assertTrue(BankingPolicyRules.block(rules, "0.9.0-nightly.3").all)
    }

    @Test
    fun withoutACheckABuildCountsForNinetyDays() {
        val build = 1_800_000_000L
        val grace = BankingPolicyRules.GRACE_SECONDS
        val open = Block()
        assertEquals(Verdict.OPEN, BankingPolicyRules.verdict(open, null, build, build + grace - 1))
        assertEquals(Verdict.UNCHECKED, BankingPolicyRules.verdict(open, null, build, build + grace))
        // a successful check carries the device for 90 days more
        val checked = build + grace + 10
        assertEquals(Verdict.OPEN, BankingPolicyRules.verdict(open, checked, build, checked + grace - 1))
        assertEquals(Verdict.UNCHECKED, BankingPolicyRules.verdict(open, checked, build, checked + grace))
        assertEquals(Verdict.UNCHECKED, BankingPolicyRules.verdict(open, null, null, build))
    }

    @Test
    fun aBlockAndAnUnverifiablePolicyStayClosed() {
        val now = 1_800_000_000L
        assertEquals(Verdict.BLOCKED, BankingPolicyRules.verdict(Block(all = true), now, now, now))
        assertEquals(Verdict.BLOCKED, BankingPolicyRules.verdict(null, now, now, now))
    }

    @Test
    fun aDownloadIsReadWholeUpToTheLimit() {
        val exact = ByteArray(20_000) { (it % 251).toByte() }
        assertTrue(exact.contentEquals(BankingPolicyRules.readUpTo(exact.inputStream(), 20_000)))
        assertEquals(0, BankingPolicyRules.readUpTo(ByteArray(0).inputStream(), 10)?.size)
        assertEquals(null, BankingPolicyRules.readUpTo(ByteArray(20_001).inputStream(), 20_000))
    }
}
