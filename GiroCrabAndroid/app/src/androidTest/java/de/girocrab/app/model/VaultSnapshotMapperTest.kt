package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.girocrab.app.security.NativeVaultOpener
import de.girocrab.app.security.OwnVault
import de.girocrab.app.ui.screens.SequenceType
import de.girocrab.app.ui.screens.buildPain008
import de.girocrab.app.ui.screens.collectableFrom
import java.io.File
import java.time.LocalDate
import uniffi.girocrab_core.AssetInterpolation
import uniffi.girocrab_core.AssetItem as CoreAssetItem
import uniffi.girocrab_core.AssetItemSetup as CoreAssetSetup
import uniffi.girocrab_core.BookingDirection
import uniffi.girocrab_core.BookingScope
import uniffi.girocrab_core.BookingPage as CoreBookingPage
import uniffi.girocrab_core.Holding as CoreHolding
import uniffi.girocrab_core.Mandate as CoreMandate
import uniffi.girocrab_core.LoanSetup as CoreLoanSetup
import uniffi.girocrab_core.LoanStatus as CoreLoanStatus
import uniffi.girocrab_core.ManualLoan as CoreManualLoan
import uniffi.girocrab_core.MandateScheme as CoreMandateScheme
import uniffi.girocrab_core.MatchKind as CoreMatchKind
import uniffi.girocrab_core.Rule as CoreRule
import uniffi.girocrab_core.RuleField as CoreRuleField
import uniffi.girocrab_core.SelectionFlow as CoreFlow
import uniffi.girocrab_core.StandingOrderInfo as CoreStandingOrder
import uniffi.girocrab_core.PlannedKind as CorePlannedKind
import uniffi.girocrab_core.PlannedPayment as CorePlannedPayment
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Proof for #1429 (3.1): the snapshot the screens read carries the same accounts and the same sum
 * as the vault the core opened. The fixture vault lives in `test-mapper/`, never in production.
 */
@RunWith(AndroidJUnit4::class)
class VaultSnapshotMapperTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-mapper")
    private val vaultPath = File(File(dir, "vaults"), "girocrab.sqlcipher")
    private val opener = NativeVaultOpener()

    @Before
    fun clean() {
        dir.deleteRecursively()
        dir.mkdirs()
    }

    @After
    fun tearDown() {
        dir.deleteRecursively()
    }

    /**
     * The counter-check the issue asks for: count and sum of the mapped accounts against the
     * accounts the fixture vault was built with. The ids come back from `createOfflineAccount`,
     * so the test compares against the core's own answer, not against a copied expectation.
     */
    @Test
    fun snapshotCarriesTheAccountsOfTheFixtureVault() {
        val key = newKey()
        val ids = withVault(key) { vault ->
            listOf(
                vault.createOfflineAccount("Girokonto Test", "CHECKING", "EUR", 123_456),
                vault.createOfflineAccount("Sparkonto Test", "SAVINGS", "EUR", 654_321),
            )
        }

        val snapshot = read(key)

        assertEquals("every account has to arrive", ids.size, snapshot.accounts.size)
        assertEquals(
            "account ids have to match the core's own ids",
            ids.map { it.toString() }.toSet(),
            snapshot.accounts.map { it.id }.toSet(),
        )
        assertEquals(
            setOf("Girokonto Test", "Sparkonto Test"),
            snapshot.accounts.map { it.name }.toSet(),
        )
        assertEquals(
            "balances have to add up to what was created",
            123_456L + 654_321L,
            snapshot.accounts.sumOf { it.balanceCents },
        )
        assertTrue("a vault always has at least one group", snapshot.groups.isNotEmpty())
        val knownGroups = snapshot.groups.map { it.id }.toSet()
        assertTrue(
            "no account may point at a group that is not in the snapshot",
            snapshot.accounts.all { it.groupId in knownGroups },
        )
        assertTrue(
            "kind has to survive the mapping",
            snapshot.accounts.any { it.kind == AccountKind.Giro } &&
                snapshot.accounts.any { it.kind == AccountKind.Savings },
        )
    }

    /** Mapping is a copy, not a query: reading the same vault twice yields the same snapshot. */
    @Test
    fun twoReadsOfTheSameVaultAgree() {
        val key = newKey()
        withVault(key) { it.createOfflineAccount("Girokonto Test", "CHECKING", "EUR", 42_00) }

        assertEquals(read(key).accounts, read(key).accounts)
    }

    /** The first page asks for everything: no date bound, both directions, no hidden limit. */
    @Test
    fun firstPageFilterAsksForEverything() {
        val filter = VaultSnapshotMapper.firstPageFilter()

        assertTrue("no account filter", filter.accountIds.isEmpty())
        assertEquals(0u, filter.offset)
        assertEquals(VaultSnapshotMapper.PAGE_SIZE, filter.limit)
        assertNull(filter.dateFrom)
        assertNull(filter.dateTo)
        assertNull(filter.checked)
        // Whole days let the core return more rows than the limit — the page has to stay capped.
        assertFalse("a capped page must not be extended to whole days", filter.wholeDays)
    }

    /** #3148: die Abfrage für die Teilbetragsanzeige der Splitbuchung grenzt Teile nach Kategorie/Tag ein, ohne Deckel. */
    @Test
    fun splitBadgeFilterNarrowsPartsWithoutAPageLimit() {
        val byCategory = VaultSnapshotMapper.splitBadgeFilter(listOf(1L, 2L), 5L, null)
        assertEquals(listOf(1L, 2L), byCategory.accountIds)
        assertEquals(5L, byCategory.categoryId)
        assertTrue(byCategory.tagIds.isEmpty())
        assertFalse(byCategory.untaggedOnly)
        assertEquals(0u, byCategory.limit)
        assertEquals(0u, byCategory.offset)
        assertFalse(byCategory.wholeDays)
        assertFalse("the local category filter is exact, so the core query must be too", byCategory.includeSubcategories)
        assertEquals(BookingScope.ALL, byCategory.scope)
        assertEquals(BookingDirection.ALL, byCategory.direction)

        val byTag = VaultSnapshotMapper.splitBadgeFilter(listOf(1L), null, 9L)
        assertNull(byTag.categoryId)
        assertEquals(listOf(9L), byTag.tagIds)
    }

    /**
     * #1429 (3.2): the core keeps the EUR value of a holding, the app recomputes it. The mapper
     * derives the factor from the core's numbers, so both sides land on the same value — the test
     * checks the app's own arithmetic, not the copied value.
     */
    @Test
    fun holdingsReproduceTheCoreValueInTheAppsOwnArithmetic() {
        val row = CoreHolding(
            isin = "US0378331005",
            wkn = "865985",
            name = "Apple Inc.",
            quantity = 10.0,
            currentPriceCents = 5_000,
            purchasePriceCents = 4_000,
            valueCents = 52_000,
            profitLossPurchaseCents = 2_000,
            currency = "USD",
            nativePriceCents = 5_200,
            nativePurchasePriceCents = 4_100,
        )

        val snapshot = VaultSnapshotMapper.map(
            groups = emptyList(),
            accounts = emptyList(),
            page = emptyPage(),
            categories = emptyList(),
            tags = emptyList(),
            rules = emptyList(),
            holdingsByAccount = mapOf(7L to listOf(row)),
            assets = emptyList(),
        )

        val holding = snapshot.holdings.single()
        assertEquals("the account has to come from the loop's side", "7", holding.accountId)
        assertEquals(5_000L, holding.priceCents)
        assertEquals("cost basis is what was paid: value minus gain", 50_000L, holding.costBasisCents)
        assertEquals(1.04, holding.fxRateToEur, 1e-9)
        assertEquals(
            "the app's own valueCents has to hit the core's EUR value",
            52_000L,
            holding.valueCents,
        )
        // The core reports prices in the account's currency and keeps the position's own one next
        // to it (#625) — labelling an EUR amount as "USD" was the wrong way round.
        assertEquals("quote currency is the account's", "EUR", holding.quoteCurrency)
        assertEquals("native code survives the mapping", "USD", holding.currency)
        assertEquals("the native price comes from the core", 5_200L, holding.nativePriceCents)
        assertEquals("so does the native purchase price", 4_100L, holding.nativePurchasePriceCents)
        assertEquals("printed in the native currency", "USD", holding.nativeCurrency)
    }

    /** A position without a native figure must not invent one — the price line stays bare. */
    @Test
    fun holdingWithoutNativePriceStaysWithoutOne() {
        val row = CoreHolding(
            isin = "DE0007164600",
            wkn = "716460",
            name = "SAP SE",
            quantity = 5.0,
            currentPriceCents = 10_000,
            purchasePriceCents = 9_000,
            valueCents = 50_000,
            currency = "",
        )

        val snapshot = VaultSnapshotMapper.map(
            groups = emptyList(),
            accounts = emptyList(),
            page = emptyPage(),
            categories = emptyList(),
            tags = emptyList(),
            rules = emptyList(),
            holdingsByAccount = mapOf(7L to listOf(row)),
            assets = emptyList(),
        )

        val holding = snapshot.holdings.single()
        assertEquals("blank native currency means the account's", "EUR", holding.nativeCurrency)
        assertNull("no native price in the core, none in the app", holding.nativePurchasePriceCents)
        assertNull(holding.nativePriceCents)
    }

    /** #1429 (3.2): a tangible asset carries the setup's name and date and the holding's value. */
    @Test
    fun tangibleAssetsCarryTheSetupAndTheHoldingValue() {
        val item = CoreAssetItem(
            id = 3,
            accountId = 9,
            setup = CoreAssetSetup(
                name = "Goldbarren",
                priceSource = "XAU",
                weightGrams = 31.1035,
                purityPermille = 999.9,
                interpolation = AssetInterpolation.STEP,
                purchaseDate = "2024-03-01",
                quantity = 1.0,
                purchasePriceCents = 210_000,
                startValueCents = null,
                note = "1 oz",
                symbol = "",
            ),
            holding = CoreHolding(
                isin = "",
                wkn = "",
                name = "Goldbarren",
                quantity = 1.0,
                currentPriceCents = 260_000,
                purchasePriceCents = 210_000,
                valueCents = 260_000,
            ),
            quantities = emptyList(),
            values = emptyList(),
            valueDate = "2026-11-22",
            missingPriceDate = null,
            sold = false,
        )

        val snapshot = VaultSnapshotMapper.map(
            groups = emptyList(),
            accounts = emptyList(),
            page = emptyPage(),
            categories = emptyList(),
            tags = emptyList(),
            rules = emptyList(),
            holdingsByAccount = emptyMap(),
            assets = listOf(item),
        )

        val asset = snapshot.assets.single()
        assertEquals("3", asset.id)
        assertEquals("Goldbarren", asset.name)
        assertEquals(260_000L, asset.valueCents)
        assertEquals(LocalDate.of(2024, 3, 1), asset.acquiredDate)
        assertEquals("1 oz", asset.note)
    }

    /** A truncated page has to say how much the core really holds — not how much arrived. */
    @Test
    fun truncatedPageKeepsTheCoreTotal() {
        val snapshot = VaultSnapshotMapper.map(
            groups = emptyList(),
            accounts = emptyList(),
            page = emptyPage(total = 5_000u),
            categories = emptyList(),
            tags = emptyList(),
            rules = emptyList(),
            holdingsByAccount = emptyMap(),
            assets = emptyList(),
        )

        assertEquals("the page may hold fewer rows, but the total must survive", 5_000, snapshot.bookingsTotal)
        assertTrue("empty page is smaller than the total", snapshot.bookings.isEmpty())
    }

    /** A derived rate lands on x.9999… easily; truncating would lose a cent per position. */
    @Test
    fun holdingValueIsRoundedNotTruncated() {
        val holding = Holding(
            id = "1/DE000",
            accountId = "1",
            name = "Test",
            isin = "DE000",
            quantity = 3.0,
            priceCents = 333,
            costBasisCents = 900,
            fxRateToEur = 1.001,
        )

        assertEquals("3 × 333 × 1,001 = 999,999 — rounded to 1000", 1_000L, holding.valueCents)
    }

    /** Block 4.3: der Snapshot trägt Nutzergruppen samt Baum, Farbe, Schalter und Kontozugehörigkeit. */
    @Test
    fun snapshotCarriesUserGroupsAndAccountMembership() {
        val key = newKey()
        lateinit var top: String
        var accountId = 0L
        withVault(key) { vault ->
            top = vault.createUserGroupIn("Privat", "folder", null)
            vault.createUserGroupIn("Familie", "house", top)
            accountId = vault.createOfflineAccount("Giro", "CHECKING", "EUR", 123_45)
            vault.moveAccountToGroup(accountId, top, null)
            vault.setUserGroupColor(top, "#2563EB")
            vault.updateUserGroup(top, "Privat & Familie", "house", false)
        }

        val snapshot = read(key)
        val group = snapshot.userGroups.first { it.uuid == top }
        assertEquals("Privat & Familie", group.name)
        assertEquals("house", group.sfSymbol)
        assertEquals("#2563EB", group.colorHex)
        assertFalse("eigener Schalter aus", group.includeInTotal)
        assertFalse("wirksam aus", group.inTotal)
        assertFalse(group.isUngrouped)
        assertNull(group.parentUuid)
        assertEquals(0, group.depth)
        assertEquals(listOf(accountId.toString()), group.accountIds)

        val child = snapshot.userGroups.first { it.name == "Familie" }
        assertEquals(top, child.parentUuid)
        assertEquals(1, child.depth)
        assertEquals(top, snapshot.accounts.first { it.id == accountId.toString() }.userGroupUuid)
    }

    // --- helpers ---------------------------------------------------------------------------

    private fun newKey() = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES).also { SecureRandom().nextBytes(it) }

    private fun open(key: ByteArray) =
        opener.open(vaultPath.path, key) ?: throw AssertionError("native core is not linked")

    private fun emptyPage(total: UInt = 0u) = CoreBookingPage(
        transactions = emptyList(),
        totalCount = total,
        incomeCents = 0,
        expenseCents = 0,
        consumptionCents = 0,
        investmentCents = 0,
        perkCents = 0,
        flow = CoreFlow(consumptionCents = 0, investedCents = 0, incomeCents = 0),
    )

    /** Runs [block] on a fresh handle and closes it afterwards — one place, so no test leaks. */
    private fun <T> withVault(key: ByteArray, block: (OwnVault) -> T): T {
        val vault = open(key)
        return try {
            block(vault)
        } finally {
            vault.close()
        }
    }

    /** 4.2 Rest: der Snapshot trägt Notiz, Archiv und den eigenen Summen-Schalter. */
    @Test
    fun snapshotCarriesNoteArchiveAndOwnTotalSwitch() {
        val key = newKey()
        withVault(key) { vault ->
            val id = vault.createOfflineAccount("Notiz Konto", "CHECKING", "EUR", 0)
            vault.setAccountNote(id, "  Meine Notiz  ")
            vault.setAccountArchived(id, true)
        }

        val account = read(key).accounts.single()

        assertEquals("Meine Notiz", account.note)
        assertTrue("archiviert kommt aus archived_unix", account.archived)
        assertTrue("der eigene Schalter bleibt trotz Archiv an", account.includeInTotal)
        assertFalse("die wirksame Zugehoerigkeit folgt dem Archiv", account.effectiveInTotal)
    }

    /** 4.2 Salden: das Startsaldo kommt mit Datum und abgeleitetem Flag aus dem Kern. */
    @Test
    fun snapshotCarriesOpeningBalanceFields() {
        val key = newKey()
        withVault(key) { vault ->
            val id = vault.createOfflineAccount("Startsaldo", "CASH", "EUR", 0)
            vault.setAccountOpeningBalance(id, 123_45, "")
        }

        val account = read(key).accounts.single()

        assertEquals(123_45L, account.openingBalanceCents)
        assertTrue("Offline-Konten haben einen abgeleiteten Saldo", account.balanceDerived)
        assertEquals("", account.openingBalanceDate)
    }

    /** 3.2b: a mandate carries the core's fields — debtor, scheme, sequence, last collection. */
    @Test
    fun mandateCarriesWhatTheCoreStores() {
        val m = VaultSnapshotMapper.map(
            groups = emptyList(),
            accounts = emptyList(),
            bookings = emptyList(),
            bookingsTotal = 0,
            categories = emptyList(),
            tags = emptyList(),
            rules = emptyList(),
            holdingsByAccount = emptyMap(),
            assets = emptyList(),
            mandates = listOf(coreMandate()),
        ).mandates.single()

        assertEquals("7", m.id)
        assertEquals("3", m.accountId)
        assertEquals("Vattenfall Europe Sales", m.debtorName)
        assertEquals("DE12345678901234567890", m.debtorIban)
        assertEquals("VAT-2024-0042", m.reference)
        assertEquals(LocalDate.of(2024, 3, 1), m.signedDate)
        assertEquals(MandateScheme.Core, m.scheme)
        assertFalse(m.oneOff)
        assertEquals(8_900L, m.defaultAmountCents)
        assertTrue(m.active)
        assertEquals(LocalDate.of(2026, 10, 5), m.lastCollected)
        assertEquals("RCUR", m.nextSequence)
    }

    /** A mandate without a collection keeps `null`, not a made-up date; the scheme survives. */
    @Test
    fun mandateWithoutCollectionKeepsNoDate() {
        val m = VaultSnapshotMapper.map(
            groups = emptyList(),
            accounts = emptyList(),
            bookings = emptyList(),
            bookingsTotal = 0,
            categories = emptyList(),
            tags = emptyList(),
            rules = emptyList(),
            holdingsByAccount = emptyMap(),
            assets = emptyList(),
            mandates = listOf(coreMandate(lastCollected = null, scheme = CoreMandateScheme.B2B, oneOff = true, nextSequence = "OOFF")),
        ).mandates.single()

        assertNull(m.lastCollected)
        assertEquals(MandateScheme.B2b, m.scheme)
        assertTrue(m.oneOff)
        assertEquals("OOFF", m.nextSequence)
    }

    /** 3.2b: a standing order carries the core's rhythm and both dates, no stored next date. */
    @Test
    fun standingOrderCarriesRhythmAndDates() {
        val o = VaultSnapshotMapper.map(
            groups = emptyList(),
            accounts = emptyList(),
            bookings = emptyList(),
            bookingsTotal = 0,
            categories = emptyList(),
            tags = emptyList(),
            rules = emptyList(),
            holdingsByAccount = emptyMap(),
            assets = emptyList(),
            standingOrders = listOf(coreStandingOrder()),
        ).standingOrders.single()

        assertEquals("11", o.id)
        assertEquals("4", o.accountId)
        assertEquals("Hausverwaltung Berlin", o.recipient)
        assertEquals("DE44500105175407324931", o.iban)
        assertEquals(-98_000L, o.amountCents)
        assertEquals("Miete", o.purpose)
        assertEquals("M", o.unit)
        assertEquals(3, o.every)
        assertEquals(1, o.execDay)
        assertEquals(LocalDate.of(2024, 1, 1), o.firstDate)
        assertNull(o.lastDate)
        assertEquals("vierteljährlich", o.rhythm)
    }

    /** 3.2b: the executions are the ones the core reported, not dates the app computed. */
    @Test
    fun standingOrderRunComesFromTheCore() {
        val order = coreStandingOrder()
        val mapped = VaultSnapshotMapper.map(
            groups = emptyList(),
            accounts = emptyList(),
            bookings = emptyList(),
            bookingsTotal = 0,
            categories = emptyList(),
            tags = emptyList(),
            rules = emptyList(),
            holdingsByAccount = emptyMap(),
            assets = emptyList(),
            standingOrders = listOf(order),
            planned = listOf(
                coreStandingRun(order.id, "2026-12-01"),
                coreStandingRun(order.id, "2026-11-01"),
            ),
        )
        assertEquals(
            listOf(LocalDate.of(2026, 11, 1), LocalDate.of(2026, 12, 1)),
            mapped.standingOrderRuns.map { it.date },
        )
        assertEquals(order.id.toString(), mapped.standingOrderRuns.first().orderId)
    }

    /** An order the core reports no execution for gets no invented date — it has no runs at all. */
    @Test
    fun standingOrderWithoutRunHasNoRuns() {
        val mapped = VaultSnapshotMapper.map(
            groups = emptyList(),
            accounts = emptyList(),
            bookings = emptyList(),
            bookingsTotal = 0,
            categories = emptyList(),
            tags = emptyList(),
            rules = emptyList(),
            holdingsByAccount = emptyMap(),
            assets = emptyList(),
            standingOrders = listOf(coreStandingOrder()),
        )
        assertTrue(mapped.standingOrderRuns.isEmpty())
    }

    private fun coreStandingOrder() = CoreStandingOrder(
        id = 11,
        accountId = 4,
        accountName = "Girokonto",
        orderId = "",
        recipientName = "Hausverwaltung Berlin",
        recipientIban = "DE44500105175407324931",
        amountCents = -98_000,
        purpose = "Miete",
        firstDate = "2024-01-01",
        lastDate = null,
        timeUnit = "M",
        interval = 3u,
        execDay = 1u,
        canChange = true,
        canDelete = true,
    )

    private fun coreStandingRun(orderId: Long, date: String) = CorePlannedPayment(
        id = "standing-$orderId-$date",
        kind = CorePlannedKind.STANDING_ORDER,
        accountId = 1L,
        accountName = "Girokonto",
        date = date,
        counterparty = "Hausverwaltung",
        counterpartyIban = "DE44500105175407324931",
        amountCents = -98_000L,
        purpose = "Miete",
        rhythmUnit = "M",
        rhythmInterval = 1u,
    )

    private fun coreMandate(
        lastCollected: String? = "2026-10-05",
        scheme: CoreMandateScheme = CoreMandateScheme.CORE,
        oneOff: Boolean = false,
        nextSequence: String = "RCUR",
    ) = CoreMandate(
        id = 7,
        accountId = 3,
        debtorName = "Vattenfall Europe Sales",
        debtorIban = "DE12345678901234567890",
        debtorBic = "",
        reference = "VAT-2024-0042",
        signedDate = "2024-03-01",
        scheme = scheme,
        oneOff = oneOff,
        defaultAmountCents = 8_900,
        defaultPurpose = "Abschlag Strom",
        note = "",
        active = true,
        lastCollected = lastCollected,
        nextSequence = nextSequence,
    )

    private fun read(key: ByteArray): VaultSnapshot {
        val vault = open(key)
        return try {
            vault.snapshot()
        } finally {
            vault.close()
        }
    }

    private fun coreRule(
        categoryId: Long = 12L,
        field: CoreRuleField = CoreRuleField.COUNTERPARTY_IBAN,
        matchKind: CoreMatchKind = CoreMatchKind.KEYWORD,
    ) = CoreRule(
        id = 4L,
        name = "Lebensmittel",
        categoryId = categoryId,
        field = field,
        matchKind = matchKind,
        pattern = "REWE|EDEKA",
        caseSensitive = false,
        minAmountCents = 500L,
        maxAmountCents = null,
        accountIds = listOf(1L),
        priority = 2,
        enabled = true,
        matchCount = 17u,
        tagIds = listOf(3L, 9L),
    )

    @Test
    fun ruleKeepsFieldKindPatternCategoryTagsAndRange() {
        val rule = VaultSnapshotMapper.rule(coreRule())

        assertEquals("4", rule.id)
        assertEquals("counterparty IBAN is the app's Iban field", RuleField.Iban, rule.field)
        assertEquals(MatchKind.Keyword, rule.matchKind)
        assertEquals("REWE|EDEKA", rule.pattern)
        assertEquals("12", rule.categoryId)
        assertEquals(setOf("3", "9"), rule.tagIds)
        assertEquals(500L, rule.minCents)
        assertNull("no upper bound in the core, none in the app", rule.maxCents)
        assertTrue(rule.enabled)
    }

    @Test
    fun zeroCategoryMeansNoCategory() {
        assertNull(VaultSnapshotMapper.rule(coreRule(categoryId = 0L)).categoryId)
    }

    @Test
    fun bookingTextHasItsOwnField() {
        val rule = VaultSnapshotMapper.rule(coreRule(field = CoreRuleField.BOOKING_TEXT))
        assertEquals(RuleField.BookingText, rule.field)
    }

    @Test
    fun ruleKeepsNamePriorityAndMatchCount() {
        val rule = VaultSnapshotMapper.rule(coreRule())

        assertEquals("Lebensmittel", rule.name)
        assertEquals("the core evaluates lower numbers first", 2, rule.priority)
        assertEquals(17, rule.matchCount)
    }

    @Test
    fun theWayBackKeepsEveryField() {
        val row = coreRule()
        val back = VaultSnapshotMapper.coreRule(VaultSnapshotMapper.rule(row))

        assertEquals("an edit must not drop a field on the way to the vault", row, back)
    }

    @Test
    fun aNewRuleHasCoreIdZero() {
        val rule = VaultSnapshotMapper.rule(coreRule()).copy(id = "0")
        assertEquals(0L, VaultSnapshotMapper.coreRule(rule).id)
    }

    @Test
    fun aDemoIdCannotBeWrittenIntoAVault() {
        val rule = VaultSnapshotMapper.rule(coreRule()).copy(id = "r_42")
        val thrown = runCatching { VaultSnapshotMapper.coreRule(rule) }.exceptionOrNull()

        assertTrue(
            "a demo id has to fail loudly instead of becoming a second rule: $thrown",
            thrown is IllegalArgumentException,
        )
    }

    private fun appMandate(id: String = "7", scheme: MandateScheme = MandateScheme.Core) = DirectDebitMandate(
        id = id,
        accountId = "3",
        debtorName = "Testschuldner",
        debtorIban = "DE02 1203 0000 0000 2020 51",
        reference = "REF-$id",
        signedDate = LocalDate.of(2024, 3, 1),
        scheme = scheme,
        oneOff = false,
        defaultAmountCents = 0,
        defaultPurpose = "",
        note = "",
        active = true,
        lastCollected = null,
        nextSequence = "RCUR",
    )

    /** The core collects a mandate only from its own account, and only when it is still collectable. */
    @Test
    fun mandateIsCollectableOnlyFromItsOwnAccount() {
        val m = appMandate()
        assertTrue(m.collectableFrom("3"))
        assertFalse("another account must not collect it", m.collectableFrom("4"))
        assertFalse("no account chosen", m.collectableFrom(null))
        assertFalse("inactive", m.copy(active = false).collectableFrom("3"))
        assertFalse("used one-off", m.copy(oneOff = true, lastCollected = LocalDate.of(2026, 1, 5)).collectableFrom("3"))
        assertTrue("unused one-off stays selectable", m.copy(oneOff = true).collectableFrom("3"))
    }

    /** CORE and B2B never share a payment block; every transaction names the debtor's account. */
    @Test
    fun pain008CarriesSchemeAndDebtorAccount() {
        val xml = buildPain008(
            "Verein", "DE89 3704 0044 0532 0130 00", "DE98ZZZ09999999999",
            listOf(
                Triple(appMandate(), 1_000L, SequenceType.RCUR),
                Triple(appMandate(id = "8", scheme = MandateScheme.B2b), 2_000L, SequenceType.RCUR),
            ),
            LocalDate.of(2026, 12, 1),
        )
        assertTrue(xml.contains("<LclInstrm><Cd>CORE</Cd></LclInstrm><SeqTp>RCUR</SeqTp>"))
        assertTrue(xml.contains("<LclInstrm><Cd>B2B</Cd></LclInstrm><SeqTp>RCUR</SeqTp>"))
        assertEquals("one payment block per scheme and sequence", 2, Regex("<PmtInf>").findAll(xml).count())
        assertTrue(
            "debtor IBAN without whitespace",
            xml.contains("<DbtrAcct><Id><IBAN>DE02120300000000202051</IBAN></Id></DbtrAcct>"),
        )
    }

    /**
     * #1429 (3.2b): a manual loan is an account plus a Stand. The mapper copies the core's status —
     * the counts arrive as `u32` there — so nothing about the debt is recomputed on this side.
     */
    @Test
    fun manualLoanCarriesTheCoreStandAndStatus() {
        val row = CoreManualLoan(
            accountId = 9L,
            setup = CoreLoanSetup(
                name = "Autokredit",
                originalCents = 1_800_000L,
                anchorDate = "2025-03-31",
                anchorBalanceCents = 1_500_000L,
                interestRatePpm = 49_900L,
                matchExpr = "Empfänger = Autobank",
            ),
            status = CoreLoanStatus(
                remainingCents = 1_120_000L,
                asOfDate = "2026-11-01",
                paymentCount = 10u,
                paidCents = 380_000L,
                principalCents = 350_000L,
                interestCents = 30_000L,
                beforeAnchorCount = 2u,
                lastPaymentCents = 38_000L,
                lastPaymentDate = "2026-11-01",
                monthsLeft = 29u,
            ),
        )

        val loan = VaultSnapshotMapper.map(
            groups = emptyList(),
            accounts = emptyList(),
            bookings = emptyList(),
            bookingsTotal = 0,
            categories = emptyList(),
            tags = emptyList(),
            rules = emptyList(),
            holdingsByAccount = emptyMap(),
            assets = emptyList(),
            loans = listOf(row),
        ).loans.single()

        assertEquals("9", loan.accountId)
        assertEquals("Autokredit", loan.name)
        assertEquals(1_800_000L, loan.originalCents)
        assertEquals(LocalDate.of(2025, 3, 31), loan.anchorDate)
        assertEquals(1_500_000L, loan.anchorBalanceCents)
        assertEquals(49_900L, loan.interestRatePpm)
        assertEquals("Empfänger = Autobank", loan.matchExpr)
        assertEquals(1_120_000L, loan.remainingCents)
        assertEquals(LocalDate.of(2026, 11, 1), loan.asOfDate)
        assertEquals("u32 becomes Int", 10, loan.paymentCount)
        assertEquals(380_000L, loan.paidCents)
        assertEquals(350_000L, loan.principalCents)
        assertEquals(30_000L, loan.interestCents)
        assertEquals(2, loan.beforeAnchorCount)
        assertEquals(38_000L, loan.lastPaymentCents)
        assertEquals(LocalDate.of(2026, 11, 1), loan.lastPaymentDate)
        assertEquals(29, loan.monthsLeft)
        assertEquals(
            "progress is one minus the repaid share of the original amount",
            1.0 - 1_120_000.0 / 1_800_000.0,
            loan.repaid!!,
            1e-9,
        )
    }

    /** Without an original amount there is no honest progress — the card must not invent one. */
    @Test
    fun loanWithoutOriginalAmountHasNoProgress() {
        val loan = ManualLoan(
            accountId = "9",
            name = "Autokredit",
            originalCents = null,
            anchorDate = LocalDate.of(2025, 3, 31),
            anchorBalanceCents = 1_500_000L,
            interestRatePpm = null,
            matchExpr = "",
            remainingCents = 1_500_000L,
            asOfDate = null,
            paymentCount = 0,
            paidCents = 0,
            principalCents = 0,
            interestCents = 0,
            beforeAnchorCount = 0,
            lastPaymentCents = null,
            lastPaymentDate = null,
            monthsLeft = null,
        )

        assertNull("no original amount, no progress", loan.repaid)
    }
}
