package de.girocrab.app.ui.screens

import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.ConnectorKind
import de.girocrab.app.security.CoreFileImportResult
import de.girocrab.app.security.CoreFileImportSample
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FileImportHelperTest {

    private fun account(
        id: String,
        bank: String = "Sparkasse",
        name: String = "Girokonto",
        archived: Boolean = false,
        connector: ConnectorKind? = ConnectorKind.FinTS,
    ) = Account(
        id = id,
        groupId = "g1",
        bankName = bank,
        name = name,
        iban = null,
        kind = AccountKind.Giro,
        balanceCents = 0L,
        connector = connector,
        archived = archived,
    )

    @Test
    fun eligibleAccountsIncludeOnlineAndOfflineAndExcludeArchivedAndNonNumeric() {
        val accounts = listOf(
            account("1", name = "Online Giro", connector = ConnectorKind.FinTS),
            account("2", bank = "", name = "Bargeld", connector = null),
            account("3", name = "Alt", archived = true),
            account("a_demo", name = "Demo"),
        )
        val eligible = eligibleImportAccounts(accounts)
        assertEquals(listOf("1", "2"), eligible.map { it.id })
    }

    @Test
    fun resolveInitialTargetUsesSuggestedWhenActiveOtherwiseNull() {
        val accounts = listOf(
            account("10", name = "Giro"),
            account("20", name = "Archiviert", archived = true),
        )
        assertEquals(10L, resolveInitialImportTarget(10L, accounts))
        assertNull(resolveInitialImportTarget(20L, accounts))
        assertNull(resolveInitialImportTarget(99L, accounts))
        assertNull(resolveInitialImportTarget(null, accounts))
    }

    @Test
    fun targetLabelFormatsAccountAndMasksInPrivacyMode() {
        val accounts = listOf(
            account("10", bank = "DKB", name = "Girokonto"),
            account("11", bank = "Bargeld", name = "Bargeld"),
        )
        assertEquals("DKB · Girokonto", importTargetLabel(10L, accounts, "Export", privacyMode = false))
        assertEquals("Bargeld", importTargetLabel(11L, accounts, "Export", privacyMode = false))
        assertEquals("••••", importTargetLabel(10L, accounts, "Export", privacyMode = true))
        assertEquals("Neues Archivkonto anlegen (Export)", importTargetLabel(null, accounts, "Export", privacyMode = false))
        assertEquals("Neues Archivkonto anlegen", importTargetLabel(null, accounts, "Export", privacyMode = true))
    }

    @Test
    fun sampleTitlePrefersMerchantThenCounterpartyThenPurposeAndMasksInPrivacyMode() {
        val withMerchant = CoreFileImportSample("2025-01-10", -1299, "EUR", "REWE SAGT DANKE", "Kartenzahlung", "REWE")
        val withCounterparty = CoreFileImportSample("2025-01-10", -1299, "EUR", "Bäckerei Müller", "Brötchen", "")
        val withPurpose = CoreFileImportSample("2025-01-10", -500, "EUR", "", "Gebühr", "")
        val empty = CoreFileImportSample("2025-01-10", -100, "EUR", "", "", "")

        assertEquals("REWE", formatImportSampleTitle(withMerchant, privacyMode = false))
        assertEquals("Bäckerei Müller", formatImportSampleTitle(withCounterparty, privacyMode = false))
        assertEquals("Gebühr", formatImportSampleTitle(withPurpose, privacyMode = false))
        assertEquals("Ohne Beschreibung", formatImportSampleTitle(empty, privacyMode = false))

        assertEquals("••••", formatImportSampleTitle(withMerchant, privacyMode = true))
        assertEquals("••••", formatImportSampleTitle(withPurpose, privacyMode = true))
    }

    @Test
    fun dateRangeFormattingHandlesRangesSingleDayAndMissing() {
        assertEquals("2024-01-01 – 2024-12-31", formatImportDateRange("2024-01-01", "2024-12-31"))
        assertEquals("2024-06-15", formatImportDateRange("2024-06-15", "2024-06-15"))
        assertEquals("2024-06-15", formatImportDateRange("2024-06-15", null))
        assertNull(formatImportDateRange(null, null))
    }

    @Test
    fun resultNoticeSummarizesImportedDuplicatesEnrichedAndNewAccount() {
        val simple = CoreFileImportResult(
            accountId = 1L, accountCreated = false, totalRows = 1, imported = 1,
            duplicates = 0, enriched = 0, notesImported = 0, categoriesCreated = 0, balanceCents = 0L,
        )
        assertEquals("1 Buchung importiert.", formatFileImportNotice(simple))

        val withDupes = simple.copy(totalRows = 15, imported = 12, duplicates = 3, enriched = 0)
        assertEquals("12 Buchungen importiert, 3 Duplikate übersprungen.", formatFileImportNotice(withDupes))

        val withEnrichedAndNew = simple.copy(accountCreated = true, totalRows = 10, imported = 8, duplicates = 2, enriched = 1)
        assertEquals(
            "8 Buchungen importiert, 2 Duplikate (1 ergänzt), neues Archivkonto angelegt.",
            formatFileImportNotice(withEnrichedAndNew),
        )
    }

    @Test
    fun errorTextHidesCoreMessageInPrivacyMode() {
        val core = "Datei enthält Buchungen mehrerer Konten (Girokonto, Reise). Bitte Zielkonto wählen."
        assertEquals(core, formatImportError(core, privacyMode = false))
        val masked = formatImportError(core, privacyMode = true)
        assertFalse(masked.contains("Girokonto"))
        assertFalse(masked.contains("Reise"))
        assertTrue(masked.isNotBlank())
    }

    @Test
    fun fileSizeGuardRejectsEmptyAndOversizedFiles() {
        assertNotNull(validateFileImportSize(0L))
        assertNotNull(validateFileImportSize(-1L))
        assertNull(validateFileImportSize(1L))
        assertNull(validateFileImportSize(MAX_FILE_IMPORT_BYTES))
        assertNotNull(validateFileImportSize(MAX_FILE_IMPORT_BYTES + 1L))
    }
}
