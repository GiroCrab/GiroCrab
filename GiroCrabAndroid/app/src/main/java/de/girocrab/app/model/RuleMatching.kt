package de.girocrab.app.model

import uniffi.girocrab_core.MatchKind as CoreMatchKind
import uniffi.girocrab_core.Rule as CoreRule
import uniffi.girocrab_core.RuleField as CoreRuleField

/**
 * Rules are the core's (#1880): `preview_rule` counts them, `apply_rules`/`apply_rule` write.
 *
 * Demo mode is the single exception — it has no handle, and its seed is the only place where a
 * rule is ever evaluated outside the core. This file carries that evaluation, on the core's own
 * type, field and kind values, so a rule cannot mean one thing in the demo and another in the
 * vault: same fields, same kinds, same priority order, the same "an empty keyword list never
 * matches" (`"$^"` in the core) and the same split as `RuleSet::categorise` / `tags_for`.
 *
 * A real vault never reaches these functions — [AppViewModel] hands every rule operation to the
 * handle as soon as one is open.
 *
 * The core's record hands out `var` properties, so every value is read into a local first: smart
 * casts are not allowed there, and a rule must be evaluated from one consistent read.
 */

/** Compiled demo patterns by case flag and source; the same few rules run over many bookings. */
private val regexCache = HashMap<String, kotlin.text.Regex?>()

/** Rust's named groups `(?P<name>…)` are written `(?<name>…)` in Java. Null when Java rejects it. */
private fun CoreRule.regexForDemo(): kotlin.text.Regex? {
    val source = pattern
    if (matchKind != CoreMatchKind.REGEX || source.isEmpty()) return null
    val ignoreCase = !caseSensitive
    val key = "$ignoreCase:$source"
    synchronized(regexCache) { if (key in regexCache) return regexCache[key] }
    val compiled = runCatching {
        kotlin.text.Regex(
            source.replace("(?P<", "(?<"),
            if (ignoreCase) setOf(kotlin.text.RegexOption.IGNORE_CASE) else emptySet(),
        )
    }.getOrNull()
    synchronized(regexCache) { regexCache[key] = compiled }
    return compiled
}

/** Whether this rule can be evaluated here at all. The core's search language only it understands. */
internal val CoreRule.evaluableOutsideCore: Boolean
    get() = when (matchKind) {
        CoreMatchKind.EXPRESSION -> false
        // Rust's syntax differs from Java's in its named groups; a pattern Java rejects is reported
        // instead of silently counting as "no match".
        CoreMatchKind.REGEX -> pattern.isEmpty() || regexForDemo() != null
        else -> true
    }

private fun haystacks(b: Booking, field: CoreRuleField): List<String> = when (field) {
    CoreRuleField.COUNTERPARTY -> listOf(b.counterparty)
    CoreRuleField.PURPOSE -> listOf(b.purpose)
    CoreRuleField.BOOKING_TEXT -> listOf(b.bookingText)
    // The core matches counterparty, purpose and booking text separately.
    CoreRuleField.ANY -> listOf(b.counterparty, b.purpose, b.bookingText)
    CoreRuleField.COUNTERPARTY_IBAN -> listOf(b.counterpartyIban.filterNot { it.isWhitespace() })
}

/**
 * [CoreRule.matches] for the demo. Semantics as in the core: an empty keyword list never matches,
 * an amount range is signed, an empty regex alone matches everything, and a pattern is compared
 * without case unless the rule asks otherwise.
 */
internal fun CoreRule.matches(b: Booking): Boolean {
    val kind = matchKind
    val source = pattern
    val min = minAmountCents
    val max = maxAmountCents
    val accounts = accountIds
    if (!enabled) return false
    // A regex keeps its whitespace like the core (`" "` matches a literal space); the string kinds
    // treat a blank pattern as missing.
    val blank = if (kind == CoreMatchKind.REGEX) source.isEmpty() else source.isBlank()
    if (blank && min == null && max == null) return false
    if (accounts.isNotEmpty() && b.accountId.toLongOrNull() !in accounts) return false
    // Signed, not |amount|: a core rule with a negative range has to match here too.
    if (min != null && b.amountCents < min) return false
    if (max != null && b.amountCents > max) return false
    // An empty keyword list never matches in the core, not even with an amount range.
    if (blank) return kind == CoreMatchKind.REGEX
    val fields = haystacks(b, field)
    return when (kind) {
        // Unsupported patterns are reported through [evaluableOutsideCore], not hidden here.
        CoreMatchKind.REGEX -> regexForDemo()?.let { r -> fields.any { r.containsMatchIn(it) } } ?: false
        // One keyword per line or separated by | or ,; empty terms are dropped, as in the core.
        CoreMatchKind.KEYWORD -> {
            val words = source.split('|', ',', '\n', '\r').map { it.trim() }.filter { it.isNotEmpty() }
            val ignoreCase = !caseSensitive
            words.isNotEmpty() && words.any { w -> fields.any { f -> f.contains(w, ignoreCase = ignoreCase) } }
        }
        // The core's search language (AND/OR/NOT, field prefixes, amount comparisons) — only the
        // core evaluates it, so the demo shows no match rather than a wrong one.
        CoreMatchKind.EXPRESSION -> false
    }
}

/**
 * The core's split (`RuleSet::categorise` / `tags_for`): the category comes from the first
 * matching rule that sets one (lower `priority` first), and only for an uncategorized booking;
 * tag-only rules never categorise. Tags are the union of every matching rule — a rule never
 * removes a tag. Returns [b] itself when nothing changes.
 */
internal fun applyRulesTo(rules: List<CoreRule>, b: Booking): Booking {
    val matching = rules.filter { it.enabled }.sortedBy { it.priority }.filter { it.matches(b) }
    val tags = b.tagIds + matching.flatMap { r -> r.tagIds.map { it.toString() } }
    val category = if (b.categoryId == null) {
        matching.firstOrNull { it.categoryId != 0L }?.categoryId?.toString()
    } else {
        null
    }
    return when {
        category != null -> b.copy(categoryId = category, categoryByRule = true, tagIds = tags)
        tags != b.tagIds -> b.copy(tagIds = tags)
        else -> b
    }
}
