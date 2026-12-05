package de.girocrab.app.model

/**
 * Ein bekannter Empfänger, wie ihn der Kern liefert (#2401): eine Zeile je IBAN, Name der häufigste.
 * Die Liste kommt aus `Vault::list_known_recipients` — Buchungen **und** Daueraufträge —, damit
 * Formular und Kern nicht zwei verschiedene Meinungen über denselben Empfänger haben.
 */
data class KnownRecipient(
    val name: String,
    val iban: String,
    /** "Nicht mehr vorschlagen" — kann aus dem Peer-Tresor kommen, auch wenn Android es nicht setzt. */
    val hidden: Boolean = false,
)
