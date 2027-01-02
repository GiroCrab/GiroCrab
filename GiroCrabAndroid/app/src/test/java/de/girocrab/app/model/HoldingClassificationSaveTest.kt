package de.girocrab.app.model

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test

/** Nur geänderte Felder schreiben: ein unverändertes würde beim Abgleich die Wahl eines anderen Geräts ersetzen. */
@OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
class HoldingClassificationSaveTest {

    private val holding = Holding("h1", "4", "Beispiel-ETF", "DE0000000009", 1.0, 10_000, 9_000)

    private class ClassificationVault(
        var row: HoldingClassificationRow,
        var failInstrument: Boolean = false,
        var failRead: Boolean = false,
    ) : FakeDebitVault(current = VaultSnapshot()) {
        val writes = mutableListOf<String>()
        var whileSaving: () -> Unit = {}

        override fun classifiedAssets(accountId: Long): List<HoldingClassificationRow> {
            if (failRead) throw IllegalStateException("nicht lesbar")
            return listOf(row)
        }

        override fun setAssetClassOverride(securityKey: String, value: String?) {
            writes += "class=$value"
            whileSaving().also { whileSaving = {} }
            row = row.copy(assetClass = value ?: "EQUITY", assetClassSource = if (value != null) "USER" else "RULE")
        }

        override fun setInstrumentOverride(securityKey: String, value: String?) {
            if (failInstrument) throw IllegalStateException("Instrument abgelehnt")
            writes += "instrument=$value"
            row = row.copy(instrument = value ?: "ETF", instrumentSource = if (value != null) "USER" else "RULE")
        }
    }

    private fun row(assetSource: String = "RULE", instrumentSource: String = "RULE") = HoldingClassificationRow(
        holdingIsin = holding.isin,
        holdingWkn = "",
        holdingName = holding.name,
        securityKey = "isin:${holding.isin}",
        assetClass = "EQUITY",
        assetClassSource = assetSource,
        instrument = "ETF",
        instrumentSource = instrumentSource,
    )

    private fun open(vault: ClassificationVault): AppViewModel {
        val vm = AppViewModel(ioDispatcher = Dispatchers.Unconfined)
        vm.adoptOwnVault(VaultSnapshot(), vault)
        vm.openHoldingClassification(holding)
        settle(vm)
        assertNotNull("dialog is open", vm.state.value.classificationKey)
        return vm
    }

    private fun settle(vm: AppViewModel) = runBlocking { vm.lastWrite?.join() }

    @Before
    fun setUp() = Dispatchers.setMain(Dispatchers.Unconfined)

    @After
    fun tearDown() = Dispatchers.resetMain()

    @Test
    fun changingOnlyTheInstrumentLeavesTheAssetClassAlone() {
        val vault = ClassificationVault(row())
        val vm = open(vault)
        vm.saveHoldingClassification(assetClass = null, instrument = "FUND")
        settle(vm)
        assertEquals(listOf("instrument=FUND"), vault.writes)
        assertNull("saved dialog closes", vm.state.value.classificationHoldingId)
    }

    @Test
    fun changingOnlyTheAssetClassLeavesTheInstrumentAlone() {
        val vault = ClassificationVault(row(instrumentSource = "USER"))
        val vm = open(vault)
        vm.saveHoldingClassification(assetClass = "BOND", instrument = "ETF")
        settle(vm)
        assertEquals(listOf("class=BOND"), vault.writes)
    }

    @Test
    fun automaticRemovesAnOwnChoice() {
        val vault = ClassificationVault(row(assetSource = "USER", instrumentSource = "USER"))
        val vm = open(vault)
        vm.saveHoldingClassification(assetClass = null, instrument = "ETF")
        settle(vm)
        assertEquals(listOf("class=null"), vault.writes)
    }

    @Test
    fun savingWithoutAChangeWritesNothingAndCloses() {
        val vault = ClassificationVault(row(assetSource = "USER"))
        val vm = open(vault)
        vm.saveHoldingClassification(assetClass = "EQUITY", instrument = null)
        settle(vm)
        assertEquals(emptyList<String>(), vault.writes)
        assertNull(vm.state.value.classificationHoldingId)
    }

    @Test
    fun retryAfterAPartialSaveWritesOnlyWhatIsMissing() {
        val vault = ClassificationVault(row(), failInstrument = true)
        val vm = open(vault)
        vm.saveHoldingClassification(assetClass = "BOND", instrument = "FUND")
        settle(vm)
        // Der Dialog bleibt offen und kennt nach dem Nachladen die schon gespeicherte Anlageklasse.
        settle(vm)
        assertNotNull(vm.state.value.classificationError)
        assertEquals("BOND", vm.state.value.classificationAssetClassOverride)
        vault.failInstrument = false
        vm.saveHoldingClassification(assetClass = "BOND", instrument = "FUND")
        settle(vm)
        assertEquals(listOf("class=BOND", "instrument=FUND"), vault.writes)
    }

    /** Ohne Nachladen sind die Werte im Dialog veraltet: Was beim ersten Mal versucht wurde, wird wieder geschrieben. */
    @Test
    fun anotherChoiceAfterAPartialSaveIsWrittenEvenWithoutAReload() {
        val vault = ClassificationVault(row(), failInstrument = true)
        val vm = open(vault)
        vault.failRead = true
        vm.saveHoldingClassification(assetClass = "BOND", instrument = "FUND")
        settle(vm)
        settle(vm)
        vault.failInstrument = false
        vm.saveHoldingClassification(assetClass = null, instrument = null)
        settle(vm)
        assertEquals(listOf("class=BOND", "class=null", "instrument=null"), vault.writes)
        assertNull("saved dialog closes", vm.state.value.classificationHoldingId)
    }

    /** Zweimal schnell gespeichert: Das erste Ergebnis schließt den Dialog nicht über der neueren Auswahl. */
    @Test
    fun anEarlierSaveDoesNotCloseTheDialogOverALaterOne() {
        val vault = ClassificationVault(row())
        val vm = open(vault)
        vault.whileSaving = {
            vault.failInstrument = true
            vm.saveHoldingClassification(assetClass = "BOND", instrument = "FUND")
        }
        vm.saveHoldingClassification(assetClass = "BOND", instrument = null)
        settle(vm)
        settle(vm)
        assertNotNull("the later choice failed and stays in the dialog", vm.state.value.classificationHoldingId)
        assertNotNull(vm.state.value.classificationError)
        vault.failInstrument = false
        vm.saveHoldingClassification(assetClass = "BOND", instrument = "FUND")
        settle(vm)
        assertEquals("instrument=FUND", vault.writes.last())
        assertNull(vm.state.value.classificationHoldingId)
    }
}
