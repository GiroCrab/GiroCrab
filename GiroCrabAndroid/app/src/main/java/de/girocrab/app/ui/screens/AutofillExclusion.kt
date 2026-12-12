package de.girocrab.app.ui.screens

import android.view.View
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.platform.LocalView

/**
 * Meldet das Fenster dieses Composables als nicht autofillbar
 * (`importantForAutofill = NO_EXCLUDE_DESCENDANTS` auf dem Fenster-Root).
 *
 * Hintergrund: Der Android-Autofill-Dienst matcht auf die App als Ganzes
 * (`androidapp://de.girocrab.app`), nicht auf das einzelne Feld — ein Passwortmanager schlägt
 * daher in jedem Passwortfeld der App dieselben Einträge vor (das Tresor-/Backup-Passwort),
 * auch beim Bank-Zugang oder der Banking-PIN. Die Zugangsdaten gehören aber in den Tresor
 * (`NativeVault`), nicht in einen Passwortmanager — also wird das Vorschlagen hier ausgestellt.
 *
 * Wirksam nur für ein eigenes Fenster (AlertDialog, ModalBottomSheet) und im Content dieses
 * Fensters aufrufen: `LocalView` ist dann dessen `AndroidComposeView`. Auf der Compose-View
 * selbst darf der Wert nicht gesetzt werden — sie übersteuert `getImportantForAutofill()`
 * hart mit `YES` (Compose 1.8.x) — deshalb wandern wir zum Fenster-Root und schließen den
 * ganzen Teilbaum aus. Im Hauptfenster nicht einsetzen: dort würde das die Autofill-Fähigkeit
 * der App als Ganzes betreffen (dort gehört `ContentType.Password` hin, #2682).
 */
@Composable
fun excludeWindowFromAutofill() {
    val view = LocalView.current
    DisposableEffect(view) {
        var target: View = view
        while (target.parent is View) target = target.parent as View
        val previous = target.importantForAutofill
        target.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        onDispose { target.importantForAutofill = previous }
    }
}
