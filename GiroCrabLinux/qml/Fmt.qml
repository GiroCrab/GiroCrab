pragma Singleton
import QtQuick

// Formatting.swift › enum Money, enum DateText, formatIBAN.
QtObject {
    /// The UI language with the system's region (cpp/translator.cpp sets the default locale),
    /// like Locale.autoupdatingCurrent on the Mac: "en_DE" for English on a German system.
    readonly property var locale: Qt.locale()
    readonly property bool english: locale.name.startsWith("en")
    /// The locale writes the day before the month ("9 November", not "November 9").
    readonly property bool dayFirst: {
        const f = locale.dateFormat(Locale.LongFormat)
        return f.indexOf("d") < f.indexOf("M")
    }
    /// A German date pattern in the UI language (the templates of DateText:
    /// "9. November" / "09.11.2026" in German, "November 9" / "11/09/2026" in English).
    function pattern(p) {
        if (!english) return p
        const en = dayFirst
            ? { "dd.MM.yyyy": "dd/MM/yyyy", "dd.MM.yy": "dd/MM/yy", "d. MMMM": "d MMMM", "d. MMMM yyyy": "d MMMM yyyy",
                "d. MMM": "d MMM", "d. MMM yyyy": "d MMM yyyy", "dddd, d. MMMM yyyy": "dddd, d MMMM yyyy",
                "d. MMM yyyy, HH:mm:ss": "d MMM yyyy, HH:mm:ss" }
            : { "dd.MM.yyyy": "MM/dd/yyyy", "dd.MM.yy": "MM/dd/yy", "d. MMMM": "MMMM d", "d. MMMM yyyy": "MMMM d, yyyy",
                "d. MMM": "MMM d", "d. MMM yyyy": "MMM d, yyyy", "dddd, d. MMMM yyyy": "dddd, MMMM d, yyyy",
                "d. MMM yyyy, HH:mm:ss": "MMM d, yyyy, HH:mm:ss" }
        return en[p] || p
    }
    /// Key names of a shortcut in the UI language: "Strg+Umschalt+N" → "Ctrl+Shift+N".
    function keys(s) { return english ? s.replace(/Strg/g, "Ctrl").replace(/Umschalt/g, "Shift") : s }

    function currencySymbol(code) {
        return ({ "EUR": "€", "USD": "$", "GBP": "£", "CHF": "CHF" })[code || "EUR"] || code
    }
    /// i64 cents -> "1.234,56 €" (U+2212 minus like the Swift app).
    function money(cents, code) {
        const s = Number(cents / 100).toLocaleCurrencyString(locale, currencySymbol(code))
        return s.replace("-", "−")
    }
    /// Whether no bank has reported a balance yet for one of the accounts (of this currency): its
    /// balance_cents is a placeholder 0 then.
    function hasUnknown(accounts, code) {
        const upper = c => (c || "EUR").toUpperCase()
        return accounts.some(a => !!a.balance_unknown && upper(a.currency) === upper(code))
    }
    /// An account's balance and a sum over accounts, "—" while (part of) it is unknown.
    function balance(a) { return a.balance_unknown ? "—" : money(a.balance_cents, a.currency) }
    function sum(cents, code, accounts) { return hasUnknown(accounts, code) ? "—" : money(cents, code) }
    // CardAvailability.usedForDisplay (Swift): optional issuer amount, never an accounting balance.
    function visaUsedCredit(a, enabled) {
        if (!enabled || !a || a.kind !== "CreditCard" || a.connector !== "AmazonVisa"
                || !Number.isSafeInteger(a.credit_limit_cents) || !Number.isSafeInteger(a.available_credit_cents)) return null
        const used = a.credit_limit_cents - a.available_credit_cents
        return Number.isSafeInteger(used) ? used : null
    }
    // The card displays used credit as positive, while totals show the signed debt.
    // Preserve the booked total if issuer figures are missing or arithmetic is unsafe.
    function adjustUsedCredit(cents, currency, accounts, enabled) {
        if (!enabled) return cents
        const code = c => (c || "EUR").toUpperCase()
        let result = cents
        for (const a of accounts) {
            if (a.archived_unix !== null && a.archived_unix !== undefined || code(a.currency) !== code(currency)) continue
            const used = visaUsedCredit(a, enabled)
            if (used === null || !Number.isSafeInteger(a.balance_cents)) continue
            const delta = -used - a.balance_cents
            if (!Number.isSafeInteger(delta)) continue
            const next = result + delta
            if (!Number.isSafeInteger(next)) return cents
            result = next
        }
        return result
    }
    // UsedCreditDisplay.HistorySnapshot (Swift): Core supplies the exact day contribution.
    // The date of a derived balance can be the date of its last booking.
    function usedCreditHistorySnapshot(ids, currency, date, accounts) {
        const entries = []
        const activeIDs = []
        const selected = new Set(ids)
        const seen = new Set()
        let complete = true
        for (const a of accounts) {
            if (!selected.has(a.id)) continue
            if (seen.has(a.id)) complete = false
            seen.add(a.id)
            // Core's aggregate archive cutoff excludes archived balances from today's point,
            // not from the historical selection. A lone archived account has no eligible entry.
            if (a.archived_unix !== null && a.archived_unix !== undefined) continue
            activeIDs.push(a.id)
            if (a.currency !== currency || a.kind !== "CreditCard"
                    || (a.balance_derived !== true && a.balance_date !== date)) continue
            const used = visaUsedCredit(a, true)
            if (used === null || !Number.isSafeInteger(a.balance_cents)) continue
            entries.push([a.id, a.balance_cents, used])
        }
        entries.sort((a, b) => a[0] - b[0])
        if (seen.size !== selected.size) complete = false
        return { ids: ids.slice().sort((a, b) => a - b), activeIDs: activeIDs.sort((a, b) => a - b),
                 currency: currency, date: date, complete: complete, entries: entries }
    }
    function sameUsedCreditHistorySnapshot(snapshot, current) {
        return snapshot !== null && current !== null && JSON.stringify(snapshot) === JSON.stringify(current)
    }
    function displayUsedCreditHistory(points, snapshot, current, enabled, core) {
        if (!enabled || !sameUsedCreditHistorySnapshot(snapshot, current) || !points.length || !core) return points
        const last = points[points.length - 1]
        // Verify issuer observations against the actual Core read, not the current sum of
        // unrelated accounts (which can include future-dated bookings).
        const contributions = core.contributions.slice().sort((a, b) => a.account_id - b.account_id)
        // Core may omit a card whose issuer observation is stale or unknown.
        // Leave that booked contribution intact; validate every confirmed card.
        const confirmedIDs = new Set(contributions.map(c => c.account_id))
        const confirmed = contributions.map(c => [c.account_id, c.booked_cents, c.used_cents])
        if (!snapshot.complete || last.date !== snapshot.date
                || JSON.stringify(core.active_account_ids.slice().sort((a, b) => a - b)) !== JSON.stringify(snapshot.activeIDs)
                || confirmedIDs.size !== contributions.length
                || JSON.stringify(confirmed) !== JSON.stringify(snapshot.entries.filter(e => confirmedIDs.has(e[0])))) return points
        let cents = last.balance_cents
        if (!Number.isSafeInteger(cents)) return points
        for (const entry of contributions) {
            if (!Number.isSafeInteger(entry.contribution_cents)) return points
            const delta = -entry.used_cents - entry.contribution_cents
            if (!Number.isSafeInteger(delta)) continue
            const next = cents + delta
            if (!Number.isSafeInteger(next)) return points
            cents = next
        }
        if (cents === last.balance_cents) return points
        return points.slice(0, -1).concat([{ date: last.date, balance_cents: cents }])
    }
    /// `PrintReportFormat` of the core's print report (#3066): how `money` and `medium` write
    /// amounts and days in this locale (separators, symbol position, day pattern, language).
    function reportFormat() {
        // "1.234,56 €" / "€1,234.56": where the symbol stands and what parts it from the digits
        const s = Number(1).toLocaleCurrencyString(locale, "¤")
        const at = s.indexOf("¤")
        const digits = s.match(/\d(?:.*\d)?/)
        const before = at >= 0 && digits && at < digits.index
        const separator = at < 0 || !digits ? "\u00a0"
                        : before ? s.slice(at + 1, digits.index) : s.slice(digits.index + digits[0].length, at)
        return { decimal_separator: locale.decimalPoint, grouping_separator: locale.groupSeparator,
                 symbol_before: !!before, symbol_separator: separator,
                 date_pattern: pattern("dd.MM.yyyy"), language: locale.name.split("_")[0] || "de" }
    }
    /// "+1.234,56 €" for inflows.
    function signed(cents) { return cents > 0 ? "+" + money(cents) : money(cents) }
    function plain(cents) { return Number(cents / 100).toLocaleString(locale, "f", 2).replace("-", "−") }
    function clipboard(cents) { return plain(cents).replace("−", "-") }

    function date(iso) {
        if (!iso) return null
        const p = iso.split("-")
        return new Date(Number(p[0]), Number(p[1]) - 1, Number(p[2]))
    }
    function iso(d) {
        const pad = n => (n < 10 ? "0" : "") + n
        return d.getFullYear() + "-" + pad(d.getMonth() + 1) + "-" + pad(d.getDate())
    }
    function medium(s) { const d = date(s); return d ? d.toLocaleDateString(locale, pattern("dd.MM.yyyy")) : s }
    function longDate(s) { const d = date(s); return d ? d.toLocaleDateString(locale, pattern("dddd, d. MMMM yyyy")) : s }
    function shortDay(d) { return d.toLocaleDateString(locale, pattern("d. MMM")) }

    /// "Heute, 9. November" / "Gestern, 8. November" / "Montag, 2. November" (+ year if not this year).
    function dayHeader(s) {
        const d = date(s)
        if (!d) return s
        const now = new Date()
        const today = new Date(now.getFullYear(), now.getMonth(), now.getDate())
        const dm = d.toLocaleDateString(locale, pattern(d.getFullYear() === now.getFullYear() ? "d. MMMM" : "d. MMMM yyyy"))
        const diff = Math.round((today - d) / 86400000)
        if (diff === 0) return qsTr("Heute, %1").arg(dm)
        if (diff === 1) return qsTr("Gestern, %1").arg(dm)
        return d.toLocaleDateString(locale, "dddd") + ", " + dm
    }

    /// RelativeDateTimeFormatter (.full): "vor 1 Stunde".
    function relative(unix) {
        const secs = Math.max(0, Date.now() / 1000 - unix)
        const units = [[31536000, qsTr("vor 1 Jahr"), qsTr("vor %1 Jahren")], [2592000, qsTr("vor 1 Monat"), qsTr("vor %1 Monaten")],
                       [604800, qsTr("vor 1 Woche"), qsTr("vor %1 Wochen")], [86400, qsTr("vor 1 Tag"), qsTr("vor %1 Tagen")],
                       [3600, qsTr("vor 1 Stunde"), qsTr("vor %1 Stunden")], [60, qsTr("vor 1 Minute"), qsTr("vor %1 Minuten")]]
        for (const u of units) {
            const n = Math.floor(secs / u[0])
            if (n >= 1) return n === 1 ? u[1] : u[2].arg(n)
        }
        return qsTr("gerade eben")
    }

    /// "DE12 3456 …" in blocks of four.
    function iban(s) { return (s || "").replace(/\s+/g, "").replace(/(.{4})/g, "$1 ").trim() }

    /// Search folding: ignores case and diacritics ("Lebensmittel" ≈ "lebensmittel", "Café" ≈ "cafe").
    function fold(s) { return String(s).normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase() }
    function percent(x) { return Math.round(x * 100) + " %" }

    /// Money.parseCents: "280.000,50" / "280,000.50" / "280000.5" → cents (null if invalid).
    /// Both separators: the last one is decimal. One kind: grouping if every group after it has 3 digits.
    function parseCents(input) {
        // U+2212 is the minus `plain` writes, so a prefilled amount parses again
        const t = (input || "").replace(/[€\s']/g, "").replace(/−/g, "-")
        if (t === "") return null
        const used = new Set(t.split("").filter(c => c === "." || c === ","))
        let n = t
        if (used.size === 2) {
            const last = Math.max(t.lastIndexOf("."), t.lastIndexOf(","))
            const dec = t[last], grp = dec === "," ? "." : ","
            n = t.split(grp).join("").replace(dec, ".")
        } else if (used.size === 1) {
            const sep = [...used][0]
            const groups = t.split(sep)
            const localeGrouping = locale.groupSeparator
            const isGrouping = (sep === localeGrouping || groups.length > 2) && groups.slice(1).every(g => g.length === 3)
            n = isGrouping ? groups.join("") : groups.join(".")
        }
        if (!/^-?\d+(\.\d+)?$/.test(n)) return null
        const [i, f] = n.split(".")
        const frac = ((f || "") + "00").slice(0, 2)
        const rest = (f || "").slice(2)
        let cents = Math.abs(parseInt(i, 10)) * 100 + parseInt(frac, 10) + (rest && rest[0] >= "5" ? 1 : 0)
        return n.startsWith("-") ? -cents : cents
    }
    /// ByteCountFormatter(countStyle: .file): powers of 1000, "345 Byte", "12 KB", "1,5 MB", "1,23 GB".
    function byteCount(n) {
        if (n === 0) return qsTr("Null KB")
        if (n < 1000) return n + " Byte"
        if (n < 1e6) return Math.round(n / 1e3) + " KB"
        if (n < 1e9) return Number(n / 1e6).toLocaleString(locale, "f", 1) + " MB"
        return Number(n / 1e9).toLocaleString(locale, "f", 2) + " GB"
    }
    /// A count with grouping: 4820 -> "4.820".
    function count(n) { return Number(n).toLocaleString(locale, "f", 0) }
    /// "2012–2026" (or one year) for an import preview's date range; null without one.
    function yearSpan(p) {
        if (!p || !p.date_range_start || !p.date_range_end) return null
        const a = p.date_range_start.slice(0, 4), b = p.date_range_end.slice(0, 4)
        return a === b ? a : a + "–" + b
    }
    /// PercentText.ppm: "4,99" / "4.99" / "4,99 %" -> 49900 (millionths); null for anything else.
    function percentPpm(input) {
        const t = (input || "").replace(/[%\s]/g, "").replace(/,/g, ".")
        if (!/^[-+]?(\d+\.?\d*|\.\d+)$/.test(t)) return null
        return Math.round(Number(t) * 10000)
    }
    /// PercentText.format: 49900 -> "4,99" (2 to 3 fraction digits, the user's locale).
    function percentText(ppm) {
        const s = Number(ppm / 10000).toLocaleString(locale, "f", 3)
        const dec = locale.decimalPoint
        return s.endsWith("0") && s.indexOf(dec) >= 0 ? s.slice(0, -1) : s
    }
    /// "Jun 26" (DateText.monthLabel) for "2026-06".
    function monthLabel(ym) { const d = date(ym + "-01"); return d ? d.toLocaleDateString(locale, "MMM yy") : ym }
}
