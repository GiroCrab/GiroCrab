package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.girocrab_core.ManualBookingSetup as CoreManualBookingSetup

/**
 * Block 4.5b gegen den echten Kern: manuelle Buchungen in einem Offline-Konto anlegen, bearbeiten
 * und löschen, danach schließen und neu öffnen. Der Weg läuft über die Reflection-Brücke
 * (`list_offline_account_ids`, `save_manual_booking`, `delete_manual_booking`); eine falsche
 * Signatur oder ein vertauschtes Argument fällt hier auf, nicht erst in der Oberfläche.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultOfflineBookingTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-offline-booking")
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

    @Test
    fun manualBookingSurvivesCloseAndReopen() {
        val path = File(dir, "offline-booking.sqlcipher").path
        val key = randomKey()
        var accountId = 0L
        var bookingId = 0L
        var deletedId = 0L

        val vault = handle(opener.open(path, key), "opener returned no handle (core not linked?)")
        try {
            accountId = vault.createOfflineAccount("Kasse", "CHECKING", "EUR", 100_00L)
            assertEquals(
                "das Offline-Konto nimmt Handbuchungen an",
                listOf(accountId),
                vault.listOfflineAccountIds(),
            )
            val categoryId = vault.createCategory("Haushalt", null, "", "#123456")
            val setup = CoreManualBookingSetup(
                bookingDate = "2026-12-01",
                amountCents = -12_50L,
                counterparty = "Bäcker",
                purpose = "Brötchen",
                categoryId = categoryId,
                note = "Notiz",
            )

            bookingId = vault.saveManualBooking(accountId, null, setup)
            val created = vault.snapshot()
            val booking = created.bookings.single { it.id == bookingId.toString() }
            assertEquals("Datum", "2026-12-01", booking.bookingDate.toString())
            assertEquals("Betrag in Cent, negativ = Ausgabe", -12_50L, booking.amountCents)
            assertEquals("Gegenpartei", "Bäcker", booking.counterparty)
            assertEquals("Zweck", "Brötchen", booking.purpose)
            assertEquals("Kategorie", categoryId.toString(), booking.categoryId)
            assertEquals("Notiz", "Notiz", booking.note)
            assertEquals(
                "der Saldo folgt der manuellen Buchung",
                100_00L - 12_50L,
                created.accounts.single { it.id == accountId.toString() }.balanceCents,
            )

            // Bearbeiten: Some(id), neuer Betrag, neuer Text.
            assertEquals(
                bookingId,
                vault.saveManualBooking(
                    accountId,
                    bookingId,
                    setup.copy(amountCents = -20_00L, counterparty = "Bäckerei", note = "Korrigiert"),
                ),
            )

            // Eine zweite Buchung anlegen und wieder löschen.
            deletedId = vault.saveManualBooking(
                accountId,
                null,
                setup.copy(amountCents = -5_00L, counterparty = "Kiosk"),
            )
            vault.deleteManualBooking(deletedId)
            assertNull(
                "die gelöschte Buchung ist weg",
                vault.snapshot().bookings.firstOrNull { it.id == deletedId.toString() },
            )
        } finally {
            vault.close()
        }

        // Reopening is the real proof: the booking lives in the vault, not just in memory.
        val reopened = handle(opener.open(path, key), "reopening returned no handle")
        try {
            val snapshot = reopened.snapshot()
            val booking = snapshot.bookings.single { it.id == bookingId.toString() }
            assertEquals("Betrag der Bearbeitung", -20_00L, booking.amountCents)
            assertEquals("Gegenpartei der Bearbeitung", "Bäckerei", booking.counterparty)
            assertEquals("Notiz der Bearbeitung", "Korrigiert", booking.note)
            assertEquals(
                "der Saldo bleibt nach dem Neuladen",
                100_00L - 20_00L,
                snapshot.accounts.single { it.id == accountId.toString() }.balanceCents,
            )
            assertNull(
                "die gelöschte Buchung bleibt gelöscht",
                snapshot.bookings.firstOrNull { it.id == deletedId.toString() },
            )
            assertEquals(listOf(accountId), reopened.listOfflineAccountIds())
            assertNotNull("die Kategorie bleibt", snapshot.categories.firstOrNull { it.id == booking.categoryId })
        } finally {
            reopened.close()
        }
    }

    @Test
    fun nonOfflineAccountIsRefusedByTheCore() {
        val path = File(dir, "not-offline.sqlcipher").path
        val key = randomKey()
        val vault = handle(opener.open(path, key), "opener returned no handle (core not linked?)")
        try {
            // Bankbuchungen aus dem Demo-Seed liegen auf Konten mit Bankzugang, nicht auf Offline-Konten.
            vault.seedDemoData()
            val booking = vault.snapshot().bookings.first()
            val accountId = booking.accountId.toLong()
            assertFalse(
                "ein Bankkonto steht nicht in list_offline_account_ids",
                vault.listOfflineAccountIds().contains(accountId),
            )
            val failed = runCatching { vault.deleteManualBooking(booking.id.toLong()) }.exceptionOrNull()
            assertNotNull("der Kern lehnt das Nicht-Offline-Konto ab", failed)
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
