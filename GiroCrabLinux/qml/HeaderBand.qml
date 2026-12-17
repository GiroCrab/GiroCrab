pragma Singleton
import QtQuick
import QtCore

// HeaderBand.swift: colour of the booking list's header band (title, balance chart, figures; the
// filter row, cash flow and budgets below are not on it, #3102). The colour style's band by default (light in light mode, dark
// in dark mode) or a chosen colour (`list.headerBandColor`, GiroCrab.conf section [list]). A dark
// band gets light text and a white chart, a light band dark text, whatever the app's appearance.
// The text on the band takes the colours below instead of Theme's; cards on the band (figures,
// loan, holdings) and menus keep the app's. Design page: docs/BUCHUNGSLISTE_UI.md › Kopfbereich.
QtObject {
    id: band

    property Settings store: Settings {
        category: "list"
        property string headerBandColor: ""
    }
    /// `--header-band <#RRGGBB>` (demo and screenshots) wins over the setting; "" = the style's band.
    readonly property string hex: resolve(AppModel.launchValue("--header-band"), store.headerBandColor)
    function resolve(flag, stored) { return normalized(flag !== "" ? flag : stored) }
    /// HeaderBand.presets: suggestions in the picker; "" is the colour style's band
    readonly property var presets: [
        { name: qsTr("Standard"), hex: "" },
        { name: qsTr("Schieferblau"), hex: "#52627A" },
        { name: qsTr("Anthrazit"), hex: "#3F4651" },
        { name: qsTr("Petrol"), hex: "#2F6670" },
        { name: qsTr("Tannengrün"), hex: "#3E6152" },
        { name: qsTr("Aubergine"), hex: "#5B4A6B" },
        { name: qsTr("Hellgrau"), hex: "#DDE1E6" }]
    /// the picker's choice: a preset, a colour of the dialog, or "" for the style's band
    function choose(h) { store.headerBandColor = normalized(h) }
    /// `#RRGGBB` in capitals, "" for anything else
    function normalized(h) {
        const t = String(h || "").trim().toUpperCase()
        const v = t.charAt(0) === "#" ? t : "#" + t
        return /^#[0-9A-F]{6}$/.test(v) ? v : ""
    }

    /// HeaderBand.isDark: white text reads on the band (relative luminance below 0.18);
    /// the style's band ("") is dark exactly in dark mode.
    function isDark(h, appDark) { return h === "" ? appDark : luminance(h) < 0.18 }
    /// A minimised header leaves no coloured area behind (#3102): the page's colours instead.
    readonly property bool off: AppModel.compactHeader
    readonly property bool dark: off ? Theme.dark : isDark(hex, Theme.dark)
    /// the band's tone differs from the app's: its text needs the other shades
    readonly property bool flipped: dark !== Theme.dark

    /// HeaderBand.color: the chosen colour moved just enough that all band text reaches 4.5:1.
    function fill(h, appDark) {
        return h === "" ? bandFill(Theme.shade("headerBand", appDark), appDark) : bandFill(h, isDark(h, false))
    }
    readonly property string fillHex: fill(hex, Theme.dark)
    readonly property color color: off ? "transparent" : fillHex

    // MARK: text on the band – BandText: the theme's increased-contrast shades (`ReadableColor.bandTexts`)
    readonly property var texts: ({ text: ["#000000", "#FFFFFF"], secondary: ["#1E293B", "#E2E8F0"],
                                     tertiary: ["#334155", "#CBD5E1"], inflow: ["#065F46", "#6EE7B7"] })
    function bandTexts(darkBand) { return ["text", "secondary", "tertiary", "inflow"].map(n => texts[n][darkBand ? 1 : 0]) }
    readonly property color text: off ? Theme.text : texts.text[dark ? 1 : 0]
    readonly property color secondary: off ? Theme.secondary : texts.secondary[dark ? 1 : 0]
    readonly property color tertiary: off ? Theme.tertiary : texts.tertiary[dark ? 1 : 0]
    readonly property color inflow: off ? Theme.inflow : texts.inflow[dark ? 1 : 0]
    readonly property color outflow: text
    // the other colours in the band's tone
    // accent, loan grey and red carry text too: moved like the band, just enough to reach 4.5:1 on it
    readonly property color accent: off ? Theme.accent : readable(Theme.shade("accent", dark), fillHex, dark)
    readonly property color border: Theme.shade("border", dark)
    /// Divider() on the band: the text colour faded, so it shows on any band colour (a custom
    /// band can match the theme's border exactly)
    readonly property color rule: off ? Theme.border : Theme.withAlpha(text, 0.18)
    readonly property color card: Theme.shade("card", dark)
    readonly property color negative: off ? Theme.negative : readable(Theme.shade("negative", dark), fillHex, dark)
    /// the budget bar's yellow: no text, so 3:1 like other graphics (WCAG 1.4.11)
    readonly property color warning: readable(Theme.shade("warning", dark), fillHex, dark, 3)
    readonly property color loan: off ? Theme.loan : readable(Theme.shade("loan", dark), fillHex, dark)
    readonly property color invest: Theme.shade("invest", dark)
    readonly property color neutralTile: Theme.shade("neutralTile", dark)
    /// `onHeaderBand`: on a dark band the balance chart is white
    readonly property color chart: dark ? "#FFFFFF" : accent

    // MARK: ReadableColor (Formatting.swift): WCAG luminance and contrast, HSL moves
    function rgb(h) {
        const v = parseInt(h.replace("#", ""), 16)
        return [((v >> 16) & 255) / 255, ((v >> 8) & 255) / 255, (v & 255) / 255]
    }
    function luminance(h) {
        const lin = c => c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4)
        const c = rgb(h)
        return 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
    }
    function contrast(a, b) {
        const x = luminance(a), y = luminance(b)
        return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05)
    }
    function hexString(c) {
        const digits = v => { const s = Math.round(Math.min(1, Math.max(0, v)) * 255).toString(16).toUpperCase(); return s.length < 2 ? "0" + s : s }
        return "#" + digits(c[0]) + digits(c[1]) + digits(c[2])
    }
    function hsl(c) {
        const r = c[0], g = c[1], b = c[2]
        const mx = Math.max(r, g, b), mn = Math.min(r, g, b), l = (mx + mn) / 2
        if (mx === mn) return [0, 0, l]
        const d = mx - mn
        const s = l > 0.5 ? d / (2 - mx - mn) : d / (mx + mn)
        const h = mx === r ? (g - b) / d + (g < b ? 6 : 0) : mx === g ? (b - r) / d + 2 : (r - g) / d + 4
        return [h / 6, s, l]
    }
    function rgbFromHSL(h, s, l) {
        if (s <= 0) return [l, l, l]
        const q = l < 0.5 ? l * (1 + s) : l + s - l * s
        const p = 2 * l - q
        const hue = t0 => {
            let t = t0
            if (t < 0) t += 1
            if (t > 1) t -= 1
            if (t < 1 / 6) return p + (q - p) * 6 * t
            if (t < 1 / 2) return q
            if (t < 2 / 3) return p + (q - p) * (2 / 3 - t) * 6
            return p
        }
        return [hue(h + 1 / 3), hue(h), hue(h - 1 / 3)]
    }
    /// `fg` with its lightness moved away from `bg` (lighter on a dark band, darker on a light one,
    /// hue and saturation kept) until it reaches `minContrast`; unchanged when it already does.
    function readable(fg, bg, darkBand, minContrast) {
        const min = minContrast || 4.5
        const c0 = hsl(rgb(fg))
        let l = c0[2]
        let out = hexString(rgb(fg))
        while (contrast(out, bg) < min && l > 0 && l < 1) {
            l = darkBand ? Math.min(1, l + 0.01) : Math.max(0, l - 0.01)
            out = hexString(rgbFromHSL(c0[0], c0[1], l))
        }
        return out
    }
    /// ReadableColor.bandFill: lightness moved (darker under light text, lighter under dark text,
    /// hue and saturation kept) until every band text colour reaches `minContrast`.
    function bandFill(h, darkBand, minContrast) {
        const min = minContrast || 4.5
        const ts = bandTexts(darkBand)
        const c0 = hsl(rgb(h))
        let l = c0[2]
        let out = hexString(rgb(h))
        while (ts.some(t => contrast(t, out) < min) && l > 0 && l < 1) {
            l = darkBand ? Math.max(0, l - 0.01) : Math.min(1, l + 0.01)
            out = hexString(rgbFromHSL(c0[0], c0[1], l))
        }
        return out
    }
}
