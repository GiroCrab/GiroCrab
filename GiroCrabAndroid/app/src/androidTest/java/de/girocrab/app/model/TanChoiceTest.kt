package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith

/** Der Hinweis unter „TAN-Verfahren" (#2047) sagt, warum die Auswahl gesperrt ist. */
@RunWith(AndroidJUnit4::class)
class TanChoiceTest {

    private fun choice(synced: Boolean, offered: List<TanMethod> = emptyList()) =
        TanChoice(connectionId = 7, displayName = "Testbank", synced = synced, offered = offered, stored = "")

    @Test
    fun beforeTheFirstSyncTheListFollows() {
        assertEquals("Nach dem ersten Abruf wählbar.", choice(synced = false).hint)
    }

    @Test
    fun aSyncedLoginWithoutMethodsWaitsForTheNextSync() {
        assertEquals(
            "Keine wählbaren Verfahren bekannt. Der nächste Abruf aktualisiert die Liste.",
            choice(synced = true).hint,
        )
    }

    @Test
    fun theKeyIsPerLogin() {
        assertEquals("fints.tan_function.7", TanChoice.key(7))
    }
}
