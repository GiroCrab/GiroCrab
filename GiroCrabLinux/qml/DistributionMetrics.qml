pragma Singleton
import QtQuick

// DistributionMetrics.swift (#3070): what the distributions view shows, computed from the core's
// summaries (`distribution_summary`) and the depots' activities. Only booked payments: nothing is
// estimated. Sums never mix currencies (#569): the figures and the table are in one currency (euro;
// the other one when nothing was paid in euro), the others stand apart. Design: docs/AUSSCHUETTUNGEN_UI.md.
QtObject {
    /// DistributionYears.maxShown: the most years the chips offer.
    readonly property int maxShown: 5

    // MARK: DistributionData (`all`: every payment, `period`: the chosen year or everything;
    // each a [DistributionCurrency] as the core returns it, euro first)

    /// The currency of the figures and the table: euro if anything was ever paid in euro.
    function currency(all) { return all.length ? all[0].currency : "EUR" }
    function primary(list, cur) { return list.find(c => c.currency === cur) || null }
    /// Years with a payment in any currency, oldest first.
    function years(all) {
        const seen = {}
        for (const c of all) for (const m of c.months) seen[Number(m.month.slice(0, 4))] = true
        return Object.keys(seen).map(Number).sort((a, b) => a - b)
    }
    /// Net per month (`YYYY-MM`) in `cur`.
    function netByMonth(all, cur) {
        const out = {}
        const p = primary(all, cur)
        for (const m of p ? p.months : []) out[m.month] = (out[m.month] || 0) + m.amounts.net_cents
        return out
    }
    function monthKey(year, month) { return String(year).padStart(4, "0") + "-" + String(month).padStart(2, "0") }
    /// Net of a calendar year in `cur`.
    function netOfYear(byMonth, year) {
        let sum = 0
        for (let m = 1; m <= 12; m++) sum += byMonth[monthKey(year, m)] || 0
        return sum
    }
    /// Net per year of every other currency: [{ currency, byYear: { "2025": cents } }].
    function otherCurrencyYears(all, cur) {
        return all.filter(c => c.currency !== cur).map(c => {
            const byYear = {}
            for (const m of c.months) { const y = m.month.slice(0, 4); byYear[y] = (byYear[y] || 0) + m.amounts.net_cents }
            return { currency: c.currency, byYear: byYear }
        })
    }

    // MARK: periods (ISO days; nothing after `today` counts)

    function iso(d) { return Qt.formatDate(d, "yyyy-MM-dd") }
    /// DistributionRange.bounds: a calendar year up to today; null = everything ("" = the core's open start).
    function bounds(year, today) {
        const last = iso(today)
        if (year === null) return { from: "", to: last }
        const end = year + "-12-31"
        return { from: year + "-01-01", to: end < last ? end : last }
    }
    /// DistributionGrowth.spans: in the running year 1 January up to today against 1 January up to the same
    /// day a year earlier (29 February: the 28th), else the whole year against the whole year before.
    function growthSpans(year, today) {
        if (year !== today.getFullYear())
            return { now: bounds(year, today), before: bounds(year - 1, today), toDate: false }
        const ago = new Date(today.getFullYear() - 1, today.getMonth(), today.getDate())
        if (ago.getMonth() !== today.getMonth()) ago.setDate(0)   // 29 February → 28 February
        return { now: { from: year + "-01-01", to: iso(today) }, before: { from: (year - 1) + "-01-01", to: iso(ago) }, toDate: true }
    }
    /// DistributionGrowth.make: the change in percent; null without a payment before.
    function growth(now, before) { return before > 0 ? (now / before - 1) * 100 : null }
    /// Months of `year` begun by `today`: up to the current one in the running year, else all twelve.
    function monthsBegun(year, today) { return year === today.getFullYear() ? today.getMonth() + 1 : 12 }
    /// monthsCovered: months begun in the period, of `year` or (null) from January of `firstYear` on.
    function monthsCovered(year, firstYear, today) {
        const from = year !== null ? year : firstYear
        if (from === null || from === undefined || from > today.getFullYear()) return 0
        let n = 0
        for (let y = from; y <= (year !== null ? year : today.getFullYear()); y++) n += monthsBegun(y, today)
        return n
    }
    /// The years of the chips: the newest five with payments, and a chosen older one.
    function chipYears(all, chosen) {
        const ys = years(all)
        const shown = ys.slice(Math.max(0, ys.length - maxShown))
        if (chosen !== null && shown.indexOf(chosen) < 0 && ys.indexOf(chosen) >= 0) shown.unshift(chosen)
        return shown
    }

    // MARK: texts

    function payments(n) { return n === 1 ? qsTr("1 Zahlung") : qsTr("%1 Zahlungen").arg(n) }
    /// DistributionRhythm.adverb ("" for a single payment)
    function rhythmAdverb(r) {
        switch (r) {
        case "Monthly": return qsTr("monatlich")
        case "Quarterly": return qsTr("quartalsweise")
        case "SemiAnnual": return qsTr("halbjährlich")
        case "Annual": return qsTr("jährlich")
        case "Irregular": return qsTr("unregelmäßig")
        }
        return ""
    }
    /// paymentsLine: "Bisher 3 Zahlungen (quartalsweise)"; `running` while more may still be booked in the period.
    function paymentsLine(count, rhythm, running) {
        let line = payments(count)
        if (running) line = qsTr("Bisher %1").arg(line)
        const adverb = rhythmAdverb(rhythm)
        return adverb ? line + " (" + adverb + ")" : line
    }
    /// The core's key of a security: ISIN, else WKN, else name.
    function securityKey(isin, wkn, name) { return isin || wkn || name || "" }
    /// The newest payment of a security in `cur` among the activities up to `until` (ISO day), for
    /// "Zuletzt …"; a payment booked ahead of that day is not in the summary either.
    function newestPayment(transactions, key, cur, until) {
        let newest = null
        for (const t of transactions)
            if (t.direction === "Dividend" && t.currency === cur && securityKey(t.isin, t.wkn, t.name) === key
                && t.booking_date <= until && (!newest || t.booking_date > newest.booking_date)) newest = t
        return newest
    }
    /// DistributionPayment.perShare: gross by quantity first, else the stored price.
    function perShare(t) {
        if (t.quantity > 0) return Math.round(t.value_cents / t.quantity)
        return t.price_cents > 0 ? t.price_cents : null
    }
}
