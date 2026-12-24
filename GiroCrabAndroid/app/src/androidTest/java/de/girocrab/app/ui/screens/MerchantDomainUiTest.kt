package de.girocrab.app.ui.screens

import androidx.compose.foundation.layout.Column
import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.MerchantLogoState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * 4.8b: Die Domain-Zeile im Buchungsdetail (iOS `MerchantDomainRow`): Domain und Quelle, manuelle
 * Zuordnung setzen/entfernen, Logo-Fehler sichtbar und im Privatmodus maskiert.
 */
@RunWith(AndroidJUnit4::class)
class MerchantDomainUiTest {

    @get:Rule
    val compose = createComposeRule()

    @Test
    fun domainSourceIsShownAndEditingSavesTheEnteredDomain() {
        var saved: String? = "not called"
        compose.setContent {
            MaterialTheme {
                Column {
                    MerchantDomainRow(
                        domain = "enbw.com",
                        domainSource = "override",
                        logo = null,
                        masked = false,
                        editable = true,
                        onSetDomain = { saved = it },
                    )
                }
            }
        }

        compose.onNodeWithText("enbw.com").assertExists()
        compose.onNodeWithText("· manuell").assertExists()

        compose.onNodeWithContentDescription("Domain bearbeiten").performClick()
        compose.onNodeWithText("enbw.com").performTextReplacement("rewe.de")
        compose.onNodeWithText("Logo laden").performClick()

        assertEquals("rewe.de", saved)
    }

    @Test
    fun restoringAutomaticDetectionSendsNull() {
        var saved: String? = "not called"
        compose.setContent {
            MaterialTheme {
                MerchantDomainRow(
                    domain = "enbw.com",
                    domainSource = "override",
                    logo = null,
                    masked = false,
                    editable = true,
                    onSetDomain = { saved = it },
                )
            }
        }

        compose.onNodeWithContentDescription("Domain bearbeiten").performClick()
        compose.onNodeWithText("Automatische Erkennung wiederherstellen").performClick()

        assertNull(saved)
    }

    @Test
    fun privacyModeMasksTheDomainAndDisablesEditing() {
        compose.setContent {
            MaterialTheme {
                MerchantDomainRow(
                    domain = "enbw.com",
                    domainSource = "override",
                    logo = MerchantLogoState(domain = "enbw.com"),
                    masked = true,
                    editable = true,
                    onSetDomain = {},
                )
            }
        }

        compose.onNodeWithText("enbw.com").assertDoesNotExist()
        compose.onNodeWithText("••••••").assertExists()
        compose.onNodeWithContentDescription("Domain bearbeiten").assertIsNotEnabled()
    }

    @Test
    fun aLogoErrorIsShownInsteadOfSilentlyHavingNoLogo() {
        compose.setContent {
            MaterialTheme {
                MerchantDomainRow(
                    domain = "enbw.com",
                    domainSource = "owner",
                    logo = MerchantLogoState(
                        domain = "enbw.com",
                        error = "Logo laden fehlgeschlagen: kein Netz",
                    ),
                    masked = false,
                    editable = true,
                    onSetDomain = {},
                )
            }
        }

        compose.onNodeWithText("Logo laden fehlgeschlagen: kein Netz").assertExists()
        compose.onNodeWithText("Logo wird geladen …").assertDoesNotExist()
    }
}
