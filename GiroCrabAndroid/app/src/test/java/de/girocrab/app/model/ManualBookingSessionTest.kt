package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test

class ManualBookingSessionTest {
    @Test
    fun everySessionGetsItsOwnSaveableKey() {
        val keys = (0..50).map(::manualBookingSessionKey)
        assertEquals(keys.size, keys.toSet().size)
        assertEquals("manual-booking-0", manualBookingSessionKey(0))
        assertEquals("manual-booking-1", manualBookingSessionKey(1))
        assertNotEquals("manual-booking", manualBookingSessionKey(0))
    }

    @Test
    fun counterSurvivesRecreationSoTheNextEditorDoesNotReuseTheOldKey() {
        // rememberSaveable hält den Zähler über Activity-Neuerstellung; der alte Entwurf liegt
        // unter dem Schlüssel der alten Sitzung.
        var rememberedSession = 0
        val firstSessionKey = manualBookingSessionKey(rememberedSession)

        // Recreation: derselbe gespeicherte Zählerstand, neue Editorsitzung öffnet sich.
        rememberedSession = nextManualBookingSession(rememberedSession)
        val nextSessionKey = manualBookingSessionKey(rememberedSession)

        assertNotEquals(firstSessionKey, nextSessionKey)
        assertEquals("manual-booking-1", nextSessionKey)
    }

    @Test
    fun nextSessionNumbersAdvanceMonotonically() {
        var session = 0
        val seen = mutableSetOf(manualBookingSessionKey(session))
        repeat(20) {
            session = nextManualBookingSession(session)
            val key = manualBookingSessionKey(session)
            assertEquals("jede Sitzung muss einen neuen Schlüssel erhalten", true, seen.add(key))
        }
        assertEquals(21, seen.size)
    }
}
