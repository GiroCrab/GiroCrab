package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.girocrab.app.model.AccountKind
import java.io.File
import java.security.SecureRandom
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The transfer path against the real core.
 *
 * `begin_transfer` is synchronous but `start`/`poll` on the returned session are `suspend` in the
 * UniFFI bindings, which the reflection layer cannot drive (a suspend function is a Java method with
 * a `Continuation`). This test is the proof that the typed adapter works: it runs a demo transfer
 * through the core's own state machine — login challenge, transfer challenge, `Finished` — and then
 * reads the booking back from the vault instead of trusting the step.
 *
 * The demo bank needs no network; it is the same connector the core's `demo_transfer_flow` test uses.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultTransferTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-native-transfer")
    private val opener = NativeVaultOpener()
    private val path get() = File(dir, "transfer.sqlcipher").path
    private lateinit var key: ByteArray

    @Before
    fun clean() {
        dir.deleteRecursively()
        dir.mkdirs()
        key = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES).also { SecureRandom().nextBytes(it) }
    }

    @After
    fun tearDown() {
        dir.deleteRecursively()
    }

    /**
     * The whole flow: the demo connector asks twice (login, then the order), the last answer is
     * `Finished`, and the core has stored the pending booking itself.
     */
    @Test
    fun aDemoTransferRunsThroughTheStateMachineAndStoresTheBooking() = runBlocking {
        // `open` takes a plain lambda; the vault is fetched first so the suspend calls below really
        // run inside the coroutine.
        val vault = openVault()
        try {
            vault.seedDemoData()
            // The demo seed has several accounts; only one of them sits on a bank connection, and
            // that is what `begin_transfer` needs. Take the first one it accepts instead of guessing.
            val candidates = vault.snapshot().accounts.filter { it.kind == AccountKind.Giro && it.iban != null }
            val started = candidates.firstNotNullOfOrNull { account ->
                runCatching { account to vault.beginTransfer(requestFor(account.id.toLong()), "demo", true) }.getOrNull()
            } ?: throw AssertionError("kein Demokonto nimmt eine Überweisung an")

            val (_, run) = started
            // No `use`: its block is not a coroutine, and `start`/`poll` are suspend.
            try {
                var step = run.start()
                // The demo bank approves on every poll; the core test does the same.
                var polls = 0
                while ((step is TransferStep.NeedsChallenge || step is TransferStep.StillWaiting) && polls < 10) {
                    step = run.poll()
                    polls++
                }
                val finished = step as? TransferStep.Finished
                    ?: throw AssertionError("erwartet Finished, bekommen: $step")
                assertTrue(
                    "die Demo-Bank meldet eine Ende-zu-Ende-Kennung, war: ${finished.outcome.endToEndId}",
                    finished.outcome.endToEndId.isNotBlank(),
                )
            } finally {
                run.close()
            }

            // The booking is the core's, not the app's: read it back from a fresh snapshot.
            val booking = vault.snapshot().bookings.firstOrNull { it.counterparty == "Testfirma GmbH" }
                ?: throw AssertionError("der Kern hat die Buchung nicht angelegt")
            assertEquals("ausgehend, wie gebucht", -1250L, booking.amountCents)
            assertEquals("DE89370400440532013000", booking.counterpartyIban)
            assertTrue("als Überweisung erkennbar", booking.isTransfer)
        } finally {
            vault.close()
        }
    }

    /** The core's own validation reaches the app: a wrong IBAN is refused before anything is begun. */
    @Test
    fun theCoreRefusesABadIbanWithItsOwnMessage() {
        open { vault ->
            vault.seedDemoData()
            val account = vault.snapshot().accounts.first { it.kind == AccountKind.Giro && it.iban != null }
            val failure = runCatching {
                // A valid checksum form is required; this one is not.
                vault.beginTransfer(requestFor(account.id.toLong(), iban = "DE00370400440532013000"), "demo", true)
            }.exceptionOrNull()

            assertNotNull("die ungültige IBAN muss abgelehnt werden", failure)
            assertTrue(
                "die Meldung des Kerns muss ankommen, war: ${failure?.message}",
                failure?.message?.contains("IBAN") == true,
            )
        }
    }

    /**
     * Template records and the list/delete calls against the real generated bindings: the
     * reflection bridge has to find `listTransferTemplates`, `saveTransferTemplate` and
     * `deleteTransferTemplate`, and the core's trims/checks must come back unchanged.
     */
    @Test
    fun transferTemplatesRoundTripThroughTheCore() {
        open { vault ->
            val id = vault.saveTransferTemplate(
                TransferTemplate(
                    id = 0,
                    name = "Miete",
                    recipientName = "Vermieter GmbH",
                    recipientIban = "DE89370400440532013000",
                    recipientBic = "",
                    defaultAmountCents = 85000,
                    defaultPurpose = "Miete",
                ),
            )
            assertTrue("a new template gets an id, was: $id", id > 0)
            val saved = vault.listTransferTemplates().single { it.id == id }
            assertEquals("Miete", saved.name)
            assertEquals("DE89370400440532013000", saved.recipientIban)
            assertEquals(85000L, saved.defaultAmountCents)

            val updated = vault.saveTransferTemplate(
                saved.copy(name = "Miete Dezember", defaultPurpose = "Miete 12/2026"),
            )
            assertEquals(id, updated)
            assertEquals("Miete Dezember", vault.listTransferTemplates().single().name)

            vault.deleteTransferTemplate(id)
            assertTrue("the template is gone", vault.listTransferTemplates().isEmpty())

            val failure = runCatching {
                vault.saveTransferTemplate(
                    TransferTemplate(0, "   ", "Niemand", "DE89370400440532013000", "", null, ""),
                )
            }.exceptionOrNull()
            assertNotNull("the core must refuse a template without a name", failure)
            assertTrue(
                "the core's message must reach the caller, was: ${failure?.message}",
                failure?.message?.contains("Vorlage") == true,
            )
        }
    }

    private fun requestFor(accountId: Long, iban: String = "DE89370400440532013000") = TransferRequest(
        accountId = accountId,
        recipientName = "Testfirma GmbH",
        recipientIban = iban,
        recipientBic = null,
        amountCents = 1250,
        purpose = "Testlauf",
        instant = false,
        executionDate = null,
    )

    private fun openVault(): OwnVault =
        opener.open(path, key) ?: throw AssertionError("opener returned no handle (core not linked?)")

    private fun <T> open(block: (OwnVault) -> T): T = openVault().use(block)
}
