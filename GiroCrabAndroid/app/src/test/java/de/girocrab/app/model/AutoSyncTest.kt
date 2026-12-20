package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AutoSyncTest {
    private val now = 1_700_000_000_000L / 1000 // Unix-Sekunden

    @Test
    fun disabledScheduleNeverRuns() {
        assertEquals(AutoSync.Decision.Off, AutoSync.decide(0, true, null, null, now))
        assertEquals(AutoSync.Decision.Off, AutoSync.decide(AutoSync.never, true, null, null, now))
    }

    @Test
    fun lockedVaultSkipsWithoutChangingAnything() {
        assertEquals(AutoSync.Decision.SkippedLocked, AutoSync.decide(6, false, null, null, now))
    }

    @Test
    fun dueUsesTheNewerOfSyncAndAttempt() {
        assertTrue(AutoSync.isDue(null, null, 6, now))
        assertFalse(AutoSync.isDue(now - 3600, null, 6, now))
        assertFalse(AutoSync.isDue(null, now - 3600, 6, now))
        assertTrue(AutoSync.isDue(now - 6 * 3600, now - 10 * 3600, 6, now))
    }

    @Test
    fun scaBackOffLasts24Hours() {
        val key = AutoSync.scaBlockKey(7)
        assertEquals("autoSync.sca_block.7", key)
        assertFalse(AutoSync.scaBackOffActive(now - 24 * 3600 - 1, now))
        assertTrue(AutoSync.scaBackOffActive(now - 23 * 3600, now))
    }
}
