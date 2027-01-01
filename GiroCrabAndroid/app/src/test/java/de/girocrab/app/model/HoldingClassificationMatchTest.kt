package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** 4.7: the classification row for a holding must be an unambiguous identity match. */
class HoldingClassificationMatchTest {

    private fun row(
        isin: String = "",
        wkn: String = "",
        name: String = "Aktie",
        key: String = "sec-1",
    ) = HoldingClassificationRow(
        holdingIsin = isin,
        holdingWkn = wkn,
        holdingName = name,
        securityKey = key,
        assetClass = "Equity",
        assetClassSource = "core",
        instrument = "",
        instrumentSource = "",
    )

    private fun holding(
        name: String = "Aktie",
        isin: String = "",
        wkn: String = "",
    ) = Holding(
        id = "h1",
        accountId = "a1",
        name = name,
        isin = isin,
        quantity = 1.0,
        priceCents = 100,
        costBasisCents = 100,
        wkn = wkn,
    )

    @Test
    fun `unique isin match wins`() {
        val rows = listOf(row(isin = "DE1"), row(wkn = "W1", name = "Other"))
        assertEquals("sec-1", matchHoldingClassification(rows, holding(isin = "DE1"))?.securityKey)
    }

    @Test
    fun `two rows with the same isin are ambiguous`() {
        val rows = listOf(row(isin = "DE1", key = "a"), row(isin = "DE1", key = "b"))
        assertNull(matchHoldingClassification(rows, holding(isin = "DE1")))
    }

    @Test
    fun `wkn match used when isin does not match`() {
        val rows = listOf(row(wkn = "W1", name = "Other"))
        assertEquals("sec-1", matchHoldingClassification(rows, holding(isin = "DE9", wkn = "W1"))?.securityKey)
    }

    @Test
    fun `wkn match with conflicting isin is rejected`() {
        val rows = listOf(row(wkn = "W1", isin = "DE2"))
        assertNull(matchHoldingClassification(rows, holding(isin = "DE1", wkn = "W1")))
    }

    @Test
    fun `no identifier fallback to a unique same-name row without identifiers`() {
        val rows = listOf(row(name = "Aktie"))
        assertEquals("sec-1", matchHoldingClassification(rows, holding(name = "Aktie"))?.securityKey)
    }

    @Test
    fun `two same-name rows are not matched by name`() {
        val rows = listOf(row(name = "Aktie", key = "a"), row(name = "Aktie", key = "b"))
        assertNull(matchHoldingClassification(rows, holding(name = "Aktie")))
    }

    @Test
    fun `no-identifier holding does not take a same-name row with identifiers`() {
        val rows = listOf(row(name = "Aktie", isin = "DE1", wkn = "W1"))
        assertNull(matchHoldingClassification(rows, holding(name = "Aktie")))
    }

    @Test
    fun `unmatched identifiers do not fall back to the name`() {
        val rows = listOf(row(name = "Aktie", isin = "DE2", wkn = "W9"))
        assertNull(matchHoldingClassification(rows, holding(name = "Aktie", isin = "DE1", wkn = "W1")))
    }

    @Test
    fun `no rows means no classification`() {
        assertNull(matchHoldingClassification(emptyList(), holding(isin = "DE1")))
    }
}
