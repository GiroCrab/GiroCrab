package de.girocrab.app.model

import java.time.LocalDate
import uniffi.girocrab_core.Rule as CoreRule

/** Domain models mirroring `girocrab-core` (models.rs). All money values are cents (Long). */

enum class ConnectorKind { FinTS, Comdirect, TradeRepublic, EnableBanking, PayPal, Import, Manual }

enum class AccountKind { Giro, Savings, CreditCard, Depot, Loan, Wallet, Cash }

data class AccountGroup(
    val id: String,
    val name: String,
    val connector: ConnectorKind,
    val colorHex: Long = 0xFF2E7D32,
)

data class Account(
    val id: String,
    val groupId: String,
    val bankName: String,
    val name: String,
    val iban: String?,
    val kind: AccountKind,
    val balanceCents: Long,
    val currency: String = "EUR",
    val hidden: Boolean = false,
    /** The core's `inTotal`: false = the account is excluded from overall sums. */
    val includeInTotal: Boolean = true,
    /** Account holder (#587). */
    val holder: String = "",
)

data class SplitPart(
    val categoryId: String?,
    val amountCents: Long,
    val note: String = "",
)

data class Booking(
    val id: String,
    val accountId: String,
    val bookingDate: LocalDate,
    val valueDate: LocalDate = bookingDate,
    val amountCents: Long,
    val counterparty: String,
    val purpose: String,
    val reference: String? = null,
    val categoryId: String? = null,
    val categoryByRule: Boolean = false,
    val tagIds: Set<String> = emptySet(),
    val note: String = "",
    val splits: List<SplitPart> = emptyList(),
    val currency: String = "EUR",
    val checked: Boolean = true,
    val documentCount: Int = 0,
    val isTransfer: Boolean = false,
    val transferReason: String = "",
    val counterpartyIban: String = "",
    /** Separate from [purpose] in the core; rules can match it on its own. */
    val bookingText: String = "",
) {
    val isIncome get() = amountCents > 0
}

data class Category(
    val id: String,
    val name: String,
    val parentId: String? = null,
    val colorHex: Long = 0xFF607D8B,
    val icon: String = "label",
    val monthlyBudgetCents: Long? = null,
)

data class Tag(val id: String, val name: String, val colorHex: Long = 0xFF1976D2)

/**
 * What a rule would change right now (#1880, Teil 3). With an open vault the core counts the
 * matches itself (`preview_rule`), capped at the limit the caller asked for; the demo counts
 * locally and says so, because its answer is the app's stand-in, not the core's.
 */
data class RulePreview(val count: Int, val capped: Boolean = false, val local: Boolean = false)

/*
 * Rules are the core's type (#1880): [VaultSnapshot.rules] holds `uniffi.girocrab_core.Rule`
 * directly, the same record the Apple client uses. There is no app-side rule type anymore, so a
 * rule the editor writes cannot differ from a rule the core reads back.
 */

/**
 * A standing order as the core stores it. There is no "next date" field in the core: the dates are
 * [firstDate], [lastDate], [execDay] plus [unit]/[every]. Everything shown as the next run comes
 * from the core via list_planned_payments and is mapped into [nextDate].
 */
data class StandingOrder(
    val id: String,
    val accountId: String,
    val recipient: String,
    val iban: String,
    val amountCents: Long,
    val purpose: String,
    /** `W` = weeks, `M` = months — the core's `time_unit`. */
    val unit: String,
    /** How many [unit]s lie between two runs (1 = monthly or weekly, 3 = quarterly). */
    val every: Int,
    /** Day of the month the bank executes on; 0 is clamped to day 1, like the core. */
    val execDay: Int,
    val firstDate: LocalDate,
    /** Last execution the bank reported; `null` = open-ended. */
    val lastDate: LocalDate?,
    /** Next execution the core computed for this order inside the snapshot window. */
    val nextDate: LocalDate? = null,
) {
    /** "wöchentlich", "monatlich", "alle 2 Monate", … */
    val rhythm: String
        get() = when {
            unit == "W" && step == 1 -> "wöchentlich"
            unit == "W" -> "alle $step Wochen"
            step == 1 -> "monatlich"
            step == 3 -> "vierteljährlich"
            step == 12 -> "jährlich"
            else -> "alle $step Monate"
        }

    /** How many [unit]s lie between two runs; a stored 0 counts as one, like the core. */
    private val step: Int get() = maxOf(every, 1)
}

/**
 * What the card may claim when the core reported no run for this order (#1429, 3.2b): ended only
 * once the bank's last reported execution lies strictly before today. An order that ran today, or an
 * open one without a run in the window, is not called ended — the card says the window is empty.
 */
fun StandingOrder.noNextRunNote(today: LocalDate): String? = when {
    nextDate != null -> null
    lastDate != null && lastDate.isBefore(today) -> "keine (beendet)"
    else -> "kein Termin im Zeitfenster"
}

/**
 * One execution of a standing order, computed by the core (list_planned_payments).
 * The app never derives these dates itself.
 */
data class StandingOrderRun(
    val orderId: String,
    val date: LocalDate,
)

/** SEPA scheme of a mandate, as the core stores it (`MandateScheme`). */
enum class MandateScheme(val label: String) { Core("CORE"), Cor1("COR1"), B2b("B2B") }

/**
 * A SEPA direct-debit mandate. The fields are the core's `Mandate`: the debtor is the counterpart
 * the money is collected from, the creditor id is the account's own and lives in the collection
 * dialog, not on the mandate. Category `0`/empty has no meaning here — nothing is invented.
 */
data class DirectDebitMandate(
    val id: String,
    val accountId: String,
    val debtorName: String,
    val debtorIban: String,
    val reference: String,
    val signedDate: LocalDate,
    val scheme: MandateScheme,
    val oneOff: Boolean,
    val defaultAmountCents: Long,
    val defaultPurpose: String,
    val note: String,
    val active: Boolean,
    val lastCollected: LocalDate?,
    /** `FRST`, `RCUR` or `OOFF` — what the next collection gets. */
    val nextSequence: String,
)

data class Holding(
    val id: String,
    val accountId: String,
    val name: String,
    val isin: String,
    val quantity: Double,
    val priceCents: Long,
    /** Total purchase cost in EUR cents. */
    val costBasisCents: Long,
    val wkn: String = "",
    /**
     * Currency of [priceCents] and [costBasisCents]. The core reports holdings in the currency of
     * their account, never in the position's own one (#625) — so a EUR amount must not be labelled
     * with the share's native code.
     */
    val quoteCurrency: String = "EUR",
    /** Native currency of the position; "" = same as [quoteCurrency]. */
    val currency: String = "",
    /** Price per unit in [currency]; null when the core has no native figure. */
    val nativePriceCents: Long? = null,
    /** Purchase price per unit in [currency]; null when the core has no native figure. */
    val nativePurchasePriceCents: Long? = null,
    /** Factor from the position's own currency to [quoteCurrency]. */
    val fxRateToEur: Double = 1.0,
) {
    /** Current value in cents of [quoteCurrency]. */
    // Rounded, not truncated: a derived rate (see the mapper) lands on x.9999… often enough that
    // truncating would lose a cent per position (#1429).
    val valueCents get() = kotlin.math.round(quantity * priceCents * fxRateToEur).toLong()
    val gainCents get() = valueCents - costBasisCents
    val gainPct get() = if (costBasisCents > 0) gainCents * 100.0 / costBasisCents else 0.0
    /** Currency to print the native figures in; the account currency when the core has none. */
    val nativeCurrency get() = currency.ifEmpty { quoteCurrency }
}

/**
 * A manual loan as the core stores it (GitHub #36): a loan account whose debt comes from a Stand —
 * the outstanding balance at the end of [anchorDate] — minus the repayments the core links to it,
 * with only the principal share counting once a rate is set.
 *
 * Nothing in this class is calculated here: [remainingCents] and everything below it is the core's
 * `LoanStatus`. The account itself already carries the debt as a negative balance, so every sum has
 * to count the loan once — never the account *and* [remainingCents].
 */
data class ManualLoan(
    /** The loan account; its balance is the core's own figure for the same debt. */
    val accountId: String,
    val name: String,
    /** Original amount for the progress bar; null = not set, the Stand then stands for itself. */
    val originalCents: Long?,
    /** Stand date: repayments booked after this day reduce the balance. */
    val anchorDate: LocalDate,
    /** Outstanding balance at the end of [anchorDate] (positive cents). */
    val anchorBalanceCents: Long,
    /** Nominal rate p.a. in millionths (4.99 % = 49_900); null = no interest. */
    val interestRatePpm: Long?,
    /** Rule syntax that links repayments by itself; "" = none. */
    val matchExpr: String,
    val remainingCents: Long,
    /** Date [remainingCents] refers to: the last counted payment, else [anchorDate]. */
    val asOfDate: LocalDate?,
    val paymentCount: Int,
    val paidCents: Long,
    /** Part of [paidCents] that reduced the debt. */
    val principalCents: Long,
    val interestCents: Long,
    /** Linked bookings on or before the Stand date — shown, not counted. */
    val beforeAnchorCount: Int,
    val lastPaymentCents: Long?,
    val lastPaymentDate: LocalDate?,
    /** Monthly payments still needed at the last payment's amount; null = not known. */
    val monthsLeft: Int?,
) {
    /** Share repaid, 0…1; null while no original amount is stored. */
    val repaid: Double?
        get() = originalCents
            ?.takeIf { it > 0 }
            ?.let { (1.0 - remainingCents.toDouble() / it).coerceIn(0.0, 1.0) }
}

/**
 * The currency most of the money sits in — the one the app adds up in.
 *
 * Account balances arrive in their own currencies and the vault carries no exchange rates for
 * whole accounts, so a total across currencies would be a number without a unit. Everything that
 * sums money uses this currency and reports the rest as not converted instead.
 */
fun VaultSnapshot.primaryCurrency(): String =
    accounts
        .groupBy { it.currency.ifBlank { "EUR" } }
        .mapValues { (_, rows) -> rows.sumOf { kotlin.math.abs(it.balanceCents) } }
        .maxByOrNull { it.value }
        ?.key
        ?: "EUR"

data class TangibleAsset(
    val id: String,
    val name: String,
    val valueCents: Long,
    val acquiredDate: LocalDate,
    val note: String = "",
    /** The account the asset sits in — its balance already contains the value. */
    val accountId: String = "",
)

data class Announcement(
    val id: String,
    val title: String,
    val body: String,
    val date: LocalDate,
    val url: String? = null,
)

/** What the booking list / dashboard is scoped to (sidebar selection). */
sealed interface Scope {
    data object All : Scope
    data class Group(val groupId: String) : Scope
    data class OneAccount(val accountId: String) : Scope
}

enum class Direction { Any, Income, Expense }

data class BookingFilter(
    val direction: Direction = Direction.Any,
    val minCents: Long? = null,
    val maxCents: Long? = null, // compared against |amount|
    val categoryId: String? = null,
    val tagId: String? = null,
    val uncategorizedOnly: Boolean = false,
    val from: LocalDate? = null,
    val to: LocalDate? = null,
) {
    val isActive get() = this != BookingFilter()
}

/** Everything a vault (demo or own) provides. */
data class VaultSnapshot(
    val groups: List<AccountGroup> = emptyList(),
    /** How many bookings the core holds in total; more than [bookings] means a truncated page. */
    val bookingsTotal: Int = 0,
    val accounts: List<Account> = emptyList(),
    val bookings: List<Booking> = emptyList(),
    val categories: List<Category> = emptyList(),
    val tags: List<Tag> = emptyList(),
    val rules: List<CoreRule> = emptyList(),
    val standingOrders: List<StandingOrder> = emptyList(),
    val standingOrderRuns: List<StandingOrderRun> = emptyList(),
    val mandates: List<DirectDebitMandate> = emptyList(),
    val holdings: List<Holding> = emptyList(),
    val loans: List<ManualLoan> = emptyList(),
    val assets: List<TangibleAsset> = emptyList(),
    val announcements: List<Announcement> = emptyList(),
)
