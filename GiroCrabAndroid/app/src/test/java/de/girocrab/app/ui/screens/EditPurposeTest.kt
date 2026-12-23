package de.girocrab.app.ui.screens

import org.junit.Assert.assertEquals
import org.junit.Test

/** #2777: multiline purpose editing keeps existing text at the character limit. */
class EditPurposeTest {
    @Test
    fun returnAtCharacterLimitKeepsExistingText() {
        val tail = "D".repeat(133) + "Z"
        val current = "A\nB\nC\n$tail"
        assertEquals(140, current.length)

        // A Return at the start of line 4 becomes a space when the fifth line is folded into it.
        val typed = "A\nB\nC\n\n$tail"
        assertEquals(current, editPurpose(current, typed))
    }

    @Test
    fun returnAtLineLimitAddsSpaceWhenThereIsRoom() {
        val tail = "D".repeat(132) + "Z"
        val current = "A\nB\nC\n$tail"
        assertEquals(139, current.length)

        val typed = "A\nB\nC\n\n$tail"
        val expected = "A\nB\nC\n $tail"
        assertEquals(140, expected.length)
        assertEquals(expected, editPurpose(current, typed))
    }

    @Test
    fun normalEditUnderLimitsIsKept() {
        val current = "Miete"
        assertEquals("Miete\nDezember", editPurpose(current, "Miete\nDezember"))
    }

    @Test
    fun overflowLinesJoinWithSpacesIncludingEmptyLines() {
        val typed = "A\nB\nC\n\nD"
        assertEquals("A\nB\nC\n D", editPurpose("", typed))
    }
}
