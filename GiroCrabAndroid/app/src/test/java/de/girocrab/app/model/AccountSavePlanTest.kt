package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** #3670 review: der Konto-Editor darf nur tatsächlich bearbeitete Felder schreiben. */
class AccountSavePlanTest {

    private fun account(
        holder: String = "",
        note: String = "",
        colorHex: Long = 0xFF607D8B,
        openingBalanceCents: Long? = null,
        balanceDerived: Boolean = false,
    ) = Account(
        id = "42", groupId = "1", bankName = "Bank", name = "Giro",
        iban = "DE00", kind = AccountKind.Giro, balanceCents = 0,
        holder = holder, includeInTotal = true, note = note,
        colorHex = colorHex, balanceDerived = balanceDerived,
        openingBalanceCents = openingBalanceCents, openingBalanceDate = "2026-01-01",
    )

    private fun draft(
        owner: String = "",
        note: String = "",
        colorHex: Long? = 0xFF607D8B,
        openingCents: Long? = null,
        editedFields: Set<AccountEditField>,
    ) = AccountEditDraft(
        name = "Giro", owner = owner, iban = "DE00", includeInTotal = true,
        note = note, colorHex = colorHex, archived = false, kind = AccountKind.Giro,
        openingCents = openingCents, editedFields = editedFields,
    )

    @Test
    fun untouchedDraftDoesNotClearHolderLoadedByBankSync() {
        // Sheet öffnete mit leerem Inhaber; Bank-Sync füllt ihn, während nur die Notiz geändert wird.
        val current = account(holder = "Bank AG", note = "alt")
        val plan = accountSavePlan(current, draft(note = "neu", editedFields = setOf(AccountEditField.Note)))

        assertNull(plan.basic.owner)
        assertEquals("neu", plan.more.note)
        assertNull(plan.basic.name)
        assertNull(plan.basic.iban)
        assertNull(plan.basic.includeInTotal)
        assertNull(plan.more.colorHex)
        assertFalse(plan.more.resetColor)
        assertNull(plan.more.archived)
        assertNull(plan.more.kind)
        assertFalse(plan.openingChanged)
    }

    @Test
    fun explicitlyClearedOwnerIsStillWritten() {
        val current = account(holder = "Bank AG")
        val plan = accountSavePlan(current, draft(owner = "", editedFields = setOf(AccountEditField.Owner)))

        assertEquals("", plan.basic.owner)
    }

    @Test
    fun uneditedColorAndOpeningBalanceAreNotReset() {
        val current = account(
            colorHex = 0xFF2563EB, openingBalanceCents = 10_00,
            balanceDerived = true,
        )
        // Im Entwurf steht die Standardfarbe (null) und ein anderes Startsaldo, ohne dass der
        // Nutzer diese Felder berührt hat.
        val plan = accountSavePlan(
            current,
            draft(colorHex = null, openingCents = 25_00, editedFields = setOf(AccountEditField.Note)),
        )

        assertNull(plan.more.colorHex)
        assertFalse(plan.more.resetColor)
        assertFalse(plan.openingChanged)

        val openingPlan = accountSavePlan(
            current,
            draft(openingCents = 25_00, editedFields = setOf(AccountEditField.OpeningBalance)),
        )
        assertTrue(openingPlan.openingChanged)
    }

    @Test
    fun partialWriteRecoveryKeepsPendingEditedFieldButSkipsAlreadyAppliedOne() {
        // Erster Save: Inhaber "Hans" und Notiz "neu"; der Inhaber wurde vom Kern übernommen,
        // das Notiz-Schreiben scheiterte. Der retry sieht den aktuellen Kernstand.
        val current = account(holder = "Hans", note = "alt")
        val plan = accountSavePlan(
            current,
            draft(
                owner = "Hans", note = "neu",
                editedFields = setOf(AccountEditField.Owner, AccountEditField.Note),
            ),
        )

        assertNull(plan.basic.owner)
        assertEquals("neu", plan.more.note)
    }

    @Test
    fun callersWithoutEditedFieldsKeepWritingAllDifferences() {
        val current = account(holder = "Bank AG", note = "alt")
        val plan = accountSavePlan(current, draft(owner = "", note = "neu", editedFields = AccountEditField.ALL))

        assertEquals("", plan.basic.owner)
        assertEquals("neu", plan.more.note)
    }
}
