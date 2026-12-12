package de.girocrab.app.ui.screens

import android.view.View
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.platform.LocalView

/**
 * Meldet das Fenster dieses Composables als nicht autofillbar (`importantForAutofill = no`).
 *
 * Hintergrund: Der Android-Autofill-Dienst matcht auf die App als Ganzes
 * (`androidapp://de.girocrab.app`), nicht auf das einzelne Feld — ein Passwortmanager schlägt
 * daher in jedem Passwortfeld der App dieselben Einträge vor (das Tresor-/Backup-Passwort),
 * auch beim Bank-Zugang oder der Banking-PIN. Die Zugangsdaten gehören aber in den Tresor
 * (`NativeVault`), nicht in einen Passwortmanager — also wird das Vorschlagen hier ausgestellt.
 * Wirksam nur für ein eigenes Fenster (AlertDialog, ModalBottomSheet); im Hauptfenster würde
 * das die Autofill-Fähigkeit der App als Ganzes betreffen (dort gehört `ContentType.Password`
 * hin, #2682), deshalb nicht dort einsetzen.
 */
@Composable
fun excludeWindowFromAutofill() {
    val view = LocalView.current
    DisposableEffect(view) {
        val previous = view.importantForAutofill
        view.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
        onDispose { view.importantForAutofill = previous }
    }
}
