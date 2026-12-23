package de.girocrab.app.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.Booking
import de.girocrab.app.model.Category
import de.girocrab.app.model.manualBookingAccounts
import java.math.BigInteger
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset

/** Welche manuelle Buchung der Editor öffnet: neu (`booking == null`) oder bearbeiten. */
data class ManualBookingRequest(
    val accountId: String?,
    val booking: Booking? = null,
)

private fun manualCentsInput(cents: Long): String {
    val magnitude = BigInteger.valueOf(cents).abs()
    val hundred = BigInteger.valueOf(100)
    return "${magnitude.divide(hundred)},${magnitude.mod(hundred).toString().padStart(2, '0')}"
}

private val MANUAL_PICKER_YEARS = 1900..2100

/**
 * Block 4.5b: manuelle Buchung in einem Offline-Konto anlegen oder bearbeiten — die Android-Fassung
 * von iOS `ManualBookingSheet` (`OfflineAccountsUI.swift`). Der Kern ist die Wahrheit: gespeichert
 * wird über `save_manual_booking`, nichts wird optimistisch angezeigt. Gibt es kein passendes
 * Offline-Konto, rendert das Sheet nichts — statt am Kern mit „account is not offline“ zu scheitern.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ManualBookingSheet(
    request: ManualBookingRequest,
    state: AppUiState,
    onDismiss: () -> Unit,
    onClearError: () -> Unit = {},
    onSave: (
        accountId: String,
        bookingId: String?,
        bookingDate: String,
        amountCents: Long,
        counterparty: String,
        purpose: String,
        categoryId: String?,
        note: String,
    ) -> Unit,
    onDelete: (bookingId: String) -> Unit = {},
) {
    val accounts = manualBookingAccounts(state.data, state.offlineAccountIds)
    val booking = request.booking
    val editable = booking == null || accounts.any { it.id == booking.accountId }
    if (accounts.isEmpty() || !editable) return

    val initialAccount = request.accountId?.takeIf { id -> accounts.any { it.id == id } }
        ?: booking?.accountId?.takeIf { id -> accounts.any { it.id == id } }
        ?: accounts.first().id
    val initialIsLoan = accounts.firstOrNull { it.id == initialAccount }?.kind == AccountKind.Loan
    val masked = state.privacyMode
    var accountId by rememberSaveable(booking?.id, request.accountId) { mutableStateOf(initialAccount) }
    var date by rememberSaveable(booking?.id) {
        mutableStateOf(booking?.bookingDate?.toString() ?: LocalDate.now().toString())
    }
    // Nur der frische Entwurf setzt die Richtung aus der Kontoart; ein wiederhergestellter bleibt.
    var income by rememberSaveable(booking?.id) {
        mutableStateOf(booking?.let { it.amountCents > 0 } ?: initialIsLoan)
    }
    var defaultDirection by rememberSaveable(booking?.id) { mutableStateOf(initialIsLoan) }
    var amountText by rememberSaveable(booking?.id) {
        mutableStateOf(booking?.let { manualCentsInput(it.amountCents) } ?: "")
    }
    var counterparty by rememberSaveable(booking?.id) { mutableStateOf(booking?.counterparty ?: "") }
    var purpose by rememberSaveable(booking?.id) { mutableStateOf(booking?.purpose ?: "") }
    var categoryId by rememberSaveable(booking?.id) { mutableStateOf(booking?.categoryId) }
    var note by rememberSaveable(booking?.id) { mutableStateOf(booking?.note ?: "") }
    var pickDate by remember { mutableStateOf(false) }
    var pickAccount by remember { mutableStateOf(false) }
    var pickCategory by remember { mutableStateOf(false) }
    var confirmDelete by remember { mutableStateOf(false) }

    val selectedAccount = accounts.firstOrNull { it.id == accountId } ?: accounts.first()
    val isLoan = selectedAccount.kind == AccountKind.Loan
    // Eine Splitbuchung trägt ihre Beträge und Kategorien in den Teilen (wie iOS).
    val splitLock = booking != null && booking.splits.isNotEmpty()

    LaunchedEffect(isLoan, booking?.id) {
        if (booking == null && isLoan != defaultDirection) {
            income = isLoan
            defaultDirection = isLoan
        }
    }

    val parsedCents: Long? = if (splitLock) {
        booking?.amountCents
    } else {
        parseCents(amountText)?.let { if (income) it else -it }
    }
    val dateValid = runCatching { LocalDate.parse(date.trim()) }.isSuccess
    val canSave = parsedCents != null && dateValid && !state.saving

    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .navigationBarsPadding()
                .padding(horizontal = 16.dp)
                .padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(
                if (booking == null) "Neue Buchung" else "Buchung bearbeiten",
                style = MaterialTheme.typography.titleLarge,
            )
            state.error?.let { message ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .padding(vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        message,
                        Modifier.weight(1f),
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodySmall,
                    )
                    TextButton(onClick = onClearError) { Text("OK") }
                }
            }

            if (booking == null && accounts.size > 1) {
                OutlinedButton(onClick = { pickAccount = true }, enabled = !masked) {
                    Text(if (masked) "••••" else "Konto: ${selectedAccount.name}")
                }
                DropdownMenu(expanded = pickAccount, onDismissRequest = { pickAccount = false }) {
                    accounts.forEach { account ->
                        DropdownMenuItem(
                            text = { Text(account.name) },
                            onClick = { accountId = account.id; pickAccount = false },
                        )
                    }
                }
            } else {
                Text(
                    "Konto: ${if (masked) "••••" else selectedAccount.name}",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            OutlinedTextField(
                value = if (masked) "••••••" else date,
                onValueChange = { if (!masked) date = it },
                label = { Text("Datum (JJJJ-MM-TT)") },
                singleLine = true,
                readOnly = masked,
                isError = !masked && !dateValid,
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )
            TextButton(onClick = { pickDate = true }, enabled = !masked) { Text("Datum wählen") }

            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(
                    selected = !income,
                    onClick = { income = false },
                    enabled = !splitLock && !masked,
                    label = { Text(if (isLoan) "Schuld erhöhen" else "Ausgabe") },
                )
                FilterChip(
                    selected = income,
                    onClick = { income = true },
                    enabled = !splitLock && !masked,
                    label = { Text(if (isLoan) "Tilgung" else "Einnahme") },
                )
            }

            OutlinedTextField(
                value = if (masked) "••••" else amountText,
                onValueChange = { if (!masked && !splitLock) amountText = it },
                label = { Text("Betrag") },
                singleLine = true,
                readOnly = masked || splitLock,
                isError = !masked && !splitLock && amountText.isNotBlank() && parseCents(amountText) == null,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal),
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )

            OutlinedTextField(
                value = if (masked) "••••••" else counterparty,
                onValueChange = { if (!masked) counterparty = it },
                label = { Text("Name oder Empfänger") },
                singleLine = true,
                readOnly = masked,
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )
            OutlinedTextField(
                value = if (masked) "••••••" else purpose,
                onValueChange = { if (!masked) purpose = it },
                label = { Text("Verwendungszweck") },
                readOnly = masked,
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )

            val category = state.data.categories.firstOrNull { it.id == categoryId }
            OutlinedButton(onClick = { pickCategory = true }, enabled = !splitLock && !masked) {
                Text(
                    when {
                        masked -> "Kategorie: ••••"
                        category != null -> "Kategorie: ${category.name}"
                        else -> "Ohne Kategorie"
                    },
                )
            }
            DropdownMenu(expanded = pickCategory, onDismissRequest = { pickCategory = false }) {
                DropdownMenuItem(
                    text = { Text("Ohne Kategorie") },
                    onClick = { categoryId = null; pickCategory = false },
                )
                state.data.categories
                    .sortedWith(compareBy({ it.parentId ?: it.id }, { it.parentId != null }, { it.name }))
                    .forEach { option ->
                        DropdownMenuItem(
                            text = { Text((if (option.parentId != null) "   ↳ " else "") + option.name) },
                            onClick = { categoryId = option.id; pickCategory = false },
                        )
                    }
            }

            OutlinedTextField(
                value = if (masked) "••••••" else note,
                onValueChange = { if (!masked) note = it },
                label = { Text("Notiz") },
                maxLines = 4,
                readOnly = masked,
                visualTransformation = if (masked) PasswordVisualTransformation() else VisualTransformation.None,
                modifier = Modifier.fillMaxWidth(),
            )

            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                if (booking != null) {
                    TextButton(onClick = { confirmDelete = true }) {
                        Text("Löschen", color = MaterialTheme.colorScheme.error)
                    }
                }
                Spacer(Modifier.weight(1f))
                TextButton(onClick = onDismiss) { Text("Abbrechen") }
                Button(
                    enabled = canSave,
                    onClick = {
                        val cents = parsedCents ?: return@Button
                        onSave(
                            selectedAccount.id,
                            booking?.id,
                            date.trim(),
                            cents,
                            counterparty,
                            purpose,
                            categoryId,
                            note,
                        )
                    },
                ) { Text("Sichern") }
            }
        }
    }

    if (pickDate) {
        val parsed = runCatching { LocalDate.parse(date.trim()) }.getOrNull()
        // Material 3 1.3.2 supports 1900..2100; an out-of-range typed date must not crash the picker.
        val initial = parsed?.let { d ->
            when {
                d.year < MANUAL_PICKER_YEARS.first -> LocalDate.of(MANUAL_PICKER_YEARS.first, 1, 1)
                d.year > MANUAL_PICKER_YEARS.last -> LocalDate.of(MANUAL_PICKER_YEARS.last, 12, 31)
                else -> d
            }
        } ?: LocalDate.now()
        val st = rememberDatePickerState(
            initialSelectedDateMillis = initial.atStartOfDay().toInstant(ZoneOffset.UTC).toEpochMilli(),
            yearRange = MANUAL_PICKER_YEARS,
        )
        AlertDialog(
            onDismissRequest = { pickDate = false },
            confirmButton = {
                TextButton(onClick = {
                    st.selectedDateMillis?.let { ms ->
                        date = Instant.ofEpochMilli(ms).atZone(ZoneOffset.UTC).toLocalDate().toString()
                    }
                    pickDate = false
                }) { Text("OK") }
            },
            dismissButton = { TextButton(onClick = { pickDate = false }) { Text("Abbrechen") } },
            text = { DatePicker(state = st, showModeToggle = false) },
        )
    }

    if (confirmDelete && booking != null) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text("Buchung löschen?") },
            text = { Text("Die Buchung wird gelöscht; der Kontosaldo wird neu berechnet.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmDelete = false
                    onDelete(booking.id)
                }) { Text("Löschen") }
            },
            dismissButton = { TextButton(onClick = { confirmDelete = false }) { Text("Abbrechen") } },
        )
    }
}
