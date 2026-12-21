package de.girocrab.app.ui.screens

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** #3634: die Ziehgeste startet nur den normalen Abruf und nie einen zweiten. */
@RunWith(AndroidJUnit4::class)
class PullToRefreshGateTest {

    @Test
    fun allowsRefreshWithConnection() {
        assertTrue(pullToRefreshAllowed(demoActive = false, hasConnections = true, syncBusy = false, saving = false))
    }

    @Test
    fun blocksSecondRefreshWhileBusy() {
        assertFalse(pullToRefreshAllowed(demoActive = false, hasConnections = true, syncBusy = true, saving = false))
        assertFalse(pullToRefreshAllowed(demoActive = false, hasConnections = true, syncBusy = false, saving = true))
    }

    @Test
    fun blocksDemoAndMissingConnection() {
        assertFalse(pullToRefreshAllowed(demoActive = true, hasConnections = true, syncBusy = false, saving = false))
        assertFalse(pullToRefreshAllowed(demoActive = false, hasConnections = false, syncBusy = false, saving = false))
    }
}
