package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.girocrab.app.model.RecurrenceInterval
import java.io.File
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * 4.5: `mark_booking_recurring` through the real core and the reflection bridge. The interval
 * reaches the typed UniFFI enum, custom dates survive, and the change survives closing/reopening.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultRecurringTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-native-recurring")
    private val opener = NativeVaultOpener()
    private val path get() = File(dir, "recurring.sqlcipher").path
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

    @Test
    fun aBookingCanBeMarkedRecurringWithIntervalAndCustomDates() {
        val booking = open { vault ->
            vault.seedDemoData()
            val target = vault.snapshot().bookings.firstOrNull { it.recurrenceKey.isNotEmpty() }
                ?: throw AssertionError("Demo-Seed enthält keine Buchung mit Serienschlüssel")
            val bookingId = target.id.toLong()
            val baseKey = target.recurrenceKey

            vault.markBookingRecurring(bookingId, RecurrenceInterval.Quarterly)
            val quarterly = vault.listRecurring(emptyList())
                .firstOrNull { it.baseKey == baseKey }
                ?: throw AssertionError("die markierte Serie fehlt in listRecurring")
            assertEquals("der gewählte Turnus kommt als Kern-Enum zurück", "QUARTERLY", quarterly.interval)
            assertEquals("manuell markiert", "MANUAL", quarterly.source)
            assertTrue("die Serie kennt ihre letzte Buchung", quarterly.lastBookingId > 0L)

            vault.markBookingRecurring(
                bookingId,
                RecurrenceInterval.Custom,
                listOf("03-15", "08-15"),
            )
            val custom = vault.listRecurring(emptyList())
                .firstOrNull { it.baseKey == baseKey }
                ?: throw AssertionError("die Custom-Serie fehlt in listRecurring")
            assertEquals("CUSTOM", custom.interval)
            assertEquals(listOf("03-15", "08-15"), custom.customDates)
            assertEquals("MANUAL", custom.source)
            target
        }

        // Der Schreibzugriff überlebt Schließen und neu öffnen.
        open { vault ->
            val series = vault.listRecurring(emptyList())
                .firstOrNull { it.baseKey == booking.recurrenceKey }
                ?: throw AssertionError("die Serie fehlt nach dem erneuten Öffnen")
            assertEquals("CUSTOM", series.interval)
            assertEquals(listOf("03-15", "08-15"), series.customDates)
            assertEquals("MANUAL", series.source)
        }
    }

    @Test
    fun customWithoutDatesIsRejectedByTheCore() {
        open { vault ->
            vault.seedDemoData()
            val target = vault.snapshot().bookings.first { it.recurrenceKey.isNotEmpty() }
            val result = runCatching {
                vault.markBookingRecurring(target.id.toLong(), RecurrenceInterval.Custom)
            }
            assertTrue("der Kern lehnt Custom ohne Datum ab", result.isFailure)
        }
    }

    private fun <T> open(block: (OwnVault) -> T): T {
        val vault = opener.open(path, key)
            ?: throw AssertionError("opener returned no handle (core not linked?)")
        return vault.use(block)
    }
}
