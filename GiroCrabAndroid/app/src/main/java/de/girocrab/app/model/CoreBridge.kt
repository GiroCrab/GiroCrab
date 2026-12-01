package de.girocrab.app.model

import de.girocrab.app.security.NativeVaultOpener
import de.girocrab.app.security.OwnVault
import java.time.LocalDate
import uniffi.girocrab_core.MatchKind as CoreMatchKind
import uniffi.girocrab_core.Rule as CoreRule
import uniffi.girocrab_core.RuleField as CoreRuleField
import org.json.JSONObject
import kotlin.random.Random

/**
 * Bridge to `girocrab-core`. The UniFFI-generated Kotlin bindings (package `uniffi.girocrab_core`)
 * are mapped to the models here once they are built by scripts/build-rust-android.sh.
 * Until then (or if the native library is missing) the app falls back to a rich demo seed.
 */
interface CoreBridge {
    /** True when the native core is linked and can open a real vault. */
    val nativeAvailable: Boolean

    /**
     * Opens the user's own vault at [path] with the raw 32-byte master key (#1428, 2.3).
     * Returns null when the native core is not linked. Reading the data into a [VaultSnapshot]
     * is the mapper's job (#1429, 3.1) — this call only proves the vault opens.
     */
    fun openOwnVault(path: String, key: ByteArray): OwnVault?

    /** Demo data (always available). */
    fun demoSnapshot(): VaultSnapshot
}

class DefaultCoreBridge(
    private val opener: NativeVaultOpener = NativeVaultOpener(),
) : CoreBridge {
    override val nativeAvailable: Boolean get() = opener.available

    override fun openOwnVault(path: String, key: ByteArray): OwnVault? = opener.open(path, key)

    override fun demoSnapshot(): VaultSnapshot = DemoData.build()
}

/** Payment fields found by the core parser; `null` = not found. Mirrors `PaymentDetails` in girocrab-core. */
data class CorePaymentDetails(
    val name: String?,
    val iban: String?,
    val bic: String?,
    val amountCents: Long?,
    val purpose: String?,
)

/**
 * Payment parser of `girocrab-core` (`payment_input.rs`), shared with the other front ends.
 * Like [DefaultCoreBridge] it reaches the UniFFI bindings by reflection, so the app builds and runs without
 * the native library; every function then returns null and the caller falls back to its own parser.
 * UniFFI puts the top-level functions of the namespace `girocrab_core` into the file `girocrab_core.kt`
 * (JVM class `Girocrab_coreKt`) and names them in lowerCamelCase; record fields become getters.
 * Never log the text: it is clipboard or QR content.
 */
object CorePaymentParser {
    private val bindings: Class<*>? by lazy {
        runCatching { Class.forName("uniffi.girocrab_core.Girocrab_coreKt") }.getOrNull()
    }

    /** EPC QR (GiroCode) payload, or null when it is none or the core is unavailable. */
    fun parseEpcPayload(payload: String): CorePaymentDetails? = call("parseEpcPayload", payload)

    /** Free text (clipboard): IBAN with valid checksum, BIC, amount, name and purpose. */
    fun parsePaymentText(text: String): CorePaymentDetails? = call("parsePaymentText", text)

    private fun call(function: String, input: String): CorePaymentDetails? = runCatching {
        val cls = bindings ?: return@runCatching null
        val record = cls.getMethod(function, String::class.java).invoke(null, input) ?: return@runCatching null
        fun field(getter: String): Any? = record.javaClass.getMethod(getter).invoke(record)
        CorePaymentDetails(
            name = field("getName") as String?,
            iban = field("getIban") as String?,
            bic = field("getBic") as String?,
            amountCents = (field("getAmountCents") as Number?)?.toLong(),
            purpose = field("getPurpose") as String?,
        )
    }.getOrNull()
}

/** Realistic German demo data across 7 banks. Deterministic (seeded). */
object AnnouncementLoader {
    /** Parses `policy/announcements.json` (bundled as a Java resource). Signature verification is the caller's job. */
    fun load(today: LocalDate = LocalDate.now(), lang: String = "de", version: String = "0.8.5"): List<Announcement> = runCatching {
        val raw = AnnouncementLoader::class.java.classLoader?.getResourceAsStream("announcements.json")
            ?.bufferedReader()?.use { it.readText() } ?: return emptyList()
        val arr = JSONObject(raw).getJSONArray("announcements")
        fun JSONObject.text(k: String): String = optJSONObject(k)?.let { it.optString(lang).ifBlank { it.optString("en") } } ?: optString(k)
        (0 until arr.length()).map { arr.getJSONObject(it) }.mapNotNull { o ->
            val until = o.optString("until").takeIf { it.isNotBlank() }?.let { runCatching { LocalDate.parse(it) }.getOrNull() }
            if (until != null && until.isBefore(today)) return@mapNotNull null
            Announcement(o.getString("id"), o.text("title"), o.text("body").ifBlank { o.text("summary") }, today, o.optString("link").takeIf { it.isNotBlank() })
        }
    }.getOrDefault(emptyList())
}

object DemoData {
    private fun cat(id: String, name: String, color: Long, icon: String, budget: Long? = null, parent: String? = null) =
        Category(id, name, parent, color, icon, budget)

    val categories = listOf(
        cat("1", "Einkommen", 0xFF2E7D32, "payments"),
        cat("2", "Wohnen & Miete", 0xFF6D4C41, "home", 95_000),
        cat("3", "Lebensmittel", 0xFF43A047, "shopping_cart", 40_000),
        cat("4", "Restaurants & Café", 0xFFEF6C00, "restaurant", 15_000),
        cat("5", "Mobilität", 0xFF1E88E5, "directions_car", 20_000),
        cat("6", "Versicherungen", 0xFF5E35B1, "shield"),
        cat("7", "Abos & Medien", 0xFFD81B60, "subscriptions", 5_000),
        cat("8", "Shopping", 0xFF8E24AA, "shopping_bag", 15_000),
        cat("9", "Strom & Internet", 0xFFFDD835, "bolt"),
        cat("10", "Reisen", 0xFF00ACC1, "flight"),
        cat("11", "Sparen & Anlage", 0xFF00897B, "savings"),
        cat("12", "Gesundheit", 0xFFE53935, "favorite"),
    )

    val tags = listOf(
        Tag("1", "Steuerlich relevant", 0xFF455A64),
        Tag("2", "Urlaub 2026", 0xFF00ACC1),
        Tag("3", "Fixkosten", 0xFF6D4C41),
        Tag("4", "Erstattung offen", 0xFFEF6C00),
    )

    // The seed uses the same numeric ids a real vault has (the core's ids are i64), so a rule —
    // which is a core record — can point at a category or a tag (#1880, Teil 3).
    private fun rule(
        id: Long, name: String, pattern: String, categoryId: Long,
        field: CoreRuleField = CoreRuleField.COUNTERPARTY, tagIds: List<Long> = emptyList(),
    ) = CoreRule(
        id = id, name = name, categoryId = categoryId, field = field,
        matchKind = CoreMatchKind.KEYWORD, pattern = pattern, caseSensitive = false,
        minAmountCents = null, maxAmountCents = null, accountIds = emptyList(),
        priority = (id * 10).toInt(), enabled = true, matchCount = 0u, tagIds = tagIds,
    )

    val rules = listOf(
        rule(1, "REWE", "REWE", 3),
        rule(2, "EDEKA", "EDEKA", 3),
        rule(3, "LIDL", "LIDL", 3),
        rule(4, "Deutsche Bahn", "Deutsche Bahn", 5, tagIds = listOf(2)),
        rule(5, "Netflix", "Netflix", 7, tagIds = listOf(3)),
        rule(6, "Spotify", "Spotify", 7, tagIds = listOf(3)),
        rule(7, "Gehalt", "Gehalt", 1, field = CoreRuleField.PURPOSE),
        rule(8, "Vattenfall", "Vattenfall", 9, tagIds = listOf(3)),
        rule(9, "Amazon", "Amazon", 8),
        rule(10, "Allianz", "Allianz", 6, tagIds = listOf(3)),
    )

    fun build(today: LocalDate = LocalDate.now()): VaultSnapshot {
        val rnd = Random(42)
        val groups = listOf(
            AccountGroup("g_spk", "Sparkasse", ConnectorKind.FinTS, 0xFFE53935),
            AccountGroup("g_ing", "ING", ConnectorKind.FinTS, 0xFFFF6200),
            AccountGroup("g_dkb", "DKB", ConnectorKind.EnableBanking, 0xFF1E88E5),
            AccountGroup("g_cbk", "Commerzbank", ConnectorKind.FinTS, 0xFFFBC02D),
            AccountGroup("g_cdi", "comdirect", ConnectorKind.Comdirect, 0xFFF9A825),
            AccountGroup("g_tr", "Trade Republic", ConnectorKind.TradeRepublic, 0xFF212121),
            AccountGroup("g_pp", "PayPal", ConnectorKind.PayPal, 0xFF003087),
        )
        val accounts = listOf(
            Account("a_spk", "g_spk", "Sparkasse", "Girokonto", "DE89370400440532013000", AccountKind.Giro, 284_512, holder = "Max Mustermann"),
            Account("a_ing", "g_ing", "ING", "Extra-Konto", "DE02500105170137075030", AccountKind.Savings, 1_250_000),
            Account("a_dkb", "g_dkb", "DKB", "Visa Kreditkarte", "DE12120300001234567890", AccountKind.CreditCard, -64_230),
            Account("a_cbk", "g_cbk", "Commerzbank", "Girokonto", "DE75512108001245126199", AccountKind.Giro, 91_877),
            Account("a_cdi", "g_cdi", "comdirect", "Verrechnungskonto", "DE68210501700012345678", AccountKind.Giro, 342_050),
            Account("a_tr", "g_tr", "Trade Republic", "Depot", null, AccountKind.Depot, 0),
            Account("a_kredit", "g_dkb", "DKB", "Autokredit", null, AccountKind.Loan, -1_120_000),
            Account("a_pp", "g_pp", "PayPal", "PayPal-Konto", null, AccountKind.Wallet, 12_340),
        )

        val bookings = mutableListOf<Booking>()
        var n = 0
        fun add(acc: String, date: LocalDate, cents: Long, who: String, purpose: String, cat: String? = null, tags: Set<String> = emptySet()) {
            val i = n++
            bookings += Booking(
                "b$i", acc, date, amountCents = cents, counterparty = who, purpose = purpose, categoryId = cat, tagIds = tags,
                checked = !(date.isAfter(today.minusDays(20)) && i % 3 == 0),
                documentCount = if (cat == "6" || cat == "8" || cat == "10") 1 else 0,
            )
        }

        for (m in 0 until 12) {
            val first = today.minusMonths(m.toLong()).withDayOfMonth(1)
            fun d(day: Int) = first.plusDays((day - 1).toLong().coerceAtMost(first.lengthOfMonth() - 1L)).let { if (it.isAfter(today)) today else it }
            add("a_spk", d(1), 385_000, "Muster GmbH", "Gehalt ${first.month.value}/${first.year}", "1")
            add("a_spk", d(2), -98_000, "Hausverwaltung Berlin", "Miete ${first.month.value}/${first.year}", "2", setOf("3"))
            add("a_spk", d(5), -7_890, "Vattenfall Strom", "Abschlag Kundennr. 40012345", "9", setOf("3"))
            add("a_cbk", d(6), -3_999, "Telekom Deutschland", "Internet & Mobilfunk", "9", setOf("3"))
            add("a_dkb", d(7), -1_299, "Netflix", "Abo", "7", setOf("3"))
            add("a_dkb", d(8), -999, "Spotify", "Premium", "7", setOf("3"))
            add("a_cbk", d(10), -12_450, "Allianz Versicherung", "Haftpflicht/Hausrat", "6", setOf("3"))
            add("a_cdi", d(15), -50_000, "Trade Republic", "Sparplan Überweisung", "11")
            add("a_ing", d(16), 30_000, "Eigenübertrag", "Sparrate", "11")
            repeat(7 + rnd.nextInt(4)) {
                val store = listOf("REWE Markt", "EDEKA Center", "LIDL Dienstleistung", "dm-drogerie markt", "Bäckerei Schmidt").random(rnd)
                add(listOf("a_spk", "a_dkb").random(rnd), d(1 + rnd.nextInt(27)), -(1_200L + rnd.nextInt(7_500)), store, "Kartenzahlung $store", "3")
            }
            repeat(3 + rnd.nextInt(3)) {
                val p = listOf("Restaurant Zur Linde", "Café Einstein", "Burgerei", "Vapiano").random(rnd)
                add("a_dkb", d(1 + rnd.nextInt(27)), -(1_800L + rnd.nextInt(5_500)), p, "Kartenzahlung $p", "4")
            }
            repeat(1 + rnd.nextInt(3)) {
                add("a_pp", d(1 + rnd.nextInt(27)), -(1_990L + rnd.nextInt(12_000)), "Amazon EU S.a.r.l.", "Bestellung 302-${rnd.nextInt(1_000_000)}", "8")
            }
            add("a_cbk", d(12), -(3_200L + rnd.nextInt(6_000)), "Deutsche Bahn", "Fahrkarte", "5")
            add("a_spk", d(20), -(5_000L + rnd.nextInt(5_500)), "Shell Tankstelle", "Kartenzahlung Kraftstoff", "5")
            if (m % 4 == 2) add("a_dkb", d(18), -(18_000L + rnd.nextInt(30_000)), "Booking.com", "Hotel Reservierung", "10", setOf("2"))
            if (m % 5 == 1) add("a_pp", d(22), 4_500, "Kleinanzeigen Käufer", "Verkauf Fahrrad", null, setOf("4"))
            if (m % 3 == 0) add("a_cbk", d(25), -2_850, "Apotheke am Markt", "Rezeptzuzahlung", "12", setOf("1"))
        }
        val sorted = bookings.sortedByDescending { it.bookingDate }

        val holdings = listOf(
            Holding("h1", "a_tr", "iShares Core MSCI World", "IE00B4L5Y983", 42.35, 9_812, 360_000, nativePurchasePriceCents = 8_501),
            Holding("h2", "a_tr", "Vanguard FTSE All-World", "IE00BK5BQT80", 28.10, 12_054, 300_000, nativePurchasePriceCents = 10_676),
            Holding("h3", "a_tr", "Xtrackers MSCI Emerging Markets", "IE00BTJRMP35", 55.0, 5_430, 270_000, nativePurchasePriceCents = 4_909),
            Holding("h4", "a_tr", "Apple Inc.", "US0378331005", 12.0, 23_150, 24_000, wkn = "865985", currency = "USD", nativePurchasePriceCents = 2_174, fxRateToEur = 0.92),
            Holding("h5", "a_tr", "iShares MSCI World (USD)", "IE00B0M62Q58", 20.0, 11_240, 19_500, currency = "USD", nativePurchasePriceCents = 1_060, fxRateToEur = 0.92),
        )
        // A real vault gets the runs and the next dates from the core; demo data has no core.
        val demoRuns = listOf(
            StandingOrderRun("so1", today.plusMonths(1).withDayOfMonth(1)),
            StandingOrderRun("so2", today.plusMonths(1).withDayOfMonth(15)),
            StandingOrderRun("so3", today.plusMonths(3).withDayOfMonth(1)),
        )
        return VaultSnapshot(
            groups = groups,
            accounts = accounts.map { if (it.kind == AccountKind.Depot) it.copy(balanceCents = holdings.sumOf { h -> h.valueCents }) else it },
            bookings = sorted,
            categories = categories,
            tags = tags,
            rules = rules,
            // Demo runs: a real vault gets these from the core; demo data has no core behind it.
            standingOrderRuns = demoRuns,
            // Same rule as the mapper: the earliest run of an order is its next execution, so the card
            // in demo mode shows the date the planned tab lists (no core to compute it here).
            standingOrders = listOf(
                StandingOrder("so1", "a_spk", "Hausverwaltung Berlin", "DE44500105175407324931", -98_000, "Miete", "M", 1, 1, today.minusYears(2).withDayOfMonth(1), null, nextDate = demoRuns.nextRun("so1")),
                StandingOrder("so2", "a_cdi", "Trade Republic", "DE86100123456789012345", -50_000, "Sparplan", "M", 1, 15, today.minusYears(1).withDayOfMonth(15), null, nextDate = demoRuns.nextRun("so2")),
                StandingOrder("so3", "a_cbk", "Allianz Versicherung", "DE23100400000123456789", -12_450, "Versicherung", "M", 3, 1, today.minusYears(3).withDayOfMonth(1), null, nextDate = demoRuns.nextRun("so3")),
            ),
            mandates = listOf(
                DirectDebitMandate("m1", "a_spk", "Vattenfall Europe Sales", "DE89370400440532013000", "VAT-2024-0042", today.minusYears(2), MandateScheme.Core, false, 8_900, "Abschlag Strom", "", true, today.withDayOfMonth(5), "RCUR"),
                DirectDebitMandate("m2", "a_cbk", "Telekom Deutschland GmbH", "DE02120300000000202051", "TEL-7781234", today.minusYears(3), MandateScheme.Core, false, 4_499, "MagentaZuhause", "", true, today.withDayOfMonth(6), "RCUR"),
                DirectDebitMandate("m3", "a_dkb", "Netflix International B.V.", "NL91ABNA0417164300", "NFX-5599", today.minusYears(1), MandateScheme.Cor1, true, 1_299, "Standard mit Werbung", "", true, today.withDayOfMonth(7), "OOFF"),
            ),
            holdings = holdings,
            // A loan is an account plus a Stand: the balance above is the debt, the record below the
            // core's own status for it — never a second figure for the same money.
            loans = listOf(
                ManualLoan(
                    accountId = "a_kredit",
                    name = "Autokredit",
                    originalCents = 1_800_000,
                    anchorDate = today.minusMonths(6).withDayOfMonth(1),
                    // Stand am Anker minus Tilgung ergibt den Rest: 1_332_000 - 212_000 = 1_120_000,
                    // und 231_000 gezahlt = 212_000 Tilgung + 19_000 Zins.
                    anchorBalanceCents = 1_332_000,
                    interestRatePpm = 39_000,
                    matchExpr = "",
                    remainingCents = 1_120_000,
                    asOfDate = today.withDayOfMonth(1),
                    paymentCount = 6,
                    paidCents = 231_000,
                    principalCents = 212_000,
                    interestCents = 19_000,
                    beforeAnchorCount = 0,
                    lastPaymentCents = 38_500,
                    lastPaymentDate = today.withDayOfMonth(1),
                    monthsLeft = 30,
                ),
            ),
            assets = listOf(
                TangibleAsset("ta1", "Fahrrad (E-Bike)", 180_000, today.minusYears(1), "Kaufbeleg im Ordner"),
                TangibleAsset("ta2", "Pkw", 1_450_000, today.minusYears(3)),
            ),
            announcements = AnnouncementLoader.load(today).ifEmpty {
                listOf(Announcement("n1", "Willkommen bei GiroCrab", "Du siehst Demodaten. Verbinde eine Bank oder öffne deinen Tresor, um echte Umsätze zu nutzen.", today))
            },
        )
    }

/** The earliest demo run of [id] — the same rule the mapper applies to the core's rows. */
private fun List<StandingOrderRun>.nextRun(id: String): LocalDate? =
    filter { it.orderId == id }.minOfOrNull { it.date }
}
