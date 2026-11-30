package de.girocrab.app.ui.screens

import de.girocrab.app.model.ManualLoan
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The demo loan editor must not throw away the status of an unchanged Stand (#2137). */
class LoanEditorTest {
    private val stand = LocalDate.of(2025, 1, 31)
    private val sample = ManualLoan(
        accountId = "a_sample_loan",
        name = "Beispielkredit",
        originalCents = 1_800_000,
        anchorDate = stand,
        anchorBalanceCents = 1_332_000,
        interestRatePpm = 49_900,
        matchExpr = "",
        remainingCents = 1_120_000,
        asOfDate = LocalDate.of(2025, 6, 30),
        paymentCount = 5,
        paidCents = 250_000,
        principalCents = 212_000,
        interestCents = 38_000,
        beforeAnchorCount = 1,
        lastPaymentCents = 50_000,
        lastPaymentDate = LocalDate.of(2025, 6, 30),
        monthsLeft = 23,
    )

    @Test
    fun savingWithoutChangesKeepsTheLoanAsItWas() {
        val saved = editedLoan(sample, sample.name, sample.originalCents, stand, sample.anchorBalanceCents, sample.interestRatePpm)
        assertEquals(sample, saved)
    }

    @Test
    fun renamingKeepsRemainingDebtAndPayments() {
        val saved = editedLoan(sample, "Neuer Name", sample.originalCents, stand, sample.anchorBalanceCents, sample.interestRatePpm)
        assertEquals("Neuer Name", saved.name)
        assertEquals(1_120_000L, saved.remainingCents)
        assertEquals(5, saved.paymentCount)
        assertEquals(23, saved.monthsLeft)
    }

    @Test
    fun aNewStandStartsTheStatusOver() {
        val saved = editedLoan(sample, sample.name, sample.originalCents, stand.plusDays(30), 1_000_000, sample.interestRatePpm)
        assertEquals(sample.accountId, saved.accountId)
        assertEquals(1_000_000L, saved.remainingCents)
        assertEquals(0, saved.paymentCount)
        assertNull(saved.lastPaymentDate)
        assertNull(saved.monthsLeft)
    }
}
