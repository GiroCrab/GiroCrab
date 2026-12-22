package de.girocrab.app.ui.screens

import androidx.compose.material3.MaterialTheme
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNode
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.model.Booking
import de.girocrab.app.model.RecurrenceInterval
import de.girocrab.app.security.CoreRecurringSeries
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** 4.5: recurring parser/matching and the booking-detail recurring card (iOS `RecurringUI`). */
@RunWith(AndroidJUnit4::class)
class RecurringSectionTest {

    @get:Rule
    val compose = createComposeRule()

    private fun booking(
        amountCents: Long = -90_000,
        recurrenceKey: String = "k1",
    ) = Booking(
        id = "42",
        accountId = "7",
        bookingDate = LocalDate.parse("2026-12-01"),
        amountCents = amountCents,
        counterparty = "Vermieter",
        purpose = "Miete",
        recurrenceKey = recurrenceKey,
    )

    private fun series(
        interval: String = "MONTHLY",
        baseKey: String = "k1",
        amountSpecific: Boolean = true,
        customDates: List<String> = emptyList(),
    ) = CoreRecurringSeries(
        seriesKey = "s1",
        name = "Vermieter",
        categoryName = "Wohnen",
        categorySymbol = "house",
        accountId = 7,
        interval = interval,
        amountCents = -90_000,
        lastDate = "2026-12-01",
        nextDue = "2027-01-01",
        occurrences = 3,
        source = "MANUAL",
        baseKey = baseKey,
        amountSpecific = amountSpecific,
        customDates = customDates,
        lastBookingId = 88,
    )

    @Test
    fun customDatesAcceptBothOrdersAndKeepInvalidTokensVisible() {
        assertEquals(
            ParsedCustomDates(listOf("03-15", "08-15"), emptyList()),
            parseCustomDates("15.03., 08-15"),
        )
        assertEquals(
            ParsedCustomDates(listOf("03-15"), emptyList()),
            parseCustomDates("15.03., 03-15"),
        )
        assertEquals(
            ParsedCustomDates(listOf("02-29", "03-07"), listOf("31.02.", "quatsch")),
            parseCustomDates("31.02., 29.02., quatsch; 3-7"),
        )
    }

    @Test
    fun customDatesDisplayGermanDayMonth() {
        assertEquals("15.03.", customDateShort("03-15"))
        assertEquals("15. März", customDateLong("03-15"))
        assertEquals("15. August", customDateLong("08-15"))
    }

    @Test
    fun aBookingMatchesOnlyItsSeriesAndSimilarAmount() {
        val series = series(amountSpecific = true)
        assertEquals(series, recurringSeriesFor(booking(amountCents = -100_000), listOf(series)))
        assertEquals(series, recurringSeriesFor(booking(amountCents = -101_500), listOf(series)))
        assertNull(recurringSeriesFor(booking(amountCents = -120_000), listOf(series)))
        assertNull(recurringSeriesFor(booking(recurrenceKey = ""), listOf(series)))
        assertNull(recurringSeriesFor(booking(), listOf(series(baseKey = "other"))))
        // Ohne Betragsbindung reicht der Schlüssel (mehrere Verträge eines Empfängers).
        assertEquals(
            series(amountSpecific = false),
            recurringSeriesFor(booking(amountCents = -500), listOf(series(amountSpecific = false))),
        )
    }

    @Test
    fun customIntervalTextNamesTheDays() {
        val custom = series(interval = "CUSTOM", customDates = listOf("03-15", "08-15"))
        assertEquals("Individuell (15.03., 15.08.)", recurringIntervalText(custom))
        assertEquals("Monatlich", recurringIntervalText(series()))
    }

    @Test
    fun theCardShowsTheSeriesAndReportsAChosenInterval() {
        val chosen = mutableListOf<RecurrenceInterval>()
        compose.setContent {
            MaterialTheme {
                RecurringCard(
                    booking = booking(),
                    series = series(),
                    masked = false,
                    onSetInterval = { chosen += it },
                    onSaveCustomDates = {},
                    onReset = {},
                    onIgnore = {},
                )
            }
        }

        compose.onNodeWithText("Wiederkehrend").assertExists()
        compose.onNodeWithText("Monatlich", substring = true).assertExists()
        compose.onNodeWithText("Manuell markiert", substring = true).assertExists()

        compose.onNodeWithText("Ändern").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Vierteljährlich").performClick()
        compose.waitForIdle()

        assertEquals(listOf(RecurrenceInterval.Quarterly), chosen)
    }

    @Test
    fun theCardMasksAmountsInPrivacyMode() {
        compose.setContent {
            MaterialTheme {
                RecurringCard(
                    booking = booking(),
                    series = series(),
                    masked = true,
                    onSetInterval = {},
                    onSaveCustomDates = {},
                    onReset = {},
                    onIgnore = {},
                )
            }
        }

        compose.onNodeWithText("••••", substring = true).assertExists()
        compose.onNodeWithText("900,00", substring = true).assertDoesNotExist()
    }

    @Test
    fun theCustomDatesDialogSavesNormalizedDays() {
        var saved: List<String>? = null
        compose.setContent {
            MaterialTheme {
                CustomDatesDialog(
                    initialDates = emptyList(),
                    masked = false,
                    onDismiss = {},
                    onSave = { saved = it },
                )
            }
        }

        compose.onNode(hasSetTextAction()).performTextInput("15.03., 15.08.")
        compose.waitForIdle()
        compose.onNodeWithText("Jedes Jahr am 15. März, 15. August").assertExists()
        compose.onNodeWithText("Speichern").performClick()
        compose.waitForIdle()

        assertEquals(listOf("03-15", "08-15"), saved)
    }
}
