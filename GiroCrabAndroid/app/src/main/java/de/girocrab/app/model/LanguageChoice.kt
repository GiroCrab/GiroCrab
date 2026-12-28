package de.girocrab.app.model

/**
 * Sprachwahl der App (iOS `LanguagePreference`): Systemsprache, Deutsch oder English.
 * Der Wert wird von der Activity gespeichert und auf Konfiguration/Locale angewandt;
 * hier steht nur die reine Entscheidung, welcher Code gerade gilt.
 */
object LanguageChoice {
    const val SYSTEM = "system"
    const val GERMAN = "de"
    const val ENGLISH = "en"

    val SUPPORTED = listOf(GERMAN, ENGLISH)
    val CHOICES = listOf(SYSTEM, GERMAN, ENGLISH)

    /** Unbekannte oder fehlende Werte fallen wie in iOS auf die Systemsprache zurück. */
    fun normalize(raw: String?): String = when (raw?.trim()?.lowercase()) {
        GERMAN -> GERMAN
        ENGLISH -> ENGLISH
        else -> SYSTEM
    }

    /**
     * Aufgelöster Sprachcode: die explizite Wahl, sonst die erste unterstützte Systemsprache,
     * sonst Deutsch (Quellsprache, `LanguagePreference.supported[0]`).
     */
    fun resolve(choice: String, systemLanguage: String?): String {
        val normalized = normalize(choice)
        if (normalized != SYSTEM) return normalized
        val language = systemLanguage?.trim()?.lowercase()?.substringBefore('-').orEmpty()
        return if (language in SUPPORTED) language else GERMAN
    }
}
