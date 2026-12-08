package de.girocrab.app

import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.girocrab_core.BankAccessMode
import uniffi.girocrab_core.searchBanks

/**
 * Die Kern-Suche im Bank-Anlegen-Dialog: das FinTS-Verzeichnis muss jede Bank einzeln
 * finden — auch die Sparkasse am Ort, die in der App-Liste der populären Banken fehlt
 * (#1428-Review, „Hamburger Sparkasse“). Der Test läuft gegen den echten Kern.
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
}
