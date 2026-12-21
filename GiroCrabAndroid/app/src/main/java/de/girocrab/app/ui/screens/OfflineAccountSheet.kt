package de.girocrab.app.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorType
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.AccountKind
import java.math.BigDecimal
import java.math.RoundingMode

/**
 * Offline account kinds accepted by `Vault::create_offline_account` (mirrors iOS
 * `OfflineAccountsUI.swift`; `Brokerage` and `Loan` are rejected by `offline.rs` and use
 * separate creation paths).
 */
enum class OfflineAccountKindOption(
    val coreKind: String,
    val appKind: AccountKind,
    val label: String,
) {
    Cash("CASH", AccountKind.Cash, "Bargeld"),
    Checking("CHECKING", AccountKind.Giro, "Girokonto"),
    Savings("SAVINGS", AccountKind.Savings, "Sparkonto"),
    CreditCard("CREDIT_CARD", AccountKind.CreditCard, "Kreditkarte"),
    Wallet("PAYMENT_SERVICE", AccountKind.Wallet, "Wallet / Zahlungsdienst"),
}

private val OfflineCurrencies = listOf("EUR", "CHF", "USD", "GBP")

/**
 * Parses a signed Euro/currency amount into exact cents using [BigDecimal] (`""` → `0L`,
 * `"-12,50"` → `-1250L`, `"1.234,56"` → `123456L`). Returns `null` on invalid input or overflow.
 */
fun parseSignedAmountCents(raw: String): Long? {
    val trimmed = raw.trim().replace(" ", "").replace("€", "")
    if (trimmed.isEmpty()) return 0L
    val normalized = when {
        ',' in trimmed && '.' in trimmed -> trimmed.replace(".", "").replace(',', '.')
        ',' in trimmed -> trimmed.replace(',', '.')
        else -> trimmed
    }
    return runCatching {
        BigDecimal(normalized)
            .movePointRight(2)
            .setScale(0, RoundingMode.HALF_UP)
            .longValueExact()
    }.getOrNull()
}

/**
 * Sheet to create a new offline/manual account (mirrors iOS `NewOfflineAccountSheet` in
 * `OfflineAccountsUI.swift`).
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun OfflineAccountSheet(
    masked: Boolean,
    saving: Boolean,
    onCreate: (name: String, kind: OfflineAccountKindOption, currency: String, openingCents: Long, note: String) -> Unit,
    onDismiss: () -> Unit,
) {
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var name by rememberSaveable { mutableStateOf("") }
    var kindName by rememberSaveable { mutableStateOf(OfflineAccountKindOption.Cash.name) }
    var currency by rememberSaveable { mutableStateOf("EUR") }
    var openingText by rememberSaveable { mutableStateOf("0,00") }
    var note by rememberSaveable { mutableStateOf("") }
    var kindMenuOpen by remember { mutableStateOf(false) }

    val kind = remember(kindName) {
        runCatching { OfflineAccountKindOption.valueOf(kindName) }.getOrDefault(OfflineAccountKindOption.Cash)
    }
    val parsedOpening = remember(openingText) { parseSignedAmountCents(openingText) }
    val visual = if (masked) PasswordVisualTransformation() else VisualTransformation.None
    val canSubmit = !masked && !saving && name.isNotBlank() && parsedOpening != null

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
    ) {
        Column(
            Modifier
                .fillMaxWidth()
                .navigationBarsPadding()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text("Neues Offline-Konto", style = MaterialTheme.typography.titleMedium)
            Text(
                "Für Bargeld oder Konten ohne Bankzugang. Buchungen erfasst du manuell; der Saldo berechnet sich aus Startsaldo und Buchungen.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            OutlinedTextField(
                value = name,
                onValueChange = { if (!masked) name = it },
                label = { Text("Name") },
                placeholder = { Text("z. B. Bargeld") },
                singleLine = true,
                readOnly = masked,
                visualTransformation = visual,
                modifier = Modifier.fillMaxWidth(),
            )
            ExposedDropdownMenuBox(
                expanded = kindMenuOpen && !masked,
                onExpandedChange = { if (!masked) kindMenuOpen = it },
            ) {
                OutlinedTextField(
                    value = kind.label,
                    onValueChange = {},
                    readOnly = true,
                    singleLine = true,
                    label = { Text("Kontoart") },
                    trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(kindMenuOpen) },
                    modifier = Modifier
                        .menuAnchor(MenuAnchorType.PrimaryNotEditable)
                        .fillMaxWidth(),
                )
                ExposedDropdownMenu(
                    expanded = kindMenuOpen && !masked,
                    onDismissRequest = { kindMenuOpen = false },
                ) {
                    OfflineAccountKindOption.entries.forEach { option ->
                        DropdownMenuItem(
                            text = { Text(option.label) },
                            onClick = {
                                kindName = option.name
                                kindMenuOpen = false
                            },
                        )
                    }
                }
            }
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    "Währung",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OfflineCurrencies.forEach { code ->
                        FilterChip(
                            selected = currency == code,
                            onClick = { if (!masked) currency = code },
                            label = { Text(code) },
                        )
                    }
                }
            }
            OutlinedTextField(
                value = openingText,
                onValueChange = { if (!masked) openingText = it },
                label = { Text("Startsaldo ($currency)") },
                singleLine = true,
                readOnly = masked,
                visualTransformation = visual,
                isError = openingText.isNotBlank() && parsedOpening == null,
                supportingText = if (openingText.isNotBlank() && parsedOpening == null) {
                    { Text("Bitte gültigen Betrag eingeben (z. B. 0,00 oder -50,00)") }
                } else null,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = note,
                onValueChange = { if (!masked) note = it },
                label = { Text("Notiz (optional)") },
                readOnly = masked,
                visualTransformation = visual,
                minLines = 2,
                maxLines = 4,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
            ) {
                TextButton(onClick = onDismiss) { Text("Abbrechen") }
                Button(
                    enabled = canSubmit,
                    onClick = {
                        val opening = parsedOpening ?: return@Button
                        onCreate(name.trim(), kind, currency, opening, note.trim())
                    },
                ) { Text("Anlegen") }
            }
        }
    }
}
