package de.girocrab.app.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.Account

/**
 * 4.2 Konten pflegen: Stammdaten eines Kontos, gespiegelt an iOS `SidebarView`/`AccountGroupsModel`.
 * Nur der eigene Tresor schreibt über den Kern; die Demo ändert lokal. Fehler erscheinen im
 * bestehenden Snackbar der Activity, nicht still im Sheet.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AccountEditSheet(
    account: Account,
    privacyMode: Boolean = false,
    onDismiss: () -> Unit,
    onSave: (name: String, owner: String, iban: String, includeInTotal: Boolean) -> Unit,
) {
    var name by remember(account.id) { mutableStateOf(account.name) }
    var owner by remember(account.id) { mutableStateOf(account.holder) }
    var iban by remember(account.id) { mutableStateOf(account.iban ?: "") }
    var includeInTotal by remember(account.id) { mutableStateOf(account.includeInTotal) }
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text("Konto bearbeiten", style = MaterialTheme.typography.titleLarge)
            Text(
                "Name, Inhaber und IBAN liegen im Tresor; Änderungen werden direkt gespeichert.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            OutlinedTextField(
                value = name,
                onValueChange = { name = it },
                label = { Text("Name") },
                singleLine = true,
                visualTransformation = if (privacyMode) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = owner,
                onValueChange = { owner = it },
                label = { Text("Kontoinhaber") },
                singleLine = true,
                visualTransformation = if (privacyMode) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = iban,
                onValueChange = { iban = it },
                label = { Text("IBAN") },
                singleLine = true,
                readOnly = !account.ibanEditable,
                supportingText = if (!account.ibanEditable) { { Text("Die IBAN kommt von der Bank.") } } else null,
                visualTransformation = if (privacyMode) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Switch(checked = includeInTotal, onCheckedChange = { includeInTotal = it })
                Text("In Gesamtsummen einbeziehen", style = MaterialTheme.typography.bodyMedium)
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                TextButton(onClick = onDismiss) { Text("Abbrechen") }
                TextButton(
                    enabled = name.isNotBlank(),
                    onClick = {
                        onSave(name, owner, iban, includeInTotal)
                        onDismiss()
                    },
                ) { Text("Speichern") }
            }
        }
    }
}
