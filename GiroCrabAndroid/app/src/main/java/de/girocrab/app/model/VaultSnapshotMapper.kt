package de.girocrab.app.model

import java.time.LocalDate
import uniffi.girocrab_core.Account as CoreAccount
import uniffi.girocrab_core.AssetItem as CoreAssetItem
import uniffi.girocrab_core.AccountGroup as CoreGroup
import uniffi.girocrab_core.AccountKind as CoreAccountKind
import uniffi.girocrab_core.BankConnection as CoreBankConnection
import uniffi.girocrab_core.Booking as CoreBooking
import uniffi.girocrab_core.BookingCursor as CoreCursor
import uniffi.girocrab_core.SettingEntry as CoreSettingEntry
import uniffi.girocrab_core.BookingDirection
import uniffi.girocrab_core.BookingFilter as CoreFilter
import uniffi.girocrab_core.BookingPage as CorePage
import uniffi.girocrab_core.BookingScope
import uniffi.girocrab_core.Category as CoreCategory
import uniffi.girocrab_core.CategoryRole as CoreCategoryRole
import uniffi.girocrab_core.CategorySource as CoreCategorySource
import uniffi.girocrab_core.ConnectorKind as CoreConnector
import uniffi.girocrab_core.FlowKind as CoreFlowKind
import uniffi.girocrab_core.Holding as CoreHolding
import uniffi.girocrab_core.KnownRecipient as CoreKnownRecipient
import uniffi.girocrab_core.Mandate as CoreMandate
import uniffi.girocrab_core.MandateScheme as CoreMandateScheme
import uniffi.girocrab_core.ManualLoan as CoreManualLoan
import uniffi.girocrab_core.MatchKind as CoreMatchKind
import uniffi.girocrab_core.PlannedKind as CorePlannedKind
import uniffi.girocrab_core.PlannedPayment as CorePlannedPayment
import uniffi.girocrab_core.Rule as CoreRule
import uniffi.girocrab_core.RuleField as CoreRuleField
import uniffi.girocrab_core.StandingOrderInfo as CoreStandingOrder
import uniffi.girocrab_core.SyncLogEntry as CoreSyncLogEntry
import uniffi.girocrab_core.Tag as CoreTag
import uniffi.girocrab_core.TransferReason as CoreTransferReason
import uniffi.girocrab_core.UserGroup as CoreUserGroup
import uniffi.girocrab_core.WealthHistoryPoint as CoreWealthHistoryPoint

/**
 * Translates the core's own types into the app's [VaultSnapshot] (#1429, 3.1).
 *
 * Only names and units are translated here: categorisation, rule application, balances and sums
 * stay in Rust. Nothing in this file decides what a booking is — it copies what the core says.
 *
 * The pages are read leaf-wise over the core's keyset cursor (3.3); the analysis sums from the
 * core's balance history are 3.4. Until then this mapper must not grow a second opinion about
 * money.
 */
object VaultSnapshotMapper {

    /**
     * Rows per query, not the size of the list: [BookingsPaging] follows the core's cursor until
     * every row is read. The size stays fixed so that memory and query cost per step are
     * predictable, and no page cap cuts off large vaults.
     */
    const val PAGE_SIZE: UInt = 1000u

    /**
     * Filter for one page: every account, every date, both directions, no day split.
     * [offset] is the row offset [BookingsPaging] asks for; see there for the `wholeDays` caveat.
     */
    fun firstPageFilter(offset: Int = 0, limit: UInt = PAGE_SIZE): CoreFilter = CoreFilter(
        accountIds = emptyList(),
        categoryId = null,
        includeSubcategories = true,
        uncategorizedOnly = false,
        search = null,
        dateFrom = null,
        dateTo = null,
        limit = limit,
        offset = offset.toUInt(),
        scope = BookingScope.ALL,
        merchantKey = null,
        direction = BookingDirection.ALL,
        checked = null,
        // Capped, not whole days: the core may extend a page to complete the last day, which would
        // hand back more rows than PAGE_SIZE — and the truncation notice would stay silent.
        wholeDays = false,
    )

    /**
     * Keyset filter for one snapshot page: no offset, no day split, and the position of the last
     * row of the previous page when continuing the read. Passing both a cursor and a non-zero
     * offset is rejected by the core.
     */
    fun pageFilter(cursor: CoreCursor? = null, limit: UInt = PAGE_SIZE): CoreFilter =
        firstPageFilter(offset = 0, limit = limit).copy(cursor = cursor)

    /**
     * Filter für die Kernabfrage hinter der Teilbetragsanzeige der Splitbuchung (#3148): nur die Konten der Ansicht
     * und die gewählte Kategorie bzw. den gewählten Tag, alle Zeilen (`limit = 0`). `shown_cents`
     * setzt der Kern nur, wenn der Filter Teile einer Splitbuchung eingrenzt (`narrows_parts`);
     * Datum, Richtung, Suche und Betragsgrenzen ändern daran nichts und bleiben deshalb offen.
     */
    fun splitBadgeFilter(accountIds: List<Long>, categoryId: Long?, tagId: Long?): CoreFilter = CoreFilter(
        accountIds = accountIds,
        categoryId = categoryId,
        // Die lokale Liste filtert genau die gewählte Kategorie (nicht ihre Unterkategorien);
        // die Kernabfrage muss dieselben Teile zählen, sonst nennt die Teilbetragsanzeige einen anderen Betrag.
        includeSubcategories = false,
        uncategorizedOnly = false,
        search = null,
        dateFrom = null,
        dateTo = null,
        limit = 0u,
        offset = 0u,
        scope = BookingScope.ALL,
        merchantKey = null,
        direction = BookingDirection.ALL,
        checked = null,
        wholeDays = false,
        tagIds = listOfNotNull(tagId),
        untaggedOnly = false,
    )

    /**
     * Single-page call. Kept so callers that hold one `BookingPage` (tests, spot reads) do not
     * have to unwrap it; the app itself goes through the list variant below.
     */
    fun map(
        groups: List<CoreGroup>,
        accounts: List<CoreAccount>,
        page: CorePage,
        categories: List<CoreCategory>,
        tags: List<CoreTag>,
        rules: List<CoreRule>,
        holdingsByAccount: Map<Long, List<CoreHolding>>,
        assets: List<CoreAssetItem>,
        loans: List<CoreManualLoan> = emptyList(),
        userGroups: List<CoreUserGroup> = emptyList(),
    ): VaultSnapshot = map(
        groups = groups,
        accounts = accounts,
        bookings = page.transactions,
        bookingsTotal = page.totalCount.toInt(),
        categories = categories,
        tags = tags,
        rules = rules,
        holdingsByAccount = holdingsByAccount,
        assets = assets,
        loans = loans,
        userGroups = userGroups,
    )

    fun map(
        groups: List<CoreGroup>,
        accounts: List<CoreAccount>,
        bookings: List<CoreBooking>,
        bookingsTotal: Int,
        categories: List<CoreCategory>,
        tags: List<CoreTag>,
        rules: List<CoreRule>,
        holdingsByAccount: Map<Long, List<CoreHolding>>,
        assets: List<CoreAssetItem>,
        mandates: List<CoreMandate> = emptyList(),
        standingOrders: List<CoreStandingOrder> = emptyList(),
        planned: List<CorePlannedPayment> = emptyList(),
        loans: List<CoreManualLoan> = emptyList(),
        userGroups: List<CoreUserGroup> = emptyList(),
    ): VaultSnapshot {
        // Holdings come back in the currency of their account; that is the label for their prices.
        val quoteCurrencies = accounts.associate { it.id to it.currency.ifBlank { "EUR" } }
        // The core already ran the recurrence; the app only carries its dates (no second copy).
        val runs = planned.mapNotNull { p ->
            if (p.kind != CorePlannedKind.STANDING_ORDER) return@mapNotNull null
            val orderId = STANDING_ORDER_ID.matchEntire(p.id)?.groupValues?.get(1)
                ?: throw IllegalStateException("unexpected planned-payment id '${p.id}'")
            StandingOrderRun(orderId, LocalDate.parse(p.date))
        }.sortedBy { it.date }
        return VaultSnapshot(
            groups = groups.map { group(it, accounts) },
            userGroups = userGroups.map(::userGroup),
            bookingsTotal = bookingsTotal,
            accounts = accounts.map(::account),
            bookings = bookings.map(::booking),
            categories = categories.map(::category),
            tags = tags.map(::tag),
            mandates = mandates.map(::mandate),
            standingOrders = standingOrders.map(::standingOrder),
            standingOrderRuns = runs,
            rules = rules.map(::rule),
            holdings = holdingsByAccount.flatMap { (accountId, rows) ->
                val quote = quoteCurrencies[accountId] ?: "EUR"
                rows.map { holding(accountId, it, quote) }
            },
            assets = assets.map(::asset),
            loans = loans.map(::manualLoan),
        )
    }

    private fun group(group: CoreGroup, accounts: List<CoreAccount>): AccountGroup {
        // The core's groups carry no connector; the kind is taken from their accounts so that the
        // icon in the list matches what the accounts below it really are.
        val connector = accounts
            .filter { it.groupId == group.id }
            .mapNotNull { it.connector }
            .map(::connector)
            .distinct()
            .singleOrNull()
            ?: ConnectorKind.Manual
        return AccountGroup(
            id = group.id.toString(),
            name = group.name,
            connector = connector,
        )
    }

    private fun account(row: CoreAccount): Account = Account(
        id = row.id.toString(),
        groupId = row.groupId.toString(),
        connectionId = row.connectionId,
        bankName = row.bankName,
        name = row.name,
        iban = row.iban.ifBlank { null },
        kind = accountKind(row.kind),
        balanceCents = row.balanceCents,
        currency = row.currency,
        holder = row.owner,
        // Der eigene Schalter, nicht `inTotal`: das ist der wirksame Wert aus Gruppe/Archiv und
        // würde den Schalter in der Kontobearbeitung falsch vorbelegen.
        includeInTotal = row.includeInTotal,
        effectiveInTotal = row.inTotal,
        inHistory = row.inHistory,
        ibanEditable = row.ibanEditable,
        note = row.note,
        colorHex = color(row.colorHex, 0xFF607D8B),
        archived = row.archivedUnix != null,
        openingBalanceCents = row.openingBalanceCents,
        openingBalanceDate = row.openingBalanceDate,
        balanceDerived = row.balanceDerived,
        connector = row.connector?.let(::connector),
        userGroupUuid = row.userGroupUuid,
    )

    /**
     * Eine Nutzergruppe aus `list_user_groups`. Namen, Farbe, Schalter und Baum kommen unverändert
     * aus dem Kern; [UserGroup.accountIds] hält die eigenen Konten in der Reihenfolge des Kerns.
     */
    fun userGroup(row: CoreUserGroup): UserGroup = UserGroup(
        uuid = row.uuid,
        name = row.name,
        sfSymbol = row.sfSymbol.ifBlank { "folder" },
        colorHex = row.colorHex,
        sortOrder = row.sortOrder,
        includeInTotal = row.includeInTotal,
        inTotal = row.inTotal,
        isUngrouped = row.isUngrouped,
        parentUuid = row.parentUuid,
        depth = row.depth.toInt(),
        accountIds = row.accounts.map { it.id.toString() },
    )

    private fun booking(row: CoreBooking): Booking = Booking(
        id = row.id.toString(),
        accountId = row.accountId.toString(),
        bookingDate = date(row.bookingDate),
        valueDate = date(row.valueDate.ifBlank { row.bookingDate }),
        amountCents = row.amountCents,
        // `#3148`: shown_cents ist ein Kernwert (anders als der alte, lokal aus `showLiquid`
        // gerechnete Betrag). null bleibt null — die Screens entscheiden selbst, was sie zeigen.
        shownCents = row.shownCents,
        counterparty = row.counterparty,
        purpose = row.purpose,
        cleanPurpose = row.cleanPurpose,
        merchantName = row.merchantName,
        // 4.8a: Schlüssel und Domain der Kern-Erkennung; der Schlüssel ist die Eingabe für
        // `merchant_history`, die Domain steht auf der Händler-Historie-Karte.
        merchantKey = row.merchant.key,
        merchantDomain = row.merchant.domain,
        merchantDomainSource = row.merchant.domainSource,
        merchantIsPerson = row.merchant.isPerson,
        paymentMethod = row.paymentMethod,
        categoryId = row.categoryId?.toString(),
        categoryByRule = row.categorySource == CoreCategorySource.RULE,
        currency = row.currency,
        checked = row.checked,
        counterpartyIban = row.counterpartyIban,
        bookingText = row.bookingText,
        recurrenceKey = row.recurrenceKey,
        // Existing data has to arrive too, or a search by note finds nothing on this device.
        note = row.note,
        tagIds = row.tags.map { it.id.toString() }.toSet(),
        documentCount = row.documentCount.toInt(),
        isTransfer = row.flow == CoreFlowKind.TRANSFER,
        transferCause = transferCause(row.transferReason),
        // `parts` liefert der Kern in der Buchung mit (#1662), in ihrer Reihenfolge: kein
        // Nachladen je Buchung, und die Reihenfolge ist die des Tresors, nicht eine der App.
        splits = row.parts.map {
            SplitPart(
                categoryId = it.categoryId?.toString(),
                amountCents = it.amountCents,
                note = it.note,
                uuid = it.uuid,
            )
        },
    )

    /** #2211: the core names the mechanism, the app only translates it. */
    private fun transferCause(reason: CoreTransferReason?): TransferCause? = when (reason) {
        null -> null
        CoreTransferReason.NEUTRAL_CATEGORY -> TransferCause.NeutralCategory
        CoreTransferReason.OWN_ACCOUNT -> TransferCause.OwnAccount
        CoreTransferReason.CARD_SETTLEMENT -> TransferCause.CardSettlement
        CoreTransferReason.PAYMENT_SERVICE_PAIR -> TransferCause.PaymentServicePair
        CoreTransferReason.LOAN_OUTSIDE_VIEW -> TransferCause.LoanOutsideView
        CoreTransferReason.TEXT_HINT -> TransferCause.TextHint
    }

    private fun category(row: CoreCategory): Category = Category(
        id = row.id.toString(),
        name = row.name,
        parentId = row.parentId?.toString(),
        colorHex = color(row.colorHex, 0xFF607D8B),
        icon = row.sfSymbol.ifBlank { "label" },
        monthlyBudgetCents = row.budgetCents,
        role = row.role?.let { role(it) },
        inheritedRole = role(row.inheritedRole),
        // Der Pfad trennt gleichnamige Blätter („Travel/Food" vs. „Home/Food"); CodeRabbit #3189.
        path = row.path,
    )

    /** Core-Rolle → App-Rolle; die Namen sind dieselben, die Zuordnung steht an einer Stelle. */
    fun role(value: CoreCategoryRole): CategoryRole = when (value) {
        CoreCategoryRole.CONSUMPTION -> CategoryRole.Consumption
        CoreCategoryRole.INCOME -> CategoryRole.Income
        CoreCategoryRole.SALARY -> CategoryRole.Salary
        CoreCategoryRole.INVESTMENT -> CategoryRole.Investment
        CoreCategoryRole.LOAN -> CategoryRole.Loan
        CoreCategoryRole.NEUTRAL -> CategoryRole.Neutral
    }

    /** App-Rolle → Core-Rolle, für den Schreibpfad. */
    fun coreRole(value: CategoryRole): CoreCategoryRole = when (value) {
        CategoryRole.Consumption -> CoreCategoryRole.CONSUMPTION
        CategoryRole.Income -> CoreCategoryRole.INCOME
        CategoryRole.Salary -> CoreCategoryRole.SALARY
        CategoryRole.Investment -> CoreCategoryRole.INVESTMENT
        CategoryRole.Loan -> CoreCategoryRole.LOAN
        CategoryRole.Neutral -> CoreCategoryRole.NEUTRAL
    }

    /**
     * Eine Einstellung aus dem Kern (#1430). Ein Geheimnis kommt ohne Wert an (`isSecret`), damit
     * eine Liste sie nicht auf den Bildschirm oder in einen Fehlerbericht trägt — den Wert holt nur
     * `getSetting`, und nur auf Anforderung.
     */
    fun setting(row: CoreSettingEntry): VaultSetting = VaultSetting(
        key = row.key,
        label = row.label,
        help = row.help,
        group = row.group,
        groupTitle = row.groupTitle,
        value = row.value,
        isSecret = row.isSecret,
        hasValue = row.hasValue,
    )

    /**
     * A rule comes from the core and goes back to it (#1880): the mapping keeps every field, so
     * saving a rule the app showed cannot drop one. Matching itself is not mapped — it is the
     * core's (`preview_rule`, `apply_rules`).
     */
    fun rule(row: CoreRule): Rule = Rule(
        id = row.id.toString(),
        name = row.name,
        field = when (row.field) {
            CoreRuleField.ANY -> RuleField.Any
            CoreRuleField.COUNTERPARTY -> RuleField.Counterparty
            CoreRuleField.PURPOSE -> RuleField.Purpose
            CoreRuleField.BOOKING_TEXT -> RuleField.BookingText
            CoreRuleField.COUNTERPARTY_IBAN -> RuleField.Iban
        },
        matchKind = when (row.matchKind) {
            CoreMatchKind.KEYWORD -> MatchKind.Keyword
            CoreMatchKind.REGEX -> MatchKind.Regex
            CoreMatchKind.EXPRESSION -> MatchKind.Expression
            CoreMatchKind.COUNTER_BOOKING -> MatchKind.CounterBooking
        },
        pattern = row.pattern,
        // 0 means "no category" in the core, not category 0.
        categoryId = row.categoryId.takeIf { it != 0L }?.toString(),
        tagIds = row.tagIds.map { it.toString() }.toSet(),
        enabled = row.enabled,
        minCents = row.minAmountCents,
        maxCents = row.maxAmountCents,
        caseSensitive = row.caseSensitive,
        accountIds = row.accountIds.map { it.toString() }.toSet(),
        priority = row.priority,
        matchCount = row.matchCount.toInt(),
    )

    /**
     * The way back, for `save_rule`. `"0"` is "not saved yet" (the core's own convention: id 0
     * creates); every other id has to be one the vault knows. A demo id (`r_…`) cannot be written
     * into a vault — it fails here instead of quietly becoming a second rule.
     */
    fun coreRule(rule: Rule): CoreRule = CoreRule(
        id = coreRuleId(rule.id),
        name = rule.name,
        categoryId = rule.categoryId?.let(::coreRuleId) ?: 0L,
        field = when (rule.field) {
            RuleField.Any -> CoreRuleField.ANY
            RuleField.Counterparty -> CoreRuleField.COUNTERPARTY
            RuleField.Purpose -> CoreRuleField.PURPOSE
            RuleField.BookingText -> CoreRuleField.BOOKING_TEXT
            RuleField.Iban -> CoreRuleField.COUNTERPARTY_IBAN
        },
        matchKind = when (rule.matchKind) {
            MatchKind.Keyword -> CoreMatchKind.KEYWORD
            MatchKind.Regex -> CoreMatchKind.REGEX
            MatchKind.Expression -> CoreMatchKind.EXPRESSION
            MatchKind.CounterBooking -> CoreMatchKind.COUNTER_BOOKING
        },
        pattern = rule.pattern,
        caseSensitive = rule.caseSensitive,
        minAmountCents = rule.minCents,
        maxAmountCents = rule.maxCents,
        accountIds = rule.accountIds.map(::coreRuleId),
        priority = rule.priority,
        enabled = rule.enabled,
        matchCount = rule.matchCount.toUInt(),
        tagIds = rule.tagIds.map(::coreRuleId),
    )

    private fun coreRuleId(id: String): Long =
        id.toLongOrNull() ?: throw IllegalArgumentException("\"$id\" ist keine Kennung aus dem Tresor")

    /** Booking rows from a core call that returns them (`preview_rule`), for the rule editor. */
    fun previewRows(rows: List<CoreBooking>): List<Booking> = rows.map(::booking)

    /** Die bekannten Empfänger des Kerns (#2401) unverändert in die App-Typen: Reihenfolge und
     *  Verstecken entscheidet der Kern, nicht die App. */
    fun knownRecipients(rows: List<CoreKnownRecipient>): List<KnownRecipient> =
        rows.map { KnownRecipient(name = it.name, iban = it.iban, hidden = it.hidden) }

    private fun tag(row: CoreTag): Tag = Tag(
        id = row.id.toString(),
        name = row.name,
        colorHex = color(row.colorHex, 0xFF1976D2),
    )

    /** One standing order. The core carries no next date; executions are [StandingOrderRun] rows. */
    private fun standingOrder(row: CoreStandingOrder): StandingOrder = StandingOrder(
        id = row.id.toString(),
        accountId = row.accountId.toString(),
        recipient = row.recipientName,
        iban = row.recipientIban,
        amountCents = row.amountCents,
        purpose = row.purpose,
        unit = row.timeUnit,
        every = row.interval.toInt(),
        execDay = row.execDay.toInt(),
        firstDate = LocalDate.parse(row.firstDate),
        lastDate = parseOderNull(row.lastDate),
    )

    /**
     * One mandate. The debtor is the counterpart, `scheme`/`nextSequence` are what the core
     * reports; the creditor id belongs to the collecting account and is not part of the mandate.
     */
    private fun mandate(row: CoreMandate): DirectDebitMandate = DirectDebitMandate(
        id = row.id.toString(),
        accountId = row.accountId.toString(),
        debtorName = row.debtorName,
        debtorIban = row.debtorIban,
        reference = row.reference,
        signedDate = LocalDate.parse(row.signedDate),
        scheme = when (row.scheme) {
            CoreMandateScheme.CORE -> MandateScheme.Core
            CoreMandateScheme.COR1 -> MandateScheme.Cor1
            CoreMandateScheme.B2B -> MandateScheme.B2b
        },
        oneOff = row.oneOff,
        defaultAmountCents = row.defaultAmountCents,
        defaultPurpose = row.defaultPurpose,
        note = row.note,
        active = row.active,
        lastCollected = parseOderNull(row.lastCollected),
        nextSequence = row.nextSequence,
        unclearDue = parseOderNull(row.unclearDue),
        unclearDues = row.unclearDues.mapNotNull { parseOderNull(it) },
    )

    /**
     * The core keeps the EUR value of a holding; the app recomputes it as
     * `quantity * priceCents * fxRateToEur`. Instead of assuming a rate, the rate is derived, so the
     * app's own arithmetic lands on the core's value to the cent.
     */
    private fun holding(accountId: Long, row: CoreHolding, quoteCurrency: String): Holding {
        val costBasis = row.profitLossPurchaseCents?.let { row.valueCents - it } ?: row.valueCents
        val fx = if (row.quantity > 0.0 && row.currentPriceCents > 0L) {
            row.valueCents.toDouble() / (row.quantity * row.currentPriceCents)
        } else {
            1.0
        }
        return Holding(
            id = "$accountId/${row.isin.ifBlank { row.wkn.ifBlank { row.name } }}",
            accountId = accountId.toString(),
            name = row.name,
            isin = row.isin,
            quantity = row.quantity,
            priceCents = row.currentPriceCents,
            costBasisCents = costBasis,
            wkn = row.wkn,
            quoteCurrency = quoteCurrency,
            // Native code as the core reports it: "" means "the account's currency".
            currency = row.currency,
            nativePriceCents = row.nativePriceCents,
            nativePurchasePriceCents = row.nativePurchasePriceCents,
            fxRateToEur = fx,
        )
    }

    private fun asset(row: CoreAssetItem): TangibleAsset = TangibleAsset(
        id = row.id.toString(),
        accountId = row.accountId.toString(),
        name = row.setup.name,
        valueCents = row.holding.valueCents,
        acquiredDate = date(row.setup.purchaseDate),
        note = row.setup.note,
        priceSource = row.setup.priceSource,
        quantity = row.setup.quantity,
        currentQuantity = row.holding.quantity,
        weightGrams = row.setup.weightGrams,
        purityPermille = row.setup.purityPermille,
        interpolation = row.setup.interpolation.name,
        purchasePriceCents = row.setup.purchasePriceCents,
        startValueCents = row.setup.startValueCents,
        symbol = row.setup.symbol,
        acquiredDateRaw = row.setup.purchaseDate,
    )

    internal fun wealthHistoryPoint(row: CoreWealthHistoryPoint) = WealthHistoryPointRow(
        date = row.date,
        grossCents = row.grossCents,
        netCents = row.netCents,
        coveredDepots = row.coveredDepots.toInt(),
        totalDepots = row.totalDepots.toInt(),
        coverageChanged = row.coverageChanged,
    )

    /**
     * A manual loan is an account plus a Stand; every figure here is the core's own answer. Counts
     * arrive as `u32` (hence `toInt`), the Stand date is required and therefore parsed strictly,
     * and the dates of the computed state stay lenient so a loan without any payment still maps.
     */
    private fun manualLoan(row: CoreManualLoan): ManualLoan {
        val setup = row.setup
        val status = row.status
        return ManualLoan(
            accountId = row.accountId.toString(),
            name = setup.name,
            originalCents = setup.originalCents,
            anchorDate = date(setup.anchorDate),
            anchorBalanceCents = setup.anchorBalanceCents,
            interestRatePpm = setup.interestRatePpm,
            matchExpr = setup.matchExpr,
            remainingCents = status.remainingCents,
            asOfDate = parseOderNull(status.asOfDate),
            paymentCount = status.paymentCount.toInt(),
            paidCents = status.paidCents,
            principalCents = status.principalCents,
            interestCents = status.interestCents,
            beforeAnchorCount = status.beforeAnchorCount.toInt(),
            lastPaymentCents = status.lastPaymentCents,
            lastPaymentDate = parseOderNull(status.lastPaymentDate),
            monthsLeft = status.monthsLeft?.toInt(),
        )
    }

    private fun date(raw: String): LocalDate = LocalDate.parse(raw)

    /** Optionales Datum: liefert null statt zu werfen, damit ein kaputter Wert den Snapshot nicht
     * scheitern lässt. */
    private fun parseOderNull(s: String?): LocalDate? =
        s?.takeIf { it.isNotBlank() }?.let { runCatching { LocalDate.parse(it) }.getOrNull() }

    /** Pattern of a standing-order planned payment: the prefix standing-, the numeric order id, the ISO date, each part separated by a hyphen. */
    private val STANDING_ORDER_ID = Regex("^standing-(\\d+)-\\d{4}-\\d{2}-\\d{2}$")

    /** The core sends `#RRGGBB`; the app models carry ARGB as a Long. */
    private fun color(hex: String, fallback: Long): Long {
        val digits = hex.removePrefix("#")
        if (digits.length != 6) return fallback
        val rgb = digits.toLongOrNull(16) ?: return fallback
        return 0xFF000000L or rgb
    }

    /** The way back, for writes: an app colour as the core expects it (`#RRGGBB`). */
    fun hex(color: Long): String = "#%06X".format(color and 0xFFFFFF)

    private fun accountKind(kind: CoreAccountKind): AccountKind = when (kind) {
        CoreAccountKind.CHECKING -> AccountKind.Giro
        CoreAccountKind.SAVINGS -> AccountKind.Savings
        CoreAccountKind.TIME_DEPOSIT -> AccountKind.TimeDeposit
        CoreAccountKind.BUILDING_SAVINGS -> AccountKind.BuildingSavings
        CoreAccountKind.CREDIT_CARD -> AccountKind.CreditCard
        CoreAccountKind.BROKERAGE -> AccountKind.Depot
        CoreAccountKind.LOAN -> AccountKind.Loan
        CoreAccountKind.CASH -> AccountKind.Cash
        CoreAccountKind.PAYMENT_SERVICE -> AccountKind.Wallet
        CoreAccountKind.ORDER -> AccountKind.Order
    }

    /** Rückweg für die Kontoart beim Schreiben (4.2). */
    fun coreAccountKind(kind: AccountKind): CoreAccountKind = when (kind) {
        AccountKind.Giro -> CoreAccountKind.CHECKING
        AccountKind.Savings -> CoreAccountKind.SAVINGS
        AccountKind.TimeDeposit -> CoreAccountKind.TIME_DEPOSIT
        AccountKind.BuildingSavings -> CoreAccountKind.BUILDING_SAVINGS
        AccountKind.CreditCard -> CoreAccountKind.CREDIT_CARD
        AccountKind.Depot -> CoreAccountKind.BROKERAGE
        AccountKind.Loan -> CoreAccountKind.LOAN
        AccountKind.Cash -> CoreAccountKind.CASH
        AccountKind.Wallet -> CoreAccountKind.PAYMENT_SERVICE
        AccountKind.Order -> CoreAccountKind.ORDER
    }

    /**
     * Ein Bankzugang, wie der Kern ihn führt (`list_bank_connections`). Der Anzeigename fällt auf
     * den Anmeldenamen zurück, wenn im Tresor keiner steht — sonst stünde in der Liste eine leere
     * Zeile, die man nicht zuordnen kann.
     */
    fun bankConnection(row: CoreBankConnection) = BankConnection(
        id = row.id,
        connector = bankConnector(row.connector),
        connectorLabel = bankConnectorLabel(row.connector),
        displayName = row.displayName.ifBlank { row.loginName },
        loginName = row.loginName,
        bankCode = row.bankCode,
        lastSyncUnix = row.lastSyncUnix,
        allAccountsArchived = row.allAccountsArchived,
    )

    /**
     * Dieselbe Zuordnung wie [connector], aber ohne Notlüge: was die App nicht führt, bleibt `null`
     * und wird in der Liste unter seinem eigenen Namen gezeigt (Review #2659).
     */
    private fun bankConnector(kind: CoreConnector): ConnectorKind? = when {
        kind == CoreConnector.PAY_PAL -> ConnectorKind.PayPal
        kind == CoreConnector.TRADE_REPUBLIC -> ConnectorKind.TradeRepublic
        kind == CoreConnector.COMDIRECT -> ConnectorKind.Comdirect
        kind == CoreConnector.VOLKSBANK_KASSEL_GOETTINGEN -> ConnectorKind.FinTS
        kind == CoreConnector.FIN_TS_GENERIC -> ConnectorKind.FinTS
        kind == CoreConnector.DIREKT1822 -> ConnectorKind.FinTS
        kind.name.startsWith("ENABLE") -> ConnectorKind.EnableBanking
        kind.name == "AMERICAN_EXPRESS" || kind.name == "AMAZON_VISA" -> ConnectorKind.EnableBanking
        else -> null
    }

    /** Was in der Bankliste steht; der Kern-Name in lesbarer Form. */
    private fun bankConnectorLabel(kind: CoreConnector): String = when {
        kind == CoreConnector.FIN_TS_GENERIC -> "FinTS"
        kind == CoreConnector.COMDIRECT -> "comdirect"
        kind == CoreConnector.TRADE_REPUBLIC -> "Trade Republic"
        kind == CoreConnector.PAY_PAL -> "PayPal"
        else -> kind.name.split('_')
            .joinToString(" ") { word -> word.lowercase().replaceFirstChar { it.uppercase() } }
    }

    /** Eine Protokollzeile: die Meldung bleibt unverändert, der Kern hat sie beim Schreiben bereinigt. */
    fun syncLogEntry(row: CoreSyncLogEntry): SyncLogEntry = SyncLogEntry(
        id = row.id,
        timestampMs = row.timestampMs,
        connectionName = row.connectionName,
        source = SyncLogSource.valueOf(row.source.name),
        outcome = SyncLogOutcome.valueOf(row.outcome.name),
        message = row.message,
        imported = row.imported.toInt(),
    )

    private fun connector(kind: CoreConnector): ConnectorKind = when (kind) {
        CoreConnector.PAY_PAL -> ConnectorKind.PayPal
        CoreConnector.TRADE_REPUBLIC -> ConnectorKind.TradeRepublic
        CoreConnector.COMDIRECT -> ConnectorKind.Comdirect
        CoreConnector.VOLKSBANK_KASSEL_GOETTINGEN,
        CoreConnector.FIN_TS_GENERIC,
        CoreConnector.DIREKT1822,
        -> ConnectorKind.FinTS
        else -> ConnectorKind.EnableBanking
    }
}
