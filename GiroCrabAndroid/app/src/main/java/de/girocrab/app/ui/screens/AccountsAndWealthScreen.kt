package de.girocrab.app.ui.screens

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Archive
import de.girocrab.app.ui.theme.GiroColors
import androidx.compose.material.icons.filled.AccountBalance
import androidx.compose.material.icons.filled.AccountBalanceWallet
import androidx.compose.material.icons.filled.Autorenew
import androidx.compose.material.icons.filled.ChevronRight
import androidx.compose.material.icons.filled.CreditCard
import androidx.compose.material.icons.filled.Description
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.EventRepeat
import androidx.compose.material.icons.filled.ExpandLess
import androidx.compose.material.icons.filled.ExpandMore
import androidx.compose.material.icons.filled.FiberNew
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.Money
import androidx.compose.material.icons.filled.Payments
import androidx.compose.material.icons.filled.RequestQuote
import androidx.compose.material.icons.filled.Savings
import androidx.compose.material.icons.filled.ShowChart
import androidx.compose.material.icons.filled.Sync
import androidx.compose.material.icons.filled.TrendingUp
import androidx.compose.material.icons.filled.UploadFile
import androidx.compose.material.icons.filled.Wallet
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.TextButton
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountGroup
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.AppUiState
import de.girocrab.app.model.Booking
import de.girocrab.app.model.DepotValuePoint
import de.girocrab.app.model.Holding
import de.girocrab.app.model.VaultSnapshot
import de.girocrab.app.model.ConnectorKind
import de.girocrab.app.model.Scope
import de.girocrab.app.model.manualBookingAccounts
import de.girocrab.app.model.primaryCurrency
import java.text.NumberFormat
import java.util.Currency
import java.time.LocalDate
import java.util.Locale
import java.util.UUID
import kotlin.math.abs

/** Counters not derivable from the base snapshot; supplied by the caller (defaults = no badge). */
data class AccountsBadges(
    val unreadBookings: Int = 0,
    val documents: Int = 0,
    val contracts: Int = 0,
    val plannedPayments: Int = 0,
    val directDebits: Int = 0,
    val unreadByAccount: Map<String, Int> = emptyMap(),
    val documentsByAccount: Map<String, Int> = emptyMap(),
)

/** [formatMoney], or [marker] while the balance is unknown. Privacy mode hides both alike. */
fun balanceText(cents: Long, currency: String, masked: Boolean, unknown: Boolean, marker: String = "—"): String =
    if (unknown && !masked) marker else formatMoney(cents, currency, masked)

fun formatMoney(cents: Long, currency: String = "EUR", masked: Boolean = false): String {
    if (masked) return "••••"
    val nf = NumberFormat.getCurrencyInstance(Locale.GERMANY)
    runCatching { nf.currency = Currency.getInstance(currency) }
    return nf.format(cents / 100.0).replace('\u00A0', ' ').replace('\u202F', ' ')
}

fun accountKindLabel(k: AccountKind) = when (k) {
    AccountKind.Giro -> "Girokonto"
    AccountKind.Savings -> "Sparkonto"
    AccountKind.TimeDeposit -> "Festgeld"
    AccountKind.BuildingSavings -> "Bausparen"
    AccountKind.CreditCard -> "Kreditkarte"
    AccountKind.Depot -> "Depot"
    AccountKind.Loan -> "Kredit"
    AccountKind.Wallet -> "Wallet"
    AccountKind.Cash -> "Bargeld"
    AccountKind.Order -> "Bestellkonto"
}

fun accountKindIcon(k: AccountKind): ImageVector = when (k) {
    AccountKind.Giro -> Icons.Default.AccountBalance
    AccountKind.Savings -> Icons.Default.Savings
    AccountKind.TimeDeposit -> Icons.Default.Savings
    AccountKind.BuildingSavings -> Icons.Default.Savings
    AccountKind.CreditCard -> Icons.Default.CreditCard
    AccountKind.Depot -> Icons.Default.ShowChart
    AccountKind.Loan -> Icons.Default.RequestQuote
    AccountKind.Wallet -> Icons.Default.Wallet
    AccountKind.Cash -> Icons.Default.Money
    AccountKind.Order -> Icons.Default.Wallet
}

/** Pure composition of the net worth figures, kept out of the UI for testability. */
data class WealthBreakdown(
    val cash: Long,
    val depot: Long,
    val tangibles: Long,
    val loans: Long,
    val creditCards: Long,
    /** Currency every figure above is in. */
    val currency: String = "EUR",
    /** Currencies that hold money too, but are not converted — the screen has to say so. */
    val foreignCurrencies: Set<String> = emptySet(),
    /** At least one included asset balance is unknown, so the asset sums above are incomplete. */
    val hasUnknownAssets: Boolean = false,
    /** At least one included liability balance is unknown, so the liability sums above are incomplete. */
    val hasUnknownLiabilities: Boolean = false,
) {
    val hasUnknownBalances get() = hasUnknownAssets || hasUnknownLiabilities
    val assets get() = cash + depot + tangibles
    val liabilities get() = loans + creditCards
    val net get() = assets - liabilities
}

/** No complete value: the bank reported none and the positions do not stand in for it (none, or one without a price). */
fun depotValueUnknown(account: Account, holdings: List<Holding>): Boolean =
    account.balanceUnknown && (holdings.isEmpty() || holdings.any { it.priceCents == 0L })

fun wealthBreakdown(s: AppUiState): WealthBreakdown {
    val d = s.data
    // `effectiveInTotal` ist der wirksame Wert aus Gruppe/Archiv und eigenem Schalter.
    // Der eigene Schalter bleibt in `includeInTotal` und wird nur im Bearbeitungs-Sheet benutzt.
    val visible = d.accounts.filterNot { it.hidden || !it.effectiveInTotal }
    // No conversion anywhere in the vault: a total across currencies would have no unit.
    val currency = d.primaryCurrency()
    val counted = visible.filter { it.currency.ifBlank { "EUR" } == currency }
    val countedIds = counted.map { it.id }.toSet()
    // Same rule as `netWorthCents`: a loan's debt follows its account. Only a loan whose account is
    // missing from the snapshot is counted from the record — an excluded or foreign-currency account
    // keeps its debt out of this currency's sums, and nothing here converts.
    val allAccountIds = d.accounts.map { it.id }.toSet()
    // A tangible asset sits in an account that already carries its value. That account steps out of
    // every bucket and the asset is counted once, as "Sachwerte" — for an account that is excluded
    // from the totals, its asset is excluded too.
    val tangibleAccountIds = d.assets.map { it.accountId }.filter { it.isNotBlank() }.toSet()
    val plain = counted.filter { it.id !in tangibleAccountIds }
    val plainIds = plain.map { it.id }.toSet()
    val depotAccountsById = plain.filter { it.kind == AccountKind.Depot }.associateBy { it.id }
    val holdingsByAccount = d.holdings.filter { it.accountId in plainIds }
        .groupBy { it.accountId }
    // A holding without a price has no usable position valuation. Use the bank's
    // reported depot balance in that case instead of summing the zero placeholders;
    // when every position is valued, keep the signed sum (negative positions included).
    fun valueOf(accountId: String, holdings: List<Holding>): Long {
        val account = depotAccountsById[accountId]
        return if (account != null && holdings.any { it.priceCents == 0L }) account.balanceCents
        else holdings.sumOf { it.valueCents }
    }
    val depotFromHoldings = holdingsByAccount.entries.sumOf { (accountId, holdings) ->
        valueOf(accountId, holdings)
    }
    val depotFallbackUnknown = holdingsByAccount.entries.any { (accountId, holdings) ->
        val account = depotAccountsById[accountId]
        account != null && account.balanceUnknown && holdings.any { it.priceCents == 0L }
    }
    // Only the accounts whose balance actually enters one of the sums below can make
    // that side incomplete; foreign-currency, tangible and holdings-covered depots
    // are not summed from balanceCents at all. A depot without holdings still counts.
    val summed = plain.filter { it.kind != AccountKind.Depot || it.id !in holdingsByAccount }
    fun sumOf(vararg kinds: AccountKind) =
        plain.filter { it.kind in kinds }.sumOf { it.balanceCents }
    // A depot without positions counts with its balance, also next to depots that have some.
    val depotAccounts = summed.filter { it.kind == AccountKind.Depot }.sumOf { it.balanceCents }
    val cards = sumOf(AccountKind.CreditCard)
    val loanAccounts = sumOf(AccountKind.Loan)
    val liabilityKinds = setOf(AccountKind.Loan, AccountKind.CreditCard)
    val unknownSummed = summed.filter { it.balanceUnknown }
    return WealthBreakdown(
        cash = sumOf(
            AccountKind.Giro, AccountKind.Savings, AccountKind.TimeDeposit,
            AccountKind.BuildingSavings, AccountKind.Wallet, AccountKind.Cash, AccountKind.Order,
        ),
        depot = depotFromHoldings + depotAccounts,
        tangibles = d.assets
            .filter { it.accountId.isBlank() || it.accountId in countedIds }
            .sumOf { it.valueCents },
        loans = d.loans.filter { it.accountId !in allAccountIds }.sumOf { it.remainingCents } + abs(loanAccounts),
        creditCards = if (cards < 0) -cards else 0L,
        currency = currency,
        foreignCurrencies = visible.map { it.currency.ifBlank { "EUR" } }.toSet() - currency,
        hasUnknownAssets = depotFallbackUnknown || unknownSummed.any { it.kind !in liabilityKinds },
        hasUnknownLiabilities = unknownSummed.any { it.kind in liabilityKinds },
    )
}

/** Pure partition of non-hidden accounts for the Konten screen, kept out of Compose for testability. */
data class AccountsListPartition(
    val groups: List<Pair<AccountGroup, List<Account>>>,
    val orphans: List<Account>,
    val archivedCount: Int,
)

/**
 * Filters non-hidden accounts for display in the Konten screen:
 * - Always excludes `hidden` accounts.
 * - Excludes `archived` accounts unless [showArchived] is true.
 * - Omits groups that contain no visible accounts after filtering (e.g. archive-only groups while hidden).
 */
fun partitionVisibleAccounts(
    accounts: List<Account>,
    groups: List<AccountGroup>,
    showArchived: Boolean,
): AccountsListPartition {
    val nonHidden = accounts.filterNot { it.hidden }
    val archivedCount = nonHidden.count { it.archived }
    val visible = if (showArchived) nonHidden else nonHidden.filterNot { it.archived }
    val grouped = groups.mapNotNull { g ->
        val accs = visible.filter { it.groupId == g.id }
        if (accs.isEmpty()) null else g to accs
    }
    val groupIds = groups.map { it.id }.toSet()
    val orphans = visible.filter { it.groupId !in groupIds }
    return AccountsListPartition(
        groups = grouped,
        orphans = orphans,
        archivedCount = archivedCount,
    )
}

/** Group header balance total: archived accounts never contribute (matching iOS). */
fun groupBalanceCents(accounts: List<Account>): Long =
    accounts.filterNot { it.archived }.sumOf { it.balanceCents }

/** A group total is incomplete when any active balance in it is unknown. */
fun groupBalanceUnknown(accounts: List<Account>): Boolean =
    accounts.any { !it.archived && it.balanceUnknown }

/** Currency of a group header total, or null when active accounts mix currencies (no fake EUR sum). */
fun groupBalanceCurrency(accounts: List<Account>): String? {
    val currencies = accounts.filterNot { it.archived }
        .map { it.currency.trim().uppercase(Locale.ROOT).ifBlank { "EUR" } }
    val currency = currencies.firstOrNull() ?: return null
    return if (currencies.all { it == currency }) currency else null
}

/** Whether the per-account Sync action is available for [account] in [group]. */
fun canSyncAccount(account: Account, group: AccountGroup?): Boolean =
    !account.archived &&
        group != null &&
        group.connector != ConnectorKind.Manual &&
        group.connector != ConnectorKind.Import

@Composable
fun AccountsAndWealthScreen(
    state: AppUiState,
    badges: AccountsBadges = AccountsBadges(),
    onSelectGroup: (String) -> Unit = {},
    onSelectAccount: (String) -> Unit = {},
    onSync: (Account) -> Unit = {},
    onEditAccount: (Account) -> Unit = {},
    onNewManualBooking: (String?) -> Unit = {},
    onOpenWealth: () -> Unit = {},
    onOpenGroups: () -> Unit = {},
    onImportFile: () -> Unit = {},
    onNewOfflineAccount: () -> Unit = {},
    modifier: Modifier = Modifier,
) {
    val masked = state.privacyMode
    val wealth = remember(state.data) { wealthBreakdown(state) }
    val collapsed = remember { mutableStateOf(setOf<String>()) }
    var showArchived by rememberSaveable { mutableStateOf(false) }
    val offlineAccounts = remember(state.data.accounts, state.offlineAccountIds) {
        manualBookingAccounts(state.data, state.offlineAccountIds)
    }
    val partition = remember(state.data.accounts, state.data.groups, showArchived) {
        partitionVisibleAccounts(state.data.accounts, state.data.groups, showArchived)
    }

    LazyColumn(
        modifier = modifier.fillMaxWidth(),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        // iOS SidebarView: „Vermögen“ ist ein eigenes Ziel oben, die Konten stehen darunter unter
        // ihrem Abschnitt. Von den früheren acht gleichrangigen Karten bleiben nur Ziele, die es
        // auf Android gibt — die übrigen waren ohne Funktion.
        item {
            Row(
                Modifier.fillMaxWidth().clickable(onClick = onOpenWealth).padding(horizontal = 4.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(Icons.Default.TrendingUp, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                Spacer(Modifier.size(12.dp))
                Column(Modifier.weight(1f)) {
                    Text("Vermögen", style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Medium)
                    Text(
                        balanceText(wealth.net, wealth.currency, masked, wealth.hasUnknownBalances, "— (unvollständig)"),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Icon(Icons.Default.ChevronRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }

        item {
            Row(
                Modifier.fillMaxWidth().clickable(onClick = onOpenGroups).padding(horizontal = 4.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(Icons.Default.Folder, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                Spacer(Modifier.size(12.dp))
                Column(Modifier.weight(1f)) {
                    Text("Kontogruppen", style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Medium)
                    Text(
                        "Gruppen anlegen, umbenennen und Konten zuordnen",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Icon(Icons.Default.ChevronRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }

        if (!state.demoActive) {
            item {
                Row(
                    Modifier.fillMaxWidth().clickable(onClick = onImportFile).padding(horizontal = 4.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Icons.Default.UploadFile, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                    Spacer(Modifier.size(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text("Buchungen aus Datei importieren", style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Medium)
                        Text(
                            "CSV, XML, CAMT oder MT940",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Icon(Icons.Default.ChevronRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }

        item { SectionTitle("Konten") }
        // Wie iOS `OfflineAccountsUI.swift`: Offline-Konten gehören in den eigenen Tresor.
        if (state.vaultState == de.girocrab.app.model.VaultState.Own) {
            item {
                val iconTint = if (masked) {
                    MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.5f)
                } else {
                    MaterialTheme.colorScheme.primary
                }
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clickable(enabled = !masked, onClick = onNewOfflineAccount)
                        .padding(horizontal = 4.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Icons.Default.AccountBalanceWallet, contentDescription = null, tint = iconTint)
                    Spacer(Modifier.size(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text(
                            "Neues Offline-Konto",
                            style = MaterialTheme.typography.labelLarge,
                            fontWeight = FontWeight.Medium,
                            color = if (masked) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
                        )
                        Text(
                            if (masked) "Im Datenschutzmodus nicht verfügbar" else "Bargeld oder Konto ohne Bankzugang anlegen",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    if (!masked) {
                        Icon(Icons.Default.ChevronRight, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
        }
        // 4.5b: Ohne Offline-Konten gibt es keinen Einstieg — kein Dialog, der am Kern scheitert.
        if (offlineAccounts.isNotEmpty()) {
            item {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clickable(onClick = {
                            val selected = (state.scope as? Scope.OneAccount)?.accountId
                            onNewManualBooking(selected?.takeIf { id -> offlineAccounts.any { it.id == id } })
                        })
                        .padding(horizontal = 4.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Icons.Default.Add, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                    Spacer(Modifier.size(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text("Neue Buchung", style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Medium)
                        Text(
                            if (masked) "••••" else "Für ein Offline-Konto erfassen",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }
        items(partition.groups, key = { it.first.id }) { (g, accs) ->
            AccountGroupSection(
                group = g,
                accounts = accs,
                open = g.id !in collapsed.value,
                badges = badges,
                masked = masked,
                onToggle = {
                    collapsed.value = if (g.id in collapsed.value) collapsed.value - g.id else collapsed.value + g.id
                },
                onSelectGroup = { onSelectGroup(g.id) },
                onSelectAccount = onSelectAccount,
                onSync = onSync,
                onEditAccount = onEditAccount,
            )
        }
        // Accounts whose group is unknown must never disappear.
        if (partition.orphans.isNotEmpty()) {
            items(partition.orphans, key = { "orphan-${it.id}" }) { a ->
                AccountRow(a, null, badges, masked, { onSelectAccount(a.id) }, { onSync(a) }, { onEditAccount(a) })
            }
        }
        if (partition.archivedCount > 0) {
            item(key = "archived-toggle") {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(min = 48.dp)
                        .clickable { showArchived = !showArchived }
                        .padding(horizontal = 4.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(
                        Icons.Default.Archive,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Spacer(Modifier.size(12.dp))
                    Text(
                        text = if (showArchived) {
                            "Archivierte Konten ausblenden"
                        } else {
                            "Archivierte Konten anzeigen (${partition.archivedCount})"
                        },
                        style = MaterialTheme.typography.labelLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.weight(1f),
                    )
                    Icon(
                        if (showArchived) Icons.Default.ExpandLess else Icons.Default.ExpandMore,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }
    }
}

@Composable
private fun SectionTitle(text: String) {
    Text(text, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
}

@Composable
private fun AccountGroupSection(
    group: AccountGroup,
    accounts: List<Account>,
    open: Boolean,
    badges: AccountsBadges,
    masked: Boolean,
    onToggle: () -> Unit,
    onSelectGroup: () -> Unit,
    onSelectAccount: (String) -> Unit,
    onSync: (Account) -> Unit,
    onEditAccount: (Account) -> Unit,
) {
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
        elevation = CardDefaults.cardElevation(1.dp)) {
        Column {
            Row(
                Modifier.fillMaxWidth().clickable(onClick = onToggle).padding(horizontal = 12.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(Modifier.size(10.dp).clip(CircleShape).background(Color(group.colorHex)))
                Spacer(Modifier.size(8.dp))
                Text(group.name, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.weight(1f).clickable(onClick = onSelectGroup), maxLines = 1, overflow = TextOverflow.Ellipsis)
                val totalCurrency = groupBalanceCurrency(accounts)
                if (totalCurrency != null) {
                    Text(
                        balanceText(groupBalanceCents(accounts), totalCurrency, masked, groupBalanceUnknown(accounts)),
                        style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Icon(if (open) Icons.Default.ExpandLess else Icons.Default.ExpandMore,
                    contentDescription = if (open) "Gruppe einklappen" else "Gruppe ausklappen")
            }
            AnimatedVisibility(open) {
                Column {
                    accounts.forEach { a ->
                        AccountRow(a, group, badges, masked, { onSelectAccount(a.id) }, { onSync(a) }, { onEditAccount(a) })
                    }
                }
            }
        }
    }
}

@Composable
private fun AccountRow(
    account: Account,
    group: AccountGroup?,
    badges: AccountsBadges,
    masked: Boolean,
    onClick: () -> Unit,
    onSync: () -> Unit,
    onEdit: () -> Unit,
) {
    // Die Konto-Marke trägt die gespeicherte Kontofarbe; die Gruppe behält ihre eigene Farbe.
    val isArchived = account.archived
    val mutedAlpha = if (isArchived) 0.6f else 1f
    val tint = Color(account.colorHex)
    val unread = badges.unreadByAccount[account.id] ?: 0
    val docs = badges.documentsByAccount[account.id] ?: 0
    // Subtitle `Kind · Bank · Holder` (#587); holder falls back to the group name.
    val subtitle = listOfNotNull(
        if (isArchived) "Archiviert" else null,
        accountKindLabel(account.kind),
        account.bankName.takeIf { it.isNotBlank() },
        account.holder.takeIf { it.isNotBlank() } ?: group?.name?.takeIf { it.isNotBlank() },
    ).joinToString(" · ")
    val canSync = canSyncAccount(account, group)

    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        BadgedBox(
            badge = { if (unread > 0) Badge { Text(unread.toString()) } },
            modifier = Modifier.alpha(mutedAlpha),
        ) {
            Box(Modifier.size(36.dp).clip(RoundedCornerShape(10.dp)).background(tint.copy(alpha = 0.15f)),
                contentAlignment = Alignment.Center) {
                Icon(accountKindIcon(account.kind), contentDescription = null, tint = tint)
            }
        }
        Spacer(Modifier.size(12.dp))
        Column(Modifier.weight(1f).alpha(mutedAlpha)) {
            Text(
                account.name,
                style = MaterialTheme.typography.bodyLarge,
                color = if (isArchived) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                if (masked) (if (isArchived) "Archiviert" else "••••") else subtitle,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (docs > 0) {
            Icon(Icons.Default.Description, contentDescription = "$docs Belege", modifier = Modifier.size(16.dp).alpha(0.6f))
            Text(docs.toString(), style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(start = 2.dp, end = 8.dp))
        }
        // Archived accounts show no balance (matching iOS SidebarView.swift #667).
        if (!isArchived) {
            val negative = account.balanceCents < 0
            Text(
                balanceText(account.balanceCents, account.currency, masked, account.balanceUnknown),
                style = MaterialTheme.typography.bodyMedium,
                fontWeight = FontWeight.Medium,
                color = if (negative) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
            )
        }
        if (canSync) {
            IconButton(onClick = onSync) { Icon(Icons.Default.Sync, contentDescription = "Abrufen") }
        }
        IconButton(onClick = onEdit) { Icon(Icons.Default.Edit, contentDescription = "Konto bearbeiten") }
    }
}

@Composable
fun WealthOverview(w: WealthBreakdown, masked: Boolean, modifier: Modifier = Modifier) {
    Column(modifier, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        SectionTitle("Vermögen")
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
            WealthCard("Vermögenswerte", w.assets, GiroColors.Assets, masked, w.currency,
                Modifier.weight(1f), w.hasUnknownAssets)
            WealthCard("Verbindlichkeiten", w.liabilities, GiroColors.Liabilities, masked, w.currency,
                Modifier.weight(1f), w.hasUnknownLiabilities)
        }
        Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer)) {
            Row(Modifier.fillMaxWidth().padding(14.dp), horizontalArrangement = Arrangement.SpaceBetween) {
                Text("Nettovermögen", fontWeight = FontWeight.SemiBold)
                Text(
                    balanceText(w.net, w.currency, masked, w.hasUnknownBalances, "— (unvollständig)"),
                    fontWeight = FontWeight.Bold,
                )
            }
        }
        CompositionBar("Zusammensetzung Vermögen", w.assets, masked, listOf(
            Triple("Konten", w.cash, GiroColors.WealthCash),
            Triple("Depot", w.depot, GiroColors.WealthDepot),
            Triple("Sachwerte", w.tangibles, GiroColors.WealthTangible),
        ), w.currency, w.hasUnknownAssets)
        CompositionBar("Zusammensetzung Verbindlichkeiten", w.liabilities, masked, listOf(
            Triple("Kredite", w.loans, GiroColors.Liabilities),
            Triple("Kreditkarten", w.creditCards, GiroColors.WealthCreditCard),
        ), w.currency, w.hasUnknownLiabilities)
        // Silently dropping money in another currency would look like a complete total.
        if (w.foreignCurrencies.isNotEmpty() && !masked) {
            Text(
                "Nicht umgerechnet und daher nicht enthalten: " +
                    w.foreignCurrencies.sorted().joinToString(", ") + ".",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun WealthCard(
    title: String,
    cents: Long,
    color: Color,
    masked: Boolean,
    currency: String,
    modifier: Modifier,
    incomplete: Boolean = false,
) {
    Card(modifier, colors = CardDefaults.cardColors(containerColor = color.copy(alpha = 0.12f))) {
        Column(Modifier.padding(12.dp)) {
            Text(title, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(
                balanceText(cents, currency, masked, incomplete, "— (unvollständig)"),
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.Bold, color = color,
            )
        }
    }
}

@Composable
private fun CompositionBar(
    title: String,
    total: Long,
    masked: Boolean,
    parts: List<Triple<String, Long, Color>>,
    currency: String = "EUR",
    incomplete: Boolean = false,
) {
    val shown = parts.filter { it.second > 0 }
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(title, style = MaterialTheme.typography.labelLarge)
        if (shown.isEmpty() || total <= 0) {
            Text("Keine Daten", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            return@Column
        }
        Row(Modifier.fillMaxWidth().height(14.dp).clip(RoundedCornerShape(7.dp))) {
            shown.forEach { (_, v, c) ->
                Box(Modifier.weight(v.toFloat() / total).fillMaxHeight().background(c))
            }
        }
        shown.forEach { (label, v, c) ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(8.dp).clip(CircleShape).background(c))
                Spacer(Modifier.size(8.dp))
                Text(label, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                val pct = if (masked || incomplete) "" else " · ${(v * 100.0 / total).toInt()} %"
                val amount = balanceText(v, currency, masked, incomplete, "— (unvollständig)")
                Text(amount + pct, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}


// ---- Echter Depot-Wertverlauf (#3927; Ersatz für die erfundene Einstands-Kurve) --------------

internal val DepotRanges = listOf("1M" to 30, "6M" to 180, "1J" to 365, "Max" to 0)

/** Filtert die vollständige Kern-Historie auf den Zeitraum; `rangeDays <= 0` behält alles. */
fun depotHistoryWindow(
    points: List<DepotValuePoint>,
    rangeDays: Int,
    today: LocalDate = LocalDate.now(),
): List<DepotValuePoint> = if (rangeDays <= 0) points
else points.filter { runCatching { LocalDate.parse(it.date) >= today.minusDays(rangeDays.toLong()) }.getOrDefault(true) }

@Composable
private fun DepotValueChart(points: List<DepotValuePoint>, modifier: Modifier = Modifier) {
    if (points.size < 2) return
    val up = points.last().valueCents >= points.first().valueCents
    val line = if (up) GiroColors.WealthDepot else MaterialTheme.colorScheme.error
    Canvas(modifier.fillMaxWidth().height(120.dp)) {
        val lo = points.minOf { it.valueCents }.toDouble()
        val hi = points.maxOf { it.valueCents }.toDouble()
        val span = (hi - lo).takeIf { it > 0 } ?: 1.0
        fun pt(i: Int) = Offset(
            size.width * i / (points.size - 1),
            (size.height * (1 - (points[i].valueCents - lo) / span)).toFloat().coerceIn(4f, size.height - 4f),
        )
        fun segment(from: Int, to: Int) {
            if (to <= from) return
            val path = Path().apply { moveTo(pt(from).x, pt(from).y); for (i in from + 1..to) lineTo(pt(i).x, pt(i).y) }
            val fill = Path().apply { addPath(path); lineTo(pt(to).x, size.height); lineTo(pt(from).x, size.height); close() }
            drawPath(fill, line.copy(alpha = 0.15f))
            drawPath(path, line, style = Stroke(width = 4f))
        }
        // Ein Abdeckungswechsel bedeutet: hinter den beiden Nachbartagen stehen verschiedene Depots.
        var start = 0
        for (i in 1 until points.size) {
            if (points[i].coverageChanged) {
                segment(start, i - 1)
                start = i
            }
        }
        segment(start, points.size - 1)
    }
}

/** Währung der ausgewählten Depots: genau ein Depot behält seine Währung, sonst EUR. */
fun depotHistoryCurrency(d: VaultSnapshot, scope: Scope): String {
    val depotIds = when (scope) {
        Scope.All -> return "EUR"
        is Scope.Group -> d.accounts.filter { it.groupId == scope.groupId && it.kind == AccountKind.Depot }
            .mapNotNull { it.id.toLongOrNull() }.toSet()
        is Scope.OneAccount -> setOfNotNull(scope.accountId.toLongOrNull())
    }
    if (depotIds.size != 1) return "EUR"
    return d.accounts.firstOrNull { it.id.toLongOrNull() in depotIds }?.currency?.takeIf { it.isNotBlank() } ?: "EUR"
}

/** Letzter zusammenhängender Abschnitt ohne Abdeckungswechsel: nur darin ist die Veränderung eine Performance. */
fun finalCoverageSegment(points: List<DepotValuePoint>): List<DepotValuePoint> {
    if (points.isEmpty()) return points
    val start = points.indexOfLast { it.coverageChanged }.let { if (it < 0) 0 else it }
    return points.subList(start, points.size)
}

@Composable
private fun RangeChips(selected: Int, onSelect: (Int) -> Unit) {
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        DepotRanges.forEachIndexed { i, (label, _) ->
            FilterChip(selected = selected == i, onClick = { onSelect(i) }, label = { Text(label) })
        }
    }
}

@Composable
fun DepotValueHistoryCard(
    history: List<DepotValuePoint>,
    masked: Boolean,
    range: Int,
    onRange: (Int) -> Unit,
    currency: String = "EUR",
    modifier: Modifier = Modifier,
) {
    val shown = remember(history, range) { depotHistoryWindow(history, DepotRanges[range].second) }
    val latest = (shown.lastOrNull() ?: history.lastOrNull())?.valueCents
    val segment = remember(shown) { finalCoverageSegment(shown) }
    val change = if (segment.size >= 2) segment.last().valueCents - segment.first().valueCents else null
    val changeColor = if ((change ?: 0L) >= 0) GiroColors.WealthDepot else MaterialTheme.colorScheme.error
    Column(modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        SectionTitle("Depot-Wertverlauf")
        Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surface),
            elevation = CardDefaults.cardElevation(1.dp)) {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    DepotMetric("Letzter Stand", latest?.let { formatMoney(it, currency, masked) } ?: "—",
                        MaterialTheme.colorScheme.onSurface)
                    DepotMetric("Veränderung",
                        if (masked || change == null) "••••" else formatMoney(change, currency), changeColor)
                }
                if (!masked) {
                    if (shown.size >= 2) DepotValueChart(shown)
                    else Text("Keine Daten", style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                RangeChips(range, onRange)
            }
        }
    }
}

@Composable
private fun DepotMetric(label: String, value: String, color: Color) {
    Column {
        Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold, color = color)
    }
}
