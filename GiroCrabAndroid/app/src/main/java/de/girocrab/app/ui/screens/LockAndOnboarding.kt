package de.girocrab.app.ui.screens

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.graphics.compositeOver
import de.girocrab.app.model.RestoreQuestion
import de.girocrab.app.ui.theme.GiroColors
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.AccountBalance
import androidx.compose.material.icons.filled.CloudDownload
import androidx.compose.material.icons.filled.Fingerprint
import androidx.compose.material.icons.filled.Shield
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.Science
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

// ---------------------------------------------------------------------------
// Biometric lock
// ---------------------------------------------------------------------------

/**
 * Full-screen lock. The unlock itself lives in `VaultUnlocker` (#1428, 2.2): it asks the system
 * prompt for an authenticated Keystore cipher and only that cipher can unwrap the device key.
 * This screen only starts the request and shows what came of it — [message] carries the reason
 * when nothing was unlocked.
 *
 * During a lock preview from the demo ([previewMode]) a "Zurück zur Demo" button leaves it
 * without auth. On a fresh device entered via "Konto anlegen" ([setupMode]) the screen explains
 * that no vault exists yet and makes "Tresor anlegen" the primary action, with a way back to
 * the demo — "Entsperren" would have no function here.
 */
@Composable
fun BiometricLockScreen(
    previewMode: Boolean,
    message: String?,
    onUnlockRequest: () -> Unit,
    onBackToDemo: () -> Unit,
    modifier: Modifier = Modifier,
    autoPrompt: Boolean = true,
    demoEscape: Boolean = false,
    setupMode: Boolean = false,
    onImportRequest: (() -> Unit)? = null,
    onSetupRequest: (() -> Unit)? = null,
    onKeyRestoreRequest: (() -> Unit)? = null,
    onEnrollBiometrics: (() -> Unit)? = null,
) {
    var previewHint by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(autoPrompt, previewMode, setupMode) {
        if (autoPrompt && !previewMode && !setupMode) onUnlockRequest()
    }

    val pulse by rememberInfiniteTransition(label = "crab").animateFloat(
        initialValue = 0.94f, targetValue = 1.06f,
        animationSpec = infiniteRepeatable(tween(1400), RepeatMode.Reverse), label = "pulse",
    )

    Surface(modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        Column(
            Modifier.fillMaxSize().padding(32.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            Box(
                Modifier.size(112.dp).scale(pulse),
                contentAlignment = Alignment.Center,
            ) {
                Surface(shape = CircleShape, color = MaterialTheme.colorScheme.primaryContainer, modifier = Modifier.fillMaxSize()) {}
                // Crab signet: lock glyph on brand circle (vector crab asset arrives with the icon set).
                Text("🦀", style = MaterialTheme.typography.displayMedium)
            }
            Spacer(Modifier.height(24.dp))
            Text(
                if (setupMode) "Eigenes Konto anlegen"
                else "GiroCrab ist gesperrt",
                style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold,
            )
            Spacer(Modifier.height(8.dp))
            Text(
                when {
                    setupMode -> "Auf diesem Gerät liegt noch kein Tresor. Lege ihn an und schütze ihn mit Fingerabdruck oder Gesicht — oder spiele eine Sicherung vom Desktop ein."
                    previewMode -> "Vorschau des Sperrbildschirms – in der Demo bleiben alle Daten unberührt."
                    else -> "Entsperre mit Fingerabdruck oder Gesicht."
                },
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
            )
            (previewHint ?: message)?.let {
                Spacer(Modifier.height(12.dp))
                Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center)
            }
            if (!previewMode && onEnrollBiometrics != null) {
                Spacer(Modifier.height(4.dp))
                TextButton(onClick = onEnrollBiometrics) { Text("Einstellungen öffnen") }
            }
            Spacer(Modifier.height(28.dp))
            if (setupMode && onSetupRequest != null) {
                // Fresh device: no vault to unlock, so setup is the primary action (#1428).
                Button(onClick = onSetupRequest) {
                    Icon(Icons.Default.Shield, null)
                    Spacer(Modifier.width(8.dp))
                    Text("Tresor anlegen")
                }
            } else {
                Button(onClick = {
                    if (previewMode) previewHint = "Vorschau: Entsperren ist in der Demo deaktiviert." else onUnlockRequest()
                }) {
                    Icon(Icons.Default.Fingerprint, null)
                    Spacer(Modifier.width(8.dp))
                    Text("Entsperren")
                }
            }
            // Tresor anlegen wie im Apple-Client: erster Unlock mit leerer Datei erzeugt Schlüssel
            // und Tresor. Nur angeboten, wenn der Entsperren-Versuch „nichts eingerichtet“ meldete —
            // auf einem Gerät mit bestehendem Tresor darf der Punkt nicht stehen (#1428).
            if (!previewMode && !setupMode && onSetupRequest != null) {
                Spacer(Modifier.height(4.dp))
                OutlinedButton(onClick = onSetupRequest) {
                    Icon(Icons.Default.Shield, null)
                    Spacer(Modifier.width(8.dp))
                    Text("Tresor anlegen")
                }
            }
            if (!previewMode && onImportRequest != null) {
                Spacer(Modifier.height(4.dp))
                OutlinedButton(onClick = onImportRequest) {
                    Icon(Icons.Default.CloudDownload, null)
                    Spacer(Modifier.width(8.dp))
                    Text("Aus Sicherung einspielen")
                }
            }
            if (!previewMode && onKeyRestoreRequest != null) {
                Spacer(Modifier.height(4.dp))
                OutlinedButton(onClick = onKeyRestoreRequest) {
                    Icon(Icons.Default.Lock, null)
                    Spacer(Modifier.width(8.dp))
                    Text("Tresor-Schlüssel einfügen")
                }
            }
            if (previewMode || setupMode) {
                // Preview, or entered from the demo via "Konto anlegen": never a dead end (#1428).
                Spacer(Modifier.height(8.dp))
                TextButton(onClick = onBackToDemo) { Text("Zurück zur Demo") }
            } else if (demoEscape) {
                // A vault opened, but the app cannot show it yet (#1429): offer a labelled way out
                // instead of silently falling back to the demo.
                Spacer(Modifier.height(8.dp))
                TextButton(onClick = onBackToDemo) { Text("Weiter in der Demo") }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Demo banner (#783)
// ---------------------------------------------------------------------------

/**
 * Shown on top of the stream while the demo is active. The primary action never overwrites real data:
 * without real data it starts own-account setup, with real data it returns to the own vault.
 */
@Composable
fun DemoBanner(
    vaultMayHoldRealData: Boolean,
    onCreateOwnAccount: () -> Unit,
    onBackToOwnVault: () -> Unit,
    onTestLockScreen: () -> Unit,
    modifier: Modifier = Modifier,
) {
    // Swift DemoBanner: Theme.selection fill (accent 0.15), 1 px accent 0.18 border, accent icon, Theme.text title.
    val accent = MaterialTheme.colorScheme.primary
    Surface(
        modifier.fillMaxWidth().heightIn(min = 34.dp),
        color = accent.copy(alpha = GiroColors.SelectionAlpha).compositeOver(MaterialTheme.colorScheme.surface),
        contentColor = MaterialTheme.colorScheme.onSurface,
        shape = MaterialTheme.shapes.medium,
        border = androidx.compose.foundation.BorderStroke(1.dp, accent.copy(alpha = GiroColors.DemoBorderAlpha)),
    ) {
        Row(Modifier.padding(start = 12.dp, end = 4.dp, top = 4.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Default.Science, null, Modifier.size(16.dp), tint = accent)
            Spacer(Modifier.width(6.dp))
            Column(Modifier.weight(1f)) {
                Text("Demo-Daten", style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold)
                // Swift DemoBanner.resetNote (#952): the demo snapshot is rebuilt on every start.
                Text(
                    "Änderungen werden beim Beenden zurückgesetzt.",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            val compactPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 8.dp, vertical = 0.dp)
            if (!vaultMayHoldRealData) {
                TextButton(onClick = onCreateOwnAccount, contentPadding = compactPadding, colors = androidx.compose.material3.ButtonDefaults.textButtonColors(contentColor = accent)) {
                    Text("Konto anlegen", style = MaterialTheme.typography.labelMedium)
                }
            } else {
                TextButton(onClick = onBackToOwnVault, contentPadding = compactPadding, colors = androidx.compose.material3.ButtonDefaults.textButtonColors(contentColor = accent)) {
                    Text("Eigener Tresor", style = MaterialTheme.typography.labelMedium)
                }
            }
            TextButton(onClick = onTestLockScreen, contentPadding = compactPadding, colors = androidx.compose.material3.ButtonDefaults.textButtonColors(contentColor = accent)) {
                Text("Sperren", style = MaterialTheme.typography.labelMedium)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Empty vault / onboarding
// ---------------------------------------------------------------------------

@Composable
fun EmptyVaultCard(
    onAddBank: () -> Unit,
    onRestore: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Card(
        modifier.fillMaxWidth().padding(16.dp),
        shape = MaterialTheme.shapes.extraLarge,
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant),
    ) {
        Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Text("Willkommen bei GiroCrab", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
            Text(
                "Deine Umsätze bleiben verschlüsselt auf diesem Gerät. In drei Schritten startest du:",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            SetupStep(1, "Bank hinzufügen", "Zugangsdaten werden nur lokal im Tresor gespeichert.")
            SetupStep(2, "Umsätze abrufen", "GiroCrab lädt Konten und Buchungen direkt von deiner Bank.")
            SetupStep(3, "Kategorisieren", "Regeln und Kategorien sortieren deine Ausgaben automatisch.")
            Spacer(Modifier.height(4.dp))
            ActionButton(Icons.Default.AccountBalance, "Bank suchen und hinzufügen …", primary = true, onClick = onAddBank)
            ActionButton(Icons.Default.CloudDownload, "Aus Cloud/Backup wiederherstellen", primary = false, onClick = onRestore)
        }
    }
}

@Composable
private fun SetupStep(number: Int, title: String, detail: String) {
    Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Surface(shape = CircleShape, color = MaterialTheme.colorScheme.primary, modifier = Modifier.size(28.dp)) {
            Box(contentAlignment = Alignment.Center) {
                Text("$number", color = MaterialTheme.colorScheme.onPrimary, style = MaterialTheme.typography.labelLarge)
            }
        }
        Column {
            Text(title, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun ActionButton(icon: ImageVector, label: String, primary: Boolean, onClick: () -> Unit) {
    val content: @Composable () -> Unit = {
        Icon(icon, null, Modifier.size(18.dp))
        Spacer(Modifier.width(8.dp))
        Text(label)
    }
    if (primary) Button(onClick, Modifier.fillMaxWidth()) { content() }
    else OutlinedButton(onClick, Modifier.fillMaxWidth()) { content() }
}



/**
 * Wiederherstellung des Geräteschlüssels nach Keystore-Invalidierung (#1472): die Base64-Kopie
 * aus dem Passwort-Safe wird eingefügt und über einen authentifizierten Cipher neu umwickelt.
 */
@Composable
fun RestoreKeyDialog(onDismiss: () -> Unit, onSubmit: (String) -> Unit) {
    var text by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Tresor-Schlüssel einfügen") },
        text = {
            Column {
                Text(
                    "Fügen Sie den Schlüssel ein, den Sie beim Anlegen des Tresors in Ihrem " +
                        "Passwort-Safe gespeichert haben. Ohne ihn hilft nur eine vorher erstellte " +
                        "Sicherung.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.height(12.dp))
                OutlinedTextField(
                    value = text,
                    onValueChange = { text = it },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text("Base64-Schlüssel") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                    visualTransformation = PasswordVisualTransformation(),
                )
            }
        },
        confirmButton = {
            Button(onClick = { onSubmit(text) }, enabled = text.isNotBlank()) {
                Text("Schlüssel wiederherstellen")
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Abbrechen") } },
    )
}

/**
 * Password for a desktop backup ("Tresor sichern"). Importing needs it because the file is
 * encrypted with it — the desktop's vault key is never part of the transfer.
 */
@Composable
fun ImportPasswordDialog(
    fileName: String,
    onSubmit: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    var password by remember { mutableStateOf("") }
    var reveal by remember { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Sicherung einspielen") },
        text = {
            Column {
                Text(
                    "Passwort der Sicherung. Liegt es im Passwortmanager, kann er es hier einsetzen; ohne das richtige Passwort bleibt die Sicherung zu.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.height(8.dp))
                Text(fileName, style = MaterialTheme.typography.labelSmall)
                Spacer(Modifier.height(12.dp))
                OutlinedTextField(
                    value = password,
                    onValueChange = { password = it },
                    singleLine = true,
                    // A password keyboard keeps the backup password out of the keyboard's learned
                    // words and its suggestions (#1429).
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                    // ContentType.Password (#2682): the system autofill (Bitwarden, Passwörter) can
                    // offer and save the backup password here. The vault key never leaves the
                    // Keystore — a password manager only ever sees this password.
                    modifier = Modifier.semantics { contentType = ContentType.Password },
                    label = { Text("Passwort") },
                    visualTransformation = if (reveal) androidx.compose.ui.text.input.VisualTransformation.None
                    else PasswordVisualTransformation(),
                )
                TextButton(onClick = { reveal = !reveal }) {
                    Text(if (reveal) "Passwort verbergen" else "Passwort anzeigen")
                }
            }
        },
        confirmButton = {
            TextButton(onClick = { onSubmit(password) }, enabled = password.isNotEmpty()) {
                Text("Einspielen")
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Abbrechen") } },
    )
}

/** Before a backup replaces the user's data: what goes, as the core reports it (#4049). */
@Composable
fun RestoreQuestionDialog(
    question: RestoreQuestion,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Tresor ersetzen?") },
        text = { Text(question.text, Modifier.verticalScroll(rememberScrollState())) },
        confirmButton = {
            TextButton(onClick = onConfirm) { Text("Ersetzen", color = MaterialTheme.colorScheme.error) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Abbrechen") } },
    )
}
