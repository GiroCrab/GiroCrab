package de.girocrab.app

import de.girocrab.app.ui.screens.BankAccess
import de.girocrab.app.ui.screens.directoryRowWays
import de.girocrab.app.ui.screens.pickerAdmits
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.girocrab_core.BankAccessMode
import uniffi.girocrab_core.ConnectorKind as CoreConnectorKind
import uniffi.girocrab_core.searchBanks

/**
 * Die Kern-Suche im Bank-Anlegen-Dialog: das FinTS-Verzeichnis muss jede Bank einzeln
 * finden — auch die Sparkasse am Ort, die in der App-Liste der populären Banken fehlt
 * (#1428-Review, „Hamburger Sparkasse“). Dazu die Aufnahme-Regel des Dialogs: ein
 * eigener Treffer darf nur erscheinen, wenn die App ihn auch anlegen kann. Der Test
 * läuft gegen den echten Kern.
 */
class BankDirectorySearchTest {

    @Test
    fun theDirectoryFindsTheHamburgerSparkasseByItsName() {
        val rows = searchBanks("Hamburger Sparkasse", emptyList(), 8u)
        assertTrue(
            "„Hamburger Sparkasse“ muss mit BLZ 20050550 und FinTS-Weg gefunden werden, war $rows",
            rows.any { it.blz == "20050550" && it.mode == BankAccessMode.FIN_TS },
        )
    }

    @Test
    fun theDirectoryFindsByBankCode() {
        val rows = searchBanks("20050550", emptyList(), 8u)
        assertTrue(
            "Die Suche per BLZ muss 20050550 liefern, war $rows",
            rows.any { it.blz == "20050550" },
        )
    }

    @Test
    fun anEmptyQueryYieldsNothing() {
        assertTrue(searchBanks("", emptyList(), 8u).isEmpty())
    }

    @Test
    fun comdirectAppearsAsAnOwnApiRowTheDialogCanDrive() {
        val rows = searchBanks("comdirect", emptyList(), 8u)
        val own = rows.filter { it.mode == BankAccessMode.OWN_API }
        assertTrue(
            "comdirect muss als eigene-Anbindung-Zeile mit dem Kern-Connector auftauchen, war $own",
            own.any { it.connector == CoreConnectorKind.COMDIRECT },
        )
        // Alle eigenen Zeilen müssen vom Dialog aufgenommen werden — der Name-Vergleich aus dem
        // ersten Anlauf verfehlte die SCREAMING_SNAKE-Konstanten und warf sie still weg.
        assertTrue(own.isNotEmpty() && own.all { pickerAdmits(it) })
    }

    @Test
    fun psd2RowsStaySelectableWithoutBankCode() {
        val rows = searchBanks("Revolut", emptyList(), 8u)
        val psd2 = rows.filter { it.mode == BankAccessMode.PSD2 }
        assertTrue("Revolut muss im PSD2-Katalog liegen, war $rows", psd2.isNotEmpty())
        for (row in psd2) {
            assertTrue(pickerAdmits(row))
            assertTrue(
                "Ein PSD2-Treffer braucht ASPSP und Land, war $row",
                row.aspsp.isNotBlank() && row.country.isNotBlank(),
            )
            assertEquals(
                "PSD2-Zeilen haben bewusst keine BLZ — der Dialog darf sie nicht verlangen",
                setOf(BankAccess.Psd2),
                directoryRowWays(row.mode),
            )
        }
    }

    @Test
    fun ownApiConnectorsTheAppCannotDriveAreExcluded() {
        // PayPal ist im Verzeichnis eine eigene Anbindung, die der Anlegen-Dialog (noch) nicht
        // anlegen kann — sie darf nicht als toter Treffer auftauchen.
        val rows = searchBanks("PayPal", emptyList(), 8u)
        val own = rows.filter { it.mode == BankAccessMode.OWN_API && it.connector == CoreConnectorKind.PAY_PAL }
        assertTrue(own.isNotEmpty())
        assertTrue(own.none { pickerAdmits(it) })
        assertFalse(directoryRowWays(BankAccessMode.FIN_TS).contains(BankAccess.Psd2))
    }
}
