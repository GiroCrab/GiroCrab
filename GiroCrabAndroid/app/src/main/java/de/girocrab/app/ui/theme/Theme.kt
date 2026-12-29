package de.girocrab.app.ui.theme

import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Shapes
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** 1:1 port of `Theme` in GiroCrabApp/Sources/GiroCrabUI/Formatting.swift + DESIGN.md. */
object GiroColors {
    val Accent = Color(0xFF2563EB)          // AccentColor light
    val AccentDark = Color(0xFF60A5FA)      // AccentColor dark (>= 4.5:1 on CanvasDark & CardDark; mirrors Linux Theme.qml)
    val Inflow = Color(0xFF047655)          // DESIGN.md inflow / Theme.inflowSpec light
    val InflowDark = Color(0xFF34D399)      // DESIGN.md inflow-dark
    val Negative = Color(0xFFB91C1C)        // DESIGN.md negative / Theme.negativeSpec
    val NegativeDark = Color(0xFFF87171)    // DESIGN.md negative-dark
    val Warning = Color(0xFFA84D08)         // DESIGN.md warning
    val WarningDark = Color(0xFFF59E0B)     // DESIGN.md warning-dark
    val Invest = Color(0xFF1D7457)          // DESIGN.md invest
    val InvestDark = Color(0xFF5EC79F)      // DESIGN.md invest-dark
    val Loan = Color(0xFF5A697E)            // DESIGN.md loan
    val LoanDark = Color(0xFF94A3B8)        // DESIGN.md loan-dark
    val Outflow = Color(0xFF0F172A)         // Theme.outflowSpec (expense bars)
    val OutflowDark = Color(0xFFF1F5F9)
    val Canvas = Color(0xFFF8FAFC)          // DESIGN.md canvas
    val CanvasDark = Color(0xFF0F172A)      // DESIGN.md canvas-dark
    val Sidebar = Color(0xFFEEF2F7)         // DESIGN.md sidebar
    val SidebarDark = Color(0xFF121B2D)     // DESIGN.md sidebar-dark
    val Card = Color(0xFFFFFFFF)            // DESIGN.md card
    val CardDark = Color(0xFF1E293B)        // DESIGN.md card-dark
    val CardElevatedDark = Color(0xFF263348)
    val Border = Color(0xFFE2E8F0)          // DESIGN.md border
    val BorderDark = Color(0xFF334155)      // DESIGN.md border-dark
    val Text = Color(0xFF0F172A)            // DESIGN.md text
    val TextDark = Color(0xFFF1F5F9)        // DESIGN.md text-dark
    val Secondary = Color(0xFF4B5A70)       // DESIGN.md secondary
    val SecondaryDark = Color(0xFFA3B1C4)   // DESIGN.md secondary-dark
    val Tertiary = Color(0xFF5A697E)        // DESIGN.md tertiary (>= 4.5:1 on canvas & card)
    val TertiaryDark = Color(0xFF8A99AE)    // DESIGN.md tertiary-dark (>= 4.5:1 on canvas & card)
    val InflowBadge = Color(0xFFECFDF5)
    val InflowBadgeDark = Color(0xFF064E3B)
    val OutflowBadge = Color(0xFFFEF2F2)
    val OutflowBadgeDark = Color(0xFF5B1B1B)
    // Wealth overview (AccountsAndWealthScreen): asset / category palette.
    val Assets = Color(0xFF15803D)
    val Liabilities = Color(0xFFB91C1C)
    val WealthCash = Color(0xFF1976D2)
    val WealthDepot = Color(0xFF7B1FA2)
    val WealthTangible = Color(0xFFF9A825)
    val WealthCreditCard = Color(0xFFEF6C00)
    // Category chart fallback palettes (light & dark mode adapted).
    val ChartPaletteLight = listOf(
        Color(0xFF2563EB),
        Color(0xFF5856D6),
        Color(0xFF047655),
        Color(0xFFD97706),
        Color(0xFF9333EA),
        Color(0xFF0284C7),
    )
    val ChartPaletteDark = listOf(
        Color(0xFF60A5FA),
        Color(0xFF818CF8),
        Color(0xFF34D399),
        Color(0xFFFBBF24),
        Color(0xFFC084FC),
        Color(0xFF38BDF8),
    )
    /** Chart bar opacity (CategorySumChart / BalanceHeaderView: `.opacity(0.85)`, corner radius 1.5). */
    const val BarAlpha = 0.85f
    /** `Theme.selection` on iOS: accent.opacity(0.15); demo-banner stroke accent.opacity(0.18). */
    const val SelectionAlpha = 0.15f
    const val DemoBorderAlpha = 0.18f
    const val BadgeAlpha = 0.12f
}

/** Spacing tokens mirroring DESIGN.md. */
object GiroSpacing {
    val SectionInset = 16.dp
    val SectionPadding = 8.dp
    val SectionSpacing = 4.dp
    val CardGap = 4.dp
    val CardSpacing = 8.dp
    val CardPaddingCompact = 12.dp
    val CardPadding = 16.dp
    val Block = 14.dp
}

/** Semantic colours Material 3 has no slot for. */
@Immutable
data class GiroExtraColors(
    val positive: Color,
    val negative: Color,
    val cardSurface: Color,
    val cardBorder: Color,
    val outflow: Color = GiroColors.Outflow,
    val tertiary: Color = GiroColors.Tertiary,
    val accent: Color = GiroColors.Accent,
    val warning: Color = GiroColors.Warning,
    val invest: Color = GiroColors.Invest,
    val loan: Color = GiroColors.Loan,
    val sidebar: Color = GiroColors.Sidebar,
    val chartPalette: List<Color> = GiroColors.ChartPaletteLight,
)

val LocalGiroColors = staticCompositionLocalOf {
    GiroExtraColors(GiroColors.Inflow, GiroColors.Negative, GiroColors.Card, GiroColors.Border)
}

val GiroBorderLight = GiroColors.Border
val GiroBorderDark = GiroColors.BorderDark

private val LightScheme = lightColorScheme(
    primary = GiroColors.Accent,
    onPrimary = Color.White,
    primaryContainer = GiroColors.Accent.copy(alpha = GiroColors.SelectionAlpha).compositeOver(Color.White),
    onPrimaryContainer = GiroColors.Text,
    secondary = GiroColors.Inflow,
    onSecondary = Color.White,
    secondaryContainer = GiroColors.InflowBadge,
    onSecondaryContainer = GiroColors.Inflow,
    background = GiroColors.Canvas,
    onBackground = GiroColors.Text,
    surface = GiroColors.Card,
    onSurface = GiroColors.Text,
    surfaceVariant = GiroColors.Sidebar,
    surfaceTint = Color.Transparent,
    surfaceContainerLowest = GiroColors.Card,
    surfaceContainerLow = GiroColors.Canvas,
    surfaceContainer = GiroColors.Card,
    surfaceContainerHigh = GiroColors.Sidebar,
    surfaceContainerHighest = GiroColors.Sidebar,
    onSurfaceVariant = GiroColors.Secondary,
    outline = GiroColors.Border,
    outlineVariant = GiroColors.Border,
    error = GiroColors.Negative,
)

private val DarkScheme = darkColorScheme(
    primary = GiroColors.AccentDark,
    onPrimary = GiroColors.CanvasDark,
    primaryContainer = GiroColors.AccentDark.copy(alpha = GiroColors.SelectionAlpha).compositeOver(GiroColors.CardDark),
    onPrimaryContainer = GiroColors.TextDark,
    secondary = GiroColors.InflowDark,
    onSecondary = Color(0xFF064E3B),
    secondaryContainer = GiroColors.InflowBadgeDark,
    onSecondaryContainer = GiroColors.InflowDark,
    background = GiroColors.CanvasDark,
    onBackground = GiroColors.TextDark,
    surface = GiroColors.CardDark,
    onSurface = GiroColors.TextDark,
    surfaceVariant = GiroColors.SidebarDark,
    surfaceTint = Color.Transparent,
    surfaceContainerLowest = GiroColors.CanvasDark,
    surfaceContainerLow = GiroColors.SidebarDark,
    surfaceContainer = GiroColors.CardDark,
    surfaceContainerHigh = GiroColors.CardElevatedDark,
    surfaceContainerHighest = GiroColors.CardElevatedDark,
    onSurfaceVariant = GiroColors.SecondaryDark,
    outline = GiroColors.BorderDark,
    outlineVariant = GiroColors.BorderDark,
    error = GiroColors.NegativeDark,
)

/** MD3 shape tokens (MaterialTheme.shapes): the app rounds at 8/12/16/20dp. */
val GiroShapes = Shapes(
    extraSmall = RoundedCornerShape(4.dp),
    small = RoundedCornerShape(8.dp),
    medium = RoundedCornerShape(12.dp),
    large = RoundedCornerShape(16.dp),
    extraLarge = RoundedCornerShape(20.dp),
)

/** Tabular (fixed-width) digits so amounts align in columns, like `monospacedDigit()` on iOS. */
fun TextStyle.tabular(): TextStyle = copy(fontFeatureSettings = "tnum")


private val GiroTypography = Typography().let { base ->
    base.copy(
        titleLarge = base.titleLarge.copy(fontWeight = FontWeight.SemiBold),
        titleMedium = base.titleMedium.copy(fontWeight = FontWeight.SemiBold),
        labelMedium = base.labelMedium.copy(letterSpacing = 0.2.sp),
    )
}

/** Amount text style: tabular numerals, semibold. */
@Composable
fun amountTextStyle(base: TextStyle = MaterialTheme.typography.bodyLarge): TextStyle =
    base.copy(fontWeight = FontWeight.SemiBold).tabular()

/** Emerald for income, negative red for expenses, neutral for zero. */
@Composable
fun amountColor(cents: Long): Color = when {
    cents > 0 -> LocalGiroColors.current.positive
    cents < 0 -> LocalGiroColors.current.negative
    else -> MaterialTheme.colorScheme.onSurfaceVariant
}

@Composable
fun GiroCrabTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    dynamicColor: Boolean = false, // brand palette by default, for parity with iOS/macOS
    content: @Composable () -> Unit,
) {
    val scheme: ColorScheme = when {
        dynamicColor && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> {
            val ctx = LocalContext.current
            if (darkTheme) dynamicDarkColorScheme(ctx) else dynamicLightColorScheme(ctx)
        }
        darkTheme -> DarkScheme
        else -> LightScheme
    }
    val extra = if (darkTheme) {
        GiroExtraColors(
            positive = GiroColors.InflowDark,
            negative = GiroColors.NegativeDark,
            cardSurface = scheme.surface,
            cardBorder = scheme.outline,
            outflow = GiroColors.OutflowDark,
            tertiary = GiroColors.TertiaryDark,
            accent = GiroColors.AccentDark,
            warning = GiroColors.WarningDark,
            invest = GiroColors.InvestDark,
            loan = GiroColors.LoanDark,
            sidebar = GiroColors.SidebarDark,
            chartPalette = GiroColors.ChartPaletteDark,
        )
    } else {
        GiroExtraColors(
            positive = GiroColors.Inflow,
            negative = GiroColors.Negative,
            cardSurface = scheme.surface,
            cardBorder = scheme.outline,
        )
    }
    CompositionLocalProvider(LocalGiroColors provides extra) {
        MaterialTheme(colorScheme = scheme, typography = GiroTypography, shapes = GiroShapes, content = content)
    }
}
