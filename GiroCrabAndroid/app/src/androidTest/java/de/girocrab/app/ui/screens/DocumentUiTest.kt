package de.girocrab.app.ui.screens

import androidx.compose.foundation.layout.Column
import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertHasNoClickAction
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertTextEquals
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.runtime.mutableStateOf
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.Booking
import de.girocrab.app.model.BankConnection
import de.girocrab.app.model.DocumentFilter
import de.girocrab.app.model.DocumentInfo
import de.girocrab.app.model.VaultSnapshot
import de.girocrab.app.model.VaultState
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * 4.1a: Die Dokumentansicht filtert den Scope (Alle/Belege/Postbox) und „Ungelesen“ lokal, reicht
 * Suche und Filter an den Kern, markiert gelesen/ungelesen und zeigt das Ungelesen-Abzeichen am
 * Einstieg in „Mehr“.
 */
@RunWith(AndroidJUnit4::class)
class DocumentUiTest {

    @get:Rule
    val compose = createComposeRule()

    private fun doc(
        id: Long,
        title: String,
        bank: Boolean = false,
        seen: Boolean = false,
        linkUrl: String = "",
        bookingId: Long? = null,
    ) = DocumentInfo(
        id = id,
        bookingId = bookingId,
        title = title,
        docType = if (bank) "kontoauszug" else "beleg",
        mimeType = if (linkUrl.isBlank()) "application/pdf" else "",
        fileName = if (linkUrl.isBlank()) "$title.pdf" else "",
        sizeBytes = if (linkUrl.isBlank()) 128L else 0L,
        sourceUrl = if (bank) "fints:123" else "",
        linkUrl = linkUrl,
        docDate = "2026-12-18",
        accountName = "Girokonto",
        bookingLabel = if (bank) "" else "REWE · −2,00 EUR",
        seen = seen,
    )

    @Test
    fun scopesFiltersReadStatusAndPreviewGuardsWork() {
        val marks = mutableListOf<Pair<List<Long>, Boolean>>()
        val opened = mutableListOf<DocumentInfo>()
        val filters = mutableListOf<DocumentFilter>()
        val state = AppUiState(
            vaultState = VaultState.Own,
            documents = listOf(
                doc(1L, "Kassenbeleg", seen = false),
                doc(2L, "Kontoauszug", bank = true, seen = true),
                doc(-5L, "Link-Beleg", seen = true, linkUrl = "https://example.invalid/a"),
            ),
            unseenDocuments = 1,
        )
        compose.setContent {
            MaterialTheme {
                DocumentsScreen(
                    state = state,
                    onLoad = { filters += it },
                    onMarkSeen = { ids, seen -> marks += ids to seen },
                    onMarkAllSeen = {},
                    onOpen = { opened += it },
                )
            }
        }

        compose.onNodeWithText("Kassenbeleg").assertExists()
        compose.onNodeWithText("Kontoauszug").assertExists()
        compose.onNodeWithText("Link-Beleg").assertExists()

        // Scope „Belege“: eigene Belege und Link-Belege, keine Bankdokumente.
        compose.onNodeWithTag("document-scope-Receipts").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Kassenbeleg").assertExists()
        compose.onNodeWithText("Link-Beleg").assertExists()
        compose.onNodeWithText("Kontoauszug").assertDoesNotExist()

        // Scope „Postbox“: nur Bankdokumente.
        compose.onNodeWithTag("document-scope-Postbox").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Kontoauszug").assertExists()
        compose.onNodeWithText("Kassenbeleg").assertDoesNotExist()
        compose.onNodeWithText("Link-Beleg").assertDoesNotExist()

        // Scope „Alle“ + „Ungelesen“: nur das ungelesene Dokument.
        compose.onNodeWithTag("document-scope-All").performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("document-unseen").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Kassenbeleg").assertExists()
        compose.onNodeWithText("Kontoauszug").assertDoesNotExist()
        compose.onNodeWithText("Link-Beleg").assertDoesNotExist()

        // „Ohne Buchung“ geht als Filter an den Kern.
        filters.clear()
        compose.onNodeWithTag("document-unlinked").performClick()
        compose.waitForIdle()
        assertEquals(true, filters.lastOrNull()?.unlinkedOnly)

        // Gelesen/Ungelesen schreibt über den Kern; der Link-Beleg hat keine Aktion.
        compose.onNodeWithTag("document-unseen").performClick()
        compose.waitForIdle()
        compose.onAllNodesWithText("Als gelesen").assertCountEquals(1)
        compose.onAllNodesWithText("Als ungelesen").assertCountEquals(1)
        compose.onNodeWithText("Als gelesen").performClick()
        compose.onNodeWithText("Als ungelesen").performClick()
        assertEquals(listOf(listOf(1L) to true, listOf(2L) to false), marks)

        // Der Link-Beleg mit negativer Id/ohne Bytes hat keine Klick-Aktion und wird nicht geöffnet.
        compose.onNodeWithText("Link-Beleg").assertHasNoClickAction()
        assertEquals("der Link-Beleg bleibt zu", 0, opened.size)
    }

    @Test
    fun searchCallsTheCoreWithTheTypedText() {
        val filters = mutableListOf<DocumentFilter>()
        val state = AppUiState(
            vaultState = VaultState.Own,
            documents = listOf(doc(1L, "Kassenbeleg")),
            unseenDocuments = 1,
        )
        compose.setContent {
            MaterialTheme {
                DocumentsScreen(
                    state = state,
                    onLoad = { filters += it },
                    onMarkSeen = { _, _ -> },
                    onMarkAllSeen = {},
                    onOpen = {},
                )
            }
        }
        compose.waitForIdle()
        filters.clear()

        compose.onNodeWithTag("document-search").performTextInput("Kasse")
        compose.waitForIdle()

        assertEquals("Kasse", filters.lastOrNull()?.search)
    }

    @Test
    fun multiSelectionAssignsAccountLinksBookingUnlinksDeletesWithDialogAndStartsImport() {
        val imported = mutableListOf<Unit>()
        val deleted = mutableListOf<List<Long>>()
        val linked = mutableListOf<Pair<List<Long>, Long>>()
        val unlinked = mutableListOf<List<Long>>()
        val assigned = mutableListOf<Pair<List<Long>, Long?>>()
        val account = Account(
            id = "7",
            groupId = "g1",
            bankName = "Testbank",
            name = "Testkonto",
            iban = null,
            kind = AccountKind.Giro,
            balanceCents = 0L,
        )
        val booking = Booking(
            id = "99",
            accountId = "7",
            bookingDate = LocalDate.of(2026, 12, 18),
            amountCents = -500L,
            counterparty = "REWE",
            purpose = "Einkauf",
        )
        val state = AppUiState(
            vaultState = VaultState.Own,
            documents = listOf(
                doc(1L, "Erster Beleg", bookingId = 99L),
                doc(2L, "Zweiter Beleg", bookingId = 99L),
                doc(3L, "Dritter Beleg", seen = true),
            ),
            data = VaultSnapshot(accounts = listOf(account), bookings = listOf(booking)),
            documentAccountIds = listOf(7L),
        )
        compose.setContent {
            MaterialTheme {
                DocumentsScreen(
                    state = state,
                    onLoad = {},
                    onMarkSeen = { _, _ -> },
                    onMarkAllSeen = {},
                    onOpen = {},
                    onImport = { imported += Unit },
                    onLinkDocuments = { ids, bookingId -> linked += ids to bookingId },
                    onUnlinkDocuments = { ids -> unlinked += ids },
                    onSetAccount = { ids, accountId -> assigned += ids to accountId },
                    onDeleteDocuments = { ids -> deleted += ids },
                )
            }
        }
        compose.waitForIdle()

        compose.onNodeWithTag("document-import").performScrollTo().performClick()
        compose.waitForIdle()
        assertEquals("der Import-Einstieg meldet sich", 1, imported.size)

        compose.onNodeWithTag("document-select-1").performScrollTo().performClick()
        compose.onNodeWithTag("document-select-2").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithText("2 ausgewählt").assertExists()

        compose.onNodeWithTag("document-unlink").performScrollTo().performClick()
        compose.waitForIdle()
        assertEquals("Zuordnung aufheben nimmt die Auswahl", listOf(listOf(1L, 2L)), unlinked)

        compose.onNodeWithTag("document-set-account").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("document-account-7").performClick()
        compose.waitForIdle()
        assertEquals(listOf(listOf(1L, 2L) to 7L), assigned)

        compose.onNodeWithTag("document-set-booking").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("document-booking-99").performClick()
        compose.waitForIdle()
        assertEquals(listOf(listOf(1L, 2L) to 99L), linked)

        compose.onNodeWithTag("document-delete").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithText("2 Belege werden unwiderruflich gelöscht.").assertExists()
        assertEquals("vor der Bestätigung wird nichts gelöscht", 0, deleted.size)
        compose.onNodeWithTag("document-delete-confirm").performClick()
        compose.waitForIdle()
        assertEquals(listOf(listOf(1L, 2L)), deleted)
    }

    @Test
    fun exportActionsOfferVisibleAndSelectedDocumentsAndShowProgressAndResult() {
        val exports = mutableListOf<Pair<List<Long>, String?>>()
        val state = mutableStateOf(
            AppUiState(
                vaultState = VaultState.Own,
                documents = listOf(
                    doc(1L, "Erster Beleg"),
                    doc(2L, "Zweiter Beleg"),
                    doc(3L, "Dritter Beleg", seen = true),
                ),
                documentsFilter = DocumentFilter(),
            ),
        )
        compose.setContent {
            MaterialTheme {
                DocumentsScreen(
                    state = state.value,
                    onLoad = {},
                    onMarkSeen = { _, _ -> },
                    onMarkAllSeen = {},
                    onOpen = {},
                    onExport = { ids, subfolder -> exports += ids to subfolder },
                )
            }
        }
        compose.waitForIdle()

        compose.onNodeWithTag("document-export-visible").performScrollTo().performClick()
        compose.waitForIdle()
        assertEquals(listOf(1L, 2L, 3L), exports.last().first)
        assertNull("ohne Kontofilter kein Unterordner", exports.last().second)

        compose.onNodeWithTag("document-select-1").performScrollTo().performClick()
        compose.onNodeWithTag("document-select-2").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("document-export-selected").performScrollTo().performClick()
        compose.waitForIdle()
        assertEquals("die Mehrfachauswahl wird exportiert", listOf(1L, 2L), exports.last().first)

        compose.runOnUiThread {
            state.value = state.value.copy(documentsExporting = true, documentsExportMessage = null)
        }
        compose.waitForIdle()
        compose.onNodeWithText("Belege werden exportiert …").assertExists()

        compose.runOnUiThread {
            state.value = state.value.copy(
                documentsExporting = false,
                documentsExportMessage = "2 Belege exportiert.",
            )
        }
        compose.waitForIdle()
        compose.onNodeWithTag("document-export-message").assertTextEquals("2 Belege exportiert.")
    }

    @Test
    fun theEntryShowsTheUnseenBadge() {        compose.setContent {
            MaterialTheme {
                Column {
                    DocumentsEntryRow(unseen = 3, onClick = {})
                }
            }
        }
        compose.onNodeWithText("Dokumente").assertExists()
        compose.onNodeWithText("Belege & Postbox").assertExists()
        compose.onNodeWithText("3").assertExists()
    }

    @Test
    fun theEntryHasNoBadgeWhenNothingIsUnread() {
        compose.setContent {
            MaterialTheme {
                Column {
                    DocumentsEntryRow(unseen = 0, onClick = {})
                }
            }
        }
        compose.onNodeWithText("Dokumente").assertExists()
        compose.onNodeWithText("0").assertDoesNotExist()
    }

    @Test
    fun privacyModeRedactsDocumentTitlesLabelsAndChoices() {
        val account = Account(
            id = "7",
            groupId = "g1",
            bankName = "Testbank",
            name = "Geheimkonto",
            iban = null,
            kind = AccountKind.Giro,
            balanceCents = 0L,
        )
        val booking = Booking(
            id = "99",
            accountId = "7",
            bookingDate = LocalDate.of(2026, 12, 18),
            amountCents = -500L,
            counterparty = "REWE",
            purpose = "Einkauf",
        )
        val connection = BankConnection(
            id = 3L,
            connector = null,
            connectorLabel = "FinTS",
            displayName = "Geheime Bank",
            loginName = "geheim",
        )
        compose.setContent {
            MaterialTheme {
                DocumentsScreen(
                    state = AppUiState(
                        vaultState = VaultState.Own,
                        privacyMode = true,
                        documents = listOf(doc(1L, "Geheimer Beleg", bookingId = 99L)),
                        data = VaultSnapshot(accounts = listOf(account), bookings = listOf(booking)),
                        bankConnections = listOf(connection),
                        documentAccountIds = listOf(7L),
                    ),
                    onLoad = {},
                    onMarkSeen = { _, _ -> },
                    onMarkAllSeen = {},
                    onOpen = {},
                )
            }
        }
        compose.waitForIdle()
        compose.onNodeWithText("Geheimer Beleg").assertDoesNotExist()
        compose.onNodeWithText("REWE · −2,00 EUR").assertDoesNotExist()
        compose.onNodeWithText("Geheimkonto").assertDoesNotExist()
        compose.onNodeWithText("Girokonto").assertDoesNotExist()
        compose.onNodeWithText("Geheime Bank").assertDoesNotExist()
        compose.onNodeWithText("••••••").assertExists()

        compose.onNodeWithTag("document-select-1").performScrollTo().performClick()
        compose.onNodeWithTag("document-set-booking").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithText("REWE").assertDoesNotExist()
        compose.onNodeWithText("Buchung 1").assertExists()
    }

    @Test
    fun exportActionsRequireTheLoadedResultToMatchTheActiveFilter() {
        val exports = mutableListOf<Pair<List<Long>, String?>>()
        val account = Account(
            id = "7",
            groupId = "g1",
            bankName = "Testbank",
            name = "Testkonto",
            iban = null,
            kind = AccountKind.Giro,
            balanceCents = 0L,
        )
        val state = mutableStateOf(
            AppUiState(
                vaultState = VaultState.Own,
                documents = listOf(doc(1L, "Erster Beleg", bookingId = 99L)),
                documentsFilter = DocumentFilter(),
                data = VaultSnapshot(accounts = listOf(account)),
                documentAccountIds = listOf(7L),
            ),
        )
        compose.setContent {
            MaterialTheme {
                DocumentsScreen(
                    state = state.value,
                    onLoad = {},
                    onMarkSeen = { _, _ -> },
                    onMarkAllSeen = {},
                    onOpen = {},
                    onExport = { ids, subfolder -> exports += ids to subfolder },
                )
            }
        }
        compose.waitForIdle()
        compose.onNodeWithTag("document-export-visible").assertIsEnabled()

        // Konto B wählen, während der Load noch aussteht / fehlgeschlagen ist:
        // keine Exportaktion darf A's Dokumente in B's Ordner schreiben.
        compose.onNodeWithText("Alle Konten").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Testkonto").performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("document-export-visible").assertIsNotEnabled()
        compose.onNodeWithTag("document-select-1").performScrollTo().performClick()
        compose.waitForIdle()
        compose.onNodeWithTag("document-export-selected").assertIsNotEnabled()

        compose.runOnUiThread {
            state.value = state.value.copy(documentsFilter = DocumentFilter(accountId = 7L))
        }
        compose.waitForIdle()
        compose.onNodeWithTag("document-export-visible").assertIsEnabled()
        compose.onNodeWithTag("document-export-visible").performScrollTo().performClick()
        compose.waitForIdle()
        assertEquals(listOf(1L), exports.last().first)
        assertEquals("Testkonto", exports.last().second)
    }
}
