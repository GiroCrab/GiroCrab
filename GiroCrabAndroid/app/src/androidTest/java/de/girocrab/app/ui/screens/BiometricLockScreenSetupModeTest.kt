package de.girocrab.app.ui.screens

import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * „Konto anlegen“ aus der Demo auf einem frischen Gerät: kein funktionsloser Entsperren-Knopf,
 * sondern Hinweis, Anlegen als Primäraktion und ein Rückweg in die Demo (#1428, iOS-Parität).
 */
@RunWith(AndroidJUnit4::class)
class BiometricLockScreenSetupModeTest {

    @get:Rule
    val compose = createComposeRule()

    @Test
    fun freshDeviceShowsSetupHintPrimaryActionAndDemoEscape() {
        var setupCalls = 0
        var backCalls = 0
        compose.setContent {
            MaterialTheme {
                BiometricLockScreen(
                    previewMode = false,
                    message = null,
                    setupMode = true,
                    autoPrompt = false,
                    onUnlockRequest = { error("Entsperren darf auf einem frischen Gerät nicht angeboten werden") },
                    onBackToDemo = { backCalls++ },
                    onImportRequest = {},
                    onSetupRequest = { setupCalls++ },
                )
            }
        }
        compose.onNodeWithText("Eigenes Konto anlegen").assertExists()
        compose.onNodeWithText(
            "Auf diesem Gerät liegt noch kein Tresor. Lege ihn an und schütze ihn mit Fingerabdruck oder Gesicht — oder spiele eine Sicherung vom Desktop ein.",
        ).assertExists()
        compose.onNodeWithText("Entsperren").assertDoesNotExist()
        compose.onNodeWithText("Zurück zur Demo").assertExists()
        compose.onNodeWithText("Tresor anlegen").performClick()
        compose.onNodeWithText("Zurück zur Demo").performClick()
        assertEquals(1, setupCalls)
        assertEquals(1, backCalls)
    }

    @Test
    fun missingEnrollmentOffersTheSettings() {
        var settingsCalls = 0
        compose.setContent {
            MaterialTheme {
                BiometricLockScreen(
                    previewMode = false,
                    message = null,
                    setupMode = true,
                    autoPrompt = false,
                    onUnlockRequest = {},
                    onBackToDemo = {},
                    onSetupRequest = {},
                    onEnrollBiometrics = { settingsCalls++ },
                )
            }
        }
        compose.onNodeWithText("Einstellungen öffnen").performClick()
        assertEquals(1, settingsCalls)
    }

    @Test
    fun normalLockKeepsUnlockAndHasNoDemoEscape() {
        var unlockCalls = 0
        compose.setContent {
            MaterialTheme {
                BiometricLockScreen(
                    previewMode = false,
                    message = null,
                    setupMode = false,
                    autoPrompt = false,
                    onUnlockRequest = { unlockCalls++ },
                    onBackToDemo = { error("Kein Demo-Rückweg am normalen Sperrbildschirm") },
                )
            }
        }
        compose.onNodeWithText("GiroCrab ist gesperrt").assertExists()
        compose.onNodeWithText("Entsperren").performClick()
        compose.onNodeWithText("Zurück zur Demo").assertDoesNotExist()
        assertEquals(1, unlockCalls)
    }
}
