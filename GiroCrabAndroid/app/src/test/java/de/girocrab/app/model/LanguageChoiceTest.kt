package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Test

class LanguageChoiceTest {

    @Test
    fun supportedChoicesMatchIos() {
        assertEquals(listOf("system", "de", "en"), LanguageChoice.CHOICES)
        assertEquals(listOf("de", "en"), LanguageChoice.SUPPORTED)
    }

    @Test
    fun unknownOrMissingValuesFallBackToSystem() {
        assertEquals("system", LanguageChoice.normalize(null))
        assertEquals("system", LanguageChoice.normalize(""))
        assertEquals("system", LanguageChoice.normalize("fr"))
        assertEquals("de", LanguageChoice.normalize("DE"))
        assertEquals("en", LanguageChoice.normalize(" en "))
    }

    @Test
    fun explicitChoiceOverridesSystem() {
        assertEquals("de", LanguageChoice.resolve("de", "en-US"))
        assertEquals("en", LanguageChoice.resolve("en", "de-DE"))
    }

    @Test
    fun systemChoiceResolvesToFirstSupportedSystemLanguage() {
        assertEquals("de", LanguageChoice.resolve("system", "de-DE"))
        assertEquals("en", LanguageChoice.resolve("system", "en-US"))
        assertEquals("de", LanguageChoice.resolve("system", "fr-FR"))
        assertEquals("de", LanguageChoice.resolve("system", null))
    }
}
