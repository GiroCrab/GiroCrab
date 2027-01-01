package de.girocrab.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

/** Synthetic keys only — no real vault material. */
class RecoveryKeyDialogTest {
    @Test
    fun displaysTheFullKeyWithoutMasking() {
        val key = "Q29tcGxldGVseVN5bnRoZXRpY0tleUZvclVuaXRUZXN0czEyMzQ1Njc4OTAxMjM0NTY3ODk="
        assertEquals(key, recoveryKeyDisplayText(key))
        assertFalse(recoveryKeyDisplayText(key).contains("•••"))
    }

    @Test
    fun doesNotTruncateLongBase64Keys() {
        val key = "A".repeat(256) + "=="
        val shown = recoveryKeyDisplayText(key)
        assertEquals(258, shown.length)
        assertEquals(key, shown)
    }
}
