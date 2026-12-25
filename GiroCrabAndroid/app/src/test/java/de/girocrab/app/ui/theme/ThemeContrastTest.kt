package de.girocrab.app.ui.theme

import androidx.compose.ui.graphics.Color
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow

/**
 * Mirrors Apple's `ThemeContrastTests` (see DESIGN.md): every text and semantic colour must
 * achieve at least 4.5:1 WCAG 2.1 contrast on both `canvas` and `card` in light and dark mode.
 */
class ThemeContrastTest {

    private fun relativeLuminance(color: Color): Double {
        fun channel(c: Float): Double =
            if (c <= 0.03928f) c / 12.92 else ((c + 0.055) / 1.055).pow(2.4)
        return 0.2126 * channel(color.red) +
            0.7152 * channel(color.green) +
            0.0722 * channel(color.blue)
    }

    private fun contrastRatio(fg: Color, bg: Color): Double {
        val l1 = relativeLuminance(fg)
        val l2 = relativeLuminance(bg)
        return (max(l1, l2) + 0.05) / (min(l1, l2) + 0.05)
    }

    @Test
    fun lightModeTextTokensMeetAaContrastOnCanvasAndCard() {
        val tokens = listOf(
            "Text" to GiroColors.Text,
            "Secondary" to GiroColors.Secondary,
            "Tertiary" to GiroColors.Tertiary,
            "Inflow" to GiroColors.Inflow,
            "Negative" to GiroColors.Negative,
            "Warning" to GiroColors.Warning,
            "Invest" to GiroColors.Invest,
            "Loan" to GiroColors.Loan,
            "Accent" to GiroColors.Accent,
        )
        val surfaces = listOf("Canvas" to GiroColors.Canvas, "Card" to GiroColors.Card)
        for ((name, fg) in tokens) {
            for ((surfaceName, bg) in surfaces) {
                val ratio = contrastRatio(fg, bg)
                assertTrue(
                    "Light $name on $surfaceName contrast %.2f < 4.5".format(ratio),
                    ratio >= 4.5,
                )
            }
        }
    }

    @Test
    fun darkModeTextTokensMeetAaContrastOnCanvasAndCard() {
        val tokens = listOf(
            "TextDark" to GiroColors.TextDark,
            "SecondaryDark" to GiroColors.SecondaryDark,
            "TertiaryDark" to GiroColors.TertiaryDark,
            "InflowDark" to GiroColors.InflowDark,
            "NegativeDark" to GiroColors.NegativeDark,
            "WarningDark" to GiroColors.WarningDark,
            "InvestDark" to GiroColors.InvestDark,
            "LoanDark" to GiroColors.LoanDark,
            "AccentDark" to GiroColors.AccentDark,
        )
        val surfaces = listOf("CanvasDark" to GiroColors.CanvasDark, "CardDark" to GiroColors.CardDark)
        for ((name, fg) in tokens) {
            for ((surfaceName, bg) in surfaces) {
                val ratio = contrastRatio(fg, bg)
                assertTrue(
                    "Dark $name on $surfaceName contrast %.2f < 4.5".format(ratio),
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
