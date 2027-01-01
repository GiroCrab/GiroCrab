package de.girocrab.app

import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Synthetic keys only — no real vault material. */
@RunWith(AndroidJUnit4::class)
class RecoveryKeyDialogUiTest {

    @get:Rule
    val compose = createComposeRule()

    @Test
    fun theDialogShowsTheFullUnmaskedKey() {
        val key = "Q29tcGxldGVseVN5bnRoZXRpY0tleUZvclVuaXRUZXN0czEyMzQ1Njc4OTAxMjM0NTY3ODk="
        compose.setContent {
            MaterialTheme {
                RecoveryKeyDialog(key = key, onCopied = {}, onDone = {})
            }
        }
        compose.onNodeWithText(key).assertIsDisplayed()
        compose.onNodeWithText("Tresor-Schlüssel jetzt sichern").assertIsDisplayed()
    }
}
