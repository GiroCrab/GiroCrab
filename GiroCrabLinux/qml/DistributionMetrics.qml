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

    // MARK: charts (DistributionBar, DistributionMonthBar, DistributionYears)

    /// DistributionBar.restKey: the securities folded into "Übrige".
    readonly property string restKey: "\u0001rest"
    /// DistributionYears.span: five years at most, from the first payment on, up to the running year, or up
    /// to the last payment when that is so long ago that only empty years would show. A chosen year with
    /// payments before them moves the window back to it. Empty without payments.
    function span(yearList, currentYear, chosen) {
        if (!yearList.length) return []
        const first = yearList[0], last = yearList[yearList.length - 1]
        let end = currentYear - last < maxShown ? Math.max(last, currentYear) : last
        let start = Math.max(first, end - maxShown + 1)
        if (chosen !== null && chosen !== undefined && chosen < start && yearList.indexOf(chosen) >= 0) {
            start = chosen
            end = Math.min(end, chosen + maxShown - 1)
        }
        const out = []
        for (let y = start; y <= end; y++) out.push(y)
        return out
    }
    /// DistributionYears.shown: the picked years inside `spanYears`, else the newest three; a chosen year always.
    function shownYears(pick, spanYears, chosen) {
        let shown = (pick || spanYears.slice(-3)).filter(y => spanYears.indexOf(y) >= 0)
        if (!shown.length) shown = spanYears.slice(-3)
        if (chosen !== null && chosen !== undefined && spanYears.indexOf(chosen) >= 0 && shown.indexOf(chosen) < 0) shown.push(chosen)
        return shown.sort((a, b) => a - b)
    }
    /// A year switched on or off in the months chart; the last one shown stays.
    function toggledYears(shown, year) {
        if (shown.indexOf(year) < 0) return shown.concat([year]).sort((a, b) => a - b)
        return shown.length > 1 ? shown.filter(y => y !== year) : shown
    }
    /// DistributionYears.color: the index of a year's hue, the newest year first; a year keeps it while
    /// others are switched on or off.
    function yearHue(year, newest, hues) { return Math.max(0, newest - year) % hues }
    /// DistributionBar.years: one bar per year of `span`, net in `cur`, stacked by security: the five
    /// largest over these years by name (largest first), the rest as `restKey`.
    /// { bars: [{ id: "2026", year, parts: [{ key, cents }], total }], named: [key] }
    function yearBars(all, cur, spanYears) {
        const p = primary(all, cur)
        const inSpan = {}
        for (const y of spanYears) inSpan[String(y)] = true
        const cells = (p && p.cells ? p.cells : []).filter(c => inSpan[c.month.slice(0, 4)])
        // without a prototype: a security named only "constructor" must not read an inherited function
        const byKey = Object.create(null)
        for (const c of cells) byKey[c.security_key] = (byKey[c.security_key] || 0) + c.amounts.net_cents
        const named = Object.keys(byKey).sort((a, b) => byKey[a] !== byKey[b] ? byKey[b] - byKey[a] : (a < b ? -1 : a > b ? 1 : 0)).slice(0, 5)
        const sums = Object.create(null)
        for (const c of cells) {
            const y = c.month.slice(0, 4), k = named.indexOf(c.security_key) >= 0 ? c.security_key : restKey
            sums[y] = sums[y] || Object.create(null)
            sums[y][k] = (sums[y][k] || 0) + c.amounts.net_cents
        }
        const order = named.concat([restKey])
        const bars = spanYears.map(y => {
            const parts = order.filter(k => sums[String(y)] && sums[String(y)][k] !== undefined).map(k => ({ key: k, cents: sums[String(y)][k] }))
            return { id: String(y), year: y, parts: parts, total: parts.reduce((t, x) => t + x.cents, 0) }
        })
        return { bars: bars, named: named }
    }
    /// The value axis of both charts: about three round steps from 0 over `maxCents`, in whole units (a step
    /// is one unit at least, so every label is a whole amount). A negative net (a fee above the payment)
    /// takes the axis below zero in the same steps down to `minCents`.
    function axisTicks(maxCents, minCents) {
        const low = minCents < 0 ? -minCents : 0
        const span = Math.max(maxCents > 0 ? maxCents : 0, low)
        if (!(span > 0)) return { top: 100, bottom: 0, ticks: [0] }
        const raw = span / 3
        const mag = Math.pow(10, Math.floor(Math.log10(raw)))
        const step = Math.max(100, [1, 2, 2.5, 5, 10].map(f => f * mag).find(st => st >= raw) || 10 * mag)
        const ticks = []
        let b = 0
        while (b > -low) b -= step
        let v = b
        for (; v < maxCents || v <= 0; v += step) ticks.push(v)
        if (maxCents > 0) ticks.push(v)
        return { top: ticks[ticks.length - 1] > 0 ? ticks[ticks.length - 1] : (b < 0 ? 0 : 100), bottom: b, ticks: ticks }
    }

    // MARK: payments (DistributionPayment): the booked dividends themselves, for the months and the chosen month

    function netOf(t) { return t.value_cents - t.taxes_cents - t.fees_cents }
    function byNetThenName(a, b) {
        const d = netOf(b) - netOf(a)
        return d !== 0 ? d : (a.name < b.name ? -1 : a.name > b.name ? 1 : 0)
    }
    /// DistributionPayment.byMonth: the payments of `year` per month (index 0 = January), every currency,
    /// largest net first.
    function paymentsByMonth(year, list) {
        const out = [[], [], [], [], [], [], [], [], [], [], [], []]
        const prefix = String(year) + "-"
        for (const t of list)
            if (t.direction === "Dividend" && t.booking_date.indexOf(prefix) === 0) out[Number(t.booking_date.slice(5, 7)) - 1].push(t)
        return out.map(m => m.sort(byNetThenName))
    }
    /// Net per currency, `cur` first, the others by name: amounts of different currencies are never added up.
    function netByCurrency(list, cur) {
        const sums = {}
        for (const t of list) sums[t.currency] = (sums[t.currency] || 0) + netOf(t)
        return Object.keys(sums).sort((a, b) => a === cur ? -1 : b === cur ? 1 : (a < b ? -1 : a > b ? 1 : 0))
                     .map(c => ({ currency: c, cents: sums[c] }))
    }
    function dayNumber(iso) { return Math.round(Date.UTC(Number(iso.slice(0, 4)), Number(iso.slice(5, 7)) - 1, Number(iso.slice(8, 10))) / 86400000) }
    /// DistributionPayment.month: the payments of `month` (`YYYY-MM`), largest net first, each with its
    /// amount per share and the change of that amount against the payment of the same security about a
    /// year earlier (the closest day within a month of it). One event per security, currency and day:
    /// the bookings of one depot add up (regular and special payment), several depots paid the same per share.
    /// [{ t, perShare, change }]
    function monthPayments(month, list) {
        const paid = list.filter(t => t.direction === "Dividend" && t.booking_date !== "")
        const events = {}
        const byDepot = {}
        for (const t of paid) {
            const k = securityKey(t.isin, t.wkn, t.name) + "|" + t.currency + "|" + t.booking_date + "|" + t.account_id
            byDepot[k] = byDepot[k] || []
            byDepot[k].push(t)
        }
        for (const k of Object.keys(byDepot)) {
            const shares = byDepot[k].map(perShare)
            if (shares.some(x => x === null)) continue
            const parts = k.split("|"), ev = parts[0] + "|" + parts[1], day = parts[2]
            events[ev] = events[ev] || {}
            const sum = shares.reduce((a, b) => a + b, 0)
            events[ev][day] = Math.max(events[ev][day] === undefined ? -Infinity : events[ev][day], sum)
        }
        return paid.filter(t => t.booking_date.indexOf(month + "-") === 0).sort(byNetThenName).map(t => {
            const days = events[securityKey(t.isin, t.wkn, t.name) + "|" + t.currency] || {}
            const now = days[t.booking_date]
            let change = null
            if (now !== undefined) {
                const y = Number(t.booking_date.slice(0, 4)) - 1
                let target = String(y) + t.booking_date.slice(4)
                if (target.slice(5) === "02-29") target = String(y) + "-02-28"
                const tn = dayNumber(target)
                let best = null
                for (const d of Object.keys(days)) {
                    const dist = Math.abs(dayNumber(d) - tn)
                    if (dist <= 30 && (best === null || dist < best.dist || (dist === best.dist && d < best.day))) best = { day: d, dist: dist }
                }
                const before = best ? days[best.day] : 0
                if (best && before > 0) change = (now / before - 1) * 100
            }
            return { t: t, perShare: perShare(t), change: change }
        })
    }
    /// The month the chart picks in its group of month `m` (1…12): of the chosen year when shown, else of
    /// the newest shown year that paid then, else of the newest shown year.
    function pickedInChart(m, chosen, visible, byMonth) {
        if (!visible.length) return null
        let y = chosen !== null && visible.indexOf(chosen) >= 0 ? chosen : null
        for (let i = visible.length - 1; y === null && i >= 0; i--) if (byMonth[monthKey(visible[i], m)] !== undefined) y = visible[i]
        return monthKey(y === null ? visible[visible.length - 1] : y, m)
    }

    // MARK: yields (DistributionYield): gross of the last twelve months against the positions' value and cost

    /// DistributionRange.lastTwelveMonths: the day after one year ago up to `today` (29 February: from 1 March).
    function lastTwelveMonths(today) {
        const y = today.getFullYear(), m = today.getMonth(), d = today.getDate()
        const ago = new Date(y - 1, m, d)
        // a year before 29 February is 28 February
        if (ago.getMonth() !== m) ago.setDate(0)
        ago.setDate(ago.getDate() + 1)
        return { from: iso(ago), to: iso(today) }
    }
    /// { current, onCost } in percent, each null without a base or without payments.
    function yieldOf(grossCents, valueCents, costCents) {
        return { current: valueCents > 0 && grossCents > 0 ? grossCents / valueCents * 100 : null,
                 onCost: costCents > 0 && grossCents > 0 ? grossCents / costCents * 100 : null }
    }
    /// DistributionYield.positions: value and cost per security key (the core's key: ISIN, else WKN, else
    /// name). The cost is null as soon as one of its positions has none: a yield on part of the cost would
    /// be too high. `gainOf(asset)` gives { costCents } or null (DepotMetrics.assetGain).
    function yieldPositions(assets, gainOf) {
        const out = {}
        for (const a of assets) {
            const h = a.holding, k = securityKey(h.isin, h.wkn, h.name), g = gainOf(a)
            const old = out[k] || { value: 0, cost: 0 }
            out[k] = { value: old.value + h.value_cents, cost: old.cost === null || !g ? null : old.cost + g.costCents }
        }
        return out
    }
    /// The yield of all positions together: { current, onCost } (on cost only when every position knows its cost).
    function totalYield(grossCents, positions) {
        let value = 0, cost = 0
        for (const k of Object.keys(positions)) {
            value += positions[k].value
            cost = cost === null || positions[k].cost === null ? null : cost + positions[k].cost
        }
        return yieldOf(grossCents, value, cost === null ? 0 : cost)
    }
    /// DistributionYield.positionsCover: whether the positions stand for every depot whose payments count;
    /// a yield on the value of only some of them would be too high. A depot without positions passes only
    /// when it holds nothing; at a Stichtag it also must not have paid in the twelve months before, its
    /// value then being unknown. Depots whose positions do not add up to their total (`incomplete`) never pass.
    /// depots: [{ id, balance_cents }], positions: { id: [asset] }
    function positionsCover(depots, positions, transactions, stichtag, incomplete) {
        if (depots.some(d => incomplete[d.id])) return false
        const window = stichtag !== "" ? lastTwelveMonths(new Date(Number(stichtag.slice(0, 4)), Number(stichtag.slice(5, 7)) - 1, Number(stichtag.slice(8, 10)))) : null
        return depots.every(d => {
            if ((positions[d.id] || []).length) return true
            if (d.balance_cents !== 0) return false
            if (!window) return true
            return !transactions.some(t => t.account_id === d.id && t.direction === "Dividend" && t.booking_date >= window.from && t.booking_date <= window.to)
        })
    }
}
