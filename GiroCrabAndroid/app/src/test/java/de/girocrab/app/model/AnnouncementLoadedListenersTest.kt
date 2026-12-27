package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Several Activity-scoped centers can register before the shared persisted feed finishes loading. */
class AnnouncementLoadedListenersTest {
    @Test
    fun everyRegisteredCenterIsNotifiedOnceWhenTheLoadCompletes() {
        val listeners = AnnouncementLoadedListeners()
        val notified = mutableListOf<String>()
        assertFalse(listeners.onLoaded { notified += "first" })
        assertFalse(listeners.onLoaded { notified += "second" })
        assertFalse(listeners.onLoaded { notified += "third" })

        val ready = listeners.onLoadedComplete()
        assertEquals(3, ready.size)
        ready.forEach { it.invoke() }
        assertEquals(listOf("first", "second", "third"), notified)

        // The load is done: the caller runs a late action itself, and draining again is a no-op.
        assertTrue(listeners.onLoaded { notified += "late" })
        assertTrue(listeners.onLoadedComplete().isEmpty())
        assertEquals(listOf("first", "second", "third"), notified)
    }
}
