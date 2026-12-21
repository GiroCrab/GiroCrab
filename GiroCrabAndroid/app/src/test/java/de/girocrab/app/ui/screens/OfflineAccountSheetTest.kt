package de.girocrab.app.ui.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class OfflineAccountSheetTest {

    @Test
    fun parsesSignedGermanAndDotAmounts() {
        assertEquals(0L, parseSignedAmountCents(""))
        assertEquals(0L, parseSignedAmountCents("0,00"))
        assertEquals(12550L, parseSignedAmountCents("125,50"))
        assertEquals(-5000L, parseSignedAmountCents("-50,00"))
        assertEquals(123456L, parseSignedAmountCents("1.234,56 €"))
        assertEquals(-99L, parseSignedAmountCents("-0.99"))
    }

    @Test
    fun rejectsNonNumericAmounts() {
        assertNull(parseSignedAmountCents("abc"))
        assertNull(parseSignedAmountCents("12,34,56"))
    }
}
