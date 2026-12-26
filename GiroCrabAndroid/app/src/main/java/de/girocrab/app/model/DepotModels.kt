package de.girocrab.app.model

import java.text.NumberFormat
import java.time.YearMonth
import java.util.Currency
import java.util.Locale
import kotlin.math.abs
import kotlin.math.floor

// 4.7a: Lesemodelle des Depots. Die Form folgt den Kern-Records; gerechnet wird nur, was
// iOS ebenfalls in `DepotMetrics` rechnet (GuV, Tagesveränderung, Kennzahlen, Verlauf).

/** One securities position of a depot as `list_holdings` returns it. */
data class DepotHolding(
    val isin: String = "",
    val wkn: String = "",
    val name: String = "",
    val quantity: Double = 0.0,
    val currentPriceCents: Long = 0,
    val purchasePriceCents: Long = 0,
    val valueCents: Long = 0,
    val prevDayPriceCents: Long? = null,
    val prevDayValueCents: Long? = null,
    val profitLossPurchaseCents: Long? = null,
    val profitLossPurchaseRel: Double? = null,
    val profitLossPrevDayCents: Long? = null,
    val profitLossPrevDayRel: Double? = null,
    val custodyType: String = "",
    /** Native currency of the position; "" = the account currency. */
    val currency: String = "",
    val nativePriceCents: Long? = null,
    val nativePurchasePriceCents: Long? = null,
    val nativeValueCents: Long? = null,
) {
    /** Stable key of a position: what identifies it, not where it currently ranks. */
    val key: String get() = isin.ifEmpty { wkn.ifEmpty { name } }
    val displayName: String get() = name.ifEmpty { isin.ifEmpty { wkn } }
    val nativeCurrency: String? get() = currency.takeIf { it.isNotEmpty() }
}

private fun isPositionWhitespace(c: Char): Boolean =
    c.isWhitespace() || Character.isSpaceChar(c)

/**
 * Ordinally valid ISIN (ISO 6166 structure and Luhn check digit), uppercased like the core's
 * `normalized_isin`. Anything else is not an identity and must not join a position series.
 */
private fun normalizedIsin(raw: String): String? {
    var start = 0
    var end = raw.length
    while (start < end && isPositionWhitespace(raw[start])) start++
    while (end > start && isPositionWhitespace(raw[end - 1])) end--
    val s = buildString(end - start) {
        for (c in raw.substring(start, end)) {
            append(if (c in 'a'..'z') (c.code - ('a'.code - 'A'.code)).toChar() else c)
        }
    }
    if (s.length != 12) return null
    if (s[0] !in 'A'..'Z' || s[1] !in 'A'..'Z') return null
    for (i in 2..10) {
        val c = s[i]
        if (!(c in 'A'..'Z' || c in '0'..'9')) return null
    }
    if (s[11] !in '0'..'9') return null
    val digits = ArrayList<Int>(24)
    for (c in s) {
        if (c in '0'..'9') {
            digits += c - '0'
        } else {
            val n = c - 'A' + 10
            digits += n / 10
            digits += n % 10
        }
    }
    var sum = 0
    for (i in digits.indices) {
        var n = digits[digits.lastIndex - i]
        if (i % 2 == 1) n *= 2
        sum += n / 10 + n % 10
    }
    return if (sum % 10 == 0) s else null
}

/**
 * 4.7a: the core's `position_key` (`depot_values::observations`): valid normalized ISIN, `cash`
 * for the liquidity fallback name, or `name:<lowercased, whitespace-collapsed name>`; `null`
 * without either. The depot history maps its positions by this key, not by a raw display name.
 */
fun holdingPositionKey(isin: String, name: String): String? {
    normalizedIsin(isin)?.let { return it }
    val words = ArrayList<String>()
    val current = StringBuilder()
    fun flush() {
        if (current.isNotEmpty()) {
            words += current.toString()
            current.clear()
        }
    }
    for (c in name) {
        if (isPositionWhitespace(c)) flush() else current.append(c)
    }
    flush()
    val low = words.joinToString(" ").lowercase(Locale.ROOT)
    return when (low) {
        "" -> null
        "liquidität", "liquiditaet", "liquidity", "cash" -> "cash"
        else -> "name:$low"
    }
}

enum class SecurityDirection { Buy, Sell, Dividend, Fee, Tax, TaxRefund, Other }

/** One securities transaction of a depot (`list_security_transactions`). */
data class SecurityTransaction(
    val id: Long = 0,
    val accountId: Long = 0,
    val externalId: String = "",
    val bookingDate: String = "",
    val settlementDate: String = "",
    val isin: String = "",
    val wkn: String = "",
    val name: String = "",
    val direction: SecurityDirection = SecurityDirection.Other,
    val quantity: Double = 0.0,
    val priceCents: Long = 0,
    val currency: String = "",
    val valueCents: Long = 0,
    val feesCents: Long = 0,
    val taxesCents: Long = 0,
    val accruedInterestCents: Long = 0,
    val fxRate: Double? = null,
    val bookingText: String = "",
    val cashTransactionId: Long? = null,
)

/** One day of the value history of securities depots (`depot_value_history`). */
data class DepotValuePoint(
    val date: String = "",
    val valueCents: Long = 0,
    val coveredDepots: Int = 0,
    val totalDepots: Int = 0,
    val coverageChanged: Boolean = false,
)

/** A position of a depot with a value history, sold ones included (`depot_value_positions`). */
data class ValuePosition(
    val position: String = "",
    val name: String = "",
    val currency: String = "",
    val firstDate: String = "",
    val lastDate: String = "",
    val lastValueCents: Long = 0,
    val held: Boolean = true,
)

data class CoverageSpan(val from: String = "", val to: String = "", val days: Int = 0)

data class CoverageGap(val from: String = "", val to: String = "", val missingDays: Int = 0)

data class SourceCoverage(
    val source: String = "",
    val firstDate: String = "",
    val lastDate: String = "",
    val days: Int = 0,
    val assumedDays: Int = 0,
    val overlapDays: Int = 0,
    val spans: List<CoverageSpan> = emptyList(),
    val gaps: List<CoverageGap> = emptyList(),
)

data class PositionCoverage(
    val position: String = "",
    val name: String = "",
    val currency: String = "",
    val foreignCurrency: Boolean = false,
    val held: Boolean = true,
    val sold: Boolean = false,
    val firstDate: String = "",
    val lastDate: String = "",
    val days: Int = 0,
    val stale: Boolean = false,
    val spans: List<CoverageSpan> = emptyList(),
    val gaps: List<CoverageGap> = emptyList(),
)

data class HeldPosition(val isin: String = "", val name: String = "")

/** Data coverage of one depot's value history (`depot_history_coverage`). */
data class DepotCoverage(
    val accountId: Long = 0,
    val name: String = "",
    val currency: String = "",
    val crypto: Boolean = false,
    val balanceOnly: Boolean = false,
    val today: String = "",
    val firstDate: String = "",
    val lastDate: String = "",
    val stale: Boolean = false,
    val spans: List<CoverageSpan> = emptyList(),
    val gaps: List<CoverageGap> = emptyList(),
    val sources: List<SourceCoverage> = emptyList(),
    val foreignCurrencies: List<String> = emptyList(),
    val positions: List<PositionCoverage> = emptyList(),
    val heldWithoutHistory: List<HeldPosition> = emptyList(),
)

/** Minimal merchant info of a savings plan; the fields shown come from the core. */
data class PlanMerchant(
    val key: String = "",
    val name: String = "",
    val isin: String = "",
    val wkn: String = "",
)

data class PlanExecution(val month: String = "", val amountCents: Long = 0)

data class SavingsPlan(
    val merchant: PlanMerchant = PlanMerchant(),
    val monthlyCents: Long = 0,
    val dayOfMonth: Int = 0,
    val lastDate: String = "",
    val active: Boolean = false,
    val totalInvestedCents: Long = 0,
    val executions: List<PlanExecution> = emptyList(),
    val runDays: List<Int> = emptyList(),
)

data class InvestmentMonthFlow(
    val month: String = "",
    val consumptionCents: Long = 0,
    val investmentCents: Long = 0,
    val incomeCents: Long = 0,
)

/** Savings plans of one depot (`depot_savings_plans`). */
data class InvestmentDashboard(
    val months: List<String> = emptyList(),
    val plans: List<SavingsPlan> = emptyList(),
    val totalMonthlyCents: Long = 0,
    val monthly: List<InvestmentMonthFlow> = emptyList(),
)

/** 4.7a: zusammenhängend gelesene Depotdaten eines eigenen Kontos. */
data class DepotReadState(
    val accountId: Long = 0,
    val holdings: List<DepotHolding> = emptyList(),
    val transactions: List<SecurityTransaction> = emptyList(),
    val valuePoints: List<DepotValuePoint> = emptyList(),
    val valuePositions: List<ValuePosition> = emptyList(),
    val coverage: List<DepotCoverage> = emptyList(),
    val plans: InvestmentDashboard? = null,
    val loading: Boolean = false,
    val error: String? = null,
)

/** 4.7a: das offene Positionshistorie-Blatt (eine Position eines Depots). */
data class PositionHistoryState(
    val accountId: Long = 0,
    val position: String = "",
    val name: String = "",
    val currency: String = "",
    val points: List<DepotValuePoint> = emptyList(),
    val loading: Boolean = false,
    val error: String? = null,
)

// ---- Rechenlogik (rein, wie iOS `DepotMetrics`) ------------------------------------------

enum class PriceBasis { PerUnit, PercentOfNominal, Unknown }

/** A gain figure with the cost basis it refers to. */
data class HoldingGain(
    val cents: Long,
    val costCents: Long,
    val reported: Boolean,
) {
    val percent: Double? get() = if (costCents > 0) cents.toDouble() / costCents * 100 else null
}

/** Change against the previous day. */
data class HoldingDay(val cents: Long, val previousValueCents: Long) {
    val percent: Double get() = cents.toDouble() / previousValueCents * 100
}

/** A summed figure with the share of positions it is based on. */
data class DepotFigure(
    val amountCents: Long = 0,
    val baseCents: Long = 0,
    val covered: Int = 0,
    val total: Int = 0,
    val calculated: Int = 0,
) {
    /** Percentage of the summed amounts, never an average of single percentages. */
    val percent: Double? get() = if (baseCents > 0) amountCents.toDouble() / baseCents * 100 else null
    val isPartial: Boolean get() = covered < total
}

object HoldingFigures {

    private fun matches(computed: Double, value: Long): Boolean {
        if (!computed.isFinite()) return false
        return abs(computed - value.toDouble()) <= maxOf(value.toDouble() * 0.02, 2.0)
    }

    /**
     * How a holding's price relates to its value. `isBond = null` means the asset class is not
     * known (this block does not read classifications), so a bond is never assumed.
     */
    fun priceBasis(h: DepotHolding, isBond: Boolean? = null): PriceBasis {
        if (!h.quantity.isFinite() || h.quantity <= 0.0) return PriceBasis.Unknown
        if (h.currentPriceCents == 0L && h.valueCents == 0L && isBond != null) {
            return if (isBond) PriceBasis.PercentOfNominal else PriceBasis.PerUnit
        }
        if (h.currentPriceCents <= 0L || h.valueCents <= 0L) return PriceBasis.Unknown
        val perUnit = h.quantity * h.currentPriceCents.toDouble()
        if (matches(perUnit, h.valueCents)) return PriceBasis.PerUnit
        if (isBond == true && matches(perUnit / 100.0, h.valueCents)) return PriceBasis.PercentOfNominal
        return PriceBasis.Unknown
    }

    /** Unrealized profit/loss: the bank's figure first, else value − cost when the basis fits. */
    fun gain(h: DepotHolding, basis: PriceBasis = priceBasis(h)): HoldingGain? {
        h.profitLossPurchaseCents?.let { reported ->
            val cost = runCatching { Math.subtractExact(h.valueCents, reported) }.getOrNull() ?: return null
            return HoldingGain(reported, cost, reported = true)
        }
        return when (basis) {
            PriceBasis.PerUnit -> {
                val g = calculatedGain(h) ?: return null
                HoldingGain(g.first, h.valueCents - g.first, reported = false)
            }
            PriceBasis.PercentOfNominal -> {
                if (h.purchasePriceCents <= 0L) return null
                val cost = floor(h.quantity * h.purchasePriceCents / 100.0 + 0.5)
                if (!cost.isFinite() || cost < 1.0 || cost >= Long.MAX_VALUE.toDouble() || h.valueCents < 0) return null
                val costLong = cost.toLong()
                HoldingGain(h.valueCents - costLong, costLong, reported = false)
            }
            PriceBasis.Unknown -> null
        }
    }

    /** Change against the previous day, only from the bank's previous-day value (or P&L). */
    fun dayChange(h: DepotHolding): HoldingDay? {
        val prev = h.prevDayValueCents
        if (prev != null && prev > 0) return HoldingDay(h.valueCents - prev, prev)
        val change = h.profitLossPrevDayCents
        if (change != null) {
            val previous = h.valueCents - change
            if (previous > 0) return HoldingDay(change, previous)
        }
        return null
    }

    /** Derived from the existing fields; missing cost prices stay unknown (per piece). */
    fun calculatedGain(h: DepotHolding): Pair<Long, Double>? {
        if (!h.quantity.isFinite() || h.quantity <= 0.0 ||
            h.purchasePriceCents <= 0L || h.valueCents < 0
        ) return null
        val cost = floor(h.quantity * h.purchasePriceCents + 0.5)
        if (!cost.isFinite() || cost < 1.0 || cost >= Long.MAX_VALUE.toDouble()) return null
        val costLong = cost.toLong()
        val gain = runCatching { Math.subtractExact(h.valueCents, costLong) }.getOrNull() ?: return null
        return gain to gain.toDouble() / costLong * 100
    }
}

object DepotMetrics {

    /** Totals over the current inventory. */
    fun unrealized(holdings: List<DepotHolding>): DepotFigure? {
        var f = DepotFigure(total = holdings.size)
        for (h in holdings) {
            val g = HoldingFigures.gain(h) ?: continue
            f = f.copy(
                amountCents = f.amountCents + if (g.reported || g.costCents > 0L) g.cents else 0L,
                baseCents = f.baseCents + maxOf(g.costCents, 0L),
                covered = f.covered + 1,
                calculated = f.calculated + if (g.reported) 0 else 1,
            )
        }
        return f.takeIf { it.covered > 0 }
    }

    fun dayChange(holdings: List<DepotHolding>): DepotFigure? {
        var f = DepotFigure(total = holdings.size)
        for (h in holdings) {
            val d = HoldingFigures.dayChange(h) ?: continue
            f = f.copy(
                amountCents = f.amountCents + d.cents,
                baseCents = f.baseCents + d.previousValueCents,
                covered = f.covered + 1,
            )
        }
        return f.takeIf { it.covered > 0 }
    }

    fun share(valueCents: Long, totalCents: Long): Double? =
        if (totalCents > 0 && valueCents >= 0) valueCents.toDouble() / totalCents.toDouble() else null

    fun matches(query: String, name: String, isin: String, wkn: String): Boolean =
        matches(query, listOf(name, isin, wkn))

    fun matches(query: String, fields: List<String>): Boolean {
        val words = query.split(' ', '\t', '\n').filter { it.isNotBlank() }
        if (words.isEmpty()) return true
        val haystack = fields.joinToString(" ")
        return words.all { haystack.contains(it, ignoreCase = true) }
    }
}

enum class DepotValueSource { Reported, PositionSum }

data class DepotValue(
    val cents: Long,
    val source: DepotValueSource,
    val positionSumCents: Long,
    val positionCount: Int,
    val differenceCents: Long?,
) {
    companion object {
        /**
         * What the depot is worth: what the bank reports, otherwise the sum of its positions. A
         * larger gap between both is shown, not hidden (same rule as iOS `DepotValue.resolve`).
         */
        fun resolve(reportedCents: Long, holdings: List<DepotHolding>): DepotValue {
            val sum = holdings.sumOf { it.valueCents }
            if (reportedCents == 0L && holdings.isNotEmpty() && sum != 0L) {
                return DepotValue(sum, DepotValueSource.PositionSum, sum, holdings.size, null)
            }
            val diff = reportedCents - sum
            val tolerance = maxOf(holdings.size.toLong(), 100L)
            val flagged = holdings.isNotEmpty() && abs(diff) > tolerance
            return DepotValue(reportedCents, DepotValueSource.Reported, sum, holdings.size, if (flagged) diff else null)
        }
    }
}

/** Distributions, fees and taxes of one depot, in one currency. */
data class SecurityActivityTotals(
    val distributionsCents: Long = 0,
    val distributionCount: Int = 0,
    val feesCents: Long = 0,
    val taxesCents: Long = 0,
    val count: Int = 0,
    val otherCurrencyCount: Int = 0,
) {
    val costsCents: Long get() = feesCents + taxesCents
    val isEmpty: Boolean get() = count == 0

    companion object {
        /**
         * Fees and taxes are positive amounts. A fee or tax line counts with its own value; fee/tax
         * fields of trades and distributions count on top, never twice.
         */
        fun make(
            transactions: List<SecurityTransaction>,
            currency: String,
            from: String? = null,
            to: String? = null,
        ): SecurityActivityTotals {
            var r = SecurityActivityTotals()
            for (t in transactions) {
                if (!DepotActivities.inPeriod(t.bookingDate, from, to)) continue
                if (t.currency.ifBlank { currency } != currency) {
                    r = r.copy(otherCurrencyCount = r.otherCurrencyCount + 1)
                    continue
                }
                r = r.copy(count = r.count + 1)
                when (t.direction) {
                    SecurityDirection.Dividend -> r = r.copy(
                        distributionsCents = r.distributionsCents + t.valueCents,
                        distributionCount = r.distributionCount + 1,
                    )
                    SecurityDirection.Fee -> r = r.copy(
                        feesCents = r.feesCents + abs(if (t.valueCents != 0L) t.valueCents else t.feesCents),
                    )
                    SecurityDirection.Tax -> r = r.copy(
                        taxesCents = r.taxesCents + abs(if (t.valueCents != 0L) t.valueCents else t.taxesCents),
                    )
                    SecurityDirection.Buy, SecurityDirection.Sell,
                    SecurityDirection.TaxRefund, SecurityDirection.Other -> Unit
                }
                if (t.direction != SecurityDirection.Fee) r = r.copy(feesCents = r.feesCents + t.feesCents)
                if (t.direction != SecurityDirection.Tax) r = r.copy(taxesCents = r.taxesCents + t.taxesCents)
            }
            return r
        }
    }
}

object DepotActivities {
    fun displayName(t: SecurityTransaction): String =
        t.name.ifEmpty { t.isin.ifEmpty { t.wkn } }

    /** Own fee and tax lines have no securities value. */
    fun shownValueCents(t: SecurityTransaction): Long? =
        if (t.direction == SecurityDirection.Fee || t.direction == SecurityDirection.Tax) null else t.valueCents

    fun kindTitle(t: SecurityTransaction): String = when (t.direction) {
        SecurityDirection.Buy -> "Kauf"
        SecurityDirection.Sell -> "Verkauf"
        SecurityDirection.Dividend -> "Ausschüttung"
        SecurityDirection.Fee -> "Gebühr"
        SecurityDirection.Tax -> "Steuer"
        SecurityDirection.TaxRefund -> "Steuererstattung"
        SecurityDirection.Other -> "Sonstige"
    }

    /** Fees as shown: an own fee line counts with its amount, others as they are. */
    fun feeCents(t: SecurityTransaction): Long =
        if (t.direction == SecurityDirection.Fee) abs(if (t.valueCents != 0L) t.valueCents else t.feesCents) else t.feesCents

    fun taxCents(t: SecurityTransaction): Long =
        if (t.direction == SecurityDirection.Tax) abs(if (t.valueCents != 0L) t.valueCents else t.taxesCents) else t.taxesCents

    /** The bank's note as people read it: internal event codes are dropped, first letter capital. */
    fun noteText(t: SecurityTransaction): String {
        val words = t.bookingText.split(' ').filter { !it.contains('_') }
        val first = words.firstOrNull() ?: return ""
        val text = words.joinToString(" ")
        return first.take(1).uppercase(Locale.GERMANY) + text.drop(1)
    }

    /** ISO dates compare as strings; an open end is null. */
    fun inPeriod(date: String, from: String?, to: String?): Boolean {
        if (from == null && to == null) return true
        if (date.isEmpty()) return false
        if (from != null && date < from) return false
        if (to != null && date > to) return false
        return true
    }

    fun keeps(t: SecurityTransaction, filter: DepotActivityFilter): Boolean = when (filter) {
        DepotActivityFilter.All -> true
        DepotActivityFilter.Buys -> t.direction == SecurityDirection.Buy
        DepotActivityFilter.Sells -> t.direction == SecurityDirection.Sell
        DepotActivityFilter.Distributions -> t.direction == SecurityDirection.Dividend
        DepotActivityFilter.Costs -> t.direction == SecurityDirection.Fee ||
            t.direction == SecurityDirection.Tax || t.direction == SecurityDirection.TaxRefund ||
            t.feesCents != 0L || t.taxesCents != 0L
    }

    /** Only this depot's own transactions, filtered; the store's order (newest first) stays. */
    fun filtered(
        all: List<SecurityTransaction>,
        accountId: Long,
        filter: DepotActivityFilter = DepotActivityFilter.All,
        query: String = "",
        from: String? = null,
        to: String? = null,
    ): List<SecurityTransaction> = all.filter { t ->
        t.accountId == accountId &&
            inPeriod(t.bookingDate, from, to) &&
            keeps(t, filter) &&
            DepotMetrics.matches(query, t.name, t.isin, t.wkn)
    }
}

enum class DepotActivityFilter(val title: String) {
    All("Alle"),
    Buys("Käufe"),
    Sells("Verkäufe"),
    Distributions("Ausschüttungen"),
    Costs("Kosten"),
}

/** Pure logic of the depot value chart (iOS `DepotValueHistory`). */
data class DepotValueSegment(
    val points: List<DepotValuePoint>,
    val isPartial: Boolean = points.firstOrNull()?.let { it.coveredDepots < it.totalDepots } ?: false,
)

object DepotValueHistory {
    /** How far back the view asks the core; the period then cuts what it shows. */
    const val LOOKBACK_DAYS = 3650

    const val FOOTNOTE = "Wertänderung, keine Rendite: Käufe, Verkäufe und Übertragungen verändern den Wert."

    fun points(all: List<DepotValuePoint>, from: String? = null, to: String? = null): List<DepotValuePoint> =
        all.filter { p -> (from == null || p.date >= from) && (to == null || p.date <= to) }

    private fun sameCoverage(a: DepotValuePoint, b: DepotValuePoint): Boolean {
        val aFull = a.totalDepots > 0 && a.coveredDepots == a.totalDepots
        val bFull = b.totalDepots > 0 && b.coveredDepots == b.totalDepots
        if (aFull && bFull) return true
        return a.coveredDepots == b.coveredDepots && a.totalDepots == b.totalDepots
    }

    /** The line breaks where the coverage changes or days after a partial sum are missing. */
    fun isBreak(prev: DepotValuePoint, next: DepotValuePoint): Boolean {
        if (next.coverageChanged || !sameCoverage(prev, next)) return true
        if (prev.coveredDepots >= prev.totalDepots) return false
        val from = runCatching { java.time.LocalDate.parse(prev.date) }.getOrNull() ?: return false
        val to = runCatching { java.time.LocalDate.parse(next.date) }.getOrNull() ?: return false
        return java.time.temporal.ChronoUnit.DAYS.between(from, to) > 1
    }

    /** A day on which no depot was covered is unknown, not 0. */
    fun valued(points: List<DepotValuePoint>): List<DepotValuePoint> =
        points.filter { it.coveredDepots > 0 }

    fun segments(points: List<DepotValuePoint>): List<DepotValueSegment> {
        val result = mutableListOf<DepotValueSegment>()
        var prev: DepotValuePoint? = null
        var current: MutableList<DepotValuePoint>? = null
        for (point in points) {
            val before = prev
            prev = point
            if (point.coveredDepots <= 0) continue
            if (current != null && before != null && !isBreak(before, point)) {
                current.add(point)
            } else {
                current?.let { result += DepotValueSegment(it.toList()) }
                current = mutableListOf(point)
            }
        }
        current?.let { result += DepotValueSegment(it.toList()) }
        return result
    }

    /** Equal values in a row collapse into the first; long series keep the last of each stretch. */
    fun drawn(points: List<DepotValuePoint>, maxPoints: Int = 900): List<DepotValuePoint> {
        val collapsed = mutableListOf<DepotValuePoint>()
        for (point in points) {
            val last = collapsed.lastOrNull()
            if (last != null && last.valueCents == point.valueCents && sameCoverage(last, point)) continue
            collapsed += point
        }
        val end = points.lastOrNull()
        if (end != null && collapsed.lastOrNull()?.date != end.date) collapsed += end
        if (collapsed.size <= maxPoints || maxPoints <= 2) return collapsed
        val step = kotlin.math.ceil(collapsed.size.toDouble() / maxPoints).toInt()
        val thinned = mutableListOf(collapsed.first())
        var i = step
        while (i < collapsed.size - 1) {
            thinned += collapsed[i]
            i += step
        }
        thinned += collapsed.last()
        return thinned
    }

    fun drawnSegments(points: List<DepotValuePoint>, maxPoints: Int = 900): List<DepotValueSegment> =
        segments(points).map { it.copy(points = drawn(it.points, maxPoints)) }

    /** "Teilsumme · 2 von 3 Depots" when some day is not fully covered, else null. */
    fun coverageNote(points: List<DepotValuePoint>): String? {
        val worst = points.filter { it.coveredDepots < it.totalDepots }
            .minByOrNull { it.coveredDepots } ?: return null
        return "Teilsumme · ${worst.coveredDepots} von ${worst.totalDepots} Depots"
    }

    /** The value that holds on `day` (ISO): the last covered point up to it. */
    fun valueOn(day: String, points: List<DepotValuePoint>): DepotValuePoint? =
        points.lastOrNull { it.coveredDepots > 0 && it.date <= day }

    data class Change(val cents: Long, val percent: Double?)

    /** The change since the first point, only between days with the same coverage. */
    fun change(point: DepotValuePoint, first: DepotValuePoint): Change? {
        if (point.coveredDepots != first.coveredDepots || point.totalDepots != first.totalDepots) return null
        val cents = point.valueCents - first.valueCents
        return Change(cents, if (first.valueCents > 0) cents.toDouble() / first.valueCents * 100 else null)
    }
}

/** Texts of the coverage sheet (`DepotHistoryCoverageSheet`), kept free of UI. */
object DepotCoverageText {
    fun summary(d: DepotCoverage): String {
        if (d.balanceOnly) return "meldet nur den Saldo"
        if (d.firstDate.isEmpty()) return "kein Verlauf"
        val days = d.spans.sumOf { it.days }
        val gaps = if (d.gaps.isEmpty()) "lückenlos" else "${d.gaps.size} Lücken"
        return "$days Tage · ${d.firstDate} – ${d.lastDate} · $gaps"
    }

    fun sourceTitle(source: String): String = when (source) {
        "fetch" -> "Abruf"
        "import" -> "Import"
        "prices" -> "Berechnet"
        else -> source
    }

    fun sourceDetail(s: SourceCoverage): String {
        val assumed = if (s.assumedDays > 0) " · ${s.assumedDays} ohne Datum" else ""
        return "${s.days} Tage · ${s.firstDate} – ${s.lastDate}$assumed"
    }

    fun gap(g: CoverageGap, crypto: Boolean): String {
        val unit = if (crypto) "Tage" else "Werktage"
        return "Lücke ${g.from} – ${g.to} (${g.missingDays} $unit)"
    }

    fun position(p: PositionCoverage): String {
        val end = if (p.sold) "verkauft" else if (!p.held) "zuletzt ${p.lastDate}" else "im Bestand"
        return "${p.days} Tage · ${p.firstDate} – ${p.lastDate} · $end"
    }
}

/** Figures of the plans tab (`DepotPlanFigures`). */
data class DepotPlanFigures(
    val investedCents: Long = 0,
    val months: Int = 0,
    val executedMonths: Int = 0,
    val pausedMonths: Int = 0,
    val activePlans: Int = 0,
    val monthlyCents: Long = 0,
) {
    /** Paid in ÷ months of the period, rounded half away from zero to the cent. */
    val averageCents: Long
        get() {
            if (months <= 0) return 0
            val m = months.toLong()
            val q = investedCents / m
            val r = investedCents % m
            return if (2 * abs(r) >= m) q + if (investedCents > 0) 1 else if (investedCents < 0) -1 else 0 else q
        }

    companion object {
        fun of(d: InvestmentDashboard): DepotPlanFigures {
            var invested = 0L
            var paused = 0
            val ran = mutableSetOf<String>()
            for (plan in d.plans) {
                val amounts = plan.executions.map { it.amountCents }
                invested += amounts.sum()
                plan.executions.filter { it.amountCents > 0 }.forEach { ran += it.month }
                val first = amounts.indexOfFirst { it > 0 }
                val last = amounts.indexOfLast { it > 0 }
                if (first >= 0 && last >= first) {
                    paused += amounts.subList(first, last + 1).count { it <= 0 }
                }
            }
            return DepotPlanFigures(
                investedCents = invested,
                months = d.months.size,
                executedMonths = ran.size,
                pausedMonths = paused,
                activePlans = d.plans.count { it.active },
                monthlyCents = d.totalMonthlyCents,
            )
        }
    }
}

/** Months and end offset for `depot_savings_plans` (iOS `DepotPlans.window`, open period). */
fun depotPlanWindow(transactions: List<SecurityTransaction>, today: YearMonth): Pair<Int, Int> {
    val earliest = transactions.map { it.bookingDate }.filter { it.length >= 7 }.minOrNull()
    fun index(s: String?): Int? {
        if (s == null || s.length < 7) return null
        val y = s.substring(0, 4).toIntOrNull() ?: return null
        val m = s.substring(5, 7).toIntOrNull() ?: return null
        if (m !in 1..12) return null
        return y * 12 + m - 1
    }
    val current = today.year * 12 + today.monthValue - 1
    val end = current
    val start = minOf(maxOf(index(earliest) ?: end, end - 120 + 1), end)
    return (end - start + 1) to (current - end)
}

// ---- Formatting shared by the depot screen and tests ---------------------------------------

fun depotMoney(cents: Long, currency: String = "EUR"): String {
    val nf = NumberFormat.getCurrencyInstance(Locale.GERMANY)
    runCatching { nf.currency = Currency.getInstance(currency.trim().uppercase().ifEmpty { "EUR" }) }
    return nf.format(cents / 100.0)
}

fun depotSignedMoney(cents: Long, currency: String = "EUR"): String = when {
    cents > 0 -> "+" + depotMoney(cents, currency)
    cents < 0 -> "-" + depotMoney(-cents, currency)
    else -> depotMoney(0, currency)
}

fun depotPercent(value: Double): String = String.format(Locale.GERMANY, "%+.2f %%", value)

data class DepotTile(
    val title: String,
    val value: String?,
    val detail: String?,
    val footnote: String,
    val missing: String,
    val negative: Boolean = false,
    val positive: Boolean = false,
)

object DepotKpis {
    private fun otherCurrencyNote(t: SecurityActivityTotals): String =
        if (t.otherCurrencyCount > 0) " · ${t.otherCurrencyCount} in Fremdwährung nicht enthalten" else ""

    /** The four tiles of a securities depot (iOS `DepotKPIs.securities`). */
    fun securities(
        holdings: List<DepotHolding>,
        transactions: List<SecurityTransaction>,
        currency: String,
        periodTitle: String = "Gesamt",
        from: String? = null,
        to: String? = null,
    ): List<DepotTile> {
        val totals = SecurityActivityTotals.make(transactions, currency, from, to)
        val unrealized = DepotMetrics.unrealized(holdings)
        val day = DepotMetrics.dayChange(holdings)
        val unrealNote = listOfNotNull(
            "Aktueller Bestand seit Einstand",
            unrealized?.takeIf { it.isPartial }?.let { "für ${it.covered} von ${it.total} Positionen" },
            (unrealized?.calculated ?: 0).takeIf { it > 0 }?.let { "teils berechnet" },
        ).joinToString(" · ")
        return listOf(
            DepotTile(
                title = "Unrealisierte GuV",
                value = unrealized?.let { depotSignedMoney(it.amountCents, currency) },
                detail = unrealized?.percent?.let(::depotPercent),
                footnote = unrealNote,
                missing = "Keine Einstandsdaten geliefert",
                positive = (unrealized?.amountCents ?: 0) > 0,
                negative = (unrealized?.amountCents ?: 0) < 0,
            ),
            DepotTile(
                title = "Tagesveränderung",
                value = day?.let { depotSignedMoney(it.amountCents, currency) },
                detail = day?.percent?.let(::depotPercent),
                footnote = listOfNotNull(
                    "Aktueller Bestand zum Vortag",
                    day?.takeIf { it.isPartial }?.let { "für ${it.covered} von ${it.total} Positionen" },
                ).joinToString(" · "),
                missing = "Keine Vortagswerte geliefert",
                positive = (day?.amountCents ?: 0) > 0,
                negative = (day?.amountCents ?: 0) < 0,
            ),
            DepotTile(
                title = "Ausschüttungen",
                value = if (totals.isEmpty) null else depotMoney(totals.distributionsCents, currency),
                detail = if (totals.isEmpty) null else "${totals.distributionCount} Zahlungen",
                footnote = "Zeitraum: $periodTitle" + otherCurrencyNote(totals),
                missing = "Keine Aktivitäten im Zeitraum erfasst",
                positive = true,
            ),
            DepotTile(
                title = "Gebühren & Steuern",
                value = if (totals.isEmpty) null else depotMoney(-totals.costsCents, currency),
                detail = if (totals.isEmpty) null
                else "Gebühren ${depotMoney(totals.feesCents, currency)} · Steuern ${depotMoney(totals.taxesCents, currency)}",
                footnote = "Zeitraum: $periodTitle" + otherCurrencyNote(totals),
                missing = "Keine Aktivitäten im Zeitraum erfasst",
                negative = totals.costsCents > 0,
            ),
        )
    }
}
