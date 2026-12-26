package de.girocrab.app.ui.screens

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.Alignment
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.Account
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.DepotActivities
import de.girocrab.app.model.DepotActivityFilter
import de.girocrab.app.model.DepotCoverage
import de.girocrab.app.model.DepotCoverageText
import de.girocrab.app.model.DepotHolding
import de.girocrab.app.model.DepotKpis
import de.girocrab.app.model.DepotMetrics
import de.girocrab.app.model.DepotPlanFigures
import de.girocrab.app.model.DepotReadState
import de.girocrab.app.model.DepotTile
import de.girocrab.app.model.DepotValue
import de.girocrab.app.model.DepotValueHistory
import de.girocrab.app.model.DepotValuePoint
import de.girocrab.app.model.DepotValueSegment
import de.girocrab.app.model.HoldingFigures
import de.girocrab.app.model.InvestmentDashboard
import de.girocrab.app.model.PositionCoverage
import de.girocrab.app.model.PositionHistoryState
import de.girocrab.app.model.SecurityTransaction
import de.girocrab.app.model.ValuePosition
import de.girocrab.app.model.depotMoney
import de.girocrab.app.model.depotPercent
import de.girocrab.app.model.depotSignedMoney
import de.girocrab.app.model.holdingPositionKey
import java.time.LocalDate
import java.time.YearMonth
import java.time.format.DateTimeFormatter
import java.util.Locale

private val DepotGainGreen = Color(0xFF15803D)
private val DepotLossRed = Color(0xFFB91C1C)
private const val DEPOT_MASK = "•••••"

/** Einmal je Punktliste vorbereitete Chartgeometrie; Canvas-Zeichnen parst keine Daten mehr. */
private class DepotChartData(
    val segments: List<DepotValueSegment>,
    val points: List<DepotValuePoint>,
    val epochByDate: Map<String, Long>,
    val firstEpoch: Long,
    val lastEpoch: Long,
    val minValue: Double,
    val maxValue: Double,
)

/**
 * 4.7a: das geöffnete Depot eines eigenen Kontos — Kennzahlen, Positionen, Aktivitäten, Wertverlauf
 * und (falls der Kern welche liefert) Sparpläne. Die Zahlen rechnen die reinen Funktionen aus
 * `DepotModels.kt` wie im Referenzclient; die Ansicht zeigt sie nur an.
 */
@Composable
fun DepotDetailContent(
    state: AppUiState,
    read: DepotReadState,
    account: Account,
    onOpenPositionHistory: (Long, ValuePosition) -> Unit,
    onClosePositionHistory: () -> Unit,
    onRetry: () -> Unit = {},
    detailTab: Int = 0,
    onDetailTab: (Int) -> Unit = {},
) {
    val masked = state.privacyMode
    val currency = account.currency.ifBlank { "EUR" }
    val hasPlans = read.plans?.plans?.isNotEmpty() == true
    val titles = buildList {
        add("Positionen")
        add("Aktivitäten")
        add("Verlauf")
        if (hasPlans) add("Sparpläne")
    }
    val selected = detailTab.coerceIn(0, titles.lastIndex)

    Column(Modifier.fillMaxWidth()) {
        if (read.loading && read.holdings.isEmpty() && read.transactions.isEmpty()) {
            LinearProgressIndicator(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp))
        }
        if (read.error != null) {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    read.error,
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.weight(1f),
                )
                TextButton(onClick = onRetry) { Text("Erneut versuchen") }
            }
        }
        TabRow(selectedTabIndex = selected) {
            titles.forEachIndexed { i, t ->
                Tab(
                    selected = selected == i,
                    onClick = { onDetailTab(i) },
                    text = { Text(t, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                )
            }
        }
        when (titles[selected]) {
            "Positionen" -> PositionsTab(read, currency, masked, account, onOpenPositionHistory)
            "Aktivitäten" -> ActivitiesTab(read, masked)
            "Verlauf" -> HistoryTab(read, account, masked)
            else -> PlansTab(read.plans ?: InvestmentDashboard(), currency, masked)
        }
    }

    state.positionHistory?.let { history ->
        PositionHistoryDialog(history, masked, onClosePositionHistory)
    }
}

// ---------------------------------------------------------------- Positionen

@Composable
private fun PositionsTab(
    read: DepotReadState,
    currency: String,
    masked: Boolean,
    account: Account,
    onOpenPositionHistory: (Long, ValuePosition) -> Unit,
) {
    val holdings = read.holdings
    val tiles = remember(holdings, read.transactions, currency) {
        DepotKpis.securities(holdings, read.transactions, currency)
    }
    val positionsByKey = remember(read.valuePositions) { read.valuePositions.associateBy { it.position } }
    val sold = read.valuePositions.filter { !it.held }
    LazyColumn(
        Modifier.fillMaxWidth().testTag("depot-positions"),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item { DepotTileGrid(tiles, masked) }
        item {
            val value = DepotValue.resolve(account.balanceCents, holdings)
            val label = if (value.source == de.girocrab.app.model.DepotValueSource.PositionSum) {
                "Summe der Positionen"
            } else {
                "Depotwert"
            }
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(
                    "$label: ${if (masked) DEPOT_MASK else depotMoney(value.cents, currency)}",
                    style = MaterialTheme.typography.titleSmall,
                )
                if (value.differenceCents != null) {
                    Text(
                        "Positionen: ${if (masked) DEPOT_MASK else depotMoney(value.positionSumCents, currency)} " +
                            "(${if (masked) DEPOT_MASK else depotSignedMoney(value.differenceCents, currency)} Differenz)",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
                Text(
                    "${holdings.size} Positionen",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        if (holdings.isEmpty()) {
            item { Text("Keine Positionen.", color = MaterialTheme.colorScheme.onSurfaceVariant) }
        }
        itemsIndexed(holdings.sortedByDescending { it.valueCents }, key = { index, h -> "holding:${h.key}:$index" }) { _, h ->
            val positionKey = holdingPositionKey(h.isin, h.name)
            DepotHoldingRow(
                h, currency, masked,
                positionKey?.let { positionsByKey[it] },
                read.accountId, onOpenPositionHistory,
            )
        }
        if (sold.isNotEmpty()) {
            item {
                Text(
                    "Verkaufte Positionen (${sold.size})",
                    style = MaterialTheme.typography.titleSmall,
                    modifier = Modifier.padding(top = 6.dp),
                )
            }
            items(sold, key = { "sold:${it.position}" }) { p ->
                SoldPositionRow(p, read.accountId, masked, onOpenPositionHistory)
            }
        }
    }
}

@Composable
private fun DepotTileGrid(tiles: List<DepotTile>, masked: Boolean) {
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        tiles.chunked(2).forEach { row ->
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                row.forEach { tile -> DepotTileCard(tile, masked, Modifier.weight(1f)) }
                if (row.size == 1) androidx.compose.foundation.layout.Spacer(Modifier.weight(1f))
            }
        }
    }
}

@Composable
private fun DepotTileCard(tile: DepotTile, masked: Boolean, modifier: Modifier = Modifier) {
    Card(
        modifier,
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant),
    ) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                tile.title,
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 2,
            )
            if (tile.value != null) {
                val tint = when {
                    tile.negative -> DepotLossRed
                    tile.positive -> DepotGainGreen
                    else -> Color.Unspecified
                }
                Text(
                    if (masked) DEPOT_MASK else tile.value,
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.SemiBold,
                    color = tint,
                    maxLines = 1,
                )
                tile.detail?.let {
                    Text(
                        if (masked) DEPOT_MASK else it,
                        style = MaterialTheme.typography.bodySmall,
                        color = tint,
                        maxLines = 2,
                    )
                }
                Text(
                    tile.footnote,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 3,
                )
            } else {
                Text(
                    "Nicht verfügbar",
                    style = MaterialTheme.typography.titleMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Text(
                    tile.missing,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 3,
                )
            }
        }
    }
}

@Composable
private fun DepotHoldingRow(
    h: DepotHolding,
    currency: String,
    masked: Boolean,
    valuePosition: ValuePosition?,
    accountId: Long,
    onOpenPositionHistory: (Long, ValuePosition) -> Unit,
) {
    val gain = HoldingFigures.gain(h)
    val day = HoldingFigures.dayChange(h)
    val clickable = valuePosition?.let { Modifier.clickable { onOpenPositionHistory(accountId, it) } } ?: Modifier
    Card(Modifier.fillMaxWidth().then(clickable)) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(
                    if (masked) DEPOT_MASK else h.displayName,
                    Modifier.weight(1f),
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    if (masked) DEPOT_MASK else depotMoney(h.valueCents, currency),
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                )
            }
            val ids = listOf(h.isin, h.wkn).filter { it.isNotBlank() }.joinToString(" · ")
            if (ids.isNotEmpty()) {
                Text(
                    if (masked) DEPOT_MASK else ids,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Text(
                "${if (masked) DEPOT_MASK else qty(h.quantity)} Stk. · " +
                    (if (masked) DEPOT_MASK else depotMoney(h.currentPriceCents, currency)) +
                    (h.nativePurchasePriceCents?.let {
                        " (Kauf ${if (masked) DEPOT_MASK else depotMoney(it, h.currency.ifBlank { currency })})"
                    } ?: ""),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (gain != null) {
                Text(
                    "${if (masked) DEPOT_MASK else depotSignedMoney(gain.cents, currency)}  " +
                        (gain.percent?.let { if (masked) DEPOT_MASK else depotPercent(it) } ?: ""),
                    style = MaterialTheme.typography.bodyMedium,
                    color = if (gain.cents >= 0) DepotGainGreen else DepotLossRed,
                    fontWeight = FontWeight.Medium,
                )
            }
            if (day != null) {
                Text(
                    "Tagesveränderung ${if (masked) DEPOT_MASK else depotSignedMoney(day.cents, currency)} " +
                        (if (masked) DEPOT_MASK else depotPercent(day.percent)),
                    style = MaterialTheme.typography.bodySmall,
                    color = if (day.cents >= 0) DepotGainGreen else DepotLossRed,
                )
            }
            if (valuePosition != null) {
                Text(
                    "Wertverlauf anzeigen",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
        }
    }
}

@Composable
private fun SoldPositionRow(
    p: ValuePosition,
    accountId: Long,
    masked: Boolean,
    onOpenPositionHistory: (Long, ValuePosition) -> Unit,
) {
    val whenText = if (p.lastValueCents == 0L) "verkauft ${p.lastDate}" else "zuletzt ${p.lastDate}"
    Card(Modifier.fillMaxWidth().clickable { onOpenPositionHistory(accountId, p) }) {
        Row(
            Modifier.fillMaxWidth().padding(12.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(
                    if (masked) DEPOT_MASK else p.name.ifEmpty { p.position },
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    if (masked) DEPOT_MASK else "$whenText · Verlauf ${p.firstDate} – ${p.lastDate}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Text(
                if (masked) DEPOT_MASK else depotMoney(p.lastValueCents, p.currency.ifBlank { "EUR" }),
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 1,
            )
        }
    }
}

// ---------------------------------------------------------------- Aktivitäten

@Composable
private fun ActivitiesTab(read: DepotReadState, masked: Boolean) {
    var filter by rememberSaveable { mutableStateOf(DepotActivityFilter.All) }
    val items = remember(read.transactions, filter) {
        DepotActivities.filtered(read.transactions, read.accountId, filter)
    }
    LazyColumn(
        Modifier.fillMaxWidth().testTag("depot-activities"),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item {
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                DepotActivityFilter.entries.forEach { f ->
                    FilterChip(
                        selected = filter == f,
                        onClick = { filter = f },
                        label = { Text(f.title) },
                    )
                }
            }
        }
        if (items.isEmpty()) {
            item {
                Text(
                    "Keine Aktivitäten im Zeitraum erfasst.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        items(items, key = { it.id }) { t -> DepotActivityRow(t, masked) }
    }
}

@Composable
private fun DepotActivityRow(t: SecurityTransaction, masked: Boolean) {
    val currency = t.currency.ifBlank { "EUR" }
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(
                    if (masked) DEPOT_MASK else DepotActivities.displayName(t),
                    Modifier.weight(1f),
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                val shown = DepotActivities.shownValueCents(t)
                Text(
                    if (shown == null) "–" else if (masked) DEPOT_MASK else depotMoney(shown, currency),
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                )
            }
            Text(
                (if (masked) DEPOT_MASK else DepotActivities.kindTitle(t)) +
                    " · ${if (masked) DEPOT_MASK else t.bookingDate}" +
                    (if (t.quantity != 0.0) " · ${if (masked) DEPOT_MASK else qty(t.quantity)} Stk." else ""),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            val fee = DepotActivities.feeCents(t)
            val tax = DepotActivities.taxCents(t)
            if (fee != 0L || tax != 0L) {
                Text(
                    "Gebühren ${if (masked) DEPOT_MASK else depotMoney(fee, currency)} · " +
                        "Steuern ${if (masked) DEPOT_MASK else depotMoney(tax, currency)}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            val note = DepotActivities.noteText(t)
            if (note.isNotEmpty()) {
                Text(
                    if (masked) DEPOT_MASK else note,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

// ---------------------------------------------------------------- Verlauf

@Composable
private fun HistoryTab(read: DepotReadState, account: Account, masked: Boolean) {
    val currency = account.currency.ifBlank { "EUR" }
    val points = read.valuePoints
    val coverageNote = DepotValueHistory.coverageNote(points)
    LazyColumn(
        Modifier.fillMaxWidth().testTag("depot-history"),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("Wertverlauf", style = MaterialTheme.typography.titleSmall)
                if (points.isEmpty()) {
                    Text(
                        "Noch kein Verlauf: der Wert wird ab dem ersten Abruf festgehalten.",
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                } else {
                    val valued = DepotValueHistory.valued(points)
                    if (masked) DepotMaskedChart(Modifier.fillMaxWidth().height(180.dp))
                    else DepotValueChart(points, Modifier.fillMaxWidth().height(180.dp))
                    coverageNote?.let {
                        Text(
                            it,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                    if (valued.isNotEmpty()) {
                        val first = valued.first()
                        val last = valued.last()
                        Text(
                            "Erster Wert ${if (masked) DEPOT_MASK else first.date}: ${if (masked) DEPOT_MASK else depotMoney(first.valueCents, currency)} · " +
                                "Letzter Wert ${if (masked) DEPOT_MASK else last.date}: ${if (masked) DEPOT_MASK else depotMoney(last.valueCents, currency)}",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                Text(
                    DepotValueHistory.FOOTNOTE,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        item {
            Text("Datenlage", style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(top = 6.dp))
        }
        if (read.coverage.isEmpty()) {
            item {
                Text(
                    "Keine Wertpapierdepots.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        // Die vielen Positionszeilen eines Depots sind eigene LazyColumn-Elemente: in einer
        // einzelnen Coverage-Karte würden sie beim Öffnen des Verlaufs alle sofort komponiert.
        read.coverage.forEach { d ->
            val prefix = "coverage-${d.accountId}"
            item(key = "$prefix-header") { DepotCoverageCard(d, masked) }
            val held = d.positions.filter { it.held }
            if (held.isNotEmpty()) {
                item(key = "$prefix-held-heading") {
                    DepotCoverageHeading("Positionen im Bestand (${held.size})")
                }
                items(held, key = { "$prefix-held-${it.position}" }) { p ->
                    DepotCoveragePositionRow(p, masked)
                }
            }
            if (d.heldWithoutHistory.isNotEmpty()) {
                item(key = "$prefix-nohist-heading") {
                    DepotCoverageHeading("Im Bestand ohne Verlauf (${d.heldWithoutHistory.size})")
                }
                itemsIndexed(
                    d.heldWithoutHistory,
                    key = { index, h -> "$prefix-nohist-$index-${h.isin}-${h.name}" },
                ) { _, h ->
                    Text(
                        if (masked) DEPOT_MASK else h.name.ifEmpty { h.isin },
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp),
                    )
                }
            }
            val ended = d.positions.filter { !it.held }
            if (ended.isNotEmpty()) {
                item(key = "$prefix-ended-heading") {
                    DepotCoverageHeading("Verlauf ohne Bestand (${ended.size})")
                }
                items(ended, key = { "$prefix-ended-${it.position}" }) { p ->
                    DepotCoveragePositionRow(p, masked)
                }
            }
        }
    }
}

@Composable
private fun DepotCoverageHeading(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.labelMedium,
        modifier = Modifier.padding(start = 12.dp, end = 12.dp, top = 4.dp),
    )
}

@Composable
private fun DepotCoveragePositionRow(p: PositionCoverage, masked: Boolean) {
    val label = if (masked) DEPOT_MASK else p.name.ifEmpty { p.position }
    Text(
        (if (masked) DEPOT_MASK else "$label: ${DepotCoverageText.position(p)}") +
            if (p.foreignCurrency) " (andere Währung)" else "",
        style = MaterialTheme.typography.bodySmall,
        maxLines = 2,
        overflow = TextOverflow.Ellipsis,
        modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp),
    )
}

@Composable
private fun DepotCoverageCard(d: DepotCoverage, masked: Boolean) {
    // Im Datenschutzmodus bleibt die Karte sichtbar, aber Depotname und Tarif-/Abdeckungsdaten
    // (Tage, Zeiträume, Quellen, Lücken) werden wie die übrigen Werte verdeckt.
    fun display(value: String): String = if (masked) DEPOT_MASK else value
    Card(Modifier.fillMaxWidth()) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(
                display(d.name.ifBlank { "Depot" }),
                fontWeight = FontWeight.SemiBold,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                display(DepotCoverageText.summary(d)),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            if (d.balanceOnly) {
                Text(
                    "Dieses Depot meldet nur seinen Saldo. Ein Verlauf entsteht mit den nächsten Abrufen.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (d.stale) {
                Text(
                    "Letzter Wert vom ${display(d.lastDate)}, älter als drei Werktage",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.error,
                )
            }
            if (d.foreignCurrencies.isNotEmpty()) {
                Text(
                    "Werte in ${display(d.foreignCurrencies.joinToString(", "))} werden getrennt geführt und nicht in die Summe gerechnet.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (!d.balanceOnly && d.sources.isNotEmpty()) {
                d.sources.forEach { s ->
                    Text(
                        "${DepotCoverageText.sourceTitle(s.source)}: ${display(DepotCoverageText.sourceDetail(s))}",
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
                if (d.sources.size > 1) {
                    Text("Zusammen: ${display(DepotCoverageText.summary(d))}", style = MaterialTheme.typography.bodySmall)
                }
                d.gaps.take(8).forEach { g ->
                    Text(
                        display(DepotCoverageText.gap(g, d.crypto)),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
                if (d.gaps.size > 8) {
                    Text(
                        "und ${if (masked) DEPOT_MASK else (d.gaps.size - 8).toString()} weitere",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

/**
 * Der Wertverlauf als Treppenlinie. Teilsummen (`coveredDepots < totalDepots`) laufen gestrichelt
 * und die Linie bricht an jedem Segment-Anfang, wie im Referenzclient (`DepotValueChart`).
 */
/** Datenschutzmodus: kein echter Kurvenverlauf, nur ein inhaltsunabhängiger Platzhalter. */
@Composable
private fun DepotMaskedChart(modifier: Modifier = Modifier) {
    Box(
        modifier.background(MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.35f)),
        contentAlignment = Alignment.Center,
    ) {
        Text(DEPOT_MASK, style = MaterialTheme.typography.titleLarge,
            color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun DepotValueChart(points: List<DepotValuePoint>, modifier: Modifier = Modifier, color: Color = Color.Unspecified) {
    val chart = remember(points) {
        val segments = DepotValueHistory.drawnSegments(points)
        val all = segments.flatMap { it.points }
        val dates = all.map { it.date }.sorted()
        val epochByDate = dates.mapNotNull { date ->
            runCatching { date to LocalDate.parse(date).toEpochDay() }.getOrNull()
        }.toMap()
        val d0 = epochByDate.values.firstOrNull() ?: 0L
        val d1 = epochByDate.values.lastOrNull() ?: d0
        DepotChartData(
            segments = segments,
            points = all,
            epochByDate = epochByDate,
            firstEpoch = d0,
            lastEpoch = d1,
            minValue = all.minOfOrNull { it.valueCents }?.toDouble() ?: 0.0,
            maxValue = all.maxOfOrNull { it.valueCents }?.toDouble() ?: 0.0,
        )
    }
    val lineColor = if (color == Color.Unspecified) MaterialTheme.colorScheme.primary else color
    val partialColor = lineColor.copy(alpha = 0.65f)
    Canvas(modifier) {
        val all = chart.points
        if (all.isEmpty()) return@Canvas
        val lo = chart.minValue
        val hi = chart.maxValue
        val span = if (hi > lo) hi - lo else 1.0
        fun x(date: String): Float {
            val d = chart.epochByDate[date] ?: chart.firstEpoch
            val f = if (chart.lastEpoch > chart.firstEpoch) {
                (d - chart.firstEpoch).toDouble() / (chart.lastEpoch - chart.firstEpoch)
            } else {
                0.5
            }
            return (size.width * f).toFloat()
        }
        fun y(value: Long): Float =
            (size.height * (1.0 - (value.toDouble() - lo) / span)).toFloat()
        val pad = 4f
        for (seg in chart.segments) {
            val pts = seg.points
            if (pts.size == 1) {
                drawCircle(partialColor, radius = 3f, center = Offset(x(pts[0].date), y(pts[0].valueCents)))
                continue
            }
            val path = Path()
            var prevY = y(pts[0].valueCents)
            path.moveTo(x(pts[0].date), prevY)
            for (i in 1 until pts.size) {
                val px = x(pts[i].date)
                val py = y(pts[i].valueCents)
                // step line: hold the previous value until the next date
                path.lineTo(px, prevY)
                path.lineTo(px, py)
                prevY = py
            }
            val effect = if (seg.isPartial) PathEffect.dashPathEffect(floatArrayOf(8f, 6f), 0f) else null
            drawPath(
                path,
                color = if (seg.isPartial) partialColor else lineColor,
                style = Stroke(width = 2.5f, pathEffect = effect),
            )
        }
        // Endwert as small dot at the right edge
        val last = all.last()
        drawCircle(lineColor, radius = 4f, center = Offset(x(last.date), y(last.valueCents)))
        // baseline
        drawLine(
            color = lineColor.copy(alpha = 0.15f),
            start = Offset(0f, size.height - pad),
            end = Offset(size.width, size.height - pad),
            strokeWidth = 1f,
        )
    }
}

// ---------------------------------------------------------------- Sparpläne

@Composable
private fun PlansTab(dashboard: InvestmentDashboard, currency: String, masked: Boolean) {
    val figures = remember(dashboard) { DepotPlanFigures.of(dashboard) }
    LazyColumn(
        Modifier.fillMaxWidth().testTag("depot-plans"),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item {
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        (if (masked) DEPOT_MASK else depotMoney(figures.investedCents, currency)) + " eingezahlt",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        color = Color(0xFF0E7490),
                    )
                    Text(
                        (if (masked) DEPOT_MASK else depotMoney(figures.monthlyCents, currency)) + " monatlich · " +
                            "Ø " + (if (masked) DEPOT_MASK else depotMoney(figures.averageCents, currency)) +
                            " je Monat im Zeitraum · " +
                            "${figures.executedMonths} von ${figures.months} Monaten mit Ausführung · " +
                            "${figures.pausedMonths}× ausgesetzt · ${figures.activePlans} aktive Pläne",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
        if (dashboard.plans.isEmpty()) {
            item {
                Text("Keine Sparpläne erkannt", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        items(dashboard.plans, key = { "plan:${it.merchant.key}" }) { plan ->
            Card(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                        Text(
                            if (masked) DEPOT_MASK else plan.merchant.name.ifBlank { "Sparplan" },
                            Modifier.weight(1f),
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            if (masked) DEPOT_MASK else depotMoney(plan.monthlyCents, currency),
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 1,
                        )
                    }
                    val ids = listOf(plan.merchant.isin, plan.merchant.wkn).filter { it.isNotBlank() }.joinToString(" · ")
                    if (ids.isNotEmpty()) {
                        Text(if (masked) DEPOT_MASK else ids, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Text(
                        (if (plan.active) "aktiv" else "beendet") +
                            (if (plan.lastDate.isNotEmpty()) " · zuletzt ${if (masked) DEPOT_MASK else plan.lastDate}" else "") +
                            " · insgesamt ${if (masked) DEPOT_MASK else depotMoney(plan.totalInvestedCents, currency)}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
        if (dashboard.months.isNotEmpty()) {
            item {
                Text("Eingezahlt je Monat", style = MaterialTheme.typography.titleSmall, modifier = Modifier.padding(top = 6.dp))
            }
            items(dashboard.months.reversed(), key = { it }) { month ->
                val sum = dashboard.plans.sumOf { plan ->
                    plan.executions.firstOrNull { it.month == month }?.amountCents ?: 0L
                }
                Row(Modifier.fillMaxWidth().padding(vertical = 2.dp), horizontalArrangement = Arrangement.SpaceBetween) {
                    Text(monthLabel(month), style = MaterialTheme.typography.bodySmall)
                    Text(
                        if (masked) DEPOT_MASK else depotMoney(sum, currency),
                        style = MaterialTheme.typography.bodySmall,
                    )
                }
            }
        }
    }
}

private fun monthLabel(month: String): String {
    val ym = runCatching { YearMonth.parse(month) }.getOrNull() ?: return month
    return ym.format(DateTimeFormatter.ofPattern("MMM yyyy", Locale.GERMANY))
}

// ---------------------------------------------------------------- Positionshistorie

@Composable
private fun PositionHistoryDialog(state: PositionHistoryState, masked: Boolean, onClose: () -> Unit) {
    val currency = state.currency.ifBlank { "EUR" }
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(if (masked) DEPOT_MASK else state.name.ifBlank { state.position }, maxLines = 2, overflow = TextOverflow.Ellipsis) },
        text = {
            Column(
                Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                when {
                    state.loading -> LinearProgressIndicator(Modifier.fillMaxWidth())
                    state.error != null -> Text(
                        if (masked) DEPOT_MASK else state.error,
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodySmall,
                    )
                    state.points.size < 2 -> Text(
                        "Noch kein Verlauf für diese Position",
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    else -> {
                        if (masked) DepotMaskedChart(Modifier.fillMaxWidth().height(180.dp))
                        else DepotValueChart(state.points, Modifier.fillMaxWidth().height(180.dp))
                        val first = state.points.first()
                        val last = state.points.last()
                        Text(
                            if (masked) DEPOT_MASK else "Verlauf ab ${first.date}",
                            style = MaterialTheme.typography.bodySmall,
                        )
                        if (last.valueCents == 0L) {
                            Text(
                                if (masked) DEPOT_MASK else "Nicht mehr im Depot seit ${last.date}",
                                style = MaterialTheme.typography.bodySmall,
                            )
                        } else {
                            Text(
                                "Letzter Wert: ${if (masked) DEPOT_MASK else depotMoney(last.valueCents, currency)}",
                                style = MaterialTheme.typography.bodySmall,
                            )
                        }
                    }
                }
                Text(
                    "Wert der Position (Menge × Kurs). Käufe und Verkäufe verändern ihn – er ist kein Kursverlauf.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        },
        confirmButton = { TextButton(onClick = onClose) { Text("Fertig") } },
    )
}

private fun qty(q: Double): String =
    java.text.NumberFormat.getNumberInstance(Locale.GERMANY).apply { maximumFractionDigits = 6 }.format(q)
