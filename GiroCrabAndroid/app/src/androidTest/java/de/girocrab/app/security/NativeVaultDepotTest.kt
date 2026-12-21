package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.DepotCoverage
import de.girocrab.app.model.DepotHolding
import de.girocrab.app.model.DepotValuePoint
import de.girocrab.app.model.InvestmentDashboard
import de.girocrab.app.model.SecurityTransaction
import de.girocrab.app.model.ValuePosition
import java.io.File
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * 4.7a gegen den echten Kern: Depot lesen über die Reflection-Brücke (`listHoldings`,
 * `listSecurityTransactions`, `depotValueHistory`, `depotValueHistoryAggregate`,
 * `depotValuePositions`, `positionValueHistory`, `depotHistoryCoverage`, `depotSavingsPlans`).
 * Die Werte müssen nach Schließen und Neuöffnen gleich bleiben; `days = 0` und die leere
 * Konto-Liste werden als Sonderfälle mitgeprüft.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultDepotTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-depot-read")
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

    private class Read(
        val holdings: List<DepotHolding>,
        val transactions: List<SecurityTransaction>,
        val history: List<DepotValuePoint>,
        val positions: List<ValuePosition>,
        val coverage: List<DepotCoverage>,
        val plans: InvestmentDashboard,
    )

    @Test
    fun depotReadsSurviveCloseAndReopen() {
        val path = File(dir, "depot.sqlcipher").path
        val key = randomKey()
        var depotId = 0L
        var before: Read? = null
        var oldestForOneDay: List<DepotValuePoint> = emptyList()
        var allDepotsHistory: List<DepotValuePoint> = emptyList()

        val vault = handle(opener.open(path, key), "opener returned no handle (core not linked?)")
        try {
            vault.seedDemoData()
            val snap = vault.snapshot()
            val depotIds = snap.accounts
                .filter { it.kind == AccountKind.Depot }
                .mapNotNull { it.id.toLongOrNull() }
            assertTrue("die Demodaten enthalten Wertpapierdepots", depotIds.isNotEmpty())

            depotId = depotIds.firstOrNull { vault.listHoldings(it).isNotEmpty() }
                ?: throw AssertionError("kein Demo-Depot mit Beständen")

            val holdings = vault.listHoldings(depotId)
            assertTrue("Bestände kommen aus dem Kern", holdings.isNotEmpty())
            assertTrue("jede Position hat eine Kennung", holdings.all { it.key.isNotBlank() })
            assertTrue("Mengen sind positiv", holdings.all { it.quantity > 0.0 })
            assertTrue("Werte sind positiv", holdings.any { it.valueCents > 0L })

            val transactions = vault.listSecurityTransactions(depotId)
            assertTrue("Aktivitäten kommen aus dem Kern", transactions.isNotEmpty())
            assertTrue("Aktivitäten gehören zum Depot", transactions.all { it.accountId == depotId })
            assertTrue(
                "Aktivitäten sind neueste zuerst",
                transactions.zipWithNext().all { it.first.bookingDate >= it.second.bookingDate },
            )

            val history = vault.depotValueHistory(listOf(depotId), 3650)
            assertTrue("Wertverlauf kommt aus dem Kern", history.isNotEmpty())
            assertTrue("jeder Punkt hat ein Datum", history.all { it.date.length == 10 })
            assertTrue("jeder Punkt ist bekannt oder 0/N", history.all { it.totalDepots >= it.coveredDepots })

            val positions = vault.depotValuePositions(depotId)
            assertTrue("Positionsverlauf kommt aus dem Kern", positions.isNotEmpty())
            val position = positions.first()
            val positionHistory = vault.positionValueHistory(depotId, position.position)
            assertTrue("die Position hat Tageswerte", positionHistory.isNotEmpty())
            assertTrue("Tageswerte gehören zu derselben Achse", positionHistory.all { it.coveredDepots > 0 })

            val coverage = vault.depotHistoryCoverage(listOf(depotId))
            assertEquals("die Datenlage nennt genau das gefragte Depot", 1, coverage.size)
            assertEquals(depotId, coverage.single().accountId)
            assertTrue("die Datenlage hat einen Namen", coverage.single().name.isNotBlank())

            val plans = vault.depotSavingsPlans(depotId, 12, 0)
            assertEquals("Sparpläne über 12 Monate", 12, plans.months.size)
            assertTrue("die Sparrate ist nicht negativ", plans.totalMonthlyCents >= 0L)

            before = Read(holdings, transactions, history, positions, coverage, plans)
            oldestForOneDay = vault.depotValueHistory(listOf(depotId), 0)
            allDepotsHistory = vault.depotValueHistory(emptyList(), 3650)
        } finally {
            vault.close()
        }

        val reopened = handle(opener.open(path, key), "reopening returned no handle")
        try {
            val after = Read(
                holdings = reopened.listHoldings(depotId),
                transactions = reopened.listSecurityTransactions(depotId),
                history = reopened.depotValueHistory(listOf(depotId), 3650),
                positions = reopened.depotValuePositions(depotId),
                coverage = reopened.depotHistoryCoverage(listOf(depotId)),
                plans = reopened.depotSavingsPlans(depotId, 12, 0),
            )
            val expected = before ?: throw AssertionError("der erste Lauf hat nichts gelesen")
            assertEquals("Bestände bleiben", expected.holdings, after.holdings)
            assertEquals("Aktivitäten bleiben", expected.transactions, after.transactions)
            assertEquals("Wertverlauf bleibt", expected.history, after.history)
            assertEquals("Positionsverlauf bleibt", expected.positions, after.positions)
            assertEquals("Datenlage bleibt", expected.coverage, after.coverage)
            assertEquals("Sparpläne bleiben", expected.plans, after.plans)
        } finally {
            reopened.close()
        }

        assertEquals("days = 0 liefert höchstens den heutigen Tag", true, oldestForOneDay.size <= 1)
        assertTrue("die leere Konto-Liste ist die Gesamtsumme aller Depots", allDepotsHistory.isNotEmpty())
        assertTrue("die Gesamtsumme enthält keine 0/N-Lücke", allDepotsHistory.all { it.coveredDepots > 0 })
    }

    @Test
    fun aggregateDropsGapDaysAndUnknownDepotIsEmpty() {
        val path = File(dir, "depot-aggregate.sqlcipher").path
        val key = randomKey()
        val vault = handle(opener.open(path, key), "opener returned no handle")
        try {
            vault.seedDemoData()
            val snap = vault.snapshot()
            val depotIds = snap.accounts
                .filter { it.kind == AccountKind.Depot }
                .mapNotNull { it.id.toLongOrNull() }
            val depotId = depotIds.firstOrNull { vault.listHoldings(it).isNotEmpty() }
                ?: throw AssertionError("kein Demo-Depot mit Beständen")

            val normal = vault.depotValueHistory(listOf(depotId), 3650)
            val aggregate = vault.depotValueHistoryAggregate(listOf(depotId), 3650)
            assertTrue("das Aggregat kommt aus dem Kern", aggregate.isNotEmpty())
            assertTrue("Aggregat lässt keine 0/N-Tage stehen", aggregate.all { it.coveredDepots > 0 })
            assertTrue("normale Abfrage kann Lücken enthalten oder gleich sein", normal.size >= aggregate.size)

            assertTrue(
                "ein unbekanntes Konto liefert leere Listen",
                vault.listHoldings(999_999L).isEmpty() &&
                    vault.listSecurityTransactions(999_999L).isEmpty(),
            )
            val emptyDepotCoverage = vault.depotHistoryCoverage(listOf(999_999L))
            assertFalse("die Datenlage zu einem unbekannten Id ist leer", emptyDepotCoverage.isNotEmpty())
            assertNotNull("die Demo hat Depots mit Datenlage", vault.depotHistoryCoverage(emptyList()).firstOrNull())
        } finally {
            vault.close()
        }
    }

    private fun handle(vault: OwnVault?, message: String): OwnVault =
        vault ?: throw AssertionError(message)

    private fun randomKey(): ByteArray = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES).also {
        SecureRandom().nextBytes(it)
    }
}
