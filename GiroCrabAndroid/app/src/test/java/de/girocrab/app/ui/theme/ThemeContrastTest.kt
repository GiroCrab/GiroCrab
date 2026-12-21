package de.girocrab.app.ui.theme

import androidx.compose.ui.graphics.Color
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow

/** WCAG 2.1 AA (>= 4.5:1) contrast audit for Android theme text tokens on canvas and card surfaces. */
class ThemeContrastTest {
    private fun linearize(channel: Float): Double {
        val c = channel.toDouble()
        return if (c <= 0.03928) c / 12.92 else ((c + 0.055) / 1.055).pow(2.4)
    }

    private fun relativeLuminance(color: Color): Double =
        0.2126 * linearize(color.red) +
            0.7152 * linearize(color.green) +
            0.0722 * linearize(color.blue)

    private fun contrastRatio(fg: Color, bg: Color): Double {
        val l1 = relativeLuminance(fg)
        val l2 = relativeLuminance(bg)
        return (max(l1, l2) + 0.05) / (min(l1, l2) + 0.05)
    }

    @Test
    fun lightTextTokensReachWcagAAOnCanvasAndCard() {
        val surfaces = listOf("Canvas" to GiroColors.Canvas, "Card" to GiroColors.Card)
        val tokens = listOf(
            "Text" to GiroColors.Text,
            "Secondary" to GiroColors.Secondary,
            "Tertiary" to GiroColors.Tertiary,
            "Inflow" to GiroColors.Inflow,
            "Negative" to GiroColors.Negative,
            "Outflow" to GiroColors.Outflow,
        )
        for ((surfaceName, surface) in surfaces) {
            for ((tokenName, fg) in tokens) {
                val ratio = contrastRatio(fg, surface)
                assertTrue(
                    "Light $tokenName on $surfaceName contrast $ratio < 4.5",
                    ratio >= 4.5,
                )
            }
        }
    }

    @Test
    fun darkTextTokensReachWcagAAOnCanvasAndCard() {
        val surfaces = listOf("CanvasDark" to GiroColors.CanvasDark, "CardDark" to GiroColors.CardDark)
        val tokens = listOf(
            "TextDark" to GiroColors.TextDark,
            "SecondaryDark" to GiroColors.SecondaryDark,
            "TertiaryDark" to GiroColors.TertiaryDark,
            "InflowDark" to GiroColors.InflowDark,
            "NegativeDark" to GiroColors.NegativeDark,
            "OutflowDark" to GiroColors.OutflowDark,
        )
        for ((surfaceName, surface) in surfaces) {
            for ((tokenName, fg) in tokens) {
                val ratio = contrastRatio(fg, surface)
                assertTrue(
                    "Dark $tokenName on $surfaceName contrast $ratio < 4.5",
                    ratio >= 4.5,
                )
            }
        }
    }

    @Test
    fun tertiaryMeetsFiveToOneOnCardAndCanvas() {
        val pairs = listOf(
            Triple("Tertiary on Card", GiroColors.Tertiary, GiroColors.Card),
            Triple("Tertiary on Canvas", GiroColors.Tertiary, GiroColors.Canvas),
            Triple("TertiaryDark on CardDark", GiroColors.TertiaryDark, GiroColors.CardDark),
            Triple("TertiaryDark on CanvasDark", GiroColors.TertiaryDark, GiroColors.CanvasDark),
        )
        for ((label, fg, bg) in pairs) {
            val ratio = contrastRatio(fg, bg)
            assertTrue("$label contrast $ratio < 5.0", ratio >= 5.0)
        }
    }
}
