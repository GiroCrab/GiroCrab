package de.girocrab.app.ui.screens

import de.girocrab.app.security.CoreBuiltinMerchant
import de.girocrab.app.model.AutoSync
import de.girocrab.app.model.VaultState
import de.girocrab.app.model.SyncSchedule
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import uniffi.girocrab_core.BankAccessMode
import uniffi.girocrab_core.BankSearchResult
import uniffi.girocrab_core.ConnectorKind as CoreConnectorKind
import uniffi.girocrab_core.searchBanks
import android.content.Intent
import android.graphics.BitmapFactory
import android.net.Uri
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.ui.Alignment
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.ui.window.DialogProperties
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.background
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.Password
import androidx.compose.material.icons.filled.Schedule
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Sync
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorType
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRow
import androidx.compose.material3.ScrollableTabRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.Announcement
import de.girocrab.app.model.AppViewModel
import de.girocrab.app.model.LanguageChoice
import de.girocrab.app.model.MergeUiState
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.BankConnection
import de.girocrab.app.model.VaultManagementState
import de.girocrab.app.security.ManagedVault
import de.girocrab.app.model.TanChoice
import de.girocrab.app.model.TanMethod
import de.girocrab.app.security.ChallengeKind
import de.girocrab.app.security.SyncChallenge
import de.girocrab.app.model.ConnectorKind
import de.girocrab.app.model.Category
import de.girocrab.app.model.CategoryRole
import de.girocrab.app.model.CategoryRoleChoice
import de.girocrab.app.model.MatchKind
import de.girocrab.app.model.Rule
import de.girocrab.app.model.RuleField
import de.girocrab.app.model.VaultSetting
import java.time.format.DateTimeFormatter
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

// ---------------------------------------------------------------------------------------------
// Add Bank assistant (#789)
// ---------------------------------------------------------------------------------------------

enum class BankAccess(val label: String, val hint: String) {
    FinTS("FinTS", "Direkt zur Bank, ohne Anmeldung bei Dritten (empfohlen)."),
    Psd2("PSD2 (Enable Banking)", "Über einen Zugangsdienst; Freigabe in der Bank-App."),
}

data class BankEntry(val name: String, val blz: String, val ways: Set<BankAccess>)

/** Small built-in directory; the core bridge supplies the full BIC/FinTS directory later. */
val popularBanks = listOf(
    BankEntry("Sparkasse", "", setOf(BankAccess.FinTS, BankAccess.Psd2)),
    BankEntry("Volksbank Raiffeisenbank", "", setOf(BankAccess.FinTS, BankAccess.Psd2)),
    BankEntry("DKB", "12030000", setOf(BankAccess.FinTS, BankAccess.Psd2)),
    BankEntry("ING", "50010517", setOf(BankAccess.FinTS, BankAccess.Psd2)),
    BankEntry("comdirect", "20041111", setOf(BankAccess.FinTS)),
    BankEntry("Commerzbank", "50040000", setOf(BankAccess.FinTS, BankAccess.Psd2)),
    BankEntry("Deutsche Bank", "10070024", setOf(BankAccess.FinTS, BankAccess.Psd2)),
    BankEntry("N26", "10011001", setOf(BankAccess.Psd2)),
    BankEntry("Trade Republic", "", setOf(BankAccess.Psd2)),
)

/**
 * Welche Zugangsarten kann der Anlegen-Dialog für einen Treffer aus dem Kern-Verzeichnis
 * anbieten? FinTS- und eigene-Anbindung-Treffer laufen über FinTS bzw. den Namensschluss,
 * PSD2-Treffer über Enable Banking mit Land und ASPSP aus dem Verzeichnis.
 */
fun directoryRowWays(mode: BankAccessMode): Set<BankAccess> = when (mode) {
    BankAccessMode.FIN_TS -> setOf(BankAccess.FinTS)
    BankAccessMode.OWN_API -> setOf(BankAccess.FinTS)
    BankAccessMode.PSD2 -> setOf(BankAccess.Psd2)
}

/** Nimmt der Anlegen-Dialog diesen Treffer an? Eigene Anbindungen, die die App nicht
 *  bedienen kann (PayPal, bunq, …), fliegen heraus statt beim Anlegen zu scheitern. */
fun pickerAdmits(result: BankSearchResult): Boolean = when (result.mode) {
    BankAccessMode.FIN_TS -> true
    BankAccessMode.PSD2 -> true
    BankAccessMode.OWN_API -> result.connector in setOf(
        CoreConnectorKind.COMDIRECT,
        CoreConnectorKind.TRADE_REPUBLIC,
    )
}

data class BankConnectRequest(
    val bank: BankEntry,
    val access: BankAccess,
    val userId: String,
    val pin: String,
    /** Null whenever the built-in registration is active (#789). */
    val fintsProductId: String?,
    /** Enable-Banking-Angaben aus dem Verzeichnis: ohne Land und ASPSP wäre der
     *  Zugang anonym und der Abruf wüsste nicht, welche Bank gemeint ist (#2848 Review). */
    val aspsp: String = "",
    val country: String = "",
)

/** Der Kern-Connector zu einer Auswahl im Dialog; Sonderfälle vor der Zugangsart. */
fun BankConnectRequest.connector(): ConnectorKind = when {
    bank.name.equals("Trade Republic", true) -> ConnectorKind.TradeRepublic
    bank.name.equals("comdirect", true) -> ConnectorKind.Comdirect
    access == BankAccess.Psd2 -> ConnectorKind.EnableBanking
    else -> ConnectorKind.FinTS
}

/**
 * Three steps: bank -> access -> setup. The FinTS product ID field only exists when the user
 * chose "Own ID" in settings; with the built-in ID it is never asked for (#789).
 */
@Composable
fun AddBankDialog(
    state: AppUiState,
    onDismiss: () -> Unit,
    onConnect: (BankConnectRequest) -> Unit,
    onTryDemo: () -> Unit = {},
) {
    var step by rememberSaveable { mutableStateOf(0) }
    var query by rememberSaveable { mutableStateOf("") }
    var bankName by rememberSaveable { mutableStateOf<String?>(null) }
    // Mit Bankleitzahl aus dem Kern-Verzeichnis: ohne sie würde ein Anmeldename, der bei zwei
    // Sparkassen gleich lautet, nur einen Zugang erzeugen. Leer für Einträge ohne BLZ.
    var bankBlz by rememberSaveable { mutableStateOf("") }
    // Kennzeichnet, wie der Eintrag zustande kam: "" = populäre Liste, sonst der Name des
    // BankAccessMode aus dem Verzeichnis. So schlägt ein Verzeichnis-Treffer ("Deutsche Bank",
    // BLZ 13070000) nicht versehentlich die populäre gleichnamige Bank (BLZ 10070024) nach (#2848 Review).
    var bankMode by rememberSaveable { mutableStateOf("") }
    var bankAspsp by rememberSaveable { mutableStateOf("") }
    var bankCountry by rememberSaveable { mutableStateOf("") }
    var access by rememberSaveable { mutableStateOf(BankAccess.FinTS) }
    var userId by rememberSaveable { mutableStateOf("") }
    // PIN bewusst ohne `rememberSaveable` (#2660 review): der gespeicherte Instance-State landet
    // im Bundle des Systems — eine Bank-PIN gehört dort nicht hin.
    var pin by remember { mutableStateOf("") }
    var productId by rememberSaveable { mutableStateOf(state.fintsProductId) }
    // Treffer aus dem Kern-Verzeichnis (FinTS 2021 Banken + PSD2-Katalog). Nicht saveable:
    // die Suche läuft neu, wenn der Dialog wieder erscheint — ein Bund mit 2000 Banken
    // wäre zu groß.
    var coreHits by remember { mutableStateOf<List<BankSearchResult>>(emptyList()) }

    LaunchedEffect(query) {
        val q = query.trim()
        if (q.isBlank()) {
            coreHits = emptyList()
            return@LaunchedEffect
        }
        delay(150)
        val rows = withContext(Dispatchers.IO) {
            runCatching { searchBanks(q, emptyList(), 8u) }.getOrElse { emptyList() }
        }
        // Der Anlagen-Dialog kann nur die Zugangsarten bedienen, die die App kennt:
        // FinTS (direkt), PSD2 über Enable Banking und die eigenen Anbindungen, die
        // `BankConnectRequest.connector()` aus dem Namen ableiten kann.
        coreHits = rows.filter(::pickerAdmits)
    }

    val bank = bankName?.let { name ->
        when (bankMode) {
            // Aus dem Kern-Verzeichnis gewählt: BLZ und Weg kommen aus dem Treffer selbst,
            // nicht aus der populären Liste (#2848 Review — sonst erhielt "Deutsche Bank"
            // aus dem Verzeichnis die BLZ der populären Eintrags).
            "FIN_TS", "OWN_API" -> BankEntry(name, bankBlz, setOf(BankAccess.FinTS))
            "PSD2" -> BankEntry(name, "", setOf(BankAccess.Psd2))
            else -> popularBanks.firstOrNull { it.name == name }
        }
    }
    val needsProductId = access == BankAccess.FinTS && state.useOwnFintsId
    val canNext = when (step) {
        0 -> bank != null
        1 -> bank != null && access in bank.ways
        // Die PIN ist freiwillig: der erste Abruf nimmt sie mit, gespeichert wird sie nicht
        // (Stufe 3, Schritt 2). Verbindlich ist der Anmeldename.
        else -> userId.isNotBlank() && (!needsProductId || productId.isNotBlank())
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
        modifier = Modifier
            .padding(horizontal = 16.dp, vertical = 24.dp)
            .widthIn(max = 560.dp)
            .fillMaxWidth(),
        title = { Text("Bank hinzufügen") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (state.demoActive) DemoHintBanner()
                when {
                    step == 0 -> {
                        OutlinedTextField(
                            value = query, onValueChange = { query = it }, singleLine = true,
                            leadingIcon = { Icon(Icons.Default.Search, null) },
                            label = { Text("Bank, BLZ oder IBAN suchen …") },
                            modifier = Modifier.fillMaxWidth(),
                        )
                        if (query.isBlank()) {
                            popularBanks.forEach { b ->
                                ListItem(
                                    headlineContent = { Text(b.name, style = MaterialTheme.typography.bodyMedium) },
                                    supportingContent = { Text(b.ways.joinToString(" · ") { it.label }, style = MaterialTheme.typography.bodySmall) },
                                    modifier = Modifier.clickable {
                                        bankName = b.name
                                        bankBlz = b.blz
                                        bankMode = ""
                                        bankAspsp = ""
                                        bankCountry = ""
                                        access = b.ways.first()
                                        // Andere Bank, andere PIN: die zuvor getippte bleibt nicht
                                        // für den ersten Abruf der neuen Bank stehen (#3324 Review).
                                        pin = ""
                                        // Auch hier: ein Klick reicht — die populären Banken
                                        // landen direkt bei den Anmeldedaten.
                                        step = 2
                                    },
                                    colors = androidx.compose.material3.ListItemDefaults.colors(
                                        containerColor = if (b.name == bankName) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent,
                                    ),
                                )
                            }
                        } else {
                            // Echte Suche aus dem Kern: das FinTS-Verzeichnis umfasst jede
                            // Sparkasse und Volksbank einzeln — der Name braucht den Ort.
                            if (coreHits.isEmpty()) {
                                Text(
                                    "Kein Treffer. Suche mit dem vollen Namen („Stadtsparkasse München“) oder der Bankleitzahl.",
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            }
                            coreHits.forEach { hit ->
                                ListItem(
                                    headlineContent = { Text(hit.name, style = MaterialTheme.typography.bodyMedium) },
                                    supportingContent = {
                                        val label = if (hit.mode == BankAccessMode.OWN_API) {
                                            // FinTS wäre hier die falsche Bezeichnung: comdirect und
                                            // Trade Republic laufen über die eigene Anbindung.
                                            "Eigene Schnittstelle"
                                        } else {
                                            directoryRowWays(hit.mode).joinToString(" · ") { it.label }
                                        }
                                        Text(
                                            label + (if (hit.blz.isNotBlank()) " · BLZ ${hit.blz}" else ""),
                                            style = MaterialTheme.typography.bodySmall,
                                        )
                                    },
                                    modifier = Modifier.clickable {
                                        bankName = hit.name
                                        bankBlz = hit.blz
                                        bankMode = hit.mode.name
                                        bankAspsp = hit.aspsp
                                        bankCountry = hit.country
                                        access = if (hit.mode == BankAccessMode.PSD2) BankAccess.Psd2 else BankAccess.FinTS
                                        // Andere Bank, andere PIN: die zuvor getippte bleibt nicht
                                        // für den ersten Abruf der neuen Bank stehen (#3324 Review).
                                        pin = ""
                                        // Ein Treffer Klick genügt: der Weg steht fest, also direkt
                                        // zu den Anmeldedaten. Der Zwischenschritt bleibt über
                                        // „Zurück" erreichbar.
                                        step = 2
                                    },
                                    colors = androidx.compose.material3.ListItemDefaults.colors(
                                        containerColor = if (hit.name == bankName) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent,
                                    ),
                                )
                            }
                        }
                        Text(
                            "Jede Sparkasse und Volksbank ist eine eigene Bank – suche sie über ihren Namen (meist mit Ort).",
                            style = MaterialTheme.typography.bodySmall,
                        )
                        TextButton(onClick = onTryDemo) { Text("Demo-Bank ausprobieren") }
                    }
                    step == 1 -> {
                        Text(bank?.name.orEmpty(), style = MaterialTheme.typography.titleSmall)
                        BankAccess.entries.filter { bank != null && it in bank.ways }.forEach { a ->
                            FilterChip(selected = access == a, onClick = { access = a }, label = { Text(a.label) })
                            Text(a.hint, style = MaterialTheme.typography.bodySmall)
                        }
                        Text("GiroCrab empfiehlt FinTS: direkt zur Bank, ohne Anmeldung bei Dritten.", style = MaterialTheme.typography.bodySmall)
                    }
                    else -> if (access == BankAccess.FinTS) {
                        OutlinedTextField(userId, { userId = it }, label = { Text("Anmeldename") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                        OutlinedTextField(
                            pin, { pin = it }, label = { Text("PIN (wird nicht gespeichert)") }, singleLine = true,
                            visualTransformation = PasswordVisualTransformation(),
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                            supportingText = { Text("Wird nicht gespeichert — der erste Abruf nutzt sie einmal.") },
                            modifier = Modifier.fillMaxWidth(),
                        )
                        if (needsProductId) {
                            OutlinedTextField(
                                productId, { productId = it }, label = { Text("FinTS-Produkt-ID") }, singleLine = true,
                                supportingText = { Text("Eigene ID aus den Einstellungen") },
                                modifier = Modifier.fillMaxWidth(),
                            )
                        } else {
                            if (state.fintsBuiltinAvailable) {
                                Text("FinTS-Registrierung: GiroCrab (integriert) – keine Produkt-ID nötig.", style = MaterialTheme.typography.bodySmall)
                            } else {
                                Text(
                                    "Diese Version enthält keine FinTS-Produktregistrierung — trage deine eigene in den Einstellungen ein.",
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            }
                        }
                    } else {
                        OutlinedTextField(
                            userId, { userId = it }, label = { Text("Anmeldename bei der Bank") },
                            singleLine = true, modifier = Modifier.fillMaxWidth(),
                        )
                        Text(
                            "Die Freigabe läuft bei deiner Bank; der Anmeldename ordnet den Zugang zu.",
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            }
        },
        confirmButton = {
            Button(enabled = canNext, onClick = {
                if (step < 2) {
                    step++
                } else {
                    // Der Zugang wird jetzt wirklich im Tresor angelegt. Konten und Buchungen
                    // kommen mit dem Abruf (Stufe 3, Schritt 2) — bis dahin bleibt die Liste leer.
                    onConnect(
                        BankConnectRequest(
                            bank!!,
                            access,
                            userId.trim(),
                            pin,
                            if (needsProductId) productId.trim() else null,
                            bankAspsp,
                            bankCountry,
                        ),
                    )
                    onDismiss()
                }
            }) { Text(if (step < 2) "Weiter" else "Zugang anlegen") }
        },
        dismissButton = {
            Row {
                if (step > 0) TextButton(onClick = { step-- }) { Text("Zurück") }
                TextButton(onClick = onDismiss) { Text("Abbrechen") }
            }
        },
    )
}

// ---------------------------------------------------------------------------------------------
// Rule editor (#759)
// ---------------------------------------------------------------------------------------------

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RuleEditorDialog(
    state: AppUiState,
    initial: Rule?,
    onDismiss: () -> Unit,
    onSave: (Rule) -> Unit,
    /** Applies just this rule to uncategorized matches, through the core (`apply_rule`). */
    onApplyUncategorized: (Rule) -> Unit,
    /** Asks the core which bookings the draft matches (`preview_rule`). */
    onPreview: (Rule) -> Unit,
) {
    var name by remember { mutableStateOf(initial?.name ?: "Neue Regel") }
    // "0" until the core gives the draft an id; the effect below adopts it after a save or apply.
    var id by remember { mutableStateOf(initial?.id ?: "0") }
    var priority by remember { mutableStateOf(initial?.priority ?: 0) }
    var field by remember { mutableStateOf(initial?.field ?: RuleField.Counterparty) }
    var kind by remember { mutableStateOf(initial?.matchKind ?: MatchKind.Keyword) }
    var pattern by remember { mutableStateOf(initial?.pattern.orEmpty()) }
    var categoryId by remember { mutableStateOf(initial?.categoryId) }
    var tagIds by remember { mutableStateOf(initial?.tagIds ?: emptySet()) }
    var minText by remember { mutableStateOf(initial?.minCents?.let(::centsInput).orEmpty()) }
    var maxText by remember { mutableStateOf(initial?.maxCents?.let(::centsInput).orEmpty()) }

    // A new rule is id 0 in the core's own convention; the ViewModel gives it the next priority.
    // Once the core has saved the draft, its id (and the priority it stored) replace both — a
    // second apply or a save then edits that rule instead of creating a duplicate (#2309 review).
    LaunchedEffect(state.ruleSavedId) {
        state.ruleSavedId?.let { saved ->
            id = saved
            state.data.rules.firstOrNull { it.id == saved }?.let { priority = it.priority }
        }
    }
    val rule = Rule(
        id = id,
        name = name.trim(),
        field = field,
        matchKind = kind,
        // A regex keeps its whitespace like in the core; the keyword list is trimmed.
        pattern = if (kind == MatchKind.Regex) pattern else pattern.trim(),
        categoryId = categoryId,
        tagIds = tagIds,
        enabled = initial?.enabled ?: true,
        minCents = parseBalanceCents(minText),
        maxCents = parseBalanceCents(maxText),
        // Keep what the dialog does not edit, or saving would widen the rule to all accounts.
        caseSensitive = initial?.caseSensitive ?: false,
        accountIds = initial?.accountIds ?: emptySet(),
        priority = priority,
        matchCount = initial?.matchCount ?: 0,
    )
    // The demo snapshot has no core to ask, so it can neither preview nor apply.
    val hasCore = !state.demoActive
    // An unreadable bound must not count as "no bound": the rule would match more than intended.
    val minInvalid = minText.isNotBlank() && rule.minCents == null
    val maxInvalid = maxText.isNotBlank() && rule.maxCents == null
    val boundsInvalid = minInvalid || maxInvalid
    LaunchedEffect(rule, hasCore, boundsInvalid) { if (hasCore && !boundsInvalid) onPreview(rule) }
    val valid = rule.hasAction && rule.hasCondition && rule.name.isNotBlank() && !boundsInvalid

    AlertDialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
        modifier = Modifier
            .padding(horizontal = 16.dp, vertical = 24.dp)
            .widthIn(max = 560.dp)
            .fillMaxWidth(),
        title = { Text(if (initial == null) "Neue Regel" else "Regel bearbeiten") },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    name, { name = it }, label = { Text("Name") }, singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                EnumDropdown("Feld", field, RuleField.entries) { field = it }
                // Expression is the core's own search language; the app cannot evaluate it, but the
                // core can, so a rule that came with one stays editable.
                EnumDropdown("Vergleich", kind, listOf(MatchKind.Keyword, MatchKind.Regex)) { kind = it }
                OutlinedTextField(pattern, { pattern = it }, label = { Text("Muster") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                if (kind == MatchKind.Keyword) {
                    Text(
                        "Mehrere Stichwörter mit | oder Komma trennen; ein leeres Muster trifft nie.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        minText, { minText = it }, label = { Text("Betrag ab") }, singleLine = true, isError = minInvalid,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        maxText, { maxText = it }, label = { Text("Betrag bis") }, singleLine = true, isError = maxInvalid,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal), modifier = Modifier.weight(1f),
                    )
                }
                if (boundsInvalid) {
                    Text(
                        "Bitte einen gültigen Betrag eingeben, z. B. -45,50, oder das Feld leer lassen.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
                // The range is signed like in the core: expenses need negative bounds.
                Text(
                    "Ausgaben sind negativ: z. B. ab -100,00 bis -10,00 für Ausgaben zwischen 10 und 100 €.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Text("Kategorie", style = MaterialTheme.typography.labelMedium)
                Row(Modifier.horizontalScrollCompat(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    state.data.categories.forEach { c ->
                        FilterChip(selected = categoryId == c.id, onClick = { categoryId = c.id }, label = { Text(c.name) })
                    }
                }
                if (state.data.tags.isNotEmpty()) {
                    Text("Tags", style = MaterialTheme.typography.labelMedium)
                    Row(Modifier.horizontalScrollCompat(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        state.data.tags.forEach { t ->
                            FilterChip(
                                selected = t.id in tagIds,
                                onClick = { tagIds = if (t.id in tagIds) tagIds - t.id else tagIds + t.id },
                                label = { Text(t.name) },
                            )
                        }
                    }
                }
                HorizontalDivider()
                when {
                    !hasCore -> Text(
                        "Vorschau und Anwenden sind nur mit dem eigenen Tresor möglich, nicht im Demo-Modus.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    boundsInvalid -> Text("Keine Vorschau, solange ein Betrag ungültig ist.", style = MaterialTheme.typography.bodySmall)
                    state.rulePreviewLoading -> Text("Vorschau läuft …", style = MaterialTheme.typography.bodySmall)
                    state.rulePreviewError != null -> Text(
                        // A half-typed regex is not an app failure: say it here, not in a snackbar.
                        state.rulePreviewError!!,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                    else -> Text(
                        "Vorschau: ${state.rulePreview.size} Treffer (höchstens ${de.girocrab.app.model.AppViewModel.PREVIEW_LIMIT})",
                        style = MaterialTheme.typography.titleSmall,
                    )
                }
                if (!boundsInvalid) state.rulePreview.take(5).forEach {
                    Text(
                        // The rows carry their own currency: a USD booking must not read as "10,00 €"
                        // (#2311 review). The euro sign stays only for EUR.
                        "${it.counterparty} – ${"%.2f".format(it.amountCents / 100.0)} " +
                            if (it.currency == "EUR") "€" else it.currency,
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.alpha(if (state.privacyMode) 0f else 1f),
                    )
                }
                OutlinedButton(
                    enabled = valid && hasCore,
                    onClick = { onApplyUncategorized(rule) },
                ) {
                    // `apply_rule` has no account parameter in the core, so this really is every account.
                    Text("Auf unkategorisierte Treffer anwenden (alle Konten)")
                }
                // A tag-only rule changes tags but sets no category, so "updated" covers both.
                state.ruleApplied?.let { Text("$it Buchungen aktualisiert.", style = MaterialTheme.typography.bodySmall) }
                state.ruleSkipped?.let { Text("Übersprungen: $it.", style = MaterialTheme.typography.bodySmall) }
            }
        },
        confirmButton = { Button(enabled = valid, onClick = { onSave(rule); onDismiss() }) { Text("Speichern") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Abbrechen") } },
    )
}

@Composable
private fun Modifier.horizontalScrollCompat(): Modifier =
    this.then(Modifier.horizontalScroll(rememberScrollState()))

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun <T : Enum<T>> EnumDropdown(label: String, value: T, options: List<T>, onSelect: (T) -> Unit) {
    var open by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(expanded = open, onExpandedChange = { open = it }) {
        OutlinedTextField(
            value = value.name, onValueChange = {}, readOnly = true, label = { Text(label) },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
            modifier = Modifier.menuAnchor().fillMaxWidth(),
        )
        ExposedDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            options.forEach { o -> DropdownMenuItem(text = { Text(o.name) }, onClick = { onSelect(o); open = false }) }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Tag & category managers
// ---------------------------------------------------------------------------------------------

/** Copies with the entries at [a] and [b] swapped; out-of-range indices leave the list as is. */
private fun List<String>.swapped(a: Int, b: Int): List<String> {
    if (a !in indices || b !in indices || a == b) return this
    return toMutableList().also {
        val tmp = it[a]
        it[a] = it[b]
        it[b] = tmp
    }
}

/**
 * Copies with the entry at [from] removed and re-inserted at index [to]. Unlike [swapped], tags
 * hidden by a filter between the moved tag and its visible neighbour keep their relative order;
 * only the moved tag changes position. Out-of-range indices leave the list as is.
 */
private fun List<String>.moved(from: Int, to: Int): List<String> {
    if (from !in indices || to !in indices || from == to) return this
    return toMutableList().also { list ->
        val item = list.removeAt(from)
        list.add(to, item)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun TagManagerDialog(
    state: AppUiState,
    onAdd: (String) -> Unit,
    onDelete: (String) -> Unit,
    onRename: (String, String) -> Unit,
    onMerge: (String, String) -> Unit,
    onColor: (String, Long) -> Unit,
    onReorder: (List<String>) -> Unit,
    onClearError: () -> Unit,
    onDismiss: () -> Unit,
) {
    var name by remember { mutableStateOf("") }
    var onlyNoRule by remember { mutableStateOf(false) }
    var renameFor by remember { mutableStateOf<String?>(null) }
    var renameText by remember { mutableStateOf("") }
    var colorFor by remember { mutableStateOf<String?>(null) }
    var mergeFrom by remember { mutableStateOf<String?>(null) }
    val shown = state.data.tags.filter { t -> !onlyNoRule || state.data.rules.none { t.id in it.tagIds } }
    AlertDialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
        modifier = Modifier
            .padding(horizontal = 16.dp, vertical = 24.dp)
            .widthIn(max = 560.dp)
            .fillMaxWidth(),
        title = { Text("Tags verwalten") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                if (state.error != null) {
                    Text(
                        state.error.orEmpty(),
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodySmall,
                    )
                    TextButton(onClick = onClearError) { Text("Meldung schließen") }
                }
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedTextField(name, { name = it }, label = { Text("Neuer Tag") }, singleLine = true, modifier = Modifier.weight(1f))
                    TextButton(enabled = name.isNotBlank(), onClick = { onAdd(name.trim()); name = "" }) { Text("Erstellen") }
                }
                FilterChip(selected = onlyNoRule, onClick = { onlyNoRule = !onlyNoRule }, label = { Text("Ohne Regel") })
                LazyColumn(Modifier.weight(1f, fill = false)) {
                    items(shown, key = { it.id }) { t ->
                        val uses = state.data.bookings.count { t.id in it.tagIds }
                        val ruleCount = state.data.rules.count { t.id in it.tagIds }
                        val ruleText = if (ruleCount == 0) "Ohne Regel" else if (ruleCount == 1) "1 Regel" else "$ruleCount Regeln"
                        // Die volle Tag-Liste ist die Schreibreihenfolge des Kerns (#4.6a). Bewegt
                        // wird zum sichtbaren Nachbarn (Filter „Ohne Regel“ blendet Tags aus),
                        // nicht zum flachen Nachbarn der vollen Liste. Entfernen und Einfügen
                        // erhält die Reihenfolge der ausgeblendeten Tags; ein Tausch würde sie
                        // gegenüber dem Nachbarn mit umsortieren.
                        val allIds = state.data.tags.map { it.id }
                        val visibleIndex = shown.indexOfFirst { it.id == t.id }
                        val upNeighbour = shown.getOrNull(visibleIndex - 1)?.id
                        val downNeighbour = shown.getOrNull(visibleIndex + 1)?.id
                        val canReorder = state.vaultState == VaultState.Own
                        Column(
                            Modifier
                                .fillMaxWidth()
                                .padding(vertical = 8.dp),
                            verticalArrangement = Arrangement.spacedBy(2.dp),
                        ) {
                            Row(
                                Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Box(Modifier.size(12.dp).background(Color(t.colorHex), CircleShape))
                                Spacer(Modifier.width(10.dp))
                                Column(Modifier.weight(1f)) {
                                    Text(
                                        "#${t.name}",
                                        style = MaterialTheme.typography.bodyLarge,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Text(
                                        "${if (uses == 1) "1 Buchung" else "$uses Buchungen"} · $ruleText",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                                IconButton(
                                    enabled = canReorder && upNeighbour != null,
                                    onClick = {
                                        val from = allIds.indexOf(t.id)
                                        val to = upNeighbour?.let { allIds.indexOf(it) } ?: -1
                                        if (from >= 0 && to >= 0) onReorder(allIds.moved(from, to))
                                    },
                                ) { Icon(Icons.Default.KeyboardArrowUp, "Nach oben", modifier = Modifier.size(20.dp)) }
                                IconButton(
                                    enabled = canReorder && downNeighbour != null,
                                    onClick = {
                                        val from = allIds.indexOf(t.id)
                                        val to = downNeighbour?.let { allIds.indexOf(it) } ?: -1
                                        if (from >= 0 && to >= 0) onReorder(allIds.moved(from, to))
                                    },
                                ) { Icon(Icons.Default.KeyboardArrowDown, "Nach unten", modifier = Modifier.size(20.dp)) }
                                IconButton(
                                    onClick = { onDelete(t.id) },
                                ) { Icon(Icons.Default.Delete, "Löschen", modifier = Modifier.size(18.dp)) }
                            }
                            FlowRow(
                                Modifier.padding(start = 22.dp),
                                horizontalArrangement = Arrangement.spacedBy(4.dp),
                            ) {
                                TextButton(
                                    onClick = { renameFor = t.id; renameText = t.name },
                                    modifier = Modifier.heightIn(min = 48.dp),
                                ) { Text("Umbenennen") }
                                TextButton(
                                    onClick = { colorFor = t.id },
                                    modifier = Modifier.heightIn(min = 48.dp),
                                ) { Text("Farbe") }
                                TextButton(
                                    onClick = { mergeFrom = if (mergeFrom == t.id) null else t.id },
                                    modifier = Modifier.heightIn(min = 48.dp),
                                ) { Text(if (mergeFrom == t.id) "Abbrechen" else "Verschmelzen") }
                            }
                            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                        }
                    }
                }
                mergeFrom?.let { source ->
                    val sourceName = state.data.tags.firstOrNull { it.id == source }?.name.orEmpty()
                    Text("„#$sourceName“ zusammenführen in:", style = MaterialTheme.typography.bodySmall)
                    Row(Modifier.horizontalScrollCompat(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        state.data.tags.filter { it.id != source }.forEach { target ->
                            FilterChip(
                                selected = false,
                                onClick = { onMerge(source, target.id); mergeFrom = null },
                                label = { Text("#${target.name}") },
                            )
                        }
                    }
                }
                Text("Regeln können Tags vergeben (Kategorie: Keine (nur Tags)).", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text("Fertig") } },
    )
    renameFor?.let { id ->
        AlertDialog(
            onDismissRequest = { renameFor = null },
            title = { Text("Tag umbenennen") },
            text = {
                OutlinedTextField(
                    renameText, { renameText = it },
                    label = { Text("Neuer Name") }, singleLine = true,
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    onRename(id, renameText.trim())
                    renameFor = null
                }) { Text("Speichern") }
            },
            dismissButton = { TextButton(onClick = { renameFor = null }) { Text("Abbrechen") } },
        )
    }
    colorFor?.let { id ->
        AlertDialog(
            onDismissRequest = { colorFor = null },
            title = { Text("Tag-Farbe") },
            text = {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    listOf(
                        0xFF1976D2L to "Blau", 0xFF388E3CL to "Grün", 0xFFD32F2FL to "Rot",
                        0xFFF57C00L to "Orange", 0xFF7B1FA2L to "Violett", 0xFF607D8BL to "Grau",
                    ).forEach { (c, label) ->
                        Box(
                            Modifier.size(36.dp)
                                .background(Color(c), CircleShape)
                                .clickable { onColor(id, c); colorFor = null }
                                .semantics(mergeDescendants = true) {
                                    contentDescription = "Farbe $label"
                                },
                        )
                    }
                }
            },
            confirmButton = { TextButton(onClick = { colorFor = null }) { Text("Fertig") } },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CategoryManagerDialog(
    state: AppUiState,
    onAdd: (name: String, parentId: String?) -> Unit,
    onDelete: (String) -> Unit,
    onRoles: (Category) -> List<CategoryRoleChoice>?,
    onSetRole: (String, CategoryRole?) -> Unit,
    onReorder: (String?, List<String>) -> Unit,
    onDismiss: () -> Unit,
) {
    var name by remember { mutableStateOf("") }
    var parent by remember { mutableStateOf<String?>(null) }
    var parentMenuOpen by remember { mutableStateOf(false) }
    var roleFor by remember { mutableStateOf<Category?>(null) }
    val roots = state.data.categories.filter { it.parentId == null }
    val parentIsStale = parent != null && roots.none { it.id == parent }
    val selectedParentLabel = if (parent == null) "Oberste Ebene" else roots.firstOrNull { it.id == parent }?.name ?: "Gelöschte Kategorie"
    AlertDialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
        modifier = Modifier
            .padding(horizontal = 16.dp, vertical = 24.dp)
            .widthIn(max = 560.dp)
            .fillMaxWidth(),
        title = { Text("Kategorien verwalten") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedTextField(name, { name = it }, label = { Text("Neue Kategorie") }, singleLine = true, modifier = Modifier.weight(1f))
                    TextButton(enabled = name.isNotBlank() && !parentIsStale, onClick = { onAdd(name, parent); name = "" }) { Text("Hinzufügen") }
                }
                ExposedDropdownMenuBox(
                    expanded = parentMenuOpen,
                    onExpandedChange = { parentMenuOpen = it },
                ) {
                    OutlinedTextField(
                        value = selectedParentLabel,
                        onValueChange = {},
                        readOnly = true,
                        singleLine = true,
                        label = { Text("Übergeordnete Kategorie") },
                        trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(parentMenuOpen) },
                        modifier = Modifier
                            .menuAnchor(MenuAnchorType.PrimaryNotEditable)
                            .fillMaxWidth(),
                    )
                    ExposedDropdownMenu(
                        expanded = parentMenuOpen,
                        onDismissRequest = { parentMenuOpen = false },
                    ) {
                        DropdownMenuItem(
                            text = { Text("Oberste Ebene") },
                            onClick = { parent = null; parentMenuOpen = false },
                        )
                        roots.forEach { c ->
                            DropdownMenuItem(
                                text = { Text(c.name) },
                                onClick = { parent = c.id; parentMenuOpen = false },
                            )
                        }
                    }
                }
                HorizontalDivider(color = MaterialTheme.colorScheme.outline)
                LazyColumn(Modifier.weight(1f, fill = false)) {
                    val ordered = roots.flatMap { r -> listOf(r to 0) + state.data.categories.filter { it.parentId == r.id }.map { it to 1 } }
                    items(ordered, key = { it.first.id }) { (c, depth) ->
                        // Nur die Geschwister: der Parent bleibt beim Tauschen unverändert (#4.6a).
                        val siblings = state.data.categories.filter { it.parentId == c.parentId }.map { it.id }
                        val siblingIndex = siblings.indexOf(c.id)
                        Column(Modifier.fillMaxWidth()) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(start = (depth * 16).dp, top = 6.dp, bottom = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Box(Modifier.size(12.dp).background(Color(c.colorHex), CircleShape))
                            Spacer(Modifier.width(10.dp))
                            Text(
                                c.name,
                                modifier = Modifier.weight(1f),
                                style = MaterialTheme.typography.bodyLarge,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            IconButton(
                                enabled = state.vaultState == VaultState.Own && siblingIndex > 0,
                                onClick = { onReorder(c.parentId, siblings.swapped(siblingIndex, siblingIndex - 1)) },
                            ) { Icon(Icons.Default.KeyboardArrowUp, "Nach oben", modifier = Modifier.size(20.dp)) }
                            IconButton(
                                enabled = state.vaultState == VaultState.Own &&
                                    siblingIndex in 0 until siblings.lastIndex,
                                onClick = { onReorder(c.parentId, siblings.swapped(siblingIndex, siblingIndex + 1)) },
                            ) { Icon(Icons.Default.KeyboardArrowDown, "Nach unten", modifier = Modifier.size(20.dp)) }
                            // Rollen gibt es nur mit Kern-Handle: im Demo-Modus kämen die
                            // Beschriftungen aus Kotlin statt aus dem Kern, und schreiben
                            // ließe sich dort nichts (#931).
                            if (state.vaultState == VaultState.Own) {
                                TextButton(
                                    onClick = { roleFor = c },
                                    modifier = Modifier.heightIn(min = 48.dp),
                                ) { Text("Rolle") }
                            }
                            IconButton(
                                onClick = {
                                    onDelete(c.id)
                                    if (parent == c.id) parent = null
                                },
                            ) { Icon(Icons.Default.Delete, "Löschen", modifier = Modifier.size(18.dp)) }
                        }
                        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text("Fertig") } },
    )
    roleFor?.let { category ->
        // Die Liste kommt beschriftet aus dem Kern; die Auswahl schreibt nur, wenn sie sich
        // unterscheidet (#931).
        val choices = remember(category.id, category.role) { onRoles(category) }
        AlertDialog(
            onDismissRequest = { roleFor = null },
            title = { Text("Rolle in Auswertungen") },
            text = {
                if (choices == null) {
                    Text("Die Rollen kommen aus dem Tresor; er ist gerade nicht geöffnet.")
                } else {
                    Column {
                        choices.forEach { choice ->
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable { onSetRole(category.id, choice.role); roleFor = null }
                                    .padding(vertical = 8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                RadioButton(
                                    selected = choice.selected,
                                    onClick = { onSetRole(category.id, choice.role); roleFor = null },
                                )
                                Text(choice.label, modifier = Modifier.padding(start = 8.dp))
                            }
                        }
                    }
                }
            },
            confirmButton = {},
            dismissButton = { TextButton(onClick = { roleFor = null }) { Text("Abbrechen") } },
        )
    }
}

// ---------------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------------

/**
 * One quiet banner for the first verified announcement the user has not dismissed yet.
 * Everything shown here was signature-verified by [de.girocrab.app.model.AnnouncementCenter];
 * unverified content is never passed in.
 */
@Composable
fun AnnouncementsBanner(
    announcements: List<Announcement>,
    dismissedIds: Set<String>,
    onDismiss: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val a = announcements.firstOrNull { it.id !in dismissedIds } ?: return
    val context = LocalContext.current
    var open by remember(a.id) { mutableStateOf(false) }
    Card(
        modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.tertiaryContainer),
    ) {
        Row(
            Modifier.fillMaxWidth().padding(start = 12.dp, top = 8.dp, bottom = 8.dp, end = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(
                Modifier.weight(1f).clickable { open = true }.padding(end = 8.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text(a.title, style = MaterialTheme.typography.titleSmall)
                val text = a.summary.ifBlank { a.body }
                if (text.isNotBlank()) {
                    Text(text, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
            }
            IconButton(onClick = { onDismiss(a.id) }) {
                Icon(Icons.Default.Close, contentDescription = "Mitteilung ausblenden")
            }
        }
    }
    if (open) {
        AlertDialog(
            onDismissRequest = { open = false },
            title = { Text(a.title) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    val body = a.body.ifBlank { a.summary }
                    if (body.isNotBlank()) Text(body)
                    a.url?.let { url ->
                        TextButton(onClick = {
                            runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }
                        }) { Text("Mehr erfahren") }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { open = false }) { Text("OK") } },
        )
    }
}

/**
 * Block 4.8: Bestätigung, Schlüsselabfrage und Ergebnis des Zusammenführens eines anderen
 * Tresors. Der ViewModel-Zustand trägt die Zwischenkopie; Abbrechen verwirft sie.
 */
@Composable
fun MergeVaultDialogs(
    state: MergeUiState,
    onConfirm: () -> Unit,
    onSubmitKey: (String) -> Unit,
    onCancel: () -> Unit,
    privacyMode: Boolean = false,
) {
    val error = state.error
    val fileName = state.fileName
    val shownFileName = if (privacyMode) "••••" else fileName.orEmpty()
    if (!state.keyNeeded && state.result != null) {
        AlertDialog(
            onDismissRequest = onCancel,
            title = { Text("Zusammengeführt") },
            text = { Text(state.result) },
            confirmButton = { TextButton(onClick = onCancel) { Text("OK") } },
        )
        return
    }
    if (state.keyNeeded) {
        var key by remember { mutableStateOf("") }
        AlertDialog(
            onDismissRequest = onCancel,
            title = { Text("Schlüssel des anderen Tresors") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        "„$shownFileName\" wurde mit einem anderen Geräteschlüssel verschlüsselt. " +
                            "Gib den Base64-Schlüssel dieses Geräts ein.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    OutlinedTextField(
                        value = key,
                        onValueChange = { key = it },
                        label = { Text("Base64-Schlüssel") },
                        singleLine = true,
                        visualTransformation = PasswordVisualTransformation(),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    if (error != null) {
                        Text(error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        // Den Schlüssel nicht im Textfeld stehen lassen (auch nach Fehlversuch).
                        val submittedKey = key
                        key = ""
                        onSubmitKey(submittedKey)
                    },
                    enabled = key.isNotBlank() && !state.busy,
                ) {
                    Text("Zusammenführen")
                }
            },
            dismissButton = { TextButton(onClick = onCancel, enabled = !state.busy) { Text("Abbrechen") } },
        )
        return
    }
    if (!state.keyNeeded && fileName != null) {
        AlertDialog(
            onDismissRequest = onCancel,
            title = { Text("Tresor zusammenführen?") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        "„$shownFileName\" wird in diesen Tresor übernommen. Fehlende Konten, Buchungen und " +
                            "Regeln werden ergänzt; Löschungen aus der anderen Tresordatei werden ebenfalls " +
                            "übernommen und können auch hier vorhandene Einträge entfernen.",
                    )
                    if (state.busy) {
                        Text("Zusammenführen läuft …", style = MaterialTheme.typography.bodySmall)
                        LinearProgressIndicator(Modifier.fillMaxWidth())
                    }
                    if (error != null) {
                        Text(error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                }
            },
            confirmButton = {
                Button(onClick = onConfirm, enabled = !state.busy) { Text("Zusammenführen") }
            },
            dismissButton = { TextButton(onClick = onCancel, enabled = !state.busy) { Text("Abbrechen") } },
        )
        return
    }
    if (error != null && fileName == null && state.result == null && !state.busy) {
        AlertDialog(
            onDismissRequest = onCancel,
            title = { Text("Zusammenführen") },
            text = { Text(error) },
            confirmButton = { TextButton(onClick = onCancel) { Text("OK") } },
        )
    }
}

/**
 * iOS `ConnectionEditSheet` › „TAN-Verfahren" (#2047): „Automatisch" oder eines der Verfahren, die
 * die Bank beim letzten Abruf erlaubt hat. Ohne Liste ist die Auswahl gesperrt, der Hinweis sagt
 * warum. Der Entwurf bleibt nach einem gescheiterten Speichern stehen.
 */
@Composable
private fun TanChoiceDialog(
    choice: TanChoice,
    saving: Boolean,
    error: String?,
    onSave: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    var draft by remember(choice) { mutableStateOf(choice.stored) }
    val selectable = choice.offered.isNotEmpty() && !saving
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("TAN-Verfahren") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(choice.displayName, style = MaterialTheme.typography.bodySmall)
                if (choice.keyFile) {
                    Text(
                        "Dieser Zugang meldet sich mit einer Schlüsseldatei an und braucht keine TAN.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                } else {
                    (listOf(TanMethod("", "Automatisch")) + choice.offered).forEach { method ->
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .clickable(enabled = selectable) { draft = method.code }
                                .padding(vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            RadioButton(
                                selected = draft == method.code,
                                onClick = { draft = method.code },
                                enabled = selectable,
                            )
                            Text(method.name)
                        }
                    }
                    Text(choice.hint, style = MaterialTheme.typography.bodySmall)
                }
                error?.let {
                    Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                }
            }
        },
        confirmButton = {
            if (choice.keyFile) {
                TextButton(onClick = onDismiss) { Text("Schließen") }
            } else {
                Button(onClick = { onSave(draft) }, enabled = draft != choice.stored && !saving) { Text("Speichern") }
            }
        },
        dismissButton = if (choice.keyFile) null else {
            { TextButton(onClick = onDismiss) { Text("Abbrechen") } }
        },
    )
}

/** Zugänge mit planbarem Login; Import, Manuell sowie Trade Republic und PayPal laufen nicht still. */
private fun supportsSchedule(conn: BankConnection): Boolean = conn.connector !in setOf(
    ConnectorKind.Import,
    ConnectorKind.Manual,
    ConnectorKind.TradeRepublic,
    ConnectorKind.PayPal,
)

/**
 * „Automatischer Abruf" je Zugang (iOS `AutoSync`): 7 Intervalle + „Nie"; der Wert liegt als
 * `sync.schedule.<id>` im Tresor. Der Akku-Hinweis ist permanent sichtbar und bewusst nur Text:
 * kein Systemdialog und keine `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`-Berechtigung.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SyncScheduleDialog(
    schedule: SyncSchedule,
    saving: Boolean,
    error: String?,
    onSave: (Int) -> Unit,
    onDismiss: () -> Unit,
) {
    var draft by remember(schedule) { mutableStateOf(schedule.stored) }
    var open by remember { mutableStateOf(false) }
    val options = AutoSync.scheduleOptions(schedule.stored)
    AlertDialog(
        onDismissRequest = { if (!saving) onDismiss() },
        title = { Text("Automatischer Abruf") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(schedule.displayName, style = MaterialTheme.typography.bodySmall)
                ExposedDropdownMenuBox(
                    expanded = open,
                    onExpandedChange = { if (!saving) open = it },
                ) {
                    OutlinedTextField(
                        value = AutoSync.label(draft),
                        onValueChange = {},
                        readOnly = true,
                        label = { Text("Zeitplan") },
                        trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
                        enabled = !saving,
                        modifier = Modifier.menuAnchor().fillMaxWidth(),
                    )
                    ExposedDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                        options.forEach { hours ->
                            DropdownMenuItem(
                                text = { Text(AutoSync.label(hours)) },
                                onClick = {
                                    draft = hours
                                    open = false
                                },
                            )
                        }
                    }
                }
                Text(
                    "Der automatische Abruf läuft nur, während GiroCrab geöffnet und der Tresor entsperrt ist. " +
                        "Akku-Optimierung und Energiesparmodus können den Abruf zusätzlich verzögern oder " +
                        "aussetzen — für einen zuverlässigen Zeitplan die Akku-Optimierung für GiroCrab deaktivieren.",
                    style = MaterialTheme.typography.bodySmall,
                )
                error?.let {
                    Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                }
            }
        },
        confirmButton = {
            Button(onClick = { onSave(draft) }, enabled = draft != schedule.stored && !saving) { Text("Speichern") }
        },
        dismissButton = {
            TextButton(onClick = onDismiss, enabled = !saving) { Text("Abbrechen") }
        },
    )
}

@Composable
fun SettingsScreen(
    state: AppUiState,
    /** Aktiver Einstellungen-Tab; beim Haupt-Tabwechsel bewahrt (State liegt beim Aufrufer). */
    settingsTab: Int = 0,
    onSettingsTab: (Int) -> Unit = {},
    onLanguage: (String) -> Unit,
    onTogglePrivacy: () -> Unit,
    onUseOwnFintsId: (Boolean) -> Unit,
    onFintsProductId: (String) -> Unit,
    /** Nimmt den getippten Eintrag in den Tresor (iOS `OwnProductIDField.commit`). */
    onCommitFintsProductId: () -> Unit = {},
    onExportBackup: (String) -> Unit,
    onRestoreBackup: () -> Unit,
    onImportFile: () -> Unit = {},
    /** Block 4.8: weitere Tresordatei wählen und zusammenführen (iOS `SyncFolder.merge`). */
    onMergeVault: () -> Unit = {},
    onOpenRules: () -> Unit,
    onOpenTags: () -> Unit,
    onOpenCategories: () -> Unit,
    onAddBank: () -> Unit,
    onDeleteBank: (Long) -> Unit = {},
    /** Name, Anmeldename und optional PIN eines Zugangs über den Kern ändern (Stufe 3). */
    onSaveBankEdit: (Long, String, String, String?, Boolean) -> Unit = { _, _, _, _, _ -> },
    /** 4.1: per-connection automatic document fetching (iOS ConnectionEditSheet). */
    onSaveBankDocumentsFetch: (Long, Boolean) -> Unit = { _, _ -> },
    onSyncBank: (BankConnection) -> Unit = {},
    /** „TAN-Verfahren" eines FinTS-Zugangs öffnen, speichern ("" = automatisch), schließen (#2047). */
    onTanChoice: (BankConnection) -> Unit = {},
    onSaveTanChoice: (String) -> Unit = {},
    onCloseTanChoice: () -> Unit = {},
    /** „Automatischer Abruf" eines Zugangs öffnen, speichern, schließen. */
    onSyncSchedule: (Long) -> Unit = {},
    onSaveSyncSchedule: (Int) -> Unit = {},
    onCloseSyncSchedule: () -> Unit = {},
    /** Stillabgleich über alle Zugänge (`begin_quiet_sync`, ohne Frage an den Nutzer). */
    onStartQuietSync: () -> Unit = {},
    onStartSync: (Long, String) -> Unit = { _, _ -> },
    onSyncCode: (String) -> Unit = {},
    onSkipSyncOrder: () -> Unit = {},
    onCancelSync: () -> Unit = {},
    onDismissSync: () -> Unit = {},
    onOpenPortfolio: () -> Unit = {},
    onOpenSyncLog: () -> Unit = {},
    /** 4.1a: Einstieg in „Belege & Postbox“ (Unterseite von „Mehr“). */
    onOpenDocuments: () -> Unit = {},
    onSaveSetting: (key: String, value: String) -> Unit = { _, _ -> },
    onRevealSetting: suspend (key: String) -> String = { "" },
    /** Benannte Tresore im App-Ordner (#1472): laden, anlegen, löschen, als `.girocrab` exportieren. */
    vaultManagement: VaultManagementState = VaultManagementState(),
    onLoadVaults: () -> Unit = {},
    /** Clears a create-dialog error from an earlier attempt when the dialog is reopened. */
    onClearVaultCreateError: () -> Unit = {},
    /** Creates a vault and returns the running job so the dialog can wait for the core's answer. */
    onCreateVault: (String) -> Job? = { null },
    onDeleteVault: (ManagedVault) -> Unit = {},
    onExportVault: (ManagedVault) -> Unit = {},
    /** Einstellungen › Händler: Mitgelieferte und eigene Händler, gelesen aus dem Kern. */
    merchantEnabled: Boolean = false,
    merchantBuiltin: List<CoreBuiltinMerchant> = emptyList(),
    merchantCustomNames: List<String> = emptyList(),
    merchantError: String? = null,
    onLoadMerchants: () -> Unit = {},
    onToggleMerchant: (Boolean) -> Unit = {},
    onToggleBuiltinMerchant: (String, Boolean) -> Unit = { _, _ -> },
    verifiedAnnouncements: List<Announcement> = state.announcements,
    announcementsEnabled: Boolean = state.announcementsEnabled,
    onToggleAnnouncements: (Boolean) -> Unit = {},
    onDismissAnnouncement: (String) -> Unit = {},
    /** True while the core writes or reads a backup; the section shows it instead of a progress lie. */
    backupBusy: Boolean = false,
    modifier: Modifier = Modifier,
) {
    Column(modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        // Händlerliste beim Öffnen des Tabs und nach einem Tresorwechsel aus dem Kern lesen —
        // auch wenn der Tab über eine Rotation hinweg offen bleibt.
        LaunchedEffect(settingsTab, state.vaultState) {
            if (settingsTab == 3) onLoadMerchants()
            if (settingsTab == 5 && state.vaultState == VaultState.Own) onLoadVaults()
        }


        var bankToDelete by remember { mutableStateOf<BankConnection?>(null) }
        var vaultToDelete by remember { mutableStateOf<ManagedVault?>(null) }
        var showCreateVault by remember { mutableStateOf(false) }
        var newVaultName by remember { mutableStateOf("") }
        // The create dialog waits for the core's answer: a duplicate or invalid name must keep
        // the dialog and the typed input visible with the error instead of closing on the click.
        var createJob by remember { mutableStateOf<Job?>(null) }
        var createResultReady by remember { mutableStateOf(false) }
        LaunchedEffect(createJob) {
            val job = createJob ?: return@LaunchedEffect
            job.join()
            // Let the collected vault-management state reach this composition first.
            withFrameNanos { }
            createJob = null
            createResultReady = true
        }
        LaunchedEffect(
            createResultReady, showCreateVault,
            vaultManagement.busy, vaultManagement.loading, vaultManagement.createError,
        ) {
            if (!createResultReady) return@LaunchedEffect
            if (!showCreateVault) {
                createResultReady = false
                return@LaunchedEffect
            }
            if (vaultManagement.busy || vaultManagement.loading) return@LaunchedEffect
            createResultReady = false
            // Only the create action decides the dialog; a failed follow-up list reload must not
            // keep it open and invite a duplicate-name retry.
            if (vaultManagement.createError == null) {
                showCreateVault = false
                newVaultName = ""
            }
        }
        // A list load and a vault action exclude each other; the UI mirrors that lock.
        val vaultActionLocked = vaultManagement.busy || vaultManagement.loading
        var bankToEdit by remember { mutableStateOf<BankConnection?>(null) }
        var editName by remember { mutableStateOf("") }
        var editLogin by remember { mutableStateOf("") }
        var editPin by remember { mutableStateOf("") }
        var editClearPin by remember { mutableStateOf(false) }
        var editDocumentsFetch by remember { mutableStateOf(true) }

        // Einstellungen als Tabs, wie iOS SettingsView.swift (Allgemein/Banken/Darstellung/Sicherheit).
        // Der Zustand liegt beim Aufrufer (MainActivity), damit ein Wechsel des Haupt-Tabs den
        // gewählten Einstellungen-Tab bewahrt (CodeRabbit-Review #3224).
        ScrollableTabRow(selectedTabIndex = settingsTab, edgePadding = 0.dp) {
            listOf("Allgemein", "Darstellung", "Banken", "Händler", "Sicherheit", "Tresore").forEachIndexed { i, title ->
                Tab(selected = settingsTab == i, onClick = { onSettingsTab(i) }, text = { Text(title, maxLines = 1) })
            }
        }
        var backupPw by remember { mutableStateOf("") }
        val pwOk = backupPw.length >= 8
        var draft by rememberSaveable { mutableStateOf("") }

        when (settingsTab) {
            0 -> Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            SettingsSection("Allgemein") {
                Text("Sprache", style = MaterialTheme.typography.labelMedium)
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                    val labels = mapOf(
                        LanguageChoice.SYSTEM to "System",
                        LanguageChoice.GERMAN to "Deutsch",
                        LanguageChoice.ENGLISH to "English",
                    )
                    LanguageChoice.CHOICES.forEachIndexed { i, code ->
                        SegmentedButton(
                            selected = state.language == code, onClick = { onLanguage(code) },
                            shape = SegmentedButtonDefaults.itemShape(i, LanguageChoice.CHOICES.size),
                        ) { Text(labels[code] ?: code, maxLines = 1) }
                    }
                }
                Text(
                    "Die Wahl wird gespeichert und sofort auf die App angewandt; „System\" folgt Android.",
                    style = MaterialTheme.typography.bodySmall,
                )
                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text("Mitteilungen")
                        Text(
                            "Signierte Projektneuigkeiten prüfen und als Banner zeigen. Abschalten stoppt " +
                                "die Abfrage; Sicherheitssperren bleiben unabhängig davon.",
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    Switch(checked = announcementsEnabled, onCheckedChange = onToggleAnnouncements)
                }
            }
            SettingsSection("Verwalten") {
                ListItem(headlineContent = { Text("Depot / Vermögen") }, modifier = Modifier.clickable(onClick = onOpenPortfolio))
                DocumentsEntryRow(unseen = state.unseenDocuments, onClick = onOpenDocuments)
                ListItem(headlineContent = { Text("Regeln (${state.data.rules.size})") }, modifier = Modifier.clickable(onClick = onOpenRules))
                ListItem(headlineContent = { Text("Kategorien (${state.data.categories.size})") }, modifier = Modifier.clickable(onClick = onOpenCategories))
                ListItem(headlineContent = { Text("Tags (${state.data.tags.size})") }, modifier = Modifier.clickable(onClick = onOpenTags))
            }
            SettingsSection("Hilfe") {
                ListItem(
                    headlineContent = { Text("Abrufprotokoll") },
                    supportingContent = { Text("Abrufe, Fehler und bereinigte Meldungen aus diesem Tresor.") },
                    modifier = Modifier.clickable(onClick = onOpenSyncLog),
                )
            }
            if (verifiedAnnouncements.isNotEmpty()) {
                SettingsSection("Mitteilungen") {
                    verifiedAnnouncements.forEach { a ->
                        Column(
                            Modifier.fillMaxWidth()
                                .semantics(mergeDescendants = true) {}
                                .padding(vertical = 4.dp),
                            verticalArrangement = Arrangement.spacedBy(2.dp),
                        ) {
                            Text(a.title, style = MaterialTheme.typography.titleSmall)
                            val text = a.body.ifBlank { a.summary }
                            if (text.isNotBlank()) {
                                Text(text, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
            }
            }
            1 -> Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            SettingsSection("Darstellung") {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("Privatsphäre-Modus")
                        Text("Blendet Beträge aus und sperrt Screenshots.", style = MaterialTheme.typography.bodySmall)
                    }
                    Switch(checked = state.privacyMode, onCheckedChange = { onTogglePrivacy() })
                }
                Text(
                    "Helligkeit und Schriftgröße kommen von Android: GiroCrab folgt dem System. " +
                        "Weitere Farbstile, Diagrammfarben und Logos bietet diese Version noch nicht.",
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            }
            2 -> Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            SettingsSection("Bankzugänge") {
                Text(
                    "GiroCrab verwaltet Zugänge und Konten. Eine Bank-PIN wird nur auf deinen Wunsch verschlüsselt im Tresor gespeichert. Konten und Buchungen erscheinen nach dem Abruf.",
                    style = MaterialTheme.typography.bodySmall,
                )
                if (state.bankConnections.isEmpty()) {
                    Text("Kein Bankzugang im Tresor.", style = MaterialTheme.typography.bodySmall)
                }
                state.bankConnections.forEach { conn ->
                    ListItem(
                        headlineContent = { Text(conn.displayName) },
                        supportingContent = {
                            Text(
                                buildString {
                                    append(conn.connectorLabel)
                                    append(" · ")
                                    append(if (conn.loginName.isBlank()) "ohne Anmeldenamen" else conn.loginName)
                                    append(" · ")
                                    append(lastSyncText(conn.lastSyncUnix))
                                    if (conn.allAccountsArchived) append(" · alle Konten archiviert")
                                },
                                style = MaterialTheme.typography.bodySmall,
                            )
                        },
                        trailingContent = {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                IconButton(onClick = {
                                    bankToEdit = conn
                                    editName = conn.displayName
                                    editLogin = conn.loginName
                                    editPin = ""
                                    editClearPin = false
                                    editDocumentsFetch = conn.documentsFetchEnabled
                                }) {
                                    Icon(
                                        Icons.Default.Edit,
                                        contentDescription = "Bankzugang ${conn.displayName} bearbeiten",
                                    )
                                }
                                // iOS `ConnectionEditSheet` › „TAN-Verfahren" (#2047): nur FinTS fragt TANs nach Verfahren
                                if (conn.connector == ConnectorKind.FinTS) {
                                    IconButton(onClick = { onTanChoice(conn) }) {
                                        Icon(
                                            Icons.Default.Password,
                                            contentDescription = "TAN-Verfahren von ${conn.displayName}",
                                        )
                                    }
                                }
                                // Automatischer Abruf (iOS-Parität): nur Zugänge mit planbarem Login.
                                if (supportsSchedule(conn)) {
                                    IconButton(onClick = { onSyncSchedule(conn.id) }) {
                                        Icon(
                                            Icons.Default.Schedule,
                                            contentDescription = "Automatischen Abruf für ${conn.displayName} einstellen",
                                        )
                                    }
                                }
                                IconButton(
                                    onClick = { onSyncBank(conn) },
                                    enabled = !state.syncBusy && !state.demoActive,
                                ) {
                                    Icon(
                                        Icons.Default.Sync,
                                        contentDescription = "Bankzugang ${conn.displayName} abrufen",
                                    )
                                }
                                IconButton(onClick = { bankToDelete = conn }) {
                                    Icon(
                                        Icons.Default.Delete,
                                        contentDescription = "Bankzugang ${conn.displayName} löschen",
                                    )
                                }
                            }
                        },
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton(onClick = onAddBank) { Text("Bankzugang hinzufügen") }
                    TextButton(
                        onClick = onStartQuietSync,
                        enabled = state.bankConnections.isNotEmpty() && !state.syncBusy && !state.demoActive,
                    ) { Text("Alle still abrufen") }
                }
                Text(
                    "Still abrufen fragt niemanden: läuft der Abruf mit der gespeicherten PIN und eine " +
                        "Bank will trotzdem etwas wissen, erscheint der Zugang unten als eigene Zeile.",
                    style = MaterialTheme.typography.bodySmall,
                )
            }

            // Abruf: Fortschritt, Ergebnis und was nicht gelaufen ist. Alle Zahlen kommen aus dem Kern.
            if (state.syncBusy || state.syncNotice != null || state.syncWarnings.isNotEmpty()) {
                // Privater Modus blendet diese Zeilen ganz aus (#2809 review): Kern-Warnungen können
                // Kontonamen tragen (persist.rs nennt die betroffenen Konten beim Namen), und der
                // Umschalter wirkt nachträglich — maskiert wird beim Zeichnen, nicht beim Speichern.
                if (!state.privacyMode) {
                    SettingsSection("Letzter Abruf") {
                        if (state.syncBusy) {
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                CircularProgressIndicator(modifier = Modifier.size(16.dp), strokeWidth = 2.dp)
                                Text(
                                    if (state.syncRetrying) {
                                        "Verbindung gestört – neuer Versuch läuft …"
                                    } else {
                                        "Abruf läuft …"
                                    },
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            }
                        }
                        state.syncNotice?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
                        state.syncWarnings.forEach { warning ->
                            Text(
                                warning,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.error,
                            )
                        }
                    if (!state.syncBusy) {
                        TextButton(onClick = onDismissSync) { Text("Fertig") }
                    }
                    }
                }
            }
            if (state.settings.isNotEmpty()) {
                var editing by remember { mutableStateOf<VaultSetting?>(null) }
                SettingsSection("Zugangsdaten & Verbindungen (aus dem Tresor)") {
                    Text(
                        "Diese Einstellungen liegen im verschlüsselten Tresor, nicht in der App: sie gelten auf jedem Gerät mit diesem Tresor. Geheimnisse zeigt die Liste nie an — den Wert holen Sie bewusst im Eintrag.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    state.settings.groupBy { it.groupTitle }.forEach { (group, entries) ->
                        Text(group, style = MaterialTheme.typography.labelMedium)
                        entries.forEach { entry ->
                            ListItem(
                                headlineContent = { Text(entry.label) },
                                supportingContent = {
                                    // Die Liste trägt die wirksame Einstellung: den gespeicherten Wert
                                    // oder den Standard des Kerns. Bei Geheimnissen steht dort nichts.
                                    Text(
                                        when {
                                            entry.isSecret && entry.hasValue -> "Wert hinterlegt (nicht sichtbar)"
                                            entry.isSecret -> "nicht gesetzt"
                                            entry.value.isEmpty() -> "leer"
                                            else -> entry.value
                                        },
                                        style = MaterialTheme.typography.bodySmall,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                },
                                modifier = Modifier.clickable { editing = entry },
                            )
                        }
                    }
                }
                editing?.let { setting ->
                    SettingEditDialog(
                        setting = setting,
                        onSave = { onSaveSetting(setting.key, it) },
                        onReveal = onRevealSetting,
                        onDismiss = { editing = null },
                    )
                }
            }
            // Mit eingebauter offizieller Registrierung bleibt die eigene Produkt-ID unsichtbar,
            // solange GiroCrabs Registrierung aktiv ist (iOS `fintsRegistrationSection`).
            if (!(state.fintsBuiltinAvailable && !state.useOwnFintsId)) {
            SettingsSection("FinTS-Produkt-ID") {
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                    listOf(false to "GiroCrab (integriert)", true to "Eigene ID").forEachIndexed { i, (own, label) ->
                        SegmentedButton(
                            selected = state.useOwnFintsId == own, onClick = { onUseOwnFintsId(own) },
                            shape = SegmentedButtonDefaults.itemShape(i, 2),
                        ) { Text(label) }
                    }
                }
                if (state.fintsBuiltinAvailable) {
                    Text("Die offizielle FinTS-Produktregistrierung von GiroCrab ist aktiv.", style = MaterialTheme.typography.bodySmall)
                } else {
                    // iOS `SettingsView.swift`: Warnung, wenn der Bau keine Registrierung einbindet.
                    Text(
                        "Diese Version enthält keine FinTS-Produktregistrierung. FinTS-Abrufe brauchen eine Registrierung " +
                            "bei der Deutschen Kreditwirtschaft (Die DK nimmt für GiroCrab keine Einzelregistrierungen " +
                            "mehr an — wer selbst baut, wendet sich an registrierung@hbci-zka.de).",
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                if (state.useOwnFintsId) {
                    // Die ID liegt im Tresor und ist dort ein Geheimnis (#1430): sie wird nicht aus dem
                    // Zustand vorgefüllt, sondern bei Bedarf neu eingegeben.
                    val stored = state.settings
                        .firstOrNull { it.key == AppViewModel.FINTS_PRODUCT_ID_KEY }?.hasValue == true
                    OutlinedTextField(
                        draft, { draft = it }, label = { Text("Produkt-ID") },
                        singleLine = true, modifier = Modifier.fillMaxWidth(),
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                        keyboardActions = KeyboardActions(onDone = { onCommitFintsProductId() }),
                        // Ein leerer Eintrag ändert nichts: die gespeicherte Nummer wird nie angezeigt.
                        supportingText = { Text("Wird beim Übernehmen im Tresor gespeichert (Modus „eigene Registrierung“).") },
                    )
                } else if (!state.fintsBuiltinAvailable) {
                    Text("Ohne integrierte Registrierung brauchst du eine eigene — unten „Eigene ID“ wählen und eintragen.", style = MaterialTheme.typography.bodySmall)
                } else {
                    Text("Die integrierte Registrierung wird verwendet; es wird keine Produkt-ID abgefragt.", style = MaterialTheme.typography.bodySmall)
                }
            }
            }
            }
            3 -> Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            var showAllMerchants by remember { mutableStateOf(false) }
            SettingsSection("Händlererkennung") {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = androidx.compose.ui.Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("Händler erkennen")
                        Text("Steuert die Händlererkennung im Tresor anhand von Zahlungspartner und Verwendungszweck. Auswertungen bleiben gleich.", style = MaterialTheme.typography.bodySmall)
                    }
                    Switch(
                        checked = merchantEnabled,
                        enabled = !state.demoActive && state.vaultState == VaultState.Own && !state.saving,
                        onCheckedChange = { onToggleMerchant(it) },
                    )
                }
                merchantError?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
                if (state.demoActive) {
                    Text("Im Demo-Modus gibt es keine Händlereinstellungen.", style = MaterialTheme.typography.bodySmall)
                }
                Text(
                    "Die Schalter steuern die Erkennung im Tresor. Die Buchungsliste zeigt in dieser " +
                        "Version weiter den Zahlungspartner; erkannte Namen werden noch nicht angezeigt.",
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            SettingsSection("Mitgelieferte Händler") {
                Text(
                    "Die Reihenfolge entspricht der Erkennung: der erste passende Händler gilt.",
                    style = MaterialTheme.typography.bodySmall,
                )
                val shown = if (showAllMerchants) merchantBuiltin else merchantBuiltin.take(100)
                shown.forEach { m ->
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 48.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = androidx.compose.ui.Alignment.CenterVertically,
                    ) {
                        Text(
                            m.name.ifBlank { m.key },
                            style = MaterialTheme.typography.bodyMedium,
                            modifier = Modifier.weight(1f).padding(end = 8.dp),
                        )
                        Switch(
                            checked = m.enabled,
                            enabled = merchantEnabled && !state.demoActive && !state.saving,
                            onCheckedChange = { onToggleBuiltinMerchant(m.key, it) },
                        )
                    }
                }
                if (merchantBuiltin.isEmpty() && merchantError == null) {
                    Text("Noch keine Händlerliste gelesen.", style = MaterialTheme.typography.bodySmall)
                }
                if (merchantBuiltin.size > 100 && !showAllMerchants) {
                    TextButton(onClick = { showAllMerchants = true }) {
                        Text("Alle ${merchantBuiltin.size} Händler anzeigen")
                    }
                }
            }
            if (!state.demoActive && merchantCustomNames.isNotEmpty()) {
                SettingsSection("Eigene Händler") {
                    merchantCustomNames.forEach { Text(it, style = MaterialTheme.typography.bodySmall) }
                }
            }
            }
            4 -> Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            SettingsSection("Verschlüsseltes Backup") {
                Text(
                    "Die Sicherung wird mit diesem Passwort verschlüsselt (Format der Desktop-App) und lässt sich auf einem anderen Gerät damit öffnen.",
                    style = MaterialTheme.typography.bodySmall,
                )
                OutlinedTextField(
                    backupPw, { backupPw = it }, label = { Text("Backup-Passwort (mind. 8 Zeichen)") }, singleLine = true,
                    visualTransformation = PasswordVisualTransformation(), isError = backupPw.isNotEmpty() && !pwOk,
                    supportingText = { if (backupPw.isNotEmpty() && !pwOk) Text("Das Passwort muss mindestens 8 Zeichen lang sein.") },
                    // ContentType.Password (#2682): autofill can save this password and put it back in
                    // here — the vault key itself lives in the AndroidKeyStore and has no export path.
                    modifier = Modifier.fillMaxWidth().semantics { contentType = ContentType.Password },
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(onClick = { onExportBackup(backupPw) }, enabled = !state.demoActive && pwOk && !backupBusy) {
                        Text("Exportieren")
                    }
                    OutlinedButton(onClick = onRestoreBackup, enabled = !state.demoActive && !backupBusy) {
                        Text("Wiederherstellen")
                    }
                }
                if (backupBusy) Text("Sicherung läuft …", style = MaterialTheme.typography.bodySmall)
                Text("Hinweis: Beim Wiederherstellen auf einem neuen Gerät werden Geräteeinstellungen (Privatsphäre, FinTS-ID, Ordner für den Geräteabgleich) nicht übernommen und müssen neu gesetzt werden.", style = MaterialTheme.typography.bodySmall)
                if (state.demoActive) Text("Im Demo-Modus nicht verfügbar.", style = MaterialTheme.typography.bodySmall)
            }
            SettingsSection("Tresor zusammenführen") {
                Text(
                    "Fehlende Konten, Buchungen, Regeln und Kategorien aus einer anderen Tresordatei " +
                        "übernehmen (z. B. dem Ordner für den Geräteabgleich eines zweiten Geräts). Löschungen aus der " +
                        "anderen Datei werden ebenfalls übernommen und können auch hier vorhandene " +
                        "Einträge entfernen; vorhandene Buchungen behalten den neueren Stand.",
                    style = MaterialTheme.typography.bodySmall,
                )
                OutlinedButton(
                    onClick = onMergeVault,
                    enabled = !state.demoActive && !backupBusy,
                    modifier = Modifier.heightIn(min = 48.dp),
                ) {
                    Text("Tresordatei auswählen")
                }
                if (state.demoActive) Text("Im Demo-Modus nicht verfügbar.", style = MaterialTheme.typography.bodySmall)
            }
            SettingsSection("Buchungen aus Datei importieren") {
                Text(
                    "Historische Buchungen aus CSV, XML, CAMT oder MT940 in ein bestehendes Konto oder ein neues Archivkonto importieren.",
                    style = MaterialTheme.typography.bodySmall,
                )
                OutlinedButton(
                    onClick = onImportFile,
                    enabled = !state.demoActive && !backupBusy,
                    modifier = Modifier.heightIn(min = 48.dp),
                ) {
                    Text("Buchungen aus Datei importieren")
                }
                if (state.demoActive) Text("Im Demo-Modus nicht verfügbar.", style = MaterialTheme.typography.bodySmall)
            }
            }
            5 -> Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                SettingsSection("Tresore") {
                    Text(
                        "Benannte Tresore werden von GiroCrab im App-Ordner verwaltet. Der geöffnete Tresor bleibt unverändert; „Exportieren“ kopiert eine .girocrab-Datei an einen selbst gewählten Ort.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Button(
                        onClick = {
                            onClearVaultCreateError()
                            newVaultName = ""
                            showCreateVault = true
                        },
                        enabled = state.vaultState == VaultState.Own && !state.demoActive && !vaultActionLocked,
                    ) { Text("Neuen Tresor anlegen") }
                    vaultManagement.error?.let { message ->
                        Text(message, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                    if (vaultManagement.loading) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                            Text("Tresore werden gelesen …", style = MaterialTheme.typography.bodySmall)
                        }
                    }
                    if (vaultManagement.vaults.isEmpty() && !vaultManagement.loading) {
                        Text("Noch keine benannten Tresore.", style = MaterialTheme.typography.bodySmall)
                    }
                    vaultManagement.vaults.forEach { vault ->
                        val active = vault.path == vaultManagement.activePath
                        ListItem(
                            headlineContent = { Text(vault.name) },
                            supportingContent = {
                                Text(
                                    if (active) "Geöffneter Tresor" else "Tresordatei ${vault.path.substringAfterLast('/')}",
                                    style = MaterialTheme.typography.bodySmall,
                                )
                            },
                            trailingContent = {
                                Column(horizontalAlignment = Alignment.End) {
                                    TextButton(
                                        onClick = { onExportVault(vault) },
                                        enabled = state.vaultState == VaultState.Own && !state.demoActive && !vaultActionLocked,
                                    ) { Text("Exportieren") }
                                    TextButton(
                                        onClick = { vaultToDelete = vault },
                                        enabled = !active && state.vaultState == VaultState.Own && !state.demoActive && !vaultActionLocked,
                                    ) { Text("Löschen") }
                                }
                            },
                        )
                    }
                    if (state.demoActive || state.vaultState != VaultState.Own) {
                        Text(
                            "Die Tresorverwaltung braucht einen geöffneten eigenen Tresor; in der Demo ist sie nicht verfügbar.",
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            }
        }

        if (showCreateVault) {
            AlertDialog(
                onDismissRequest = { if (!vaultActionLocked && createJob == null) showCreateVault = false },
                title = { Text("Neuen Tresor anlegen") },
                text = {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            value = newVaultName,
                            onValueChange = { newVaultName = it },
                            label = { Text("Name") },
                            singleLine = true,
                            enabled = !vaultActionLocked,
                            supportingText = {
                                Text("GiroCrab prüft den Namen und lehnt leere, zu lange oder doppelte Namen ab.")
                            },
                        )
                        vaultManagement.createError?.let { message ->
                            Text(message, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                        }
                        if (createJob != null || vaultActionLocked) {
                            Text("Tresor wird angelegt …", style = MaterialTheme.typography.bodySmall)
                        }
                    }
                },
                confirmButton = {
                    Button(
                        onClick = {
                            val requestedName = newVaultName.trim()
                            val job = onCreateVault(requestedName)
                            // Keep the dialog open; the effect closes it only after a successful
                            // core answer. A synchronous rejection leaves the error visible here.
                            if (job != null) createJob = job
                        },
                        enabled = newVaultName.isNotBlank() && !vaultActionLocked && createJob == null,
                    ) { Text("Anlegen") }
                },
                dismissButton = {
                    TextButton(
                        onClick = { showCreateVault = false },
                        enabled = !vaultActionLocked && createJob == null,
                    ) { Text("Abbrechen") }
                },
            )
        }

        vaultToDelete?.let { pendingVault ->
            AlertDialog(
                onDismissRequest = { if (!vaultActionLocked) vaultToDelete = null },
                title = { Text("Tresor löschen?") },
                text = {
                    Text(
                        "„${pendingVault.name}“ und seine Sidecar-Dateien werden aus dem App-Ordner gelöscht. " +
                            "Das lässt sich nicht rückgängig machen.",
                    )
                },
                confirmButton = {
                    Button(
                        onClick = {
                            onDeleteVault(pendingVault)
                            vaultToDelete = null
                        },
                        enabled = !vaultActionLocked,
                    ) { Text("Löschen") }
                },
                dismissButton = {
                    TextButton(onClick = { vaultToDelete = null }, enabled = !vaultActionLocked) {
                        Text("Abbrechen")
                    }
                },
            )
        }

        state.tanChoice?.let { choice ->
            TanChoiceDialog(
                choice = choice,
                saving = state.saving,
                error = state.error,
                onSave = onSaveTanChoice,
                onDismiss = onCloseTanChoice,
            )
        }

        state.syncSchedule?.let { schedule ->
            SyncScheduleDialog(
                schedule = schedule,
                saving = state.saving,
                error = state.error,
                onSave = onSaveSyncSchedule,
                onDismiss = onCloseSyncSchedule,
            )
        }

        // Löschen nimmt mehr mit als eine Zeile: der Kern entfernt Konten und Buchungen und
        // verwirft die gespeicherten Zugangsdaten. Das gehört vorher gesagt (Review #2659).
        val pending = bankToDelete
        if (pending != null) {
            AlertDialog(
                onDismissRequest = { bankToDelete = null },
                title = { Text("Zugang löschen?") },
                text = {
                    Text(
                        "„${pending.displayName}\u201C wird aus dem Tresor entfernt — mit seinen Konten und " +
                            "Buchungen, und die gespeicherten Zugangsdaten werden verworfen. " +
                            "Das lässt sich nicht rückgängig machen.",
                    )
                },
                confirmButton = {
                    Button(onClick = { onDeleteBank(pending.id); bankToDelete = null }) { Text("Löschen") }
                },
                dismissButton = {
                    TextButton(onClick = { bankToDelete = null }) { Text("Abbrechen") }
                },
            )
        }

        // Zugang bearbeiten: Name und Anmeldename über update_bank_connection, die PIN optional
        // über set_connection_pin. Sie steht nie im Snapshot und wird nicht angezeigt.
        val editing = bankToEdit
        if (editing != null) {
            AlertDialog(
                onDismissRequest = { bankToEdit = null; editPin = "" },
                title = { Text("Zugang bearbeiten") },
                text = {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            value = editName,
                            onValueChange = { editName = it },
                            label = { Text("Name") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        OutlinedTextField(
                            value = editLogin,
                            onValueChange = { editLogin = it },
                            label = { Text("Anmeldename") },
                            singleLine = true,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        OutlinedTextField(
                            value = editPin,
                            onValueChange = { editPin = it },
                            label = { Text("Neue PIN (optional)") },
                            singleLine = true,
                            enabled = !editClearPin,
                            visualTransformation = PasswordVisualTransformation(),
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                            modifier = Modifier.fillMaxWidth(),
                        )
                        if (editing.documentsFetchSupported) {
                            Row(
                                Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.SpaceBetween,
                            ) {
                                Column(Modifier.weight(1f)) {
                                    Text("Dokumente abrufen")
                                    Text(
                                        "Aktiviert den automatischen Abruf von Kontoauszügen/Postfachdokumenten beim Sync für diesen Zugang.",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                                Switch(
                                    checked = editDocumentsFetch,
                                    onCheckedChange = { editDocumentsFetch = it },
                                )
                            }
                        }
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Checkbox(
                                checked = editClearPin,
                                onCheckedChange = { clear ->
                                    editClearPin = clear
                                    if (clear) editPin = ""
                                },
                            )
                            Text("Gespeicherte PIN entfernen")
                        }
                        Text(
                            "Ändert sich der Anmeldename, verwirft GiroCrab die gespeicherte Anmeldung. " +
                                "Die PIN liegt nur verschlüsselt im Tresor und wird nie angezeigt.",
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                },
                confirmButton = {
                    val detailsValid = editName.isNotBlank() && editLogin.isNotBlank()
                    val fetchChanged = editing.documentsFetchSupported &&
                        editDocumentsFetch != editing.documentsFetchEnabled
                    Button(
                        onClick = {
                            if (detailsValid) {
                                onSaveBankEdit(editing.id, editName, editLogin, editPin, editClearPin)
                            }
                            if (fetchChanged) {
                                onSaveBankDocumentsFetch(editing.id, editDocumentsFetch)
                            }
                            editPin = ""
                            bankToEdit = null
                        },
                        enabled = detailsValid || fetchChanged,
                    ) { Text("Speichern") }
                },
                dismissButton = {
                    TextButton(onClick = { bankToEdit = null; editPin = "" }) { Text("Abbrechen") }
                },
            )
        }
    }
}

/** „zuletzt abgerufen …" oder der ehrliche Hinweis, dass es noch nie passiert ist. */
private fun lastSyncText(unix: Long?): String {
    if (unix == null) return "noch nie abgerufen"
    val day = DateTimeFormatter.ofPattern("dd.MM.yyyy")
        .withZone(java.time.ZoneId.systemDefault())
        .format(java.time.Instant.ofEpochSecond(unix))
    return "zuletzt abgerufen $day"
}

/**
 * Bearbeitet eine Einstellung des Kerns. Ein Geheimnis kommt ohne Wert an; „Gespeicherten Wert
 * anzeigen" ist der einzige Weg daran, und er ist eine bewusste Handlung des Nutzers (`get_setting`).
 */
@Composable
private fun SettingEditDialog(
    setting: VaultSetting,
    onSave: (String) -> Unit,
    onReveal: suspend (String) -> String,
    onDismiss: () -> Unit,
) {
    // Geheimnisse nie in den gespeicherten Instance-State: der eingeblendete Klartext liegt
    // bis zum Schließen nur im Speicher (wie die PIN im Bank-Dialog).
    var text by remember(setting.key) { mutableStateOf(if (setting.isSecret) "" else setting.value) }
    var revealed by remember(setting.key) { mutableStateOf(false) }
    var revealError by remember(setting.key) { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(setting.label) },
        text = {
            // Im Dialog-Content aufrufen: erst hier ist LocalView die View des Dialog-
            // Fensters; außerhalb gehört sie zum Einstellungs-Screen.
            if (setting.isSecret) excludeWindowFromAutofill()
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (setting.help.isNotBlank()) {
                    Text(setting.help, style = MaterialTheme.typography.bodySmall)
                }
                OutlinedTextField(
                    text, { text = it },
                    label = { Text("Wert") },
                    singleLine = true,
                    visualTransformation = if (setting.isSecret && !revealed) {
                        PasswordVisualTransformation()
                    } else {
                        VisualTransformation.None
                    },
                    supportingText = {
                        Text(
                            when {
                                setting.isSecret && setting.hasValue ->
                                    "Ein Wert ist hinterlegt, angezeigt wird er nicht — zum Ändern neu eingeben."
                                setting.isSecret -> "Noch kein Wert hinterlegt."
                                else -> "Gespeicherter Wert oder Standardwert."
                            },
                        )
                    },
                    modifier = Modifier.fillMaxWidth(),
                )
                revealError?.let {
                    Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                }
                if (setting.isSecret && setting.hasValue) {
                    TextButton(
                        onClick = {
                            scope.launch {
                                try {
                                    text = onReveal(setting.key)
                                    revealed = true
                                    revealError = null
                                } catch (e: kotlinx.coroutines.CancellationException) {
                                    throw e
                                } catch (e: Exception) {
                                    revealError = e.message ?: "Der Wert konnte nicht gelesen werden."
                                }
                            }
                        },
                    ) { Text("Gespeicherten Wert anzeigen") }
                }
                if (setting.hasValue) {
                    // Ein leerer Wert löscht die gespeicherte Zeile; danach gilt wieder der
                    // Standard des Kerns (`setting_inner`), nicht „nichts".
                    TextButton(onClick = { onSave(""); onDismiss() }) {
                        Text("Auf Standard zurücksetzen")
                    }
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = text.isNotBlank(),
                onClick = { onSave(text.trim()); onDismiss() },
            ) { Text("Speichern") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Abbrechen") } },
    )
}

@Composable
private fun SettingsSection(title: String, content: @Composable () -> Unit) {
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(title, style = MaterialTheme.typography.titleSmall)
            content()
        }
    }
}

/**
 * Die Frage der Bank während des Abrufs. Gezeigt wird, was der Kern geschickt hat: Text und
 * TAN-Verfahren der Bank, das photoTAN-Bild, die Weiterleitung. „Überspringen" gibt es nur, wenn
 * der Abruf schon läuft — eine Anmeldefrage lässt sich nicht auslassen, nur abbrechen (#1730).
 */
@Composable
private fun SyncChallengeDialog(
    challenge: SyncChallenge,
    fetching: Boolean,
    busy: Boolean,
    retrying: Boolean,
    onCode: (String) -> Unit,
    onSkip: () -> Unit,
    onCancel: () -> Unit,
) {
    var code by rememberSaveable(challenge.title, challenge.methodName) { mutableStateOf("") }
    val context = LocalContext.current
    var copied by remember(challenge.redirectUrl) { mutableStateOf(false) }
    var redirectProblem by remember(challenge.redirectUrl) { mutableStateOf<String?>(null) }
    val needsCode = challenge.kind == ChallengeKind.CODE || challenge.kind == ChallengeKind.IMAGE_CODE ||
        challenge.kind == ChallengeKind.REDIRECT
    val image = remember(challenge.image) {
        challenge.image?.let { bytes ->
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
        }
    }
    AlertDialog(
        onDismissRequest = onCancel,
        title = { Text(challenge.title.ifBlank { "Freigabe der Bank" }) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (challenge.message.isNotBlank()) {
                    Text(challenge.message, style = MaterialTheme.typography.bodySmall)
                }
                if (challenge.methodName.isNotBlank()) {
                    Text("Verfahren: ${challenge.methodName}", style = MaterialTheme.typography.bodySmall)
                }
                if (image != null) {
                    Image(
                        bitmap = image,
                        contentDescription = "photoTAN-Code der Bank",
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                if (challenge.kind == ChallengeKind.REDIRECT && challenge.redirectUrl != null) {
                    // Die Weiterleitung war reiner Text: sie ließ sich weder öffnen noch kopieren,
                    // also musste man sie vom Bildschirm abtippen (#2660 review).
                    Text(challenge.redirectUrl, style = MaterialTheme.typography.bodySmall)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        TextButton(
                            onClick = {
                                val opened = runCatching {
                                    context.startActivity(
                                        Intent(Intent.ACTION_VIEW, Uri.parse(challenge.redirectUrl)),
                                    )
                                }
                                redirectProblem = opened.exceptionOrNull()
                                    ?.let { "Kein Browser für die Weiterleitung (${it.javaClass.simpleName})." }
                            },
                        ) { Text("Im Browser öffnen") }
                        TextButton(
                            onClick = {
                                // Über den Systemdienst statt `LocalClipboardManager`: der ist in
                                // Compose 1.8 als veraltet markiert.
                                context.getSystemService(android.content.ClipboardManager::class.java)
                                    ?.setPrimaryClip(
                                        android.content.ClipData.newPlainText("Weiterleitung", challenge.redirectUrl),
                                    )
                                copied = true
                            },
                        ) { Text(if (copied) "Kopiert" else "Kopieren") }
                    }
                    redirectProblem?.let { problem ->
                        Text(problem, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                }
                if (!fetching) {
                    Text(
                        "Anmeldung bei der Bank — dieser Schritt lässt sich nur abbrechen.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                if (retrying) {
                    // Der Poll ist am Netz gescheitert; der Lauf lebt weiter und fragt im nächsten
                    // Takt erneut — sichtbar, statt still zu warten.
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        CircularProgressIndicator(modifier = Modifier.size(16.dp), strokeWidth = 2.dp)
                        Text(
                            "Verbindung gestört – neuer Versuch läuft …",
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
                if (needsCode) {
                    OutlinedTextField(
                        value = code,
                        onValueChange = { code = it },
                        label = {
                            Text(
                                if (challenge.kind == ChallengeKind.REDIRECT) {
                                    "Ergebnis der Weiterleitung"
                                } else {
                                    "TAN / Code"
                                },
                            )
                        },
                        singleLine = true,
                    )
                }
            }
        },
        confirmButton = {
            if (needsCode) {
                Button(onClick = { onCode(code) }, enabled = code.isNotBlank() && !busy) { Text("Weiter") }
            } else if (fetching) {
                // Während der Kern auf die Freigabe in der Bank-App wartet, ist `busy` gesetzt —
                // der Knopf war damit genau dann gesperrt, wenn man den Auftrag auslassen will
                // (#2660 review). Hier läuft kein Absenden, also gibt es nichts zu schützen.
                TextButton(onClick = onSkip) { Text("Diesen Auftrag überspringen") }
            }
        },
        dismissButton = {
            Row {
                if (fetching && needsCode) {
                    TextButton(onClick = onSkip, enabled = !busy) { Text("Überspringen") }
                }
                TextButton(onClick = onCancel) { Text("Abbrechen") }
            }
        },
    )
}

/**
 * Der Interaktionshost des Abrufs (PIN-Abfrage und Frage der Bank). Er hängt an MainActivity,
 * nicht an einer Karte: ein Abruf je Konto (#2809) kann von jedem Reiter aus fragen, nicht
 * nur von „Mehr" — sonst wartet eine Eingabe, die der Nutzer auf dem Kontenreiter nie sieht.
 */
@Composable
internal fun SyncInteractionHost(
    state: AppUiState,
    onStartSync: (Long, String) -> Unit,
    onSyncCode: (String) -> Unit,
    onSkipSyncOrder: () -> Unit,
    onCancelSync: () -> Unit,
    onDismissSync: () -> Unit,
) {
        // PIN-Abfrage: sie geht je Lauf an die Bank, nicht in den Tresor.
        val pinFor = state.syncPinFor
        if (pinFor != null) {
            // PIN nicht in den gespeicherten Zustand (#2660 review), siehe AddBankDialog.
            var pin by remember(pinFor.id) { mutableStateOf("") }
            AlertDialog(
                onDismissRequest = onDismissSync,
                title = { Text("Abruf: ${pinFor.displayName}") },
                text = {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(
                            "Für den Abruf braucht die Bank die PIN. Sie geht nur an die Bank und wird " +
                                "nicht gespeichert. Leer lassen, wenn sie im Tresor liegt.",
                            style = MaterialTheme.typography.bodySmall,
                        )
                        OutlinedTextField(
                            value = pin,
                            onValueChange = { pin = it },
                            label = { Text("PIN") },
                            singleLine = true,
                            visualTransformation = PasswordVisualTransformation(),
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                        )
                    }
                },
                confirmButton = {
                    Button(onClick = { onStartSync(pinFor.id, pin) }) { Text("Abrufen") }
                },
                dismissButton = {
                    TextButton(onClick = onDismissSync) { Text("Abbrechen") }
                },
            )
        }

        // Die Frage der Bank: Code, Freigabe in ihrer App, Weiterleitung oder ein laufender Download.
        state.syncChallenge?.let { challenge ->
            SyncChallengeDialog(
                challenge = challenge,
                fetching = state.syncFetching,
                busy = state.syncBusy,
                retrying = state.syncRetrying,
                onCode = onSyncCode,
                onSkip = onSkipSyncOrder,
                onCancel = onCancelSync,
            )
        }

}
