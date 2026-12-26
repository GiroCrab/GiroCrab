package de.girocrab.app.model

import java.time.YearMonth
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** 4.7a: die reinen Depot-Rechenregeln (wie iOS `DepotMetrics`) ohne UI und ohne Tresor. */
class DepotMetricsTest {

    private fun holding(
        name: String = "Muster ETF",
        quantity: Double = 10.0,
        price: Long = 10_000L,
        purchase: Long = 8_000L,
        value: Long = 100_000L,
        reportedGain: Long? = null,
        prevDayValue: Long? = null,
        prevDayGain: Long? = null,
    ) = DepotHolding(
        isin = "DE0000000001",
        wkn = "MUSTER",
        name = name,
        quantity = quantity,
        currentPriceCents = price,
        purchasePriceCents = purchase,
        valueCents = value,
        profitLossPurchaseCents = reportedGain,
        prevDayValueCents = prevDayValue,
        profitLossPrevDayCents = prevDayGain,
    )

    @Test
    fun reportedGainWinsOverTheCalculatedOne() {
        val h = holding(reportedGain = 20_000L)
        val gain = HoldingFigures.gain(h) ?: throw AssertionError("kein Gewinn")
        assertEquals(20_000L, gain.cents)
        assertEquals(80_000L, gain.costCents)
        assertTrue(gain.reported)
        assertEquals(25.0, gain.percent ?: 0.0, 0.0001)
    }

    @Test
    fun calculatedGainUsesTheCostPriceWhenPerUnitMatches() {
        val h = holding()
        assertEquals(PriceBasis.PerUnit, HoldingFigures.priceBasis(h))
        val gain = HoldingFigures.gain(h) ?: throw AssertionError("kein Gewinn")
        assertEquals(20_000L, gain.cents)
        assertEquals(80_000L, gain.costCents)
        assertEquals(false, gain.reported)
    }

    @Test
    fun unknownBasisAndMissingCostStayWithoutGain() {
        // price does not fit value (e.g. foreign currency quote) and no bank figure is reported
        val unknown = holding(price = 1_000L, value = 100_000L)
        assertEquals(PriceBasis.Unknown, HoldingFigures.priceBasis(unknown))
        assertNull(HoldingFigures.gain(unknown))
        assertNull(HoldingFigures.gain(holding(purchase = 0L)))
    }

    @Test
    fun dayChangeComesFromPreviousDayValueOrTheReportedChange() {
        val fromValue = HoldingFigures.dayChange(holding(prevDayValue = 98_000L))
        assertEquals(2_000L, fromValue?.cents)
        assertEquals(98_000L, fromValue?.previousValueCents)
        val fromGain = HoldingFigures.dayChange(holding(prevDayGain = -500L))
        assertEquals(-500L, fromGain?.cents)
        assertEquals(100_500L, fromGain?.previousValueCents)
        assertNull("ohne Vortagswert keine Tagesveränderung", HoldingFigures.dayChange(holding()))
    }

    @Test
    fun unrealizedAndDayChangeSumAmountsAndBases() {
        val a = holding(reportedGain = 20_000L)
        val b = holding(name = "Zweiter", quantity = 5.0, price = 2_000L, purchase = 1_000L, value = 10_000L)
        val unrealized = DepotMetrics.unrealized(listOf(a, b)) ?: throw AssertionError("keine Summe")
        assertEquals(25_000L, unrealized.amountCents)
        assertEquals(85_000L, unrealized.baseCents)
        assertEquals(2, unrealized.covered)
        assertEquals(2, unrealized.total)
        assertEquals(1, unrealized.calculated)
        assertEquals(25_000.0 / 85_000.0 * 100, unrealized.percent ?: 0.0, 0.0001)

        val day = DepotMetrics.dayChange(
            listOf(holding(prevDayValue = 98_000L), holding(name = "Zweiter", value = 10_000L, prevDayValue = 9_000L)),
        ) ?: throw AssertionError("keine Tagessumme")
        assertEquals(3_000L, day.amountCents)
        assertEquals(107_000L, day.baseCents)
        assertEquals(2, day.covered)

        assertNull("ohne Einstandsdaten keine Kennzahl", DepotMetrics.unrealized(listOf(holding(purchase = 0L))))
    }

    @Test
    fun depotValueUsesPositionSumOnlyWithoutReportedValue() {
        val holdings = listOf(holding(value = 100_000L))
        val reported = DepotValue.resolve(0L, holdings)
        assertEquals(DepotValueSource.PositionSum, reported.source)
        assertEquals(100_000L, reported.cents)
        assertNull(reported.differenceCents)

        val matching = DepotValue.resolve(100_000L, holdings)
        assertEquals(DepotValueSource.Reported, matching.source)
        assertNull(matching.differenceCents)

        val difference = DepotValue.resolve(50_000L, holdings)
        assertEquals(DepotValueSource.Reported, difference.source)
        assertEquals(-50_000L, difference.differenceCents)
    }

    @Test
    fun valueHistoryBreaksAtCoverageChangesAndOnGapsAfterPartialSums() {
        val points = listOf(
            DepotValuePoint("2026-12-01", 100L, 1, 1),
            DepotValuePoint("2026-12-02", 110L, 1, 2),
            // same counts, but other depots behind the sum: break
            DepotValuePoint("2026-12-03", 120L, 1, 2, coverageChanged = true),
            // gap of more than one day after a partial sum: break
            DepotValuePoint("2026-12-06", 130L, 1, 2),
            // a day without any value is unknown, not 0
            DepotValuePoint("2026-12-07", 0L, 0, 2),
            DepotValuePoint("2026-12-08", 140L, 2, 2),
        )
        val segments = DepotValueHistory.segments(points)
        assertEquals(5, segments.size)
        assertEquals(listOf("2026-12-01"), segments[0].points.map { it.date })
        assertEquals(listOf("2026-12-02"), segments[1].points.map { it.date })
        assertEquals(listOf("2026-12-03"), segments[2].points.map { it.date })
        assertEquals(listOf("2026-12-06"), segments[3].points.map { it.date })
        assertEquals(listOf("2026-12-08"), segments[4].points.map { it.date })
        assertEquals("Teilsumme · 0 von 2 Depots", DepotValueHistory.coverageNote(points))
        assertNull(DepotValueHistory.coverageNote(listOf(DepotValuePoint("2026-12-01", 100L, 2, 2))))
        assertEquals(5, DepotValueHistory.valued(points).size)
    }

    @Test
    fun drawnCollapsesEqualValuesButKeepsTheLastDay() {
        val points = listOf(
            DepotValuePoint("2026-12-01", 100L, 1, 1),
            DepotValuePoint("2026-12-02", 100L, 1, 1),
            DepotValuePoint("2026-12-03", 110L, 1, 1),
            DepotValuePoint("2026-12-04", 110L, 1, 1),
        )
        val drawn = DepotValueHistory.drawn(points)
        assertEquals(listOf("2026-12-01", "2026-12-03", "2026-12-04"), drawn.map { it.date })
    }

    @Test
    fun activityTotalsCountFeeAndTaxLinesWithoutDoubleCounting() {
        val txs = listOf(
            SecurityTransaction(id = 1, accountId = 7, bookingDate = "2026-12-01", direction = SecurityDirection.Buy, currency = "EUR", valueCents = 50_000, feesCents = 500, taxesCents = 0),
            SecurityTransaction(id = 2, accountId = 7, bookingDate = "2026-12-02", direction = SecurityDirection.Dividend, currency = "EUR", valueCents = 1_200, feesCents = 0, taxesCents = 100),
            SecurityTransaction(id = 3, accountId = 7, bookingDate = "2026-12-03", direction = SecurityDirection.Fee, currency = "EUR", valueCents = 300, feesCents = 300),
            SecurityTransaction(id = 4, accountId = 7, bookingDate = "2026-12-04", direction = SecurityDirection.Tax, currency = "EUR", valueCents = 0, taxesCents = 250),
            SecurityTransaction(id = 5, accountId = 7, bookingDate = "2026-12-05", direction = SecurityDirection.Buy, currency = "USD", valueCents = 9_999),
        )
        val totals = SecurityActivityTotals.make(txs, "EUR")
        assertEquals(1_200L, totals.distributionsCents)
        assertEquals(1, totals.distributionCount)
        assertEquals(300L + 500L, totals.feesCents)
        assertEquals(250L + 100L, totals.taxesCents)
        assertEquals(800L + 350L, totals.costsCents)
        assertEquals(4, totals.count)
        assertEquals(1, totals.otherCurrencyCount)
        assertEquals(
            "Dividende",
            DepotActivities.noteText(
                SecurityTransaction(bookingText = "ssp_corporate_action_cash Dividende"),
            ),
        )
    }

    @Test
    fun activityFilterAndPeriodFollowTheCoreRules() {
        val txs = listOf(
            SecurityTransaction(id = 1, accountId = 7, bookingDate = "2026-12-01", direction = SecurityDirection.Buy, currency = "EUR", valueCents = 50_000, feesCents = 500),
            SecurityTransaction(id = 2, accountId = 7, bookingDate = "2026-12-02", direction = SecurityDirection.Dividend, currency = "EUR", valueCents = 1_200),
            SecurityTransaction(id = 3, accountId = 8, bookingDate = "2026-12-02", direction = SecurityDirection.Sell, currency = "EUR", valueCents = 10_000),
        )
        val buys = DepotActivities.filtered(txs, 7L, DepotActivityFilter.Buys)
        assertEquals(listOf(1L), buys.map { it.id })
        val costs = DepotActivities.filtered(txs, 7L, DepotActivityFilter.Costs)
        assertEquals(listOf(1L), costs.map { it.id })
        val inPeriod = DepotActivities.filtered(txs, 7L, from = "2026-12-02", to = "2026-12-02")
        assertEquals(listOf(2L), inPeriod.map { it.id })
        assertEquals("Ausschüttung", DepotActivities.kindTitle(txs[1]))
        assertEquals(null, DepotActivities.shownValueCents(
            SecurityTransaction(direction = SecurityDirection.Fee, valueCents = 300),
        ))
    }

    @Test
    fun planFiguresSumExecutionsAgeAndSkippedMonths() {
        val dashboard = InvestmentDashboard(
            months = listOf("2026-10", "2026-11", "2026-12"),
            plans = listOf(
                SavingsPlan(
                    merchant = PlanMerchant(key = "a", name = "Plan A"),
                    monthlyCents = 10_000L,
                    active = true,
                    executions = listOf(
                        PlanExecution("2026-10", 10_000L),
                        PlanExecution("2026-11", 0L),
                        PlanExecution("2026-12", 10_000L),
                    ),
                ),
                SavingsPlan(
                    merchant = PlanMerchant(key = "b", name = "Plan B"),
                    monthlyCents = 5_000L,
                    active = false,
                    executions = listOf(PlanExecution("2026-12", 5_000L)),
                ),
            ),
            totalMonthlyCents = 10_000L,
        )
        val f = DepotPlanFigures.of(dashboard)
        assertEquals(25_000L, f.investedCents)
        assertEquals(3, f.months)
        assertEquals(2, f.executedMonths)
        assertEquals(1, f.pausedMonths)
        assertEquals(1, f.activePlans)
        assertEquals(10_000L, f.monthlyCents)
        assertEquals(8_333L, f.averageCents)
        assertTrue(depotMoney(10_000L).startsWith("100,00"))
        assertTrue(depotSignedMoney(123_456L).startsWith("+1.234,56"))
        assertTrue(depotSignedMoney(-123_456L).startsWith("-1.234,56"))
    }

    @Test
    fun planWindowFollowsEarliestActivityAndCapsAt120Months() {
        val now = YearMonth.of(2026, 12)
        val recent = listOf(SecurityTransaction(bookingDate = "2026-10-01"))
        assertEquals(3 to 0, depotPlanWindow(recent, now))
        val noActivity = emptyList<SecurityTransaction>()
        assertEquals(1 to 0, depotPlanWindow(noActivity, now))
        val old = listOf(SecurityTransaction(bookingDate = "2000-01-01"))
        assertEquals(120 to 0, depotPlanWindow(old, now))
    }

    @Test
    fun coverageTextNamesSourcesGapsAndPositions() {
        val d = DepotCoverage(
            accountId = 1,
            name = "Depot",
            firstDate = "2026-11-02",
            lastDate = "2026-12-01",
            spans = listOf(CoverageSpan("2026-11-02", "2026-12-01", 22)),
            gaps = listOf(CoverageGap("2026-11-10", "2026-11-11", 2)),
        )
        assertEquals("22 Tage · 2026-11-02 – 2026-12-01 · 1 Lücken", DepotCoverageText.summary(d))
        assertEquals("Abruf", DepotCoverageText.sourceTitle("fetch"))
        assertEquals("Lücke 2026-11-10 – 2026-11-11 (2 Werktage)", DepotCoverageText.gap(d.gaps.single(), crypto = false))
        assertEquals("22 Tage · 2026-11-02 – 2026-12-01 · im Bestand", DepotCoverageText.position(
            PositionCoverage("p", "P", "EUR", false, true, false, "2026-11-02", "2026-12-01", 22, false),
        ))
    }

    @Test
    fun unrealizedKeepsZeroCostReportedGainOutOfAmountAndBase() {
        val h = holding(value = 5_000L, reportedGain = 5_000L)
        assertEquals(0L, HoldingFigures.gain(h)!!.costCents)
        val f = DepotMetrics.unrealized(listOf(h))!!
        assertEquals(0L, f.amountCents)
        assertEquals(0L, f.baseCents)
        assertEquals(1, f.covered)
    }

    @Test
    fun unrealizedIgnoresGainsWithoutAPositiveCostBasis() {
        val h = holding(value = 0L, reportedGain = 5_000L)
        assertEquals(-5_000L, HoldingFigures.gain(h)!!.costCents)
        val f = DepotMetrics.unrealized(listOf(h))!!
        assertEquals(0L, f.amountCents)
        assertEquals(0L, f.baseCents)
        assertEquals(1, f.covered)
    }

    @Test
    fun activityTotalsTreatBlankCurrencyAsTheAccountsCurrencyAndAbsoluteFeeTaxValues() {
        val fee = SecurityTransaction(
            bookingDate = "2026-12-01",
            currency = "",
            direction = SecurityDirection.Fee,
            valueCents = -250L,
        )
        val tax = SecurityTransaction(
            bookingDate = "2026-12-02",
            direction = SecurityDirection.Tax,
            valueCents = -120L,
        )
        val r = SecurityActivityTotals.make(listOf(fee, tax), "EUR")
        assertEquals(2, r.count)
        assertEquals(0, r.otherCurrencyCount)
        assertEquals(250L, r.feesCents)
        assertEquals(120L, r.taxesCents)
        assertEquals(depotMoney(1_000L, "USD"), depotMoney(1_000L, " usd "))
    }
}
