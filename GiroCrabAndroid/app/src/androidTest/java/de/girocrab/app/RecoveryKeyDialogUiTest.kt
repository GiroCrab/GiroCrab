package de.girocrab.app

import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.text.TextLayoutResult
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Synthetic keys only — no real vault material.
 *
 * The key text lives in a scrollable dialog column, so `assertIsDisplayed()` alone would
 * also pass while the last visual line is clipped: the node bounds can still intersect
 * the visible area. The layout-result assertion below proves the full text is laid out
 * without visual overflow (no ellipsis, no clip on the rendered lines).
 */
@RunWith(AndroidJUnit4::class)
class RecoveryKeyDialogUiTest {

    @get:Rule
    val compose = createComposeRule()

    @Test
    fun theDialogShowsTheFullUnmaskedKey() {
        // Clearly synthetic: base64 of an English placeholder string, made long enough that
        // it wraps into several visual lines at typical dialog widths.
        val key =
            "Q29tcGxldGVseVN5bnRoZXRpY0tleUZvclVuaXRUZXN0czEyMzQ1Njc4OTAxMjM0NTY3ODkwMTIzNDU2" +
                "Nzg5MDEyMzQ1Njc4OTAxMjM0NTY3ODkwMTIzNDU2Nzg5MDEyMzQ1Njc4OTAxMjM0NTY3ODk9"
        compose.setContent {
            MaterialTheme {
                RecoveryKeyDialog(key = key, onCopied = {}, onDone = {})
            }
        }
        compose.onNodeWithText(key).assertIsDisplayed()
        compose.onNodeWithText("Tresor-Schlüssel jetzt sichern").assertIsDisplayed()

        // The rendered text must contain every character: the layout result of the key
        // node reports both the full laid-out input text and whether any line overflows.
        val layoutResults = mutableListOf<TextLayoutResult>()
        val node = compose.onNodeWithText(key).fetchSemanticsNode()
        val getLayoutResultAction = node.config[SemanticsActions.GetTextLayoutResult]?.action
        assertNotNull("Text node did not expose its TextLayoutResult", getLayoutResultAction)
        getLayoutResultAction?.invoke(layoutResults)
        val layout = layoutResults.single()
        assertEquals(key, layout.layoutInput.text.text)
        assertFalse("Key text is visually truncated", layout.hasVisualOverflow)
    }
}
