package de.girocrab.app.ui.screens

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Tab
import androidx.compose.material3.ScrollableTabRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.CryptoPositionRow
import de.girocrab.app.model.DepotValuePoint
import de.girocrab.app.model.Holding
import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.ManualLoan
import de.girocrab.app.model.VaultState
import de.girocrab.app.model.TangibleAsset
import de.girocrab.app.model.WealthHistoryPointRow
import de.girocrab.app.model.CurrencyWealthHistoryRow
import de.girocrab.app.ui.theme.LocalGiroColors
import java.text.NumberFormat
import java.time.LocalDate
import java.util.Currency
import java.util.Locale
import kotlin.math.abs

private const val MASK = "•••••"

private fun money(cents: Long, currency: String = "EUR", masked: Boolean = false): String {
    if (masked) return MASK
    val nf = NumberFormat.getCurrencyInstance(Locale.GERMANY)
    runCatching { nf.currency = Currency.getInstance(currency) }
    return nf.format(cents / 100.0)
}

private fun pct(value: Double, masked: Boolean): String =
    if (masked) MASK else String.format(Locale.GERMANY, "%+.2f %%", value)

/** An interest rate has no grouping: "4.125" and "4,125" are both 4.125 %. */
internal fun parseRatePct(s: String): Double? =
    s.trim().takeIf { t -> t.all { it in '0'..'9' || it == '.' || it == ',' } }?.replace(',', '.')?.toDoubleOrNull()

/** Purchase-price input: German grouped comma values and dot-decimal values both work. */
private fun parsePurchasePrice(s: String): Double? {
    val t = s.trim()
    if (t.isEmpty()) return null
    return if (',' in t) t.replace(".", "").replace(',', '.').toDoubleOrNull() else t.toDoubleOrNull()
}

private fun qtyText(q: Double): String =
    NumberFormat.getNumberInstance(Locale.GERMANY).apply { maximumFractionDigits = 6 }.format(q)

private fun plainCents(c: Long): String = String.format(Locale.GERMANY, "%.2f", c / 100.0)

private fun parseDate(s: String): LocalDate? = runCatching { LocalDate.parse(s.trim()) }.getOrNull()

/** Depot, manual loans ("Kredite & Darlehen") and tangible assets ("Sachwerte"). */
@Composable
fun PortfolioAndAssetsScreen(
    state: AppUiState,
    onUpsertLoan: (ManualLoan, (Boolean, String?) -> Unit) -> Unit,
    onDeleteLoan: (String) -> Unit,
    onUpsertAsset: (TangibleAsset, (String?) -> Unit) -> Unit,
    onDeleteAsset: (String) -> Unit,
    /** Wechselt den Depot-Scope; null = alle Konten (CodeRabbit #3458 review). */
    onScope: (String?) -> Unit = {},
    /** Meldet das sichtbare Depot-Zeitfenster; null = Karte nicht sichtbar (kein Kern-Abruf). */
    onDepotHistoryDays: (Int?) -> Unit = {},
    onOpenAssetHistory: (TangibleAsset) -> Unit = {},
    onCloseAssetHistory: () -> Unit = {},
    onLoadCrypto: () -> Unit = {},
    onRefreshCrypto: () -> Unit = {},
    onSaveCrypto: (CryptoPositionRow?, String, Double, Double?) -> Unit = { _, _, _, _ -> },
    onDeleteCrypto: (CryptoPositionRow) -> Unit = {},
    /** 4.7: user-initiated refresh of missing metal/asset prices. */
    onRefreshAssetPrices: () -> Unit = {},
    /** 4.7: selected single depot whose detail lists should be loaded; null = none. */
    onDepotDetailsAccount: (String?) -> Unit = {},
    onDepotSavingsMonths: (Int) -> Unit = {},
    onOpenHoldingClassification: (Holding) -> Unit = {},
    onSaveHoldingClassification: (String?, String?) -> Unit = { _, _ -> },
    onCloseHoldingClassification: () -> Unit = {},
    modifier: Modifier = Modifier,
) {
    var tab by rememberSaveable { mutableStateOf(0) }
    val titles = listOf("Alles", "Cash", "Wertpapiere", "Sachwerte", "Kredite")
    Column(modifier.fillMaxWidth()) {
        ScrollableTabRow(selectedTabIndex = tab, edgePadding = 0.dp) {
            titles.forEachIndexed { i, t ->
                Tab(selected = tab == i, onClick = { tab = i }, text = { Text(t, maxLines = 1, overflow = TextOverflow.Ellipsis) })
            }
        }
        when (tab) {
            0 -> AllesTab(state, onDepotHistoryDays)
            1 -> CashTab(state)
            2 -> DepotTab(state, onScope, onDepotHistoryDays, onRefreshAssetPrices, onDepotDetailsAccount, onDepotSavingsMonths, onOpenHoldingClassification)
            3 -> AssetsTab(state, onUpsertAsset, onDeleteAsset, onLoadCrypto, onRefreshCrypto, onSaveCrypto, onDeleteCrypto, onOpenAssetHistory)
            else -> LoansTab(state, onUpsertLoan, onDeleteLoan)
        }
    }
    if (state.assetHistoryItemId != null) {
        AssetHistoryDialog(state, onCloseAssetHistory)
    }
    if (state.classificationHoldingId != null && state.classificationKey != null) {
        HoldingClassificationDialog(
            state,
            onSave = onSaveHoldingClassification,
            onDismiss = onCloseHoldingClassification,
        )
    }
}

// ---------------------------------------------------------------- Depot


@Composable
private fun AllesTab(
    state: AppUiState,
    onDepotHistoryDays: (Int?) -> Unit,
) {
    val m = state.privacyMode
    var range by rememberSaveable { mutableStateOf(2) }
    val days = DepotRanges[range].second
    LaunchedEffect(days, state.vaultSession) { onDepotHistoryDays(days) }
    DisposableEffect(Unit) { onDispose { onDepotHistoryDays(null) } }
    val wealth = remember(state.data) { wealthBreakdown(state) }
    LazyColumn(
        Modifier.fillMaxWidth(),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item { WealthOverview(wealth, m) }
        item {
            WealthHistoryCard(
                points = state.wealthHistory,
                other = state.wealthHistoryOther,
                loading = state.wealthHistoryLoading,
                error = state.wealthHistoryError,
                masked = m,
                range = range,
                onRange = { range = it },
            )
        }
        item {
            Text(
                "Einzelne Seiten: Cash, Wertpapiere, Sachwerte und Kredite.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** The accounts of the cash page: like the account list without hidden and archived ones. */
internal fun cashAccounts(accounts: List<Account>): List<Account> {
    val cashKinds = setOf(
        AccountKind.Giro, AccountKind.Savings, AccountKind.TimeDeposit,
        AccountKind.BuildingSavings, AccountKind.Wallet, AccountKind.Cash, AccountKind.Order,
    )
    return accounts.filter { it.kind in cashKinds && !it.hidden && !it.archived }
}

@Composable
private fun CashTab(state: AppUiState) {
    val m = state.privacyMode
    val accounts = cashAccounts(state.data.accounts)
    LazyColumn(
        Modifier.fillMaxWidth(),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item {
            Text("Cash-Konten", style = MaterialTheme.typography.titleMedium)
        }
        if (accounts.isEmpty()) {
            item {
                Text(
                    "Keine Cash-Konten vorhanden.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        items(accounts, key = { it.id }) { account ->
            Card(Modifier.fillMaxWidth()) {
                Row(
                    Modifier.padding(12.dp).fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text(
                            if (m) MASK else account.name,
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            accountKindLabel(account.kind),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Text(
                        money(account.balanceCents, account.currency, masked = m),
                        fontWeight = FontWeight.SemiBold,
                    )
                }
            }
        }
    }
}

@Composable
private fun DepotTab(
    state: AppUiState,
    onScope: (String?) -> Unit = {},
    onDepotHistoryDays: (Int?) -> Unit = {},
    onRefreshAssetPrices: () -> Unit = {},
    onDepotDetailsAccount: (String?) -> Unit = {},
    onDepotSavingsMonths: (Int) -> Unit = {},
    onOpenClassification: (Holding) -> Unit = {},
) {
    val m = state.privacyMode
    var range by rememberSaveable { mutableStateOf(2) }
    val days = DepotRanges[range].second
    LaunchedEffect(days, state.vaultSession) { onDepotHistoryDays(days) }
    DisposableEffect(Unit) { onDispose { onDepotHistoryDays(null) } }
    val detailAccountId = state.selectedAccountId?.takeIf { id ->
        state.data.accounts.any { it.id == id && it.kind == AccountKind.Depot }
    }
    LaunchedEffect(detailAccountId, state.vaultSession, state.analyticsEpoch) { onDepotDetailsAccount(detailAccountId) }
    DisposableEffect(Unit) { onDispose { onDepotDetailsAccount(null) } }
    val wealth = remember(state.data) { wealthBreakdown(state) }
    val holdings = state.data.holdings.filter { it.accountId in state.scopedAccountIds }
    val value = holdings.sumOf { it.valueCents }
    val cost = holdings.sumOf { it.costBasisCents }
    val gain = value - cost
    val gainPct = if (cost > 0) gain * 100.0 / cost else 0.0
    val colors = LocalGiroColors.current
    val gainColor = if (gain >= 0) colors.positive else colors.negative

    LazyColumn(
        Modifier.fillMaxWidth(),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                TextButton(onClick = { onScope(null) }) { Text("Alle Depots") }
                state.data.accounts.filter { it.kind == AccountKind.Depot }.forEach { acc ->
                    TextButton(onClick = { onScope(acc.id) }) {
                        Text(if (acc.id == state.selectedAccountId) "✓ ${acc.name}" else acc.name)
                    }
                }
            }
        }
        item {
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (state.vaultState == de.girocrab.app.model.VaultState.Own) {
                    TextButton(
                        onClick = onRefreshAssetPrices,
                        enabled = !state.assetPriceRefreshing,
                    ) {
                        Text(if (state.assetPriceRefreshing) "Kurse werden geladen …" else "Metallkurse aktualisieren")
                    }
                }
            }
        }
        item { WealthOverview(wealth, m) }
        item {
            DepotValueHistoryCard(
                state.depotHistory, m, range, { range = it },
                currency = state.depotHistoryCurrency,
            )
        }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Kpi("Depotwert", money(value, masked = m), Modifier.weight(1f))
                    Kpi("Einstand", money(cost, masked = m), Modifier.weight(1f))
                }
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Kpi("Gewinn/Verlust", money(gain, masked = m), Modifier.weight(1f), gainColor)
                    Kpi("Rendite", pct(gainPct, m), Modifier.weight(1f), gainColor)
                }
            }
        }
        if (holdings.isEmpty()) {
            item { Text("Keine Positionen.", color = MaterialTheme.colorScheme.onSurfaceVariant) }
        }
        items(holdings.sortedByDescending { it.valueCents }, key = { it.id }) { HoldingRow(it, m, onOpenClassification) }
        val detailCurrency = state.data.accounts
            .firstOrNull { it.id == detailAccountId }?.currency ?: "EUR"
        if (detailAccountId != null && state.depotDetailsAccountId == detailAccountId &&
            state.vaultState == de.girocrab.app.model.VaultState.Own) {
            item {
                Text("Wertpapieraktivitäten", style = MaterialTheme.typography.titleMedium)
            }
            when {
                state.depotDetailsLoading -> item { Text("Depot-Details werden geladen …") }
                state.depotDetailsError != null -> item {
                    Text(state.depotDetailsError, color = MaterialTheme.colorScheme.error)
                }
                state.depotSecurityTransactions.isEmpty() -> item {
                    Text("Keine Wertpapieraktivitäten.", color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                else -> items(
                    state.depotSecurityTransactions.take(50),
                    key = { "st-${it.id}" },
                ) { tx ->
                    Card(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                Text(tx.name, Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
                                Text(money(tx.valueCents, tx.currency, m), fontWeight = FontWeight.SemiBold)
                            }
                            Text(
                                "${tx.date} · ${tx.direction} · ${if (m) MASK else qtyText(tx.quantity)} Stk.",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }
            }
            val sold = state.depotValuePositions
                .filter { !it.held && !it.name.contains("Liquidität", ignoreCase = true) }
                .sortedByDescending { it.lastDate }
            if (sold.isNotEmpty()) {
                item { Text("Nicht gehaltene Positionen", style = MaterialTheme.typography.titleMedium) }
                items(sold, key = { "vp-${it.id}" }) { p ->
                    Card(Modifier.fillMaxWidth()) {
                        Row(
                            Modifier.padding(12.dp).fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text(p.name, fontWeight = FontWeight.SemiBold)
                                Text(
                                    "${p.firstDate} bis ${p.lastDate}",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                            Text(money(p.lastValueCents, p.currency, m))
                        }
                    }
                }
            }
            item {
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text("Sparpläne (${state.depotSavingsMonths} Monate)", style = MaterialTheme.typography.titleMedium)
                    TextButton(
                        onClick = {
                            val next = when (state.depotSavingsMonths) {
                                3 -> 12
                                12 -> 36
                                36 -> 60
                                else -> 3
                            }
                            onDepotSavingsMonths(next)
                        },
                    ) { Text("Zeitraum") }
                }
            }
            if (state.depotSavingsPlans.isEmpty()) {
                if (!state.depotDetailsLoading && state.depotDetailsError == null) {
                    item {
                        Text("Keine Sparpläne erkannt.", color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            } else {
                items(state.depotSavingsPlans, key = { "sp-${it.id}" }) { plan ->
                    Card(Modifier.fillMaxWidth()) {
                        Row(
                            Modifier.padding(12.dp).fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text(plan.merchant, fontWeight = FontWeight.SemiBold)
                                Text(
                                    "${if (plan.active) "aktiv" else "beendet"} · zuletzt ${plan.lastDate}",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                            Column(horizontalAlignment = Alignment.End) {
                                Text("${money(plan.monthlyCents, detailCurrency, masked = m)} / Monat")
                                Text(
                                    "insgesamt ${money(plan.totalInvestedCents, detailCurrency, masked = m)}",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}


@Composable
internal fun WealthHistoryCard(
    points: List<WealthHistoryPointRow>,
    other: List<CurrencyWealthHistoryRow>,
    loading: Boolean,
    error: String?,
    masked: Boolean,
    range: Int,
    onRange: (Int) -> Unit,
) {
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Gesamtverlauf", style = MaterialTheme.typography.titleMedium)
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                DepotRanges.forEachIndexed { index, (label, _) ->
                    TextButton(onClick = { onRange(index) }) {
                        Text(
                            label,
                            fontWeight = if (index == range) FontWeight.Bold else FontWeight.Normal,
                            maxLines = 1,
                        )
                    }
                }
            }
            val otherText = other.mapNotNull { series ->
                val cents = series.points.lastOrNull()?.netCents ?: return@mapNotNull null
                if (cents == 0L) null else money(cents, series.currency, masked = masked)
            }
            // Scheitert nur ein Teil (Fremdwährungen), bleibt der geladene Verlauf neben der Meldung stehen.
            if (error != null) {
                Text(error, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            }
            when {
                loading -> Text("Gesamtverlauf wird geladen …", style = MaterialTheme.typography.bodySmall)
                points.isEmpty() && otherText.isEmpty() -> if (error == null) Text(
                    "Kein Gesamtverlauf verfügbar.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodySmall,
                )
                points.isEmpty() -> Text(
                    "Zusätzlich: ${otherText.joinToString(" · ")}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                else -> {
                    val last = points.last().netCents
                    // Betrag und Kurve ohne Prozentzahl: ein neu erfasstes Depot oder ein eingetragener
                    // Sachwert hebt den Verlauf an und sähe sonst wie ein Gewinn aus.
                    Text(money(last, masked = masked), style = MaterialTheme.typography.titleLarge)
                    if (!masked && otherText.isNotEmpty()) {
                        Text(
                            "Zusätzlich: ${otherText.joinToString(" · ")}",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    if (!masked) {
                        val line = LocalGiroColors.current.positive
                        Canvas(Modifier.fillMaxWidth().height(120.dp)) {
                            val values = points.map { it.netCents }
                            val min = values.minOrNull() ?: 0L
                            val max = values.maxOrNull() ?: 0L
                            val span = (max - min).coerceAtLeast(1L)
                            val step = if (values.size > 1) size.width / (values.size - 1) else 0f
                            values.forEachIndexed { i, value ->
                                val x = i * step
                                val y = size.height - ((value - min).toFloat() / span) * size.height
                                if (i > 0) {
                                    val prev = values[i - 1]
                                    val px = (i - 1) * step
                                    val py = size.height - ((prev - min).toFloat() / span) * size.height
                                    drawLine(line, Offset(px, py), Offset(x, y), strokeWidth = 2f)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Kpi(title: String, value: String, modifier: Modifier = Modifier, valueColor: Color = Color.Unspecified) {
    Card(modifier, colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant)) {
        Column(Modifier.padding(12.dp)) {
            Text(title, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(value, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold, color = valueColor, maxLines = 1)
        }
    }
}

@Composable
private fun HoldingRow(h: Holding, masked: Boolean, onOpenClassification: (Holding) -> Unit = {}) {
    val colors = LocalGiroColors.current
    val color = if (h.gainCents >= 0) colors.positive else colors.negative
    val ids = listOf(h.isin, h.wkn).filter { it.isNotBlank() }.joinToString(" · ")
    Card(Modifier.fillMaxWidth().clickable { onOpenClassification(h) }) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(h.name, Modifier.weight(1f), fontWeight = FontWeight.SemiBold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Text(money(h.valueCents, masked = masked), fontWeight = FontWeight.SemiBold, maxLines = 1)
            }
            if (ids.isNotEmpty()) {
                Text(ids, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Text(
                "${if (masked) MASK else qtyText(h.quantity)} Stk. · " +
                    // Priced in the account's currency; the purchase price only when the core has a
                    // native figure — otherwise the EUR amount would be dressed up as USD.
                    money(h.priceCents, h.quoteCurrency, masked) +
                        (h.nativePurchasePriceCents
                            ?.let { " (Kauf ${money(it, h.nativeCurrency, masked)})" }
                            ?: ""),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Text(
                "${money(h.gainCents, masked = masked)}  ${pct(h.gainPct, masked)}",
                style = MaterialTheme.typography.bodyMedium,
                color = color,
                fontWeight = FontWeight.Medium,
            )
        }
    }
}

private val assetClassOptions = listOf(
    "AUTO" to "Automatisch",
    "EQUITY" to "Aktien",
    "BOND" to "Anleihen",
    "REAL_ESTATE" to "Immobilien",
    "COMMODITY" to "Rohstoffe",
    "CRYPTO" to "Krypto",
    "CASH" to "Cash",
    "MULTI_ASSET" to "Mischfonds",
    "OTHER" to "Sonstiges",
)

private val instrumentOptions = listOf(
    "AUTO" to "Automatisch",
    "SINGLE_SECURITY" to "Einzelwert",
    "ETF" to "ETF",
    "FUND" to "Fonds",
    "ETC_ETN" to "ETC/ETN",
    "DERIVATIVE" to "Derivat",
    "DIRECT_HOLDING" to "Direktbestand",
    "OTHER" to "Sonstiges",
)

@Composable
private fun ChoiceRow(
    label: String,
    value: String,
    options: List<Pair<String, String>>,
    onPick: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(label, style = MaterialTheme.typography.labelMedium)
        Box {
            OutlinedButton(onClick = { open = true }) {
                Text(options.firstOrNull { it.first == value }?.second ?: value)
            }
            DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
                options.forEach { (key, title) ->
                    DropdownMenuItem(
                        text = { Text(title) },
                        onClick = {
                            open = false
                            onPick(key)
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun HoldingClassificationDialog(
    state: AppUiState,
    onSave: (String?, String?) -> Unit,
    onDismiss: () -> Unit,
) {
    val initialClass = state.classificationAssetClass
    val initialInstrument = state.classificationInstrument
    val initialClassChoice = state.classificationAssetClassOverride ?: "AUTO"
    val initialInstrumentChoice = state.classificationInstrumentOverride ?: "AUTO"
    var assetClass by rememberSaveable(state.classificationKey) { mutableStateOf(initialClassChoice) }
    var instrument by rememberSaveable(state.classificationKey) { mutableStateOf(initialInstrumentChoice) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Klassifikation übersteuern") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(
                    "Kern: Anlageklasse ${initialClass.ifBlank { "unbekannt" }}, Instrument ${initialInstrument.ifBlank { "unbekannt" }}. „Automatisch“ entfernt die eigene Übersteuerung.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                ChoiceRow("Anlageklasse", assetClass, assetClassOptions) { assetClass = it }
                ChoiceRow("Instrument", instrument, instrumentOptions) { instrument = it }
                state.classificationError?.takeIf { it.isNotBlank() }?.let {
                    Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    onSave(
                        assetClass.takeIf { it != "AUTO" },
                        instrument.takeIf { it != "AUTO" },
                    )
                },
            ) { Text("Speichern") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Abbrechen") } },
    )
}

// ---------------------------------------------------------------- Loans

@Composable
private fun LoansTab(state: AppUiState, onUpsert: (ManualLoan, (Boolean, String?) -> Unit) -> Unit, onDelete: (String) -> Unit) {
    val m = state.privacyMode
    var editing by remember { mutableStateOf<ManualLoan?>(null) }
    var creating by remember { mutableStateOf(false) }
    var editorError by remember { mutableStateOf<String?>(null) }
    val loans = state.data.loans
    ListWithAdd(
        total = "Restschuld gesamt: ${money(-loans.sumOf { it.remainingCents }, masked = m)}",
        empty = loans.isEmpty(),
        emptyText = "Keine Kredite oder Darlehen.",
        addLabel = "Kredit anlegen",
        onAdd = { creating = true; editing = null; editorError = null },
        showAdd = !m,
    ) {
        items(loans, key = { it.accountId }) { l ->
            Card(Modifier.fillMaxWidth().clickable(enabled = !m) { editing = l; creating = false; editorError = null }) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        Text(l.name, Modifier.weight(1f), fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(money(-l.remainingCents, masked = m), color = LocalGiroColors.current.negative, fontWeight = FontWeight.SemiBold)
                    }
                    val repaid = l.repaid
                    if (repaid != null) {
                        androidx.compose.material3.LinearProgressIndicator(
                            progress = { repaid.toFloat() },
                            Modifier.fillMaxWidth().padding(vertical = 4.dp),
                        )
                        Text(
                            "${(repaid * 100).toInt()} % getilgt von ${money(l.originalCents!!, masked = m)}",
                            style = MaterialTheme.typography.bodySmall,
                        )
                    } else {
                        Text(
                            "Ursprünglicher Kreditbetrag fehlt im Tresor — kein Fortschritt rechenbar.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Text(
                        loanPayments(l, m),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Text(
                        loanSchedule(l) + (l.asOfDate?.let { " · Stand $it" } ?: ""),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
    var saving by remember { mutableStateOf(false) }
    if (!m && (creating || editing != null)) {
        LoanEditorDialog(
            initial = editing,
            saving = saving,
            serverError = editorError,
            onDraftChanged = { editorError = null },
            onDismiss = { if (!saving) { creating = false; editing = null; editorError = null } },
            onSave = { loan ->
                saving = true
                editorError = null
                onUpsert(loan) { ok, message ->
                    saving = false
                    if (ok || state.vaultState != VaultState.Own) {
                        creating = false
                        editing = null
                        editorError = null
                    } else {
                        editorError = message ?: "Darlehen konnte nicht gespeichert werden."
                    }
                }
            },
            onDelete = editing?.let { e -> { onDelete(e.accountId); editing = null; editorError = null } },
        )
    }
}

/** What the core reports about the repayments: how many, how much, and how it split. */
private fun loanPayments(l: ManualLoan, masked: Boolean): String =
    if (l.paymentCount == 0) {
        "Noch keine Rate verknüpft"
    } else {
        "Raten: ${l.paymentCount} · gezahlt ${money(l.paidCents, masked = masked)} " +
            "(Tilgung ${money(l.principalCents, masked = masked)}, Zins ${money(l.interestCents, masked = masked)})"
    }

/** Rate and remaining term; both come from the core, nothing is projected here. */
private fun loanSchedule(l: ManualLoan): String {
    val rate = l.interestRatePpm
        ?.let { String.format(Locale.GERMANY, "%.2f %% p. a.", it / 10_000.0) }
        ?: "zinsfrei"
    val rest = when (l.monthsLeft) {
        null -> "Restlaufzeit unbekannt"
        0 -> "getilgt"
        else -> "noch ${l.monthsLeft} Raten"
    }
    return "$rate · $rest"
}

/**
 * The record the demo editor saves. While the Stand (date and balance) stays as it was, the status
 * that belongs to it — remaining debt, linked payments, months left — stays too, so saving without
 * a change shows the same debt as before and as its account (#2137). Only a new Stand starts over.
 */
internal fun editedLoan(
    initial: ManualLoan?,
    name: String,
    originalCents: Long?,
    anchorDate: LocalDate,
    anchorBalanceCents: Long,
    interestRatePpm: Long?,
): ManualLoan {
    if (initial != null && initial.anchorDate == anchorDate && initial.anchorBalanceCents == anchorBalanceCents) {
        return initial.copy(name = name, originalCents = originalCents, interestRatePpm = interestRatePpm)
    }
    return ManualLoan(
        accountId = initial?.accountId ?: "l_${System.nanoTime()}",
        name = name,
        originalCents = originalCents,
        anchorDate = anchorDate,
        anchorBalanceCents = anchorBalanceCents,
        interestRatePpm = interestRatePpm,
        matchExpr = initial?.matchExpr ?: "",
        remainingCents = anchorBalanceCents,
        asOfDate = anchorDate,
        paymentCount = 0,
        paidCents = 0,
        principalCents = 0,
        interestCents = 0,
        beforeAnchorCount = 0,
        lastPaymentCents = null,
        lastPaymentDate = null,
        monthsLeft = null,
    )
}

/**
 * Loan editor. A real loan is a core account with a Stand; [AppViewModel.upsertLoan] writes it
 * through `createManualLoan`/`updateManualLoan`. The demo snapshot keeps its local record.
 */
@Composable
private fun LoanEditorDialog(
    initial: ManualLoan?,
    saving: Boolean = false,
    serverError: String? = null,
    onDraftChanged: () -> Unit = {},
    onDismiss: () -> Unit,
    onSave: (ManualLoan) -> Unit,
    onDelete: (() -> Unit)?,
) {
    var confirmDelete by remember { mutableStateOf(false) }
    var name by remember { mutableStateOf(initial?.name ?: "") }
    var principal by remember { mutableStateOf(initial?.originalCents?.let { centsInput(it) } ?: "") }
    var balance by remember { mutableStateOf(initial?.let { centsInput(it.anchorBalanceCents) } ?: "") }
    val initialRateText = remember(initial) {
        initial?.interestRatePpm?.let { String.format(Locale.GERMANY, "%.2f", it / 10_000.0) } ?: ""
    }
    var rate by remember { mutableStateOf(initialRateText) }
    var stand by remember { mutableStateOf((initial?.anchorDate ?: LocalDate.now()).toString()) }

    // A rejection from the core belongs to the draft that was sent, not to the corrected one.
    LaunchedEffect(name, principal, balance, rate, stand) { onDraftChanged() }

    val principalC = if (principal.isBlank()) null else parseBalanceCents(principal)
    val balanceC = parseBalanceCents(balance)
    val ratePct = if (rate.isBlank()) 0.0 else parseRatePct(rate)
    val standD = parseDate(stand)
    val error = when {
        name.isBlank() -> "Bitte einen Namen angeben."
        balanceC == null || balanceC < 0 -> "Restschuld ungültig."
        principal.isNotBlank() && (principalC == null || principalC <= 0) -> "Kreditbetrag ungültig."
        ratePct == null || ratePct < 0 || ratePct > 30 -> "Zinssatz muss zwischen 0 und 30 % liegen."
        standD == null -> "Datum im Format JJJJ-MM-TT."
        else -> null
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(if (initial == null) "Kredit anlegen" else "Kredit bearbeiten") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "Für Kredite ohne eigenes Konto bei der Bank, z. B. einen Autokredit. Die Restschuld gilt " +
                        "zum Stichtag; Raten danach zieht der Kern ab.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Field("Name", name, { name = it }, "z. B. Autokredit", KeyboardType.Text, enabled = !saving)
                Field("Ursprünglicher Kreditbetrag (€)", principal, { principal = it }, enabled = !saving)
                Field("Restschuld am Stichtag (€)", balance, { balance = it }, enabled = !saving)
                Field("Sollzins p. a. in %", rate, { rate = it }, "z. B. 4,99", enabled = !saving)
                Field("Stichtag (JJJJ-MM-TT)", stand, { stand = it }, keyboard = KeyboardType.Text, enabled = !saving)
                error?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
                serverError?.takeIf { it != error }?.let {
                    Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = error == null && !saving,
                onClick = {
                    onSave(
                        editedLoan(
                            initial = initial,
                            name = name.trim(),
                            originalCents = principalC,
                            anchorDate = standD!!,
                            anchorBalanceCents = balanceC!!,
                            // Unverändert angezeigter Zinssatz behält die gespeicherte Präzision;
                            // nur eine echte Eingabe wird aus dem zweistelligen Feld berechnet.
                            interestRatePpm = if (rate.trim() == initialRateText) initial?.interestRatePpm
                            else ratePct!!.let { if (it > 0) Math.round(it * 10_000) else null },
                        ),
                    )
                },
            ) { Text(if (initial == null) "Anlegen" else "Speichern") }
        },
        dismissButton = {
            Row {
                onDelete?.let { d ->
                    IconButton(
                        onClick = { confirmDelete = true },
                        enabled = !saving,
                    ) {
                        Icon(Icons.Filled.Delete, contentDescription = "Löschen", tint = MaterialTheme.colorScheme.error)
                    }
                    if (confirmDelete) {
                        AlertDialog(
                            onDismissRequest = { if (!saving) confirmDelete = false },
                            title = { Text("Kredit löschen?") },
                            text = {
                                Text("„${initial?.name.orEmpty()}“ wird archiviert und gelöscht. Das lässt sich nicht rückgängig machen.")
                            },
                            confirmButton = {
                                TextButton(
                                    enabled = !saving,
                                    onClick = { confirmDelete = false; d() },
                                ) { Text("Löschen") }
                            },
                            dismissButton = {
                                TextButton(onClick = { confirmDelete = false }) { Text("Abbrechen") }
                            },
                        )
                    }
                }
                TextButton(onClick = onDismiss) { Text("Abbrechen") }
            }
        },
    )
}

// ---------------------------------------------------------------- Assets

@Composable
private fun AssetsTab(
    state: AppUiState,
    onUpsert: (TangibleAsset, (String?) -> Unit) -> Unit,
    onDelete: (String) -> Unit,
    onLoadCrypto: () -> Unit,
    onRefreshCrypto: () -> Unit,
    onSaveCrypto: (CryptoPositionRow?, String, Double, Double?) -> Unit,
    onDeleteCrypto: (CryptoPositionRow) -> Unit,
    onOpenHistory: (TangibleAsset) -> Unit,
) {
    val m = state.privacyMode
    var editing by remember { mutableStateOf<TangibleAsset?>(null) }
    var creating by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    var saveError by remember { mutableStateOf<String?>(null) }
    var cryptoEditing by remember { mutableStateOf<CryptoPositionRow?>(null) }
    var cryptoCreating by remember { mutableStateOf(false) }
    LaunchedEffect(state.vaultState, state.vaultSession) {
        if (state.vaultState == de.girocrab.app.model.VaultState.Own) onLoadCrypto()
    }
    val assets = state.data.assets
    val editable = state.vaultState == de.girocrab.app.model.VaultState.Own || state.demoActive
    val editorAllowed = editable && !m
    val canEditAsset: (TangibleAsset) -> Boolean = { a ->
        state.demoActive || (state.vaultState == de.girocrab.app.model.VaultState.Own && a.priceSource == "manual")
    }
    LaunchedEffect(m) {
        if (m) {
            creating = false
            editing = null
            saveError = null
        }
    }
    ListWithAdd(
        total = "Sachwerte gesamt: ${money(assets.sumOf { it.valueCents }, masked = m)}",
        empty = assets.isEmpty(),
        emptyText = "Keine Sachwerte.",
        addLabel = "Sachwert anlegen",
        onAdd = { saveError = null; creating = true },
        showAdd = editorAllowed,
    ) {
        if (state.vaultState == de.girocrab.app.model.VaultState.Own) {
            item {
                Text(
                    "Automatisch bepreiste Sachwerte werden im Desktop-Client bearbeitet; manuelle Sachwerte lassen sich hier anlegen und ändern.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        items(assets, key = { it.id }) { a ->
            val canEdit = canEditAsset(a) && !m
            val click = when {
                canEdit -> Modifier.clickable { saveError = null; editing = a }
                state.vaultState == de.girocrab.app.model.VaultState.Own && !m -> Modifier.clickable { onOpenHistory(a) }
                else -> Modifier
            }
            Card(Modifier.fillMaxWidth().then(click)) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        Text(a.name, Modifier.weight(1f), fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(money(a.valueCents, masked = m), fontWeight = FontWeight.SemiBold)
                    }
                    Text(
                        "Erworben ${a.acquiredDate}" + if (a.note.isNotBlank()) " · ${a.note}" else "",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (canEdit && state.vaultState == de.girocrab.app.model.VaultState.Own && !m) {
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                            TextButton(onClick = { onOpenHistory(a) }) { Text("Verlauf") }
                        }
                    }
                }
            }
        }
        if (state.vaultState == de.girocrab.app.model.VaultState.Own) {
            item {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text("Krypto-Positionen", style = MaterialTheme.typography.titleMedium)
                Row {
                    TextButton(
                        onClick = onRefreshCrypto,
                        enabled = !state.cryptoRefreshing,
                    ) { Text(if (state.cryptoRefreshing) "Lade Kurse …" else "Kurse") }
                    TextButton(enabled = !m, onClick = { cryptoCreating = true }) { Text("Anlegen") }
                }
            }
        }
        when {
            state.cryptoLoading -> item { Text("Krypto-Positionen werden geladen …") }
            state.cryptoError != null -> item {
                Text(state.cryptoError, color = MaterialTheme.colorScheme.error)
            }
            state.cryptoPositions.isEmpty() -> item {
                Text("Keine Krypto-Positionen.", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            else -> items(
                state.cryptoPositions,
                key = { "crypto-${it.accountId}-${it.symbol}" },
            ) { p ->
                Card(Modifier.fillMaxWidth().clickable(enabled = !m) { cryptoEditing = p }) {
                    Row(
                        Modifier.padding(12.dp).fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(p.symbol, fontWeight = FontWeight.SemiBold)
                            Text(
                                "${if (m) MASK else qtyText(p.quantity)} ${p.symbol}" +
                                    (p.priceEur?.let {
                                        " · ${if (m) MASK else if (it >= 0.005) money(Math.round(it * 100)) else String.format(java.util.Locale.GERMANY, "%.6f", it) + " €"}/Stk."
                                    } ?: ""),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Text(money(p.valueCents, masked = m), fontWeight = FontWeight.SemiBold)
                    }
                }
            }
        }
    }
    }
    if (editorAllowed && (creating || editing != null)) {
        AssetEditorDialog(
            initial = editing,
            saving = saving,
            saveError = saveError,
            onDismiss = { if (!saving) { creating = false; editing = null } },
            onSave = { asset ->
                saving = true
                saveError = null
                onUpsert(asset) { error ->
                    saving = false
                    if (error == null) {
                        creating = false
                        editing = null
                    } else {
                        saveError = error
                    }
                }
            },
            onDelete = editing?.let { e -> { onDelete(e.id); editing = null } },
        )
    }
    if (state.vaultState == de.girocrab.app.model.VaultState.Own && !m && cryptoCreating) {
        CryptoEditorDialog(
            initial = null,
            onSave = { sym, qty, price -> onSaveCrypto(null, sym, qty, price); cryptoCreating = false },
            onDismiss = { cryptoCreating = false },
            onDelete = null,
        )
    }
    if (state.vaultState == de.girocrab.app.model.VaultState.Own && !m && cryptoEditing != null) {
        val current = cryptoEditing
        CryptoEditorDialog(
            initial = current,
            onSave = { sym, qty, price -> onSaveCrypto(current, sym, qty, price); cryptoEditing = null },
            onDismiss = { cryptoEditing = null },
            onDelete = { if (current != null) onDeleteCrypto(current); cryptoEditing = null },
        )
    }
}

@Composable
private fun AssetEditorDialog(
    initial: TangibleAsset?,
    saving: Boolean,
    saveError: String?,
    onDismiss: () -> Unit,
    onSave: (TangibleAsset) -> Unit,
    onDelete: (() -> Unit)?,
) {
    var name by remember { mutableStateOf(initial?.name ?: "") }
    var value by remember { mutableStateOf(initial?.let { plainCents(it.valueCents) } ?: "") }
    var date by remember { mutableStateOf((initial?.acquiredDate ?: LocalDate.now()).toString()) }
    var note by remember { mutableStateOf(initial?.note ?: "") }
    var confirmDelete by remember { mutableStateOf(false) }

    val valueC = parseBalanceCents(value)
    val dateD = parseDate(date)
    val error = when {
        name.isBlank() -> "Bitte einen Namen angeben."
        valueC == null || valueC < 0 -> "Wert ungültig."
        dateD == null -> "Datum im Format JJJJ-MM-TT."
        dateD.isAfter(LocalDate.now()) -> "Das Datum darf nicht in der Zukunft liegen."
        else -> null
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(if (initial == null) "Sachwert anlegen" else "Sachwert bearbeiten") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Field("Name", name, { name = it }, "z. B. Fahrzeug, Immobilie", KeyboardType.Text, enabled = !saving)
                // A new asset starts with the value of its purchase date, as on the other platforms.
                Field(if (initial == null) "Kaufpreis (€)" else "Aktueller Wert (€)", value, { value = it }, enabled = !saving)
                Field("Erwerbsdatum (JJJJ-MM-TT)", date, { date = it }, keyboard = KeyboardType.Text, enabled = !saving)
                if (initial == null) {
                    Text(
                        "Der Kaufpreis ist der erste Wert im Verlauf. Den heutigen Wert tragen Sie nach dem Anlegen ein: Sachwert antippen.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Field("Notiz", note, { note = it }, keyboard = KeyboardType.Text, enabled = !saving)
                (error ?: saveError)?.let {
                    Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = error == null && !saving,
                onClick = {
                    onSave(
                        initial?.copy(
                            name = name.trim(),
                            valueCents = valueC!!,
                            acquiredDate = dateD!!,
                            note = note.trim(),
                        ) ?: TangibleAsset(
                            id = "a_${System.nanoTime()}",
                            name = name.trim(),
                            valueCents = valueC!!,
                            acquiredDate = dateD!!,
                            note = note.trim(),
                        ),
                    )
                },
            ) { Text(if (initial == null) "Anlegen" else "Speichern") }
        },
        dismissButton = {
            Row {
                if (onDelete != null) {
                    IconButton(onClick = { confirmDelete = true }, enabled = !saving) { Icon(Icons.Filled.Delete, contentDescription = "Löschen", tint = MaterialTheme.colorScheme.error) }
                }
                TextButton(onClick = onDismiss, enabled = !saving) { Text("Abbrechen") }
            }
        },
    )
    if (confirmDelete && onDelete != null) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text("„${initial?.name.orEmpty()}“ löschen?") },
            text = { Text("Der Sachwert und sein Verlauf werden entfernt.") },
            confirmButton = { TextButton(onClick = { confirmDelete = false; onDelete() }) { Text("Löschen") } },
            dismissButton = { TextButton(onClick = { confirmDelete = false }) { Text("Abbrechen") } },
        )
    }
}

@Composable
private fun CryptoEditorDialog(
    initial: CryptoPositionRow?,
    onSave: (String, Double, Double?) -> Unit,
    onDismiss: () -> Unit,
    onDelete: (() -> Unit)?,
) {
    var symbol by remember(initial?.symbol) { mutableStateOf(initial?.symbol ?: "") }
    var quantity by remember(initial?.quantity) {
        mutableStateOf(initial?.quantity?.toString()?.replace('.', ',') ?: "")
    }
    var purchase by remember(initial?.purchasePriceEur) {
        mutableStateOf(initial?.purchasePriceEur?.toString()?.replace('.', ',') ?: "")
    }
    val qty = quantity.trim().replace(',', '.').toDoubleOrNull()
    val price = if (purchase.isBlank()) null else parsePurchasePrice(purchase)
    val error = when {
        symbol.isBlank() -> "Symbol eingeben."
        qty == null || qty <= 0.0 -> "Menge größer 0 eingeben."
        purchase.isNotBlank() && price == null -> "Kaufpreis als Zahl eingeben."
        else -> null
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(if (initial == null) "Krypto-Position anlegen" else "Krypto-Position bearbeiten") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Field("Symbol", symbol, { symbol = it.uppercase() }, "z. B. BTC", KeyboardType.Text)
                Field("Menge", quantity, { quantity = it }, "z. B. 0,25", KeyboardType.Decimal)
                Field(
                    "Kaufpreis je Stück (€, optional)",
                    purchase,
                    { purchase = it },
                    "leer = unbekannt",
                    KeyboardType.Decimal,
                )
                error?.let {
                    Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = error == null,
                onClick = { onSave(symbol.trim().uppercase(), qty!!, price) },
            ) { Text(if (initial == null) "Anlegen" else "Speichern") }
        },
        dismissButton = {
            Row {
                onDelete?.let { d -> IconButton(onClick = d) { Icon(Icons.Filled.Delete, contentDescription = "Löschen", tint = MaterialTheme.colorScheme.error) } }
                TextButton(onClick = onDismiss) { Text("Abbrechen") }
            }
        },
    )
}

@Composable
private fun AssetHistoryDialog(state: AppUiState, onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(state.assetHistoryName.ifBlank { "Sachwertverlauf" }) },
        text = {
            Column(
                Modifier.heightIn(max = 360.dp).verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                when {
                    state.assetHistoryLoading -> Text("Verlauf wird geladen …")
                    state.assetHistoryError != null -> Text(
                        state.assetHistoryError,
                        color = MaterialTheme.colorScheme.error,
                    )
                    state.assetHistoryPoints.isEmpty() -> Text("Keine Wertpunkte vorhanden.")
                    else -> state.assetHistoryPoints.takeLast(90).reversed().forEach { point ->
                        Row(
                            Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                        ) {
                            Text(point.date, style = MaterialTheme.typography.bodyMedium)
                            Text(
                                money(point.valueCents, masked = state.privacyMode),
                                style = MaterialTheme.typography.bodyMedium,
                            )
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text("Schließen") } },
    )
}

// ---------------------------------------------------------------- Shared

@Composable
private fun ListWithAdd(
    total: String,
    empty: Boolean,
    emptyText: String,
    addLabel: String,
    onAdd: () -> Unit,
    showAdd: Boolean = true,
    content: androidx.compose.foundation.lazy.LazyListScope.() -> Unit,
) {
    LazyColumn(
        Modifier.fillMaxWidth(),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
                Text(total, Modifier.weight(1f), style = MaterialTheme.typography.titleSmall)
                if (showAdd) {
                    TextButton(onClick = onAdd) {
                        Icon(Icons.Filled.Add, contentDescription = null)
                        Text(addLabel, Modifier.padding(start = 4.dp))
                    }
                }
            }
        }
        if (empty) item { Text(emptyText, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        content()
    }
}

@Composable
private fun Field(
    label: String,
    value: String,
    onChange: (String) -> Unit,
    placeholder: String? = null,
    keyboard: KeyboardType = KeyboardType.Decimal,
    enabled: Boolean = true,
) {
    OutlinedTextField(
        value = value,
        onValueChange = onChange,
        label = { Text(label) },
        placeholder = placeholder?.let { { Text(it) } },
        singleLine = true,
        enabled = enabled,
        keyboardOptions = KeyboardOptions(keyboardType = keyboard),
        modifier = Modifier.fillMaxWidth(),
    )
}
