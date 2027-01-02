package de.girocrab.app.model

import java.time.LocalDate

/** Domain models mirroring `girocrab-core` (models.rs). All money values are cents (Long). */

enum class ConnectorKind { FinTS, Comdirect, TradeRepublic, EnableBanking, PayPal, Import, Manual }

enum class AccountKind {
    Giro, Savings, TimeDeposit, BuildingSavings, CreditCard, Depot, Loan, Wallet, Cash, Order,
}

data class AccountGroup(
    val id: String,
    val name: String,
    val connector: ConnectorKind,
    val colorHex: Long = 0xFF2E7D32,
)

/**
 * Eine Nutzergruppe (`list_user_groups` im Kern) — nicht zu verwechseln mit der Bankgruppe
 * [AccountGroup]. Die Liste kommt als flacher Baum: Untergruppen folgen ihrer Gruppe mit
 * größerem [depth]. `uuid == ""` und [isUngrouped] stehen für „Ohne Gruppe“.
 */
data class UserGroup(
    val uuid: String,
    val name: String,
    val sfSymbol: String = "folder",
    /** `#RRGGBB` oder leer = keine Farbe gewählt. */
    val colorHex: String = "",
    val sortOrder: Int = 0,
    val includeInTotal: Boolean = true,
    /** Wirksam: eigener Schalter, Gruppe darüber und Archiv. */
    val inTotal: Boolean = true,
    val isUngrouped: Boolean = false,
    val parentUuid: String? = null,
    val depth: Int = 0,
    /** Die eigenen Konten der Gruppe, in der Reihenfolge des Kerns. */
    val accountIds: List<String> = emptyList(),
)

/** Die Gruppe und alle Untergruppen (der Baum liegt flach vor, Untergruppen folgen direkt). */
fun List<UserGroup>.userGroupSubtree(uuid: String): List<UserGroup> {
    if (uuid.isEmpty()) return filter { it.uuid == uuid }
    val index = indexOfFirst { it.uuid == uuid }
    if (index < 0) return emptyList()
    val depth = this[index].depth
    return listOf(this[index]) + drop(index + 1).takeWhile { it.depth > depth && !it.isUngrouped }
}

/** Gruppen, in die [group] verschoben werden darf: alle außer ihr selbst und ihren Untergruppen. */
fun List<UserGroup>.parentCandidates(group: UserGroup): List<UserGroup> {
    val own = userGroupSubtree(group.uuid).map { it.uuid }.toSet()
    return filter { !it.isUngrouped && it.uuid !in own }
}

/** „Keine Konten“ / „1 Konto“ / „3 Konten“ (iOS `accountCountText`). */
fun userGroupAccountCountText(n: Int): String = when (n) {
    0 -> "Keine Konten"
    1 -> "1 Konto"
    else -> "$n Konten"
}

/**
 * Folgentext vor dem Löschen einer Gruppe (iOS `deleteMessage`): wohin die Konten und
 * Untergruppen rücken und dass dabei nichts gelöscht wird.
 */
fun userGroupDeleteMessage(group: UserGroup, parentName: String?, subgroups: Int): String {
    val target = parentName ?: "Ohne Gruppe"
    val parts = mutableListOf<String>()
    when (group.accountIds.size) {
        0 -> if (subgroups == 0) return "Die Gruppe ist leer."
        1 -> parts += "Das Konto wird nach „$target“ verschoben."
        else -> parts += "${group.accountIds.size} Konten werden nach „$target“ verschoben."
    }
    if (subgroups > 0) {
        parts += if (parentName == null) {
            "Die Untergruppen bleiben erhalten und rücken auf die oberste Ebene."
        } else {
            "Die Untergruppen bleiben erhalten und rücken nach „$target“."
        }
    }
    parts += "Es werden keine Konten oder Buchungen gelöscht."
    return parts.joinToString(" ")
}

/**
 * Ein Bankzugang des Tresors (Stufe 3, `list_bank_connections`). Die PIN steht bewusst nicht hier:
 * der Kern hält sie in einer eigenen verschlüsselten Einstellung (`set_connection_pin`), der
 * Speicherabzug und die UI bekommen sie nie zu sehen.
 */
data class BankConnection(
    val id: Long,
    /**
     * Der Connector, wie die App ihn kennt; `null` bei Anbietern ohne Gegenstück in der App (etwa
     * Bunq oder Scalable). Die App fasst Anbieter nicht zu einem falschen Namen zusammen.
     */
    val connector: ConnectorKind?,
    /** Was in der Liste steht — auch für Anbieter, die die App nicht führt. */
    val connectorLabel: String,
    /** Name aus dem Tresor; leer, dann steht dort der Anmeldename. */
    val displayName: String,
    val loginName: String,
    val bankCode: String = "",
    /** Unix-Sekunden des letzten Abrufs; `null` heißt: noch nie abgerufen. */
    val lastSyncUnix: Long? = null,
    /** Alle Konten dieses Zugangs sind archiviert. */
    val allAccountsArchived: Boolean = false,
    /** Whether this connector offers automatic document/statement fetching. */
    val documentsFetchSupported: Boolean = false,
    /** Stored preference for automatic document fetching; default is on. */
    val documentsFetchEnabled: Boolean = true,
)

/**
 * Was der Kern über die gespeicherten Zugangsdaten eines Zugangs meldet (`connection_status`):
 * nur die Flags und Zeitangaben, nie PIN oder Session selbst.
 */
data class ConnectionStatus(
    val hasPin: Boolean,
    val hasSession: Boolean,
    val sessionSavedUnix: Long?,
    /** RFC3339 aus dem Kern; Umrechnung zu Unix-Sekunden erst in Task 3. */
    val consentValidUntil: String?,
)

/** Ein TAN-Verfahren der Bank für einen FinTS-Zugang (#2047): Code wie gespeichert und Name. */
data class TanMethod(val code: String, val name: String)

/**
 * „TAN-Verfahren" eines FinTS-Zugangs (#2047, iOS `ConnectionEditSheet`): die Verfahren, die die
 * Bank beim letzten Abruf erlaubt hat (`fints_tan_functions`), und die gespeicherte Wahl
 * ("" = automatisch).
 */
data class TanChoice(
    val connectionId: Long,
    val displayName: String,
    /** Der Zugang wurde schon abgerufen; ohne Liste kommt dann ein anderer Hinweis. */
    val synced: Boolean,
    val offered: List<TanMethod>,
    val stored: String,
    /** Anmeldung mit Schlüsseldatei (RAH-10): keine TAN, nichts zu wählen. */
    val keyFile: Boolean = false,
) {
    /** Was unter der Auswahl steht: warum sie gesperrt ist, oder was eine Wahl bewirkt. */
    val hint: String
        get() = when {
            offered.isNotEmpty() ->
                "Automatisch: GiroCrab wählt das Verfahren. Ein gewähltes Verfahren gilt, solange die Bank es anbietet."
            synced -> "Keine wählbaren Verfahren bekannt. Der nächste Abruf aktualisiert die Liste."
            else -> "Nach dem ersten Abruf wählbar."
        }

    companion object {
        fun key(connectionId: Long) = "fints.tan_function.$connectionId"

        /** Eine Wahl, die die Bank nicht mehr anbietet, gilt als automatisch: so wählt der Kern. */
        fun shown(stored: String, offered: List<TanMethod>) =
            if (offered.any { it.code == stored }) stored else ""
    }
}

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
    /** Der eigene Schalter des Nutzers — fuer die Bearbeitung, nicht die wirksame Summenzugehoerigkeit. */
    val includeInTotal: Boolean = true,
    /** Das wirksame `inTotal` aus Kern: eigener Schalter, Gruppe und Archiv. */
    val effectiveInTotal: Boolean = true,
    /** Das wirksame `inHistory` aus Kern: wie `inTotal`, aber archivierte Konten bleiben drin. */
    val inHistory: Boolean = effectiveInTotal,
    /** False = die IBAN kommt von der Bank und laesst sich nicht aendern (`iban_editable`). */
    val ibanEditable: Boolean = true,
    /** Account holder (#587). */
    val holder: String = "",
    /** Connector of this account's connection (`CoreAccount.connector`); null for offline accounts. */
    val connector: ConnectorKind? = null,
    /** Kern-Id des Bankzugangs; `null` bei Offline-/Demo-Konten. */
    val connectionId: Long? = null,
    /** Notiz unter dem Kontonamen (#512); leer = keine. */
    val note: String = "",
    /** Markerfarbe als ARGB (aus `color_hex` des Kerns). */
    val colorHex: Long = 0xFF607D8B,
    /** Das Konto wurde aufgelöst (`archived_unix` im Kern). */
    val archived: Boolean = false,
    /** Startsaldo nur für abgeleitete Salden (`balance_derived`). */
    val openingBalanceCents: Long? = null,
    val openingBalanceDate: String = "",
    val balanceDerived: Boolean = false,
    /** Nutzergruppe des Kontos; `null` = „Ohne Gruppe“. */
    val userGroupUuid: String? = null,
)

/** Nur geänderte, getrimmte Felder; `null` heißt „nicht schreiben“ (wie iOS `saveAccount`). */
data class AccountDetailChanges(
    val name: String? = null,
    val owner: String? = null,
    val iban: String? = null,
    val includeInTotal: Boolean? = null,
)

fun accountDetailChanges(
    account: Account,
    name: String,
    owner: String,
    iban: String,
    includeInTotal: Boolean,
): AccountDetailChanges {
    val newName = name.trim()
    val newOwner = owner.trim()
    val newIban = iban.trim()
    return AccountDetailChanges(
        name = newName.takeIf { it.isNotEmpty() && it != account.name.trim() },
        owner = newOwner.takeIf { it != account.holder.trim() },
        // Eine von der Bank gelieferte IBAN lässt der Kern nicht überschreiben (#3584 review).
        iban = newIban.takeIf { account.ibanEditable && it != (account.iban ?: "").trim() },
        includeInTotal = includeInTotal.takeIf { it != account.includeInTotal },
    )
}

/** Felder, die der Nutzer im Konto-Editor wirklich bearbeitet hat. */
enum class AccountEditField {
    Name, Owner, Iban, IncludeInTotal, Note, Color, Archived, Kind, OpeningBalance;

    companion object {
        /** Legacy-Aufrufer ohne Dirty-Tracking behandeln alle Felder als bearbeitet. */
        val ALL: Set<AccountEditField> = entries.toSet()
    }
}

/** Der gesamte Bearbeitungsstand des Kontos, wie ihn das Sheet zurückgibt. */
data class AccountEditDraft(
    val name: String,
    val owner: String,
    val iban: String,
    val includeInTotal: Boolean,
    val note: String,
    /** `null` = Standardfarbe des Kerns. */
    val colorHex: Long?,
    val archived: Boolean,
    val kind: AccountKind,
    /** Nur gültig bei abgeleiteten, nicht archivierten Salden. */
    val openingCents: Long? = null,
    /**
     * Nur diese Felder dürfen [saveAccountAll]-Seiteneffekte auslösen. Felder, die der Nutzer
     * nicht angefasst hat, übernehmen den aktuellen Kernstand statt des eingefrorenen Entwurfs,
     * damit ein Bank-Sync während des offenen Sheets nicht überschrieben wird (#3670 review).
     */
    val editedFields: Set<AccountEditField> = AccountEditField.ALL,
)

/** Die aus [AccountEditDraft] gegen den aktuellen Kernstand berechneten Schreibänderungen. */
internal data class AccountSavePlan(
    val basic: AccountDetailChanges,
    val more: AccountMoreChanges,
    val openingChanged: Boolean,
)

/**
 * Nur bearbeitete Felder gegen den aktuellen Kernstand vergleichen; unberührte Felder nehmen
 * dessen Werte an. So bleiben concurrent geladene Werte erhalten, während ein erneuter Save nach
 * einem teilweise gelungenen Write die noch ausstehenden Felder weiterhin erkennt (#3670 review).
 */
internal fun accountSavePlan(current: Account, draft: AccountEditDraft): AccountSavePlan {
    val edited = draft.editedFields
    val basic = accountDetailChanges(
        current,
        if (AccountEditField.Name in edited) draft.name else current.name,
        if (AccountEditField.Owner in edited) draft.owner else current.holder,
        if (AccountEditField.Iban in edited) draft.iban else (current.iban ?: ""),
        if (AccountEditField.IncludeInTotal in edited) draft.includeInTotal else current.includeInTotal,
    )
    val more = accountMoreChanges(
        current,
        if (AccountEditField.Note in edited) draft.note else current.note,
        if (AccountEditField.Color in edited) draft.colorHex else current.colorHex,
        if (AccountEditField.Archived in edited) draft.archived else current.archived,
        if (AccountEditField.Kind in edited) draft.kind else current.kind,
    )
    return AccountSavePlan(
        basic = basic,
        more = more,
        openingChanged = AccountEditField.OpeningBalance in edited &&
            current.balanceDerived && !current.archived &&
            draft.openingCents != current.openingBalanceCents,
    )
}

private fun hex(color: Long): String = "#%06X".format(color and 0xFFFFFF)

/** 4.2, zweite Hälfte: nur geänderte Werte; `null` heißt „nicht schreiben“. */
data class AccountMoreChanges(
    val note: String? = null,
    val colorHex: String? = null,
    val resetColor: Boolean = false,
    val archived: Boolean? = null,
    val kind: AccountKind? = null,
)

fun accountMoreChanges(
    account: Account,
    note: String,
    colorHex: Long?,
    archived: Boolean,
    kind: AccountKind,
): AccountMoreChanges {
    val newNote = note.trim()
    return AccountMoreChanges(
        note = newNote.takeIf { it != account.note.trim() },
        colorHex = colorHex?.let(::hex)?.takeIf { it != hex(account.colorHex) && it != "#000000" },
        // Ein expliziter Klick auf „Standardfarbe“ immer an den Kern geben: auch eine
        // grau angezeigte Farbe kann eine abweichende Standardfarbe des Kerns verdecken.
        resetColor = colorHex == null,
        archived = archived.takeIf { it != account.archived },
        kind = kind.takeIf { it != account.kind },
    )
}

/** Eine Einstellung, wie der Kern sie führt (`SettingEntry`, `Vault::list_settings`). */
data class VaultSetting(
    val key: String,
    val label: String,
    val help: String,
    /** Stabile (deutsche) Gruppen-Id; angezeigt wird [groupTitle]. */
    val group: String,
    val groupTitle: String,
    /** Leer, wenn [isSecret] — dann liefert nur `getSetting` den Wert. */
    val value: String,
    val isSecret: Boolean,
    val hasValue: Boolean,
)

data class SplitPart(
    val categoryId: String?,
    val amountCents: Long,
    val note: String = "",
    /**
     * Die Identität dieses Teils im Kern (#1662), leer für einen neuen Teil. Der Kern hält daran
     * Verknüpfungen (z. B. Erstattungen) fest; ohne sie bekäme bei jedem Speichern jeder Teil eine
     * neue Identität und die Verknüpfung wäre weg.
     */
    val uuid: String = "",
)

data class Booking(
    val id: String,
    val accountId: String,
    val bookingDate: LocalDate,
    val valueDate: LocalDate = bookingDate,
    val amountCents: Long,
    /**
     * Kernwert aus `Booking.shown_cents` (#3148): bei Splitbuchungen der Betrag des hier
     * in der Liste dargestellten Teils; `null`, wenn die ganze Buchung gemeint ist.
     * Kein Nachbau aus den Teilen — der Kern entscheidet, was angezeigt wird.
     */
    val shownCents: Long? = null,
    val counterparty: String,
    val purpose: String,
    /** Kernwert `cleanPurpose`: Zweck ohne SEPA-Schlüssel und Terminal-Codes. */
    val cleanPurpose: String = "",
    /** Händlername aus der Kern-Erkennung; iOS benennt die Zeile daraus. */
    val merchantName: String = "",
    /** Stabiler Händlerschlüssel (`merchant.key`), Eingabe für `merchant_history`. */
    val merchantKey: String = "",
    /** Domain des Händlers (`merchant.domain`), leer wenn unbekannt. */
    val merchantDomain: String = "",
    /**
     * 4.8b: Quelle der Domain (`merchant.domainSource`): `dictionary`, `company`, `override`,
     * `person` oder leer. Die Domain-Zeile unterscheidet damit „manuell“ von erkannten Quellen.
     */
    val merchantDomainSource: String = "",
    /** 4.8b: Der Kern hält die Gegenseite für eine Privatperson (`merchant.isPerson`). */
    val merchantIsPerson: Boolean = false,
    /** Zahlungsart des Kerns; die iOS-Zweckzeile unterdrückt Wiederholungen davon. */
    val paymentMethod: String = "",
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
    /** Why the core counts this as a transfer (#2211); `null` for every other booking. */
    val transferCause: TransferCause? = null,
    val transferReason: String = "",
    val counterpartyIban: String = "",
    /** Separate from [purpose] in the core; rules can match it on its own. */
    val bookingText: String = "",
    /** Series key from the core (`Booking.recurrence_key`); "" = no recurring series. */
    val recurrenceKey: String = "",
) {
    val isIncome get() = amountCents > 0
}

/**
 * Recurrence interval as the Apple client exposes it (`RecurrenceInterval` in the core).
 * [coreName] is the UniFFI enum name (`CoreRecurringSeries.interval`), [label] the menu text.
 */
enum class RecurrenceInterval(val coreName: String, val label: String) {
    Monthly("MONTHLY", "Monatlich"),
    Quarterly("QUARTERLY", "Vierteljährlich"),
    HalfYearly("HALF_YEARLY", "Halbjährlich"),
    Yearly("YEARLY", "Jährlich"),
    Custom("CUSTOM", "Individuell");

    companion object {
        /** Choices offered in the recurring menu, in the Apple client's order. */
        val fixed: List<RecurrenceInterval> = listOf(Monthly, Quarterly, HalfYearly, Yearly)

        fun fromCoreName(name: String): RecurrenceInterval? =
            values().firstOrNull { it.coreName == name }
    }
}

/**
 * The core's [TransferReason] translated into the app's own vocabulary (#2211).
 *
 * The app does not decide what a transfer is any more: it renders this cause. Keeping the
 * uniffi type out of the UI models is #1429's rule (androidTest stays free of native types).
 */
enum class TransferCause {
    NeutralCategory,
    OwnAccount,
    CardSettlement,
    PaymentServicePair,
    LoanOutsideView,
    TextHint,
}

/**
 * Eine Seite der Händler-Historie (`MerchantStats`): Anzahl, Summe in Cent, Durchschnitt und
 * Zeitraum (erste/letzte Buchung). Beträge sind Cent-Longs.
 */
data class MerchantTally(
    val key: String = "",
    val name: String = "",
    val count: Int = 0,
    val totalCents: Long = 0,
    val averageCents: Long = 0,
    val firstDate: String = "",
    val lastDate: String = "",
)

/**
 * Händler-Historie einer Buchung (`merchant_history`): über alle Konten und über das eigene Konto
 * der Buchung, in einem Kernlauf berechnet (#591).
 */
data class MerchantHistory(
    val all: MerchantTally = MerchantTally(),
    val account: MerchantTally = MerchantTally(),
)

/**
 * The loaded account whose IBAN matches [iban], ignoring spaces.
 *
 * One rule for two places that must agree: the detail sheet names the target account from it, and
 * the demo transfer takes its cause from it (#2211). [excludeAccountId] drops the booking's own
 * account — it can be neither the target nor the other side of a transfer to itself.
 */
fun ownAccountFor(iban: String, accounts: List<Account>, excludeAccountId: String? = null): Account? {
    val needle = iban.filterNot(Char::isWhitespace)
    if (needle.isEmpty()) return null
    return accounts.firstOrNull { account ->
        account.id != excludeAccountId && account.iban?.filterNot(Char::isWhitespace) == needle
    }
}

/**
 * 4.5b: Konten, die manuelle Buchungen annehmen — Offline-Konten laut Kern
 * (`list_offline_account_ids`), nicht archiviert, in Sidebar-Reihenfolge (iOS `offlineAccounts`).
 * Eine leere Liste blendet den Editor aus, statt am Kern mit „account is not offline“ zu scheitern.
 */
fun manualBookingAccounts(data: VaultSnapshot, offlineAccountIds: Set<Long>): List<Account> =
    data.accounts.filter { account ->
        !account.archived && account.id.toLongOrNull()?.let { it in offlineAccountIds } == true
    }

/** 4.5b: Ob eine Buchung von Hand bearbeitet oder gelöscht werden darf (iOS `isManuallyEditable`). */
fun canEditManualBooking(
    booking: Booking,
    data: VaultSnapshot,
    offlineAccountIds: Set<Long>,
): Boolean = manualBookingAccounts(data, offlineAccountIds).any { it.id == booking.accountId }

data class Category(
    val id: String,
    val name: String,
    val parentId: String? = null,
    val colorHex: Long = 0xFF607D8B,
    val icon: String = "label",
    val monthlyBudgetCents: Long? = null,
    /** Gewählte Rolle in Auswertungen; `null` = von der übergeordneten Kategorie erben (#931). */
    val role: CategoryRole? = null,
    /** Die Rolle, die diese Kategorie beim Erben bekommt — der Kern löst sie auf (#931). */
    val inheritedRole: CategoryRole = CategoryRole.Consumption,
    /** Hierarchiepfad („Reisen › Essen"); gleich wie `name` für Kategorien der obersten Ebene. */
    val path: String = "",
)

/**
 * Ein Periodenschnitt der Zahlungsströmung über den Kern (planning.rs, `cashflow_by_period`): eine
 * Zeile pro Periode, [key] im Format `JJJJ-MM`. [incomeCents] und [expenseCents] sind beide
 * positiv — das Vorzeichen der Buchungen trägt der Kern.
 */
data class PeriodCashflow(
    val key: String,
    val incomeCents: Long,
    val expenseCents: Long,
)

/**
 * Einnahmen und Ausgaben der laufenden Ansicht, vom Kern klassifiziert (`selection_flow`).
 * Beide Beträge sind positiv; Umbuchungen zwischen eigenen Konten und Erstattungen nach
 * Kategorierolle zählt der Kern, nicht die App. [expenseCents] fasst Konsum und Investition
 * zusammen (die drei Rohwerte des Kerns sind consumption/invested/income).
 */
data class FlowTotals(
    val incomeCents: Long,
    val expenseCents: Long,
)

/**
 * Ein Kategoriebetrag über den Kern (`list_categories_filtered_amount`): die Summe einer Kategorie
 * über den gewählten Zeitraum. [amountCents] ist positiv (der Kern liefert Ausgaben negativ).
 * `id == ""` steht für die unkategorisierten Ausgaben (Drill-down wie `null`).
 */
data class CategoryAmount(
    val id: String,
    val name: String,
    val colorHex: Long,
    val monthlyBudgetCents: Long?,
    val amountCents: Long,
)

/**
 * Monatsbudget eines Kategorie über den Kern (`list_category_budget_progress`): [spentCents] ist
 * der Verbrauch des Monats (Splits und Erstattungen berücksichtigt), [percent] = spent / budget *
 * 100. Der Kern liefert die tresorweiten Werte ohne Kontoauswahl — wie die Budgetkarte in iOS.
 */
data class CoreCategoryBudgetProgress(
    val categoryId: Long,
    val name: String,
    val budgetCents: Long,
    val spentCents: Long,
    val percent: Double,
)

/**
 * Der Anteil einer Buchung an Einnahmen/Ausgaben über den Kern (`booking_kpi_shares`), je Währung
 * getrennt. Die Vorzeichen- und Rollenregeln kommen vom Kern; die App addiert nichts.
 */
data class CoreKpiShare(
    val bookingId: Long,
    val currency: String,
    val incomeCents: Long,
    val expenseCents: Long,
)

/**
 * Auswertung einer Auswahl von Buchungen: [shares] ist die Antwort des Kerns je Buchungs-Id,
 * [complete] ist false, wenn eine angefragte Id keinen Share hat (gelöschte Buchung).
 */
data class SelectionKpi(
    val shares: Map<Long, CoreKpiShare>,
    val complete: Boolean,
)

/**
 * Summe einer gewählten Buchungsauswahl je Währung. [amountCents] ist die Summe der
 * Buchungsbeträge (`amountCents`, wie iOS); [incomeCents]/[expenseCents] stammen aus
 * `booking_kpi_shares` und bleiben `null`, solange die Auswertung unvollständig ist oder
 * ein Share fehlt/zu einer anderen Währung gehört — nie als 0 ausgeben.
 */
data class SelectionTotal(
    val currency: String,
    val amountCents: Long,
    val incomeCents: Long?,
    val expenseCents: Long?,
)

private fun normalizedCurrency(currency: String): String =
    if (currency.isBlank()) "EUR" else currency.trim().uppercase()

/**
 * Reine Summenhilfe für die Auswahlleiste: Währungen bleiben getrennt und werden nie
 * addiert; bei `complete == false`, fehlendem oder währungsfremdem Share bleiben
 * Einnahmen/Ausgaben `null`.
 */
fun selectionTotals(
    bookings: List<Booking>,
    kpi: SelectionKpi?,
    complete: Boolean,
): List<SelectionTotal> {
    if (bookings.isEmpty()) return emptyList()
    return bookings
        .groupBy { normalizedCurrency(it.currency) }
        .toSortedMap()
        .map { (currency, rows) ->
            val amount = rows.sumOf { it.amountCents }
            var income: Long? = null
            var expense: Long? = null
            if (kpi != null && complete) {
                var allMatches = true
                var sumIncome = 0L
                var sumExpense = 0L
                for (b in rows) {
                    val id = b.id.toLongOrNull()
                    val share = id?.let { kpi.shares[it] }
                    if (share == null || normalizedCurrency(share.currency) != currency) {
                        allMatches = false
                        break
                    }
                    sumIncome += share.incomeCents
                    sumExpense += share.expenseCents
                }
                if (allMatches) {
                    income = sumIncome
                    expense = sumExpense
                }
            }
            SelectionTotal(currency, amount, income, expense)
        }
}

/**
 * Die finanzielle Rolle einer Kategorie (ADR 0003, #931) — dieselben sechs Rollen wie im Kern
 * (`CategoryRole` in `models.rs`). Sie entscheidet, wie die Buchungen der Kategorie in
 * Auswertungen zählen; die Beschriftungen liefert der Kern, damit alle Oberflächen dieselben zeigen.
 */
enum class CategoryRole { Consumption, Income, Salary, Investment, Loan, Neutral }

/**
 * Ein Eintrag der Rollenauswahl, so wie der Kern ihn beschriftet (`category_role_choices`, #931).
 * [label] wird unverändert angezeigt — auch der Name der Rolle, von der geerbt wird, steht dort
 * schon drin. Ein zweiter Textbau in Kotlin würde davon abweichen.
 */
data class CategoryRoleChoice(
    val role: CategoryRole?,
    val label: String,
    val selected: Boolean,
)

data class Tag(val id: String, val name: String, val colorHex: Long = 0xFF1976D2)

/**
 * What a rule looks at — exactly the core's `RuleField` (`models.rs`). There is no amount field:
 * amounts are only the signed range below.
 */
enum class RuleField { Any, Counterparty, Purpose, BookingText, Iban }

/**
 * How a rule matches — exactly the core's `MatchKind`. [Keyword] is its keyword list
 * ("REWE|EDEKA|ALDI", also comma or one per line), [Expression] its own search language. None of
 * them is evaluated here: matching, preview and applying are the core's (`preview_rule`,
 * `apply_rules`), because a second engine in Kotlin would slowly disagree with it (#1880).
 */
enum class MatchKind { Keyword, Regex, Expression, CounterBooking }

/**
 * A rule in the shape the core stores it (`girocrab_core::Rule`), field for field — no second rule
 * form in the client, the way `Rule` *is* the core type in the Apple client. `id` "0" means "not
 * saved yet"; every other value is the core's id. Saving maps it back one to one
 * ([VaultSnapshotMapper.coreRule]).
 */
data class Rule(
    val id: String,
    val name: String,
    val field: RuleField,
    val matchKind: MatchKind,
    val pattern: String,
    val categoryId: String?,
    val tagIds: Set<String> = emptySet(),
    val enabled: Boolean = true,
    /** Range on the signed amount in cents, like the core: expenses are negative. */
    val minCents: Long? = null,
    val maxCents: Long? = null,
    /** The core's `case_sensitive`; its default is case-insensitive. */
    val caseSensitive: Boolean = false,
    /** Empty means every account, as in the core. */
    val accountIds: Set<String> = emptySet(),
    /** Lower number runs first; the core keeps this across edits. */
    val priority: Int = 0,
    /** How many bookings the rule categorised — filled by `list_rules`, 0 for a fresh rule. */
    val matchCount: Int = 0,
) {
    /** An action is a category or at least one tag; the core has tag-only rules (#580). */
    val hasAction: Boolean get() = categoryId != null || tagIds.isNotEmpty()

    /**
     * The core's `save_rule` refuses any pattern whose `trim()` is empty — for every kind, regex
     * included (`vault/rules.rs`), so the editor must not accept one either (#2311 review).
     * Whitespace *inside* a pattern stays meaningful, which is why the raw pattern is kept.
     */
    val hasCondition: Boolean
        get() = pattern.isNotBlank()
}

/**
 * A standing order as the core stores it. There is no "next date" field in the core: the dates are
 * [firstDate], [lastDate], [execDay] plus [unit]/[every]. Every execution date shown in the UI comes
 * from the core's list_planned_payments ([StandingOrderRun]); the order carries no date the app
 * computed (#1878).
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
    /** Start of the order's window ([firstDate] is "seit …"). */
    val firstDate: LocalDate,
    /**
     * End of the order's window as the bank reported it ("bis …"), `null` = open-ended. It is a
     * planned date, so a future value is normal — it is not the last execution that happened.
     */
    val lastDate: LocalDate?,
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
 * once the order's window — the bank's end date — lies strictly before today. An order whose end
 * date is today or later, or an open one without a run in the window, is not called ended — the
 * card says the window is empty.
 * [nextRun] is the core's earliest run for the order from today on, or null when there is none.
 */
fun StandingOrder.noNextRunNote(nextRun: LocalDate?, today: LocalDate): String? = when {
    nextRun != null -> null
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
    /**
     * Due date of a collection whose outcome is unknown (the bank may have it), or null once
     * settled or past. Maps the core's `Mandate.unclear_due` (#4041 / #4055).
     */
    val unclearDue: LocalDate? = null,
    /** Every open unclear due date reported by the core, earliest first. */
    val unclearDues: List<LocalDate> = emptyList(),
)

/** 4.7: result of refreshing crypto prices (`Vault::refresh_crypto_prices`). */
data class CryptoRefreshResult(val updated: Int, val unknown: List<String>, val error: String?)

/** 4.7: one crypto position of a crypto account (`Vault::list_crypto_positions`). */
data class CryptoPositionRow(
    val accountId: String,
    val symbol: String,
    val quantity: Double,
    val purchasePriceEur: Double?,
    val priceEur: Double?,
    val valueCents: Long,
)

/** 4.7 / #3927: one day of the total wealth history (`Vault::wealth_history`). */
data class WealthHistoryPointRow(
    val date: String,
    val grossCents: Long,
    val netCents: Long,
    /** Depots with a known value on that day, and all depots that count (0 of 0 without any). */
    val coveredDepots: Int = 0,
    val totalDepots: Int = 0,
    val coverageChanged: Boolean = false,
)

/**
 * Change of the net wealth from the first to the last point in percent. Null without a positive
 * start value, and when the depot coverage changes in between: a depot whose value is known only
 * from some day on would otherwise look like a gain.
 */
fun wealthChangePercent(points: List<WealthHistoryPointRow>): Double? {
    val first = points.firstOrNull() ?: return null
    if (first.netCents <= 0L) return null
    val sameCoverage = points.drop(1).all {
        !it.coverageChanged && it.coveredDepots == first.coveredDepots && it.totalDepots == first.totalDepots
    }
    return if (sameCoverage) (points.last().netCents - first.netCents) * 100.0 / first.netCents else null
}

/** #3927: one foreign-currency total wealth history series. */
data class CurrencyWealthHistoryRow(
    val currency: String,
    val points: List<WealthHistoryPointRow>,
)
/** One day of the value history of one tangible asset (`Vault::asset_item_history`). */
data class AssetHistoryPoint(val date: String, val valueCents: Long)
/** 4.7: one securities activity of the selected depot (`Vault::list_security_transactions`). */
data class SecurityTransactionRow(
    val id: String,
    val date: String,
    val name: String,
    val direction: String,
    val quantity: Double,
    val valueCents: Long,
    val currency: String,
)

/** 4.7: one position of the selected depot's value history (`Vault::depot_value_positions`). */
data class ValuePositionRow(
    val id: String,
    val name: String,
    val currency: String,
    val firstDate: String,
    val lastDate: String,
    val lastValueCents: Long,
    val held: Boolean,
)

/** 4.7: one recognized savings plan (`Vault::depot_savings_plans`). */
data class SavingsPlanRow(
    val id: String,
    val merchant: String,
    val monthlyCents: Long,
    val active: Boolean,
    val lastDate: String,
    val totalInvestedCents: Long,
)

/** 4.7: classification of one depot holding including the core override key. */
data class HoldingClassificationRow(
    val holdingIsin: String,
    val holdingWkn: String,
    val holdingName: String,
    val securityKey: String?,
    val assetClass: String,
    val assetClassSource: String,
    val instrument: String,
    val instrumentSource: String,
)

/**
 * 4.7: unambiguous identity match of [holding] within the account's classification rows.
 * Match by ISIN first, then WKN, each only when the row set agrees with the holding's other
 * identifier. A name match is accepted only when the holding has no identifiers at all and
 * exactly one row shares the name; with identifiers present, an unmatched identifier never
 * falls back to the name (that could pick a different same-name holding).
 */
fun matchHoldingClassification(
    rows: List<HoldingClassificationRow>,
    holding: Holding,
): HoldingClassificationRow? {
    if (holding.isin.isNotBlank()) {
        val byIsin = rows.filter { it.holdingIsin == holding.isin }
        if (byIsin.size == 1) return byIsin[0]
        if (byIsin.size > 1) return null
    }
    if (holding.wkn.isNotBlank()) {
        val byWkn = rows.filter {
            it.holdingWkn == holding.wkn &&
                (holding.isin.isBlank() || it.holdingIsin.isBlank() || it.holdingIsin == holding.isin)
        }
        if (byWkn.size == 1) return byWkn[0]
        if (byWkn.size > 1) return null
    }
    if (holding.isin.isBlank() && holding.wkn.isBlank()) {
        val byName = rows.filter {
            it.holdingName == holding.name &&
                it.holdingIsin.isBlank() && it.holdingWkn.isBlank()
        }
        if (byName.size == 1) return byName[0]
    }
    return null
}

/** One day of the depot value history (`Vault::depot_value_history_aggregate`, #3927). */
data class DepotValuePoint(
    val date: String,
    val valueCents: Long,
    val coveredDepots: Int,
    val totalDepots: Int,
    /** The line breaks here: different depots stand behind the two neighbouring sums. */
    val coverageChanged: Boolean = false,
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
    /** `"manual"` or a metal price symbol; manual items are editable on Android. */
    val priceSource: String = "manual",
    val quantity: Double = 1.0,
    /** Current holding quantity (after partial sales/purchases); [quantity] stays the initial amount. */
    val currentQuantity: Double = quantity,
    val weightGrams: Double = 0.0,
    val purityPermille: Double = 1000.0,
    val interpolation: String = "LINEAR",
    val purchasePriceCents: Long? = null,
    val startValueCents: Long? = null,
    val symbol: String = "",
    val acquiredDateRaw: String = "",
)

/** Result of a metal/asset-price refresh (`Vault::refresh_asset_prices`). */
data class AssetPriceRefresh(
    val requested: Boolean,
    val pricesStored: Int,
    val error: String?,
)

data class Announcement(
    val id: String,
    val title: String,
    val body: String,
    val date: LocalDate,
    val url: String? = null,
    val summary: String = "",
    val important: Boolean = false,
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

/** Eine Zeile des Abrufprotokolls (#238). [message] ist die vom Kern beim Schreiben bereinigte Meldung. */
data class SyncLogEntry(
    val id: Long,
    val timestampMs: Long,
    val connectionName: String,
    val source: SyncLogSource,
    val outcome: SyncLogOutcome,
    val message: String,
    val imported: Int,
)

enum class SyncLogSource { MANUAL, AUTOMATIC, STATEMENTS }

enum class SyncLogOutcome { OK, PARTIAL, ERROR, CANCELLED, SKIPPED }
/** What a category suggestion from the core (`SuggestionBasis`, #664) is based on. */
enum class CategorySuggestionBasis { Iban, Merchant, Similar }

/** Category suggested by the core for an uncategorized booking (`CategorySuggestion`, #664). */
data class BookingCategorySuggestion(
    val bookingId: String,
    val categoryId: String,
    val basis: CategorySuggestionBasis,
    val support: Int,
    val considered: Int,
) {
    /** Short German explanation matching iOS (`BookingDetailView`). */
    fun reasonText(): String = when (basis) {
        CategorySuggestionBasis.Iban ->
            if (support == 1) "Wie 1 frühere Buchung an diese IBAN"
            else "Wie $support frühere Buchungen an diese IBAN"
        CategorySuggestionBasis.Merchant ->
            if (support == 1) "Wie 1 frühere Buchung dieses Händlers"
            else "Wie $support frühere Buchungen dieses Händlers"
        CategorySuggestionBasis.Similar ->
            if (support == 1) "Wie 1 ähnliche Buchung"
            else "Wie $support ähnliche Buchungen"
    }
}

/** Everything a vault (demo or own) provides. */
data class VaultSnapshot(
    val groups: List<AccountGroup> = emptyList(),
    /** Nutzergruppen aus `list_user_groups` (flacher Baum, „Ohne Gruppe“ am Ende). */
    val userGroups: List<UserGroup> = emptyList(),
    /** How many bookings the core holds in total; more than [bookings] means a truncated page. */
    val bookingsTotal: Int = 0,
    val accounts: List<Account> = emptyList(),
    val bookings: List<Booking> = emptyList(),
    val categories: List<Category> = emptyList(),
    val tags: List<Tag> = emptyList(),
    val rules: List<Rule> = emptyList(),
    val standingOrders: List<StandingOrder> = emptyList(),
    val standingOrderRuns: List<StandingOrderRun> = emptyList(),
    val mandates: List<DirectDebitMandate> = emptyList(),
    val holdings: List<Holding> = emptyList(),
    val loans: List<ManualLoan> = emptyList(),
    val assets: List<TangibleAsset> = emptyList(),
)

/**
 * 4.1a: Ein Dokument aus dem Kern (`DocumentInfo`). [sourceUrl] trägt bei Bankdokumenten den
 * Bank-Schlüssel; eigene Belege haben keinen. Ein reiner Link-Beleg (#590) hat eine negative
 * [id], eine [linkUrl] und keine gespeicherten Bytes.
 */
data class DocumentInfo(
    val id: Long = 0L,
    val bookingId: Long? = null,
    val accountId: Long? = null,
    val title: String = "",
    val docType: String = "",
    val mimeType: String = "",
    val fileName: String = "",
    val sizeBytes: Long = 0L,
    val sourceUrl: String = "",
    val linkUrl: String = "",
    val docDate: String = "",
    val createdAt: Long = 0L,
    val bookingLabel: String = "",
    val accountName: String = "",
    val seen: Boolean = false,
) {
    /** Postbox-Dokument der Bank; alte Demo-Tresore kennzeichnen eigene Belege mit `demo-doc-`. */
    val isBankDocument: Boolean
        get() = sourceUrl.isNotEmpty() && !sourceUrl.startsWith("demo-doc-")

    /** Reiner Link-Beleg ohne gespeicherte Datei. */
    val isLinkReceipt: Boolean
        get() = id < 0L || linkUrl.isNotEmpty()

    /** Nur gespeicherte Dateien mit Bytes lassen sich in einer Vorschau öffnen. */
    val canPreview: Boolean
        get() = id >= 0L && linkUrl.isEmpty() && sizeBytes > 0L

    val originLabel: String
        get() = if (isBankDocument) "Postbox" else "Beleg"
}

/** Filter wie im Kern (`DocumentFilter`); der Server filtert, die App reicht nur durch. */
data class DocumentFilter(
    val accountId: Long? = null,
    val docType: String? = null,
    val search: String? = null,
    val unlinkedOnly: Boolean = false,
    val connectionId: Long? = null,
)

/** Scopes der Dokumentliste wie iOS (`DocumentsScope`): alle, eigene Belege, Bankdokumente. */
enum class DocumentScope(val label: String) {
    All("Alle Dokumente"),
    Receipts("Belege"),
    Postbox("Postbox");

    fun includes(doc: DocumentInfo): Boolean = when (this) {
        All -> true
        Receipts -> !doc.isBankDocument
        Postbox -> doc.isBankDocument
    }
}
