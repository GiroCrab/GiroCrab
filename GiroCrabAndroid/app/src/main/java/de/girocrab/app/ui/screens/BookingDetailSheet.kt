package de.girocrab.app.ui.screens

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.BitmapFactory
import android.widget.Toast
import androidx.compose.foundation.Image
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.draw.clip
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Language
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.SwapHoriz
import androidx.compose.material3.AssistChip
import androidx.compose.material3.AssistChipDefaults
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.AppViewModel
import de.girocrab.app.model.Booking
import de.girocrab.app.model.MerchantHistory
import de.girocrab.app.model.MerchantHistoryState
import de.girocrab.app.model.MerchantLogoState
import de.girocrab.app.model.MerchantTally
import de.girocrab.app.model.RecurrenceInterval
import de.girocrab.app.model.TransferCause
import de.girocrab.app.model.VaultState
import de.girocrab.app.model.Category
import de.girocrab.app.model.SplitPart
import de.girocrab.app.model.ownAccountFor
import de.girocrab.app.ui.theme.LocalGiroColors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.abs

private val LongDate: DateTimeFormatter = DateTimeFormatter.ofPattern("d. MMMM yyyy", Locale.GERMANY)

/** SEPA purpose keys (EREF+/MREF+/CRED+/SVWZ+) split out of the raw purpose text. */
data class SepaFields(
    val endToEnd: String?,
    val mandate: String?,
    val creditorId: String?,
    val purpose: String,
)

private val sepaKey = Regex("""(EREF|MREF|CRED|SVWZ|KREF|ABWA|IBAN|BIC)\+""")

fun parseSepaFields(raw: String): SepaFields {
    val hits = sepaKey.findAll(raw).toList()
    if (hits.isEmpty()) return SepaFields(null, null, null, raw.trim())
    val map = mutableMapOf<String, String>()
    hits.forEachIndexed { i, m ->
        val end = hits.getOrNull(i + 1)?.range?.first ?: raw.length
        map[m.groupValues[1]] = raw.substring(m.range.last + 1, end).trim()
    }
    val head = raw.substring(0, hits.first().range.first).trim()
    val purpose = map["SVWZ"] ?: head.ifBlank { raw.trim() }
    return SepaFields(
        endToEnd = map["EREF"]?.takeIf { it.isNotBlank() && it != "NOTPROVIDED" },
        mandate = map["MREF"]?.takeIf { it.isNotBlank() },
        creditorId = map["CRED"]?.takeIf { it.isNotBlank() },
        purpose = purpose,
    )
}


private fun centsToInput(c: Long): String {
    val sign = if (c < 0) "-" else ""
    val a = abs(c)
    return "%s%d,%02d".format(sign, a / 100, a % 100)
}

private fun copyToClipboard(ctx: Context, label: String, text: String) {
    val cm = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
    cm.setPrimaryClip(ClipData.newPlainText(label, text))
    Toast.makeText(ctx, "$label kopiert", Toast.LENGTH_SHORT).show()
}

/**
 * Booking detail bottom sheet: counterparty, IBAN, dates, SEPA references, transfer banner (#574),
 * category/tag pickers, note, documents and the split editor (#654, mixed-sign splits allowed).
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun BookingDetailSheet(
    booking: Booking,
    state: AppUiState,
    vm: AppViewModel,
    onDismiss: () -> Unit,
    onEditManualBooking: ((Booking) -> Unit)? = null,
) {
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val ctx = LocalContext.current
    val masked = state.privacyMode
    val account = state.data.accounts.firstOrNull { it.id == booking.accountId }
    // 4.8b: nur ein Logo zeigen, das zur aktuellen Domain dieser Buchung gehört.
    val bookingLogo = state.merchantLogo?.takeIf { it.domain == booking.merchantDomain.trim() }
    val sepa = remember(booking.purpose) { parseSepaFields(booking.purpose) }
    // Der Sheet-Aufrufer kann den ursprünglich geöffneten Stand halten; nach einer
    // Textkorrektur zählt der aktuelle Snapshot (CodeRabbit #3738).
    val currentBooking = state.data.bookings.firstOrNull { it.id == booking.id } ?: booking
    val recurringSeries = remember(
        currentBooking.id,
        currentBooking.recurrenceKey,
        currentBooking.amountCents,
        state.recurring,
    ) { recurringSeriesFor(currentBooking, state.recurring) }
    // #3148: eine Kategorie auf einer Splitbuchung entfernt die Teile. Erst nachfragen.
    var pendingSplitCategory by remember(booking.id) { mutableStateOf<PendingSplitCategory?>(null) }
    // 4.5a: Gegenpartei/Verwendungszweck korrigieren (iOS `TextEditButton`).
    var textEditing by remember(booking.id) { mutableStateOf(false) }
    var draftCounterparty by remember(booking.id) { mutableStateOf(booking.counterparty) }
    var draftPurpose by remember(booking.id) { mutableStateOf(booking.purpose) }
    // 4.5b: Bearbeiten/Löschen nur für Offline-Konten, nicht archiviert (iOS `isManuallyEditable`).
    var confirmDelete by remember(booking.id) { mutableStateOf(false) }
    val manuallyEditable = vm.isManuallyEditable(booking)
    val chooseCategory: (String?) -> Unit = { id ->
        // Die Sheet-Buchung ist der Ursprungsstand; nach dem Speichern einer Aufteilung steht
        // der aktuelle Stand im ViewModel (#3471 review).
        val current = state.data.bookings.firstOrNull { it.id == booking.id } ?: booking
        if (current.splits.isEmpty()) vm.setCategory(booking.id, id)
        else pendingSplitCategory = PendingSplitCategory(id)
    }

    // #2211: the core says whether and why a booking is a transfer. The sheet renders that
    // cause and only resolves the account *name* for display — it no longer decides anything.
    val transferCause = booking.transferCause
    val transferTarget = remember(booking, state.data.accounts, transferCause) {
        if (transferCause != TransferCause.OwnAccount) {
            null
        } else {
            ownAccountFor(booking.counterpartyIban, state.data.accounts, booking.accountId)
        }
    }

    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheetState) {
        Column(
            Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .navigationBarsPadding()
                .padding(horizontal = 16.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            // The root snackbar draws behind this sheet's own window, so a rejected write has to be
            // shown here as well — otherwise the very case this path is about stays invisible.
            state.error?.let { message ->
                Row(
                    Modifier.fillMaxWidth()
                        .clip(MaterialTheme.shapes.medium)
                        .background(MaterialTheme.colorScheme.errorContainer)
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        message,
                        Modifier.weight(1f),
                        color = MaterialTheme.colorScheme.onErrorContainer,
                        style = MaterialTheme.typography.bodySmall,
                    )
                    TextButton(onClick = { vm.clearError() }) { Text("OK") }
                }
            }
            // Header
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Box(
                    Modifier.size(44.dp).clip(CircleShape).background(MaterialTheme.colorScheme.primary.copy(alpha = 0.15f)),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        if (masked) "•" else bookingInitial(booking),
                        fontWeight = FontWeight.Bold,
                        color = MaterialTheme.colorScheme.primary,
                    )
                }
            Column {
                Text(
                    if (masked) "••••••" else bookingDetailTitle(booking),
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    formatMoney(booking.amountCents, booking.currency, masked),
                    style = MaterialTheme.typography.headlineSmall,
                    color = if (booking.amountCents >= 0) LocalGiroColors.current.positive else MaterialTheme.colorScheme.onSurface,
                )
                account?.let {
                    Text(
                        "${it.bankName} · ${it.name}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            }

            // 4.8b: Domain des Händlers samt Logo (iOS `MerchantDomainRow`), auch zum Setzen und
            // Entfernen einer manuellen Zuordnung; im Privatmodus maskiert.
            if (booking.merchantKey.isNotBlank() || booking.merchantDomain.isNotBlank()) {
                MerchantDomainRow(
                    domain = booking.merchantDomain,
                    domainSource = booking.merchantDomainSource,
                    isPerson = booking.merchantIsPerson,
                    logo = bookingLogo,
                    masked = masked,
                    editable = state.vaultState == VaultState.Own && booking.merchantKey.isNotBlank(),
                    onSetDomain = { vm.setMerchantDomain(booking.merchantKey, it) },
                )
            }

            // Geprüft
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(
                    selected = booking.checked,
                    onClick = { vm.toggleBookingChecked(booking.id) },
                    label = { Text(if (booking.checked) "Geprüft" else "Als geprüft markieren") },
                    leadingIcon = { Icon(Icons.Filled.Check, null, Modifier.size(16.dp)) },
                )
            }
            if (manuallyEditable) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(
                        onClick = { onEditManualBooking?.invoke(booking) },
                        enabled = onEditManualBooking != null,
                    ) {
                        Icon(Icons.Filled.Edit, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.size(6.dp))
                        Text("Buchung bearbeiten")
                    }
                    OutlinedButton(onClick = { confirmDelete = true }) {
                        Icon(Icons.Filled.Delete, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.size(6.dp))
                        Text("Löschen")
                    }
                }
                if (confirmDelete) {
                    AlertDialog(
                        onDismissRequest = { confirmDelete = false },
                        title = { Text("Buchung löschen?") },
                        text = { Text("Die Buchung wird gelöscht; der Kontosaldo wird neu berechnet.") },
                        confirmButton = {
                            TextButton(onClick = {
                                confirmDelete = false
                                vm.deleteManualBooking(booking.id)
                                onDismiss()
                            }) { Text("Löschen") }
                        },
                        dismissButton = {
                            TextButton(onClick = { confirmDelete = false }) { Text("Abbrechen") }
                        },
                    )
                }
            }
            transferCause?.let { cause ->
                TransferBanner(
                    cause = cause,
                    ownAccountName = transferTarget?.name,
                    masked = masked,
                )
            }

            // Details
            Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.4f))) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    account?.iban?.let { iban ->
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text("IBAN (Konto)", style = MaterialTheme.typography.labelSmall)
                                Text(if (masked) "•••• •••• ••••" else formatIban(iban), style = MaterialTheme.typography.bodyMedium)
                            }
                            if (!masked) {
                                IconButton(onClick = { copyToClipboard(ctx, "IBAN", iban.replace(" ", "")) }) {
                                    Icon(Icons.Filled.ContentCopy, contentDescription = "IBAN kopieren")
                                }
                            }
                        }
                    }
                    if (booking.counterpartyIban.isNotBlank()) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text("IBAN (Gegenkonto)", style = MaterialTheme.typography.labelSmall)
                                Text(if (masked) "•••• •••• ••••" else formatIban(booking.counterpartyIban), style = MaterialTheme.typography.bodyMedium)
                            }
                            if (!masked) {
                                IconButton(onClick = { copyToClipboard(ctx, "IBAN", booking.counterpartyIban.replace(" ", "")) }) {
                                    Icon(Icons.Filled.ContentCopy, contentDescription = "Gegenkonto-IBAN kopieren")
                                }
                            }
                        }
                    }
                    DetailRow("Buchungsdatum", booking.bookingDate.format(LongDate))
                    DetailRow("Valuta", booking.valueDate.format(LongDate))
                    DetailRow("Buchungsart", if (booking.amountCents >= 0) "Gutschrift" else "Lastschrift / Zahlung")
                    if (booking.counterparty.isNotBlank() && booking.counterparty != bookingDetailTitle(booking)) {
                        DetailRow("Gegenpartei", booking.counterparty, masked)
                    }
                    (sepa.endToEnd ?: booking.reference)?.let { DetailRow("End-to-End-Referenz", it, masked) }
                    sepa.mandate?.let { DetailRow("Mandatsreferenz", it, masked) }
                    sepa.creditorId?.let { DetailRow("Gläubiger-ID", it, masked) }
                }
            }

            // 4.5: als wiederkehrend markieren / Turnus ändern (iOS `RecurringCard`).
            RecurringCard(
                booking = currentBooking,
                series = recurringSeries,
                masked = masked,
                onSetInterval = { vm.markBookingRecurring(currentBooking.id, it) },
                onSaveCustomDates = { dates ->
                    vm.markBookingRecurring(currentBooking.id, RecurrenceInterval.Custom, dates)
                },
                onReset = vm::resetRecurring,
                onIgnore = vm::ignoreRecurring,
                pending = state.recurringPending,
                recurringError = state.recurringError,
            )

            Column {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        "Verwendungszweck",
                        Modifier.weight(1f),
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    IconButton(onClick = {
                        draftCounterparty = booking.counterparty
                        draftPurpose = booking.purpose
                        textEditing = true
                    }) {
                        Icon(Icons.Filled.Edit, contentDescription = "Text bearbeiten")
                    }
                }
                Text(
                    if (masked) "••••••••••••" else sepa.purpose.ifBlank { "–" },
                    style = MaterialTheme.typography.bodyMedium,
                )
            }

            // iOS `RawDataCard` (BookingDetailView.swift): der Buchungstext ist eine zusätzliche
            // lesende Zeile, nie ein eigenes Eingabefeld — korrigiert werden Gegenpartei und Zweck.
            if (booking.bookingText.isNotBlank()) {
                Column {
                    Text(
                        "Buchungstext",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Text(
                        if (masked) "••••••••••••" else booking.bookingText,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }
            }

            // 4.8a: Händler-Historie aus dem Kern (`merchant_history`) statt lokaler Zählung.
            state.merchantHistory
                ?.takeIf { it.bookingId == booking.id && it.merchantKey == booking.merchantKey }
                ?.let { historyState ->
                    MerchantHistorySection(
                        state = historyState,
                        booking = booking,
                        masked = masked,
                        accountCurrency = state.data.accounts.firstOrNull { it.id == booking.accountId }?.currency
                            ?: booking.currency,
                    )
                }

            HorizontalDivider()

            CategorySuggestion(booking, state, chooseCategory)

            CategorySelector(
                categories = state.data.categories,
                selectedId = booking.categoryId,
                byRule = booking.categoryByRule,
                onSelect = chooseCategory,
            )

            TagSection(
                booking = booking,
                state = state,
                vm = vm,
            )

            NoteField(booking = booking, onSave = { vm.setNote(booking.id, it) })
            pendingSplitCategory?.let { pending ->
                AlertDialog(
                    onDismissRequest = { pendingSplitCategory = null },
                    title = { Text("Aufteilung entfernen?") },
                    text = {
                        Text(
                            "Diese Buchung ist aufgeteilt. Eine Kategorie zu setzen löscht alle " +
                                "Teile und speichert die Kategorie für die ganze Buchung.",
                        )
                    },
                    confirmButton = {
                        TextButton(onClick = {
                            vm.setCategory(booking.id, pending.id)
                            pendingSplitCategory = null
                        }) { Text("Kategorie setzen") }
                    },
                    dismissButton = {
                        TextButton(onClick = { pendingSplitCategory = null }) { Text("Abbrechen") }
                    },
                )
            }

            if (textEditing) {
                AlertDialog(
                    onDismissRequest = { textEditing = false },
                    title = { Text("Text bearbeiten") },
                    text = {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(
                                "Gegenpartei",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            OutlinedTextField(
                                value = if (masked) "••••••" else draftCounterparty,
                                onValueChange = { if (!masked) draftCounterparty = it },
                                singleLine = true,
                                modifier = Modifier.fillMaxWidth(),
                            )
                            Text(
                                "Verwendungszweck",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            OutlinedTextField(
                                value = if (masked) "••••••" else draftPurpose,
                                onValueChange = { if (!masked) draftPurpose = it },
                                minLines = 3,
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                    },
                    confirmButton = {
                        TextButton(onClick = {
                            vm.updateTransactionText(booking.id, draftCounterparty, draftPurpose)
                            textEditing = false
                        }) { Text("Speichern") }
                    },
                    dismissButton = {
                        TextButton(onClick = { textEditing = false }) { Text("Abbrechen") }
                    },
                )
            }

            HorizontalDivider()

            // Nach dem Ersetzen einer Aufteilung müssen die gemerkten Entwurfszeilen weg;
            // sonst speichert ein weiterer Tap gelöschte UUIDs (#3471 review).
            key(booking.splits.size) {
                SplitEditor(
                    booking = booking,
                    categories = state.data.categories,
                    masked = masked,
                    onSave = { vm.setSplits(booking.id, it) },
                )
            }

            Spacer(Modifier.size(16.dp))
        }
    }
}

/** #664/#832: category suggestion from core history (`suggest_categories`), 1-tap apply. */
@Composable
fun CategorySuggestion(booking: Booking, state: AppUiState, onApply: (String) -> Unit) {
    if (booking.categoryId != null || booking.splits.isNotEmpty()) return
    val suggestion = state.categorySuggestions[booking.id] ?: return
    val name = state.data.categories.firstOrNull { it.id == suggestion.categoryId }?.name ?: return
    Column {
        AssistChip(onClick = { onApply(suggestion.categoryId) }, label = { Text("⟲ Vorschlag übernehmen: $name") })
        Text(suggestion.reasonText(), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

private fun merchantDomainSourceLabel(source: String): String = when (source) {
    "dictionary" -> "Wörterbuch"
    "company" -> "Firmenname"
    "person" -> "Privatperson"
    "override" -> "manuell"
    else -> "erkannt"
}

/**
 * 4.8b: Dekodiert ein Logo für die 28-dp-Zeile. Zuerst werden nur die Maße gelesen; unplausible
 * Maße (> 4096 px) werden verworfen und größere Bilder vor dem Dekodieren herunterskaliert
 * (`inSampleSize`), damit ein kleines komprimiertes Bild keinen riesigen Bitmap erzeugen kann
 * (#928).
 */
private fun decodeLogoBitmap(data: ByteArray): ImageBitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(data, 0, data.size, bounds)
    val width = bounds.outWidth
    val height = bounds.outHeight
    if (width <= 0 || height <= 0 || width > 4096 || height > 4096) return null
    var sample = 1
    while (width / sample > 128 || height / sample > 128) sample *= 2
    val options = BitmapFactory.Options().apply { inSampleSize = sample }
    return BitmapFactory.decodeByteArray(data, 0, data.size, options)?.asImageBitmap()
}

/**
 * 4.8b: Domain-Zeile des Händlers (iOS `MerchantDomainRow`): zeigt Domain und Quelle, das
 * geladene Logo, und erlaubt das Setzen oder Entfernen der manuellen Zuordnung (`setMerchantDomain`).
 * [masked] verdeckt Domain und Logo wie überall im Datenschutzmodus; ein Logofehler bleibt sichtbar.
 */
@Composable
fun MerchantDomainRow(
    domain: String,
    domainSource: String = "",
    isPerson: Boolean = false,
    logo: MerchantLogoState? = null,
    masked: Boolean = false,
    editable: Boolean = true,
    onSetDomain: (String?) -> Unit = {},
) {
    var editing by remember(domain) { mutableStateOf(false) }
    var text by remember(domain) { mutableStateOf(domain) }
    // Dekodieren läuft auf `Dispatchers.Default` und höchstens in Anzeigegröße: ein großes oder
    // präpariertes Bild darf weder den Frame blockieren noch einen Riesen-Bitmap allozieren
    // (#928, #938).
    // Das Ergebnis trägt die Byte-Identität mit, für die es dekodiert wurde: `produceState`
    // merkt sich seinen Wert ohne den Key (Compose 1.8.3), daher würde während eines
    // Domain-/Logo-Wechsels sonst kurz das alte Bild unter der neuen Domain erscheinen (#957).
    val decodedLogo by produceState<Pair<ByteArray, ImageBitmap?>?>(initialValue = null, logo) {
        value = null
        val data = logo?.bytes ?: return@produceState
        val bitmap = withContext(Dispatchers.Default) {
            runCatching { decodeLogoBitmap(data) }.getOrNull()
        }
        value = data to bitmap
    }
    val logoBitmap = decodedLogo
        ?.takeIf { it.first === logo?.bytes }
        ?.second
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (editing) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                OutlinedTextField(
                    value = if (masked) "••••••" else text,
                    onValueChange = { if (!masked) text = it },
                    singleLine = true,
                    enabled = !masked,
                    placeholder = { Text("z. B. enbw.com") },
                    modifier = Modifier.weight(1f),
                )
                TextButton(onClick = {
                    if (!masked) {
                        onSetDomain(text.trim().ifEmpty { null })
                        editing = false
                    }
                }) { Text("Logo laden") }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                if (domainSource == "override") {
                    TextButton(
                        onClick = {
                            if (!masked) {
                                onSetDomain(null)
                                editing = false
                            }
                        },
                        enabled = !masked,
                    ) { Text("Automatische Erkennung wiederherstellen") }
                }
                TextButton(onClick = { editing = false }) { Text("Abbrechen") }
            }
        } else {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                val bitmap = logoBitmap
                if (bitmap != null && !masked) {
                    Image(
                        bitmap = bitmap,
                        contentDescription = if (masked) null else "Logo $domain",
                        contentScale = ContentScale.Fit,
                        modifier = Modifier
                            .size(28.dp)
                            .clip(RoundedCornerShape(6.dp))
                            .background(Color.White)
                            .padding(3.dp),
                    )
                } else {
                    Icon(
                        Icons.Filled.Language,
                        contentDescription = null,
                        modifier = Modifier.size(16.dp),
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Text(
                    text = when {
                        // Im Datenschutzmodus darf auch die Person-Kennzeichnung einer leeren
                        // Domain nicht verraten, wie die Gegenpartei eingeordnet ist (#977).
                        masked -> "••••••"
                        domain.isBlank() ->
                            if (isPerson) "Privatperson – kein Logo" else "Domain festlegen"
                        else -> domain
                    },
                    style = MaterialTheme.typography.bodySmall,
                )
                if (!masked && domain.isNotBlank()) {
                    Text(
                        "· ${merchantDomainSourceLabel(domainSource)}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                if (editable) {
                    IconButton(
                        onClick = {
                            text = domain
                            editing = true
                        },
                        enabled = !masked,
                    ) {
                        Icon(
                            Icons.Filled.Edit,
                            contentDescription = "Domain bearbeiten",
                            modifier = Modifier.size(16.dp),
                        )
                    }
                }
            }
        }
        if (logo?.loading == true) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                CircularProgressIndicator(
                    modifier = Modifier.size(14.dp),
                    strokeWidth = 2.dp,
                )
                Text(
                    "Logo wird geladen …",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        logo?.error?.let { message ->
            Text(
                if (masked) "••••••••" else message,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error,
            )
        }
    }
}

/**
 * 4.8a: Händler-Historie aus dem Kern (`MerchantHistoryCard` in iOS): Anzahl, Summe, Ø Betrag und
 * Zeitraum über alle Konten; hat das eigene Konto weniger Buchungen, steht es zusätzlich darunter.
 * Beträge maskiert [masked] wie anderswo im Datenschutzmodus.
 */
@Composable
fun MerchantHistoryCard(
    history: MerchantHistory,
    masked: Boolean,
    accountCurrency: String = "EUR",
    merchantDomain: String = "",
) {
    val all = history.all
    val own = history.account
    // `history.all` rechnet der Kern in EUR; `history.account` in der Kontowährung.
    // Bei fremder Kontowährung ist `own` eine eigene, nicht verschachtelte Menge und darf
    // trotz gleicher/kleinerer Zahl stehen.
    val showOwn = own.count > 0 &&
        (own.count < all.count || !accountCurrency.equals("EUR", ignoreCase = true))
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.4f))) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Händler-Historie", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
            if (all.name.isNotBlank()) {
                Text(if (masked) "••••••" else all.name, style = MaterialTheme.typography.bodyMedium)
            }
            if (merchantDomain.isNotBlank()) {
                Text(
                    if (masked) "••••••" else merchantDomain,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            // `history.all` rechnet der Kern in EUR; `history.account` in der Kontowährung.
            HistoryRows("Alle Konten", all, masked, "EUR")
            if (showOwn) {
                HorizontalDivider()
                HistoryRows("Dieses Konto", own, masked, accountCurrency)
            }
        }
    }
}

@Composable
private fun HistoryRows(label: String, stats: MerchantTally, masked: Boolean, currency: String) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        DetailRow("Buchungen", "${stats.count}×")
        DetailRow("Summe", formatMoney(stats.totalCents, currency, masked))
        DetailRow("Ø Betrag", formatMoney(stats.averageCents, currency, masked))
        DetailRow("Zeitraum", merchantHistoryPeriod(stats))
    }
}

@Composable
private fun MerchantHistorySection(
    state: MerchantHistoryState,
    booking: Booking,
    masked: Boolean,
    accountCurrency: String,
) {
    val history = state.history
    when {
        history != null -> MerchantHistoryCard(
            history = history,
            masked = masked,
            accountCurrency = accountCurrency,
            merchantDomain = booking.merchantDomain,
        )
        state.error != null -> Card(
            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer),
        ) {
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("Händler-Historie", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                Text(
                    if (masked) "••••••••" else state.error,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onErrorContainer,
                )
            }
        }
        state.loading -> Text(
            "Händler-Historie wird geladen …",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        // Ohne Kern (Demo) oder ohne Händlerschlüssel bleibt die Stelle leer — keine erfundene Historie.
    }
}

@Composable
private fun TransferBanner(cause: TransferCause, ownAccountName: String?, masked: Boolean) {
    val reason = when (cause) {
        TransferCause.OwnAccount -> ownAccountName?.let { "Gegenkonto „$it“ gehört zu Ihren eigenen Konten." }
            ?: "Die Gegenpartei ist eines Ihrer eigenen Konten."
        TransferCause.NeutralCategory -> "Die Kategorie hat die Rolle „neutral“."
        TransferCause.CardSettlement -> "Kreditkartenabrechnung — der Betrag gleicht die Karte aus."
        TransferCause.PaymentServicePair -> "Aufladung oder Auszahlung zu einem Zahlungsdienst."
        TransferCause.LoanOutsideView -> "Gehört zu einem Darlehen, das gerade ausgeblendet ist."
        TransferCause.TextHint -> "Der Verwendungszweck enthält einen Umbuchungs-Hinweis."
    }
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.secondaryContainer)) {
        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Icon(Icons.Filled.SwapHoriz, contentDescription = null)
            Column {
                Text("⇄ Als Umbuchung erkannt …", fontWeight = FontWeight.SemiBold)
                Text(
                    if (masked) "••••••••" else reason,
                    style = MaterialTheme.typography.bodySmall,
                )
                Text(
                    "Umbuchungen zählen nicht zu Einnahmen und Ausgaben.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSecondaryContainer.copy(alpha = 0.7f),
                )
            }
        }
    }
}

@Composable
private fun DetailRow(label: String, value: String, masked: Boolean = false) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(label, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Spacer(Modifier.size(12.dp))
        Text(if (masked) "••••••" else value, style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun SectionLabel(text: String) {
    Text(text, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
}

private data class PendingSplitCategory(val id: String?)

@Composable
private fun CategorySelector(
    categories: List<Category>,
    selectedId: String?,
    byRule: Boolean,
    onSelect: (String?) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    val selected = categories.firstOrNull { it.id == selectedId }
    Column {
        SectionLabel("Kategorie")
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(onClick = { open = true }) {
                Text(selected?.name ?: "Keine Kategorie")
            }
            if (showRuleBadge(byRule, selected != null)) {
                RuleOriginBadge()
            }
            DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                DropdownMenuItem(text = { Text("Keine Kategorie") }, onClick = { onSelect(null); open = false })
                categories.sortedWith(compareBy({ it.parentId ?: it.id }, { it.parentId != null }, { it.name }))
                    .forEach { c ->
                        DropdownMenuItem(
                            text = { Text((if (c.parentId != null) "   ↳ " else "") + c.name) },
                            onClick = { onSelect(c.id); open = false },
                        )
                    }
            }
        }
    }
}

internal fun showRuleBadge(byRule: Boolean, hasSelectedCategory: Boolean): Boolean =
    byRule && hasSelectedCategory

internal fun ruleBadgeLabel(): String = "per Regel"

/** Reine Herkunftsanzeige: keine AssistChip mit leerem onClick (Ripple/Fokus ohne Aktion). */
@Composable
private fun RuleOriginBadge() {
    val colors = AssistChipDefaults.assistChipColors()
    Surface(
        modifier = Modifier.heightIn(min = AssistChipDefaults.Height),
        shape = AssistChipDefaults.shape,
        color = colors.containerColor,
        contentColor = colors.labelColor,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
    ) {
        Box(
            modifier = Modifier.padding(horizontal = 12.dp),
            contentAlignment = Alignment.CenterStart,
        ) {
            Text(ruleBadgeLabel(), style = MaterialTheme.typography.labelLarge)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun TagSection(booking: Booking, state: AppUiState, vm: AppViewModel) {
    var newTag by remember { mutableStateOf("") }
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        SectionLabel("Tags")
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            state.data.tags.forEach { t ->
                FilterChip(
                    selected = t.id in booking.tagIds,
                    onClick = { vm.toggleTag(booking.id, t.id) },
                    label = { Text("#${t.name}") },
                    trailingIcon = if (t.id in booking.tagIds) {
                        { Icon(Icons.Filled.Close, contentDescription = "Tag entfernen", modifier = Modifier.size(16.dp)) }
                    } else null,
                )
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedTextField(
                value = newTag,
                onValueChange = { newTag = it },
                singleLine = true,
                label = { Text("Neuer Tag") },
                modifier = Modifier.weight(1f),
            )
            IconButton(
                enabled = newTag.isNotBlank(),
                onClick = {
                    val name = newTag.trim()
                    val existing = state.data.tags.firstOrNull { it.name.equals(name, true) }
                    if (existing != null) {
                        if (existing.id !in booking.tagIds) vm.toggleTag(booking.id, existing.id)
                    } else {
                        vm.addTag(name)
                        // The new tag is the last one added; attach it on the next state emission.
                        vm.state.value.data.tags.lastOrNull { it.name == name }?.let { vm.toggleTag(booking.id, it.id) }
                    }
                    newTag = ""
                },
            ) { Icon(Icons.Filled.Add, contentDescription = "Tag hinzufügen") }
        }
    }
}

@Composable
private fun NoteField(booking: Booking, onSave: (String) -> Unit) {
    var text by remember(booking.id) { mutableStateOf(booking.note) }
    // Like the Apple client (`BookingDetailView.save()` on focus loss): the note reaches the core
    // when the field is left, not per keystroke — a write plus a full reload per character would
    // fight with the typing. Closing the sheet saves too, so nothing typed is lost.
    val commit = { if (text != booking.note) onSave(text) }
    DisposableEffect(booking.id) { onDispose { commit() } }
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        SectionLabel("Notiz")
        OutlinedTextField(
            value = text,
            onValueChange = { text = it },
            modifier = Modifier
                .fillMaxWidth()
                .onFocusChanged { if (!it.isFocused) commit() },
            minLines = 2,
            placeholder = { Text("Notiz hinzufügen …") },
        )
    }
}

private class SplitDraft(categoryId: String?, amount: String, note: String, val uuid: String = "") {
    var amount by mutableStateOf(amount)
    var note by mutableStateOf(note)
    var categoryId2 by mutableStateOf(categoryId)
}

/** #654: multi-line split editor; parts may have mixed signs but must sum to the booking amount. */
@Composable
private fun SplitEditor(
    booking: Booking,
    categories: List<Category>,
    masked: Boolean,
    onSave: (List<SplitPart>) -> Unit,
) {
    val rows = remember(booking.id) {
        mutableStateListOf<SplitDraft>().apply {
            booking.splits.forEach {
                add(SplitDraft(it.categoryId, centsToInput(it.amountCents), it.note, it.uuid))
            }
        }
    }
    val parsed = rows.map { parseCents(it.amount) }
    val valid = parsed.all { it != null }
    val sum = parsed.filterNotNull().sum()
    val remaining = booking.amountCents - sum
    val canSave = rows.isEmpty() && booking.splits.isNotEmpty() ||
        (rows.size >= 2 && valid && remaining == 0L)

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionLabel("Buchung aufteilen")
        Text(
            "Teilbeträge dürfen unterschiedliche Vorzeichen haben; die Summe muss dem Buchungsbetrag entsprechen.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        rows.forEachIndexed { idx, row ->
            Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.4f))) {
                Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        var open by remember { mutableStateOf(false) }
                        OutlinedButton(onClick = { open = true }, modifier = Modifier.weight(1f)) {
                            Text(categories.firstOrNull { it.id == row.categoryId2 }?.name ?: "Kategorie", maxLines = 1)
                        }
                        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                            DropdownMenuItem(text = { Text("Keine Kategorie") }, onClick = { row.categoryId2 = null; open = false })
                            categories.forEach { c ->
                                DropdownMenuItem(text = { Text(c.name) }, onClick = { row.categoryId2 = c.id; open = false })
                            }
                        }
                        OutlinedTextField(
                            value = if (masked) "•••" else row.amount,
                            onValueChange = { if (!masked) row.amount = it },
                            singleLine = true,
                            label = { Text("Betrag") },
                            isError = parseCents(row.amount) == null,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Text),
                            modifier = Modifier.weight(1f),
                        )
                        IconButton(onClick = { rows.removeAt(idx) }) {
                            Icon(Icons.Filled.Delete, contentDescription = "Teil entfernen")
                        }
                    }
                    OutlinedTextField(
                        value = row.note,
                        onValueChange = { row.note = it },
                        singleLine = true,
                        label = { Text("Notiz (optional)") },
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            OutlinedButton(onClick = {
                val rest = if (rows.isEmpty()) booking.amountCents else remaining
                rows.add(SplitDraft(booking.categoryId, centsToInput(rest), ""))
                if (rows.size == 1) rows.add(SplitDraft(null, centsToInput(0), ""))
            }) {
                Icon(Icons.Filled.Add, null)
                Spacer(Modifier.size(6.dp))
                Text("Teil hinzufügen")
            }
            if (rows.isNotEmpty()) {
                Text(
                    if (remaining == 0L) "Summe stimmt" else "Rest: ${formatMoney(remaining, booking.currency, masked)}",
                    style = MaterialTheme.typography.bodySmall,
                    color = if (remaining == 0L) LocalGiroColors.current.positive else MaterialTheme.colorScheme.error,
                )
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(
                enabled = canSave,
                onClick = {
                    // `uuid` der bestehenden Teile geht mit: der Kern hält daran Verknüpfungen fest
                    // (z. B. Erstattungen), ein neuer Teil hat eine leere.
                    onSave(
                        rows.mapIndexed { i, r ->
                            SplitPart(r.categoryId2, parsed[i] ?: 0L, r.note.trim(), r.uuid)
                        },
                    )
                },
            ) { Text("Aufteilung speichern") }
            if (booking.splits.isNotEmpty() || rows.isNotEmpty()) {
                TextButton(onClick = { rows.clear(); onSave(emptyList()) }) { Text("Aufteilung aufheben") }
            }
        }
    }
}
