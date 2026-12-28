package de.girocrab.app.ui.screens

import androidx.compose.foundation.layout.Column
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertHasNoClickAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToKey
import androidx.compose.ui.test.performTextInput
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.BankConnection
import de.girocrab.app.model.Booking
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

    /** LazyColumn composiert nur sichtbare Zeilen; per Schlüssel direkt zur Dokumentzeile scrollen. */
    private fun scrollToDocument(id: Long) {
        compose.onNodeWithTag("documents-list").performScrollToKey(id)
        compose.waitForIdle()
    }

    private fun scrollToControls() {
        compose.onNodeWithTag("documents-list").performScrollToKey("document-controls")
        compose.waitForIdle()
    }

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
        scrollToDocument(-5L)
        compose.onNodeWithText("Link-Beleg").assertExists()

        // Scope „Belege“: eigene Belege und Link-Belege, keine Bankdokumente.
        scrollToControls()
        compose.onNodeWithTag("document-scope-Receipts").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Kassenbeleg").assertExists()
        scrollToDocument(-5L)
        compose.onNodeWithText("Link-Beleg").assertExists()
        compose.onNodeWithText("Kontoauszug").assertDoesNotExist()

        // Scope „Postbox“: nur Bankdokumente.
        scrollToControls()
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
        scrollToDocument(1L)
        compose.onNodeWithText("Als gelesen").performClick()
        scrollToDocument(2L)
        compose.onNodeWithText("Als ungelesen").performClick()
        assertEquals(listOf(listOf(1L) to true, listOf(2L) to false), marks)

        // Der Link-Beleg mit negativer Id/ohne Bytes hat keine Klick-Aktion und wird nicht geöffnet.
        scrollToDocument(-5L)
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

        scrollToDocument(1L)
        compose.onNodeWithTag("document-select-1").performClick()
        scrollToDocument(2L)
        compose.onNodeWithTag("document-select-2").performClick()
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

    private class StateHolder(initial: AppUiState) {
        var state by mutableStateOf(initial)
    }

    private fun uiDoc(id: Long, title: String): DocumentInfo =
        doc(id, title).copy(accountName = "", bookingLabel = "")

    private fun account(id: Long, name: String) = Account(
        id = id.toString(),
        groupId = "1",
        bankName = "Bank",
        name = name,
        iban = null,
        kind = AccountKind.Giro,
        balanceCents = 0,
    )

    private fun connection(id: Long, name: String) = BankConnection(
        id = id,
        connector = null,
        connectorLabel = "FinTS",
        displayName = name,
        loginName = "",
    )

    private fun documentState(
        accounts: List<Account>,
        connections: List<BankConnection>,
        documentAccountIds: List<Long> = emptyList(),
        documentConnectionAccountIds: List<Long> = emptyList(),
        documentConnectionAccountIdsFor: Long? = null,
        documentsLoadedGen: Int = 0,
        documentsLoading: Boolean = false,
        documentsError: String? = null,
    ) = AppUiState(
        vaultState = VaultState.Own,
        data = VaultSnapshot(accounts = accounts),
        bankConnections = connections,
        documents = listOf(uiDoc(1L, "Kassenbeleg")),
        unseenDocuments = 1,
        documentAccountIds = documentAccountIds,
        documentConnectionAccountIds = documentConnectionAccountIds,
        documentConnectionAccountIdsFor = documentConnectionAccountIdsFor,
        documentsLoadedGen = documentsLoadedGen,
        documentsLoading = documentsLoading,
        documentsError = documentsError,
    )

    private fun selectFilter(chip: String, option: String) {
        compose.onNodeWithText(chip).performClick()
        compose.onNodeWithText(option).performClick()
        compose.waitForIdle()
    }

    private fun setDocumentsState(holder: StateHolder, transform: AppUiState.() -> AppUiState) {
        compose.runOnUiThread { holder.state = holder.state.transform() }
        compose.waitForIdle()
    }

    private fun renderDocuments(
        holder: StateHolder,
        onLoad: (DocumentFilter) -> Unit,
    ) {
        compose.setContent {
            MaterialTheme {
                DocumentsScreen(
                    state = holder.state,
                    onLoad = onLoad,
                    onMarkSeen = { _, _ -> },
                    onMarkAllSeen = {},
                    onOpen = {},
                )
            }
        }
        compose.waitForIdle()
    }

    /** #3602 follow-up: Nur nach einem erfolgreichen Lauf für die gewählte Verbindung validieren. */
    @Test
    fun aCompatibleAccountSurvivesASuccessfulLoadForTheSelectedConnection() {
        val holder = StateHolder(
            documentState(
                accounts = listOf(account(10L, "Girokonto"), account(11L, "Tagesgeld")),
                connections = listOf(connection(1L, "Bank Eins")),
                documentAccountIds = listOf(10L, 11L),
                documentConnectionAccountIds = listOf(10L, 11L),
                documentConnectionAccountIdsFor = 1L,
                documentsLoadedGen = 1,
            ),
        )
        val filters = mutableListOf<DocumentFilter>()
        renderDocuments(holder) { filters += it }
        selectFilter("Alle Verbindungen", "Bank Eins")
        selectFilter("Alle Konten", "Girokonto")
        assertEquals(DocumentFilter(accountId = 10L, connectionId = 1L), filters.last())

        // Erfolgreicher Reload nach Sync/Import für dieselbe Verbindung.
        setDocumentsState(holder) {
            copy(
                documentAccountIds = listOf(10L, 11L),
                documentConnectionAccountIds = listOf(10L, 11L),
                documentsLoadedGen = 2,
            )
        }

        assertEquals(DocumentFilter(accountId = 10L, connectionId = 1L), filters.last())
        compose.onNodeWithText("Girokonto").assertExists()
    }

    @Test
    fun anImportedAccountIsSelectableAndKeptAfterTheSuccessfulLoad() {
        val holder = StateHolder(
            documentState(
                accounts = listOf(account(10L, "Girokonto"), account(20L, "Importiertes Konto")),
                connections = listOf(connection(1L, "Bank Eins")),
                documentAccountIds = listOf(10L),
                documentConnectionAccountIds = listOf(10L),
                documentConnectionAccountIdsFor = 1L,
                documentsLoadedGen = 1,
            ),
        )
        val filters = mutableListOf<DocumentFilter>()
        renderDocuments(holder) { filters += it }
        selectFilter("Alle Verbindungen", "Bank Eins")
        selectFilter("Alle Konten", "Girokonto")

        // Ein Sync importiert Belege für ein neues Konto derselben Verbindung.
        setDocumentsState(holder) {
            copy(
                documentAccountIds = listOf(10L, 20L),
                documentConnectionAccountIds = listOf(10L, 20L),
                documentsLoadedGen = 2,
            )
        }
        assertEquals("das bisherige Konto bleibt", 10L, filters.last().accountId)

        selectFilter("Girokonto", "Importiertes Konto")
        assertEquals(DocumentFilter(accountId = 20L, connectionId = 1L), filters.last())

        setDocumentsState(holder) { copy(documentsLoadedGen = 3) }

        assertEquals(20L, filters.last().accountId)
        compose.onNodeWithText("Importiertes Konto").assertExists()
    }

    @Test
    fun anIncompatibleAccountIsClearedAfterASuccessfulLoadForTheSelectedConnection() {
        val holder = StateHolder(
            documentState(
                accounts = listOf(account(10L, "Girokonto"), account(20L, "Fremdkonto")),
                connections = listOf(connection(1L, "Bank Eins"), connection(2L, "Bank Zwei")),
                documentAccountIds = listOf(10L, 20L),
                documentConnectionAccountIds = listOf(10L, 20L),
                documentConnectionAccountIdsFor = 1L,
                documentsLoadedGen = 1,
            ),
        )
        val filters = mutableListOf<DocumentFilter>()
        renderDocuments(holder) { filters += it }
        selectFilter("Alle Verbindungen", "Bank Eins")
        selectFilter("Alle Konten", "Girokonto")

        // Der erfolgreiche Lauf für die gewählte Verbindung kennt nur noch das andere Konto.
        setDocumentsState(holder) {
            copy(
                documentConnectionAccountIds = listOf(20L),
                documentConnectionAccountIdsFor = 1L,
                documentsLoadedGen = 2,
            )
        }

        assertEquals(DocumentFilter(connectionId = 1L), filters.last())
        compose.onNodeWithText("Alle Konten").assertExists()
    }

    @Test
    fun switchingConnectionsNeverValidatesAgainstThePreviousConnectionsIds() {
        val holder = StateHolder(
            documentState(
                accounts = listOf(account(10L, "Girokonto"), account(20L, "Fremdkonto")),
                connections = listOf(connection(1L, "Bank Eins"), connection(2L, "Bank Zwei")),
                documentAccountIds = listOf(10L, 20L),
                documentConnectionAccountIds = listOf(10L),
                documentConnectionAccountIdsFor = 1L,
                documentsLoadedGen = 1,
            ),
        )
        val filters = mutableListOf<DocumentFilter>()
        renderDocuments(holder) { filters += it }
        selectFilter("Alle Verbindungen", "Bank Eins")
        selectFilter("Alle Konten", "Girokonto")
        selectFilter("Bank Eins", "Bank Zwei")
        assertEquals(DocumentFilter(connectionId = 2L), filters.last())

        // Erst der erfolgreiche Lauf für Bank Zwei liefert die neue Konto-Menge.
        setDocumentsState(holder) {
            copy(
                documentConnectionAccountIds = listOf(20L),
                documentConnectionAccountIdsFor = 2L,
                documentsLoadedGen = 2,
            )
        }

        assertEquals(DocumentFilter(connectionId = 2L), filters.last())
        compose.onNodeWithText("Alle Konten").assertExists()
    }

    @Test
    fun aDelayedOrStaleLoadForThePreviousConnectionDoesNotClearTheSelection() {
        val holder = StateHolder(
            documentState(
                accounts = listOf(account(10L, "Girokonto"), account(20L, "Fremdkonto")),
                connections = listOf(connection(1L, "Bank Eins"), connection(2L, "Bank Zwei")),
                documentAccountIds = listOf(10L, 20L),
                documentConnectionAccountIds = listOf(10L),
                documentConnectionAccountIdsFor = 1L,
                documentsLoadedGen = 1,
            ),
        )
        val filters = mutableListOf<DocumentFilter>()
        renderDocuments(holder) { filters += it }
        selectFilter("Alle Verbindungen", "Bank Eins")
        selectFilter("Alle Konten", "Girokonto")

        // Der neue Lauf ist noch unterwegs.
        setDocumentsState(holder) {
            copy(
                documentsLoading = true,
                documentConnectionAccountIds = emptyList(),
                documentConnectionAccountIdsFor = null,
            )
        }
        assertEquals(10L, filters.last().accountId)

        // Eine verspätete Antwort für eine andere Verbindung darf nicht validieren.
        setDocumentsState(holder) {
            copy(
                documentsLoading = false,
                documentConnectionAccountIds = listOf(10L),
                documentConnectionAccountIdsFor = 2L,
                documentsLoadedGen = 2,
            )
        }
        assertEquals(10L, filters.last().accountId)

        // Erst der erfolgreiche Lauf für die gewählte Verbindung entfernt das inkompatible Konto.
        setDocumentsState(holder) {
            copy(
                documentConnectionAccountIds = listOf(20L),
                documentConnectionAccountIdsFor = 1L,
                documentsLoadedGen = 3,
            )
        }
        assertNull(filters.last().accountId)
        assertEquals(1L, filters.last().connectionId)
    }

    @Test
    fun aFailedLoadDoesNotClearTheAccountSelection() {
        val holder = StateHolder(
            documentState(
                accounts = listOf(account(10L, "Girokonto"), account(20L, "Fremdkonto")),
                connections = listOf(connection(1L, "Bank Eins"), connection(2L, "Bank Zwei")),
                documentAccountIds = listOf(10L, 20L),
                documentConnectionAccountIds = listOf(10L),
                documentConnectionAccountIdsFor = 1L,
                documentsLoadedGen = 1,
            ),
        )
        val filters = mutableListOf<DocumentFilter>()
        renderDocuments(holder) { filters += it }
        selectFilter("Alle Verbindungen", "Bank Eins")
        selectFilter("Alle Konten", "Girokonto")

        // Ein fehlgeschlagener Lauf darf nicht validieren — auch nicht mit leerer Ids-Liste.
        setDocumentsState(holder) {
            copy(
                documentsLoading = false,
                documentsError = "Dokumente konnten nicht gelesen werden",
            )
        }
        assertEquals(10L, filters.last().accountId)
        compose.onNodeWithText("Dokumente konnten nicht gelesen werden").assertExists()
        compose.onNodeWithText("Girokonto").assertExists()

        setDocumentsState(holder) {
            copy(
                documentConnectionAccountIds = emptyList(),
                documentConnectionAccountIdsFor = null,
            )
        }
        assertEquals(10L, filters.last().accountId)

        setDocumentsState(holder) { copy(documentsLoading = true) }
        assertEquals(10L, filters.last().accountId)

        // Erst ein erfolgreicher Lauf mit Nachweis für die gewählte Verbindung validiert.
        setDocumentsState(holder) {
            copy(
                documentsLoading = false,
                documentsError = null,
                documentConnectionAccountIds = listOf(20L),
                documentConnectionAccountIdsFor = 1L,
                documentsLoadedGen = 2,
            )
        }
        assertNull(filters.last().accountId)
        assertEquals(1L, filters.last().connectionId)
    }
}
