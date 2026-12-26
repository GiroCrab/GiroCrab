package de.girocrab.app.ui.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** #3670 review: der Inline-Fehler im Konto-Editor respektiert den Datenschutzmodus. */
class AccountEditErrorTest {
    @Test
    fun privacyModeHidesCoreMessageWhichMayContainAccountData() {
        val core = "Konto DE89370400440532013000 (Max Mustermann) konnte nicht korrigiert werden."
        assertEquals(core, formatAccountEditError(core, privacyMode = false))
        val masked = formatAccountEditError(core, privacyMode = true)
        assertFalse(masked.contains("DE89370400440532013000"))
        assertFalse(masked.contains("Max Mustermann"))
        assertTrue(masked.isNotBlank())
    }

    @Test
    fun privacyModeMasksAndLocksIbanAndNoteEvenWhenIbanIsEditable() {
        val iban = "DE89370400440532013000"
        val note = "Privater Verwendungszweck"
        assertEquals(iban, accountEditDisplay(iban, privacyMode = false))
        assertEquals(note, accountEditDisplay(note, privacyMode = false))
        assertEquals("••••••", accountEditDisplay(iban, privacyMode = true))
        assertEquals("••••••", accountEditDisplay(note, privacyMode = true))
        assertFalse(accountEditReadOnly(privacyMode = false, editable = true))
        assertTrue(accountEditReadOnly(privacyMode = false, editable = false))
        assertTrue(accountEditReadOnly(privacyMode = true, editable = true))
        assertTrue(accountEditReadOnly(privacyMode = true, editable = false))
    }
}
