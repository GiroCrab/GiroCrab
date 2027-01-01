package de.girocrab.app.ui.screens

import de.girocrab.app.model.DirectDebitMandate
import de.girocrab.app.model.MandateScheme
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Regression coverage for #4080: submitted and unclear mandates are not preselected. */
class DirectDebitPreselectionTest {

    private val today = LocalDate.parse("2026-12-27")

    @Test
    fun lastCollectedTodayOrLaterIsNotPreselectedAndNamesTheReason() {
        val mandates = listOf(
            mandate("11", lastCollected = today),
            mandate("12", lastCollected = today.plusDays(5)),
            mandate("13", lastCollected = today.minusDays(1)),
        )

        val lines = collectionLines(mandates, "1", today)

        assertEquals(listOf(11L, 12L, 13L), lines.map { it.mandateId })
        assertFalse("due today is already submitted", lines[0].included)
        assertFalse("due in the future is already submitted", lines[1].included)
        assertTrue("a past due date is collected again by default", lines[2].included)
        assertEquals("bereits eingereicht, fällig am ${dateFmt.format(today)}", lines[0].holdReason)
        assertEquals("bereits eingereicht, fällig am ${dateFmt.format(today.plusDays(5))}", lines[1].holdReason)
        assertNull(lines[2].holdReason)
        assertEquals(listOf(13L), collectionItems(lines).map { it.mandateId })
    }

    @Test
    fun unclearDueIsNotPreselectedAndNamesTheBankCheckReason() {
        val due = today.plusDays(3)
        val lines = collectionLines(
            listOf(
                mandate("21", lastCollected = today.minusDays(30), unclearDue = due),
                mandate("22", lastCollected = today.plusDays(2), unclearDue = due),
            ),
            "1",
            today,
        )

        assertFalse(lines[0].included)
        assertFalse(lines[1].included)
        val expected = "Status unklar, bitte bei der Bank prüfen (fällig am ${dateFmt.format(due)})"
        assertEquals(expected, lines[0].holdReason)
        assertEquals("unclear overrides the pending-collection reason", expected, lines[1].holdReason)
        assertTrue("no unclear mandate enters the files automatically", collectionItems(lines).isEmpty())
    }

    @Test
    fun aHeldMandateCanStillBeCheckedByHand() {
        val held = collectionLines(
            listOf(mandate("31", lastCollected = today.plusDays(4))),
            "1",
            today,
        ).single()
        assertFalse(held.included)

        val rechecked = held.copy(included = true)
        val items = collectionItems(listOf(rechecked))
        assertEquals(listOf(31L), items.map { it.mandateId })
        assertEquals("a manual tick keeps the warning visible", held.holdReason, rechecked.holdReason)
    }

    @Test
    fun nonCollectableMandatesStayExcluded() {
        val lines = collectionLines(
            listOf(
                mandate("41", active = false),
                mandate("42", oneOff = true, lastCollected = today.minusDays(1)),
                mandate("43", accountId = "2"),
                mandate("44"),
            ),
            "1",
            today,
        )
        assertEquals(listOf(44L), lines.map { it.mandateId })
        assertTrue(lines.single().included)
        assertNull(lines.single().holdReason)
    }

    @Test
    fun storedLineNewlyGainingAHoldIsUntickedWhileOtherEditsStay() {
        val hold = "Status unklar, bitte bei der Bank prüfen (fällig am ${dateFmt.format(today.plusDays(3))})"
        val source = collectionLines(listOf(mandate("51", unclearDue = today.plusDays(3))), "1", today)
        val storedEdited = collectionLines(listOf(mandate("51")), "1", today).single().copy(
            included = true,
            amountText = "9,99",
            cents = 999,
            purpose = "Eigener Zweck",
        )
        val merged = mergeStoredCollectionLines(listOf(storedEdited), source).single()
        assertFalse("a newly held line must not be resubmitted without a deliberate re-check", merged.included)
        assertEquals(hold, merged.holdReason)
        assertEquals("9,99", merged.amountText)
        assertEquals("Eigener Zweck", merged.purpose)

        val deliberateRecheck = storedEdited.copy(holdReason = hold)
        val kept = mergeStoredCollectionLines(listOf(deliberateRecheck), source).single()
        assertTrue("a deliberate re-check after the hold appeared stays selected", kept.included)
        assertEquals(hold, kept.holdReason)
        assertEquals("9,99", kept.amountText)
        assertEquals("the edited amount reaches the core", 999L, collectionItems(listOf(kept)).single().amountCents)

        assertTrue("an uncertain account shows no stored lines",
            mergeStoredCollectionLines(listOf(storedEdited), source, uncertain = true).isEmpty())
    }

    @Test
    fun storedLineWhoseHoldReasonChangesIsUntickedAndKeepsItsEdits() {
        val submitted = "bereits eingereicht, fällig am ${dateFmt.format(today.plusDays(2))}"
        val unclear = "Status unklar, bitte bei der Bank prüfen (fällig am ${dateFmt.format(today.plusDays(3))})"
        val source = collectionLines(
            listOf(mandate("61", lastCollected = today.plusDays(2), unclearDue = today.plusDays(3))),
            "1",
            today,
        )
        assertEquals(unclear, source.single().holdReason)

        // Stored: the user re-checked a line whose old hold was "already submitted"; the mandate
        // meanwhile became unclear. The old tick must not resend it without a deliberate re-check.
        val storedRechecked = collectionLines(
            listOf(mandate("61", lastCollected = today.plusDays(2))),
            "1",
            today,
        ).single().copy(included = true, holdReason = submitted, amountText = "7,50", cents = 750, purpose = "Eigener Zweck")

        val merged = mergeStoredCollectionLines(listOf(storedRechecked), source).single()
        assertFalse("a changed hold reason needs a deliberate re-check again", merged.included)
        assertEquals(unclear, merged.holdReason)
        assertEquals("7,50", merged.amountText)
        assertEquals("Eigener Zweck", merged.purpose)

        // The deliberate re-check case: the stored line already carries the new reason itself.
        val kept = mergeStoredCollectionLines(listOf(storedRechecked.copy(holdReason = unclear)), source).single()
        assertTrue("a re-check against the current hold stays selected", kept.included)
        assertEquals(unclear, kept.holdReason)
    }

    private fun mandate(
        id: String,
        active: Boolean = true,
        oneOff: Boolean = false,
        lastCollected: LocalDate? = null,
        unclearDue: LocalDate? = null,
        accountId: String = "1",
    ) = DirectDebitMandate(
        id = id,
        accountId = accountId,
        debtorName = "Debtor $id",
        debtorIban = "DE44500105175407324931",
        reference = "M-$id",
        signedDate = today.minusYears(1),
        scheme = MandateScheme.Core,
        oneOff = oneOff,
        defaultAmountCents = 1_250,
        defaultPurpose = "Beitrag",
        note = "",
        active = active,
        lastCollected = lastCollected,
        nextSequence = "FRST",
        unclearDue = unclearDue,
    )
}
