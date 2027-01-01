package de.girocrab.app.ui.screens

import org.junit.Assert.assertTrue
import org.junit.Test

class AnalyticsBudgetPeriodNoteTest {
    @Test
    fun explainsThatYearlyPaymentsAreNotProrated() {
        val note = budgetPeriodNote()
        assertTrue(note.contains("Jahreszahlungen"))
        assertTrue(note.contains("Monat der Buchung"))
        assertTrue(note.contains("keine anteilige 1/12-Umlegung"))
    }
}
