package de.girocrab.app.ui.screens

import androidx.compose.foundation.layout.Column
import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertHasNoClickAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.DocumentFilter
import de.girocrab.app.model.DocumentInfo
import de.girocrab.app.model.VaultState
import org.junit.Assert.assertEquals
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
    ) = DocumentInfo(
        id = id,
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
    fun theEntryShowsTheUnseenBadge() {
        compose.setContent {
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
}
