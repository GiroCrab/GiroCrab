package de.girocrab.app.model

/**
 * Saveable-Schlüssel je Sitzung des manuellen Buchungseditors. Jede neue Sitzung bekommt
 * eine neue Nummer, damit ein wiederhergestellter alter Entwurf nicht in einem neuen
 * Editor auftaucht.
 */
fun manualBookingSessionKey(session: Int): String = "manual-booking-$session"

/** Nächste Editorsitzung; der Zähler liegt in `rememberSaveable` und überlebt Recreation. */
fun nextManualBookingSession(current: Int): Int = current + 1
