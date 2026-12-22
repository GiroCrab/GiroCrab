pragma Singleton
import QtQuick

// DepotMetrics.swift › DepotPlans and DepotPlansHeader.swift › DepotPlans / DepotPlanFigures (#3019): the
// months the "Sparpläne" tab of a depot covers, its paging and the figures of its header line. The tab
// follows the depot's period (DepotState.depotPeriodRange): no paging window of its own.
// Layout: docs/DEPOT_UND_VERMOEGEN_UI.md › Sparpläne.
QtObject {
    /// The months for `depot_savings_plans`: from the period's first to its last month (open start: the
    /// month of the first activity, open or future end: this month), at most `maxMonths`, and how many
    /// months before this month the window ends. { months, endOffset }
    function window(from, to, earliest, now, maxMonths) {
        const max = maxMonths || 120
        const today = now || new Date()
        const current = today.getFullYear() * 12 + today.getMonth()
        const index = s => {
            if (!s || s.length < 7) return null
            const y = Number(s.slice(0, 4)), m = Number(s.slice(5, 7))
            return isNaN(y) || isNaN(m) ? null : y * 12 + m - 1
        }
        const toIndex = index(to)
        const end = Math.min(toIndex !== null ? toIndex : current, current)
        const fromIndex = index(from) !== null ? index(from) : index(earliest)
        const start = Math.min(Math.max(fromIndex !== null ? fromIndex : end, end - max + 1), end)
        return { months: end - start + 1, endOffset: current - end }
    }
    /// The earliest booking month of the activities ("YYYY-MM-DD"), for an open start.
    function earliest(transactions) {
        let first = null
        for (const t of transactions) if (t.booking_date && t.booking_date.length >= 7 && (first === null || t.booking_date < first)) first = t.booking_date
        return first
    }
    /// Identifies a period ([from, to]) for comparing.
    function key(range) { return (range[0] || "") + "…" + (range[1] || "") }

    /// One page of the plans grid: `size` months ending `back` months before the period's last month
    /// (clamped to the period, returned as `back`), and whether there are earlier or later months to page to.
    /// { shown, back, earlier, later }
    function page(months, size, back) {
        const n = Math.max(Math.min(size, months.length), 0)
        const b = Math.min(Math.max(back, 0), months.length - n)
        const end = months.length - b
        return { shown: months.slice(end - n, end), back: b, earlier: end - n > 0, later: b > 0 }
    }

    /// DepotPlans.matching: the plans whose security matches the search (name, ISIN or WKN); the total of
    /// the active ones follows.
    function matching(dashboard, query) {
        const q = query.trim().toLowerCase()
        if (q === "") return dashboard
        const plans = dashboard.plans.filter(p => [p.merchant.name, p.merchant.isin, p.merchant.wkn]
                                                    .some(s => !!s && s.toLowerCase().indexOf(q) >= 0))
        return Object.assign({}, dashboard, { plans: plans,
                                              total_monthly_cents: plans.filter(p => p.active).reduce((t, p) => t + p.monthly_cents, 0) })
    }

    /// DepotPlanFigures: what the plans of the period add up to.
    /// { investedCents, months, executedMonths, pausedMonths, activePlans, monthlyCents, averageCents }
    function figures(d) {
        const f = { investedCents: 0, months: d.months.length, executedMonths: 0, pausedMonths: 0,
                    activePlans: d.plans.filter(p => p.active).length, monthlyCents: d.total_monthly_cents, averageCents: 0 }
        const ran = {}
        for (const plan of d.plans) {
            const amounts = plan.executions.map(e => e.amount_cents)
            f.investedCents += amounts.reduce((t, a) => t + a, 0)
            for (const e of plan.executions) if (e.amount_cents > 0) ran[e.month] = true
            // skipped runs: months without a run between a plan's first and last run in the window
            const first = amounts.findIndex(a => a > 0)
            let last = -1
            for (let i = amounts.length - 1; i >= 0 && last < 0; i--) if (amounts[i] > 0) last = i
            if (first >= 0) f.pausedMonths += amounts.slice(first, last + 1).filter(a => a <= 0).length
        }
        f.executedMonths = Object.keys(ran).length
        f.averageCents = average(f.investedCents, f.months)
        return f
    }
    /// Paid in ÷ months of the period (months without a run count too), rounded half away from zero to the
    /// cent (7.250,00 € in 12 months: 604,17 €).
    function average(cents, months) {
        if (months <= 0) return 0
        const q = Math.trunc(cents / months), r = cents - q * months
        return 2 * Math.abs(r) >= months ? q + Math.sign(cents) : q
    }
    /// "1.250,00 € monatlich · Ø 604,17 € je Monat im Zeitraum · 12 von 12 Monaten mit Ausführung · 1× ausgesetzt · 2 aktive Pläne"
    function detail(f, money) {
        let executed = f.months === 1 ? qsTr("%1 von 1 Monat mit Ausführung").arg(f.executedMonths)
                                      : qsTr("%1 von %2 Monaten mit Ausführung").arg(f.executedMonths).arg(f.months)
        if (f.pausedMonths > 0) executed += " · " + qsTr("%1× ausgesetzt").arg(f.pausedMonths)
        return [qsTr("%1 monatlich").arg(money(f.monthlyCents)), qsTr("Ø %1 je Monat im Zeitraum").arg(money(f.averageCents)),
                executed, qsTr("%1 aktive Pläne").arg(f.activePlans)].join(" · ")
    }

    // MARK: header chart and share card (DepotPlansChart / DepotPlanShareCard)

    /// The paid-in amount of each month, stacked by plan (its index in the depot's list keeps its colour).
    /// [{ month, parts: [{ plan, cents }], total }]
    function monthBars(d) {
        return d.months.map(m => {
            const parts = []
            d.plans.forEach((p, i) => {
                const e = p.executions.find(x => x.month === m)
                if (e && e.amount_cents > 0) parts.push({ plan: i, cents: e.amount_cents })
            })
            return { month: m, parts: parts, total: parts.reduce((t, x) => t + x.cents, 0) }
        })
    }
    /// The value axis: about three round steps from 0 over `maxCents`, a whole unit at least (the labels
    /// show whole amounts). { top, ticks }
    function axis(maxCents) {
        if (!(maxCents > 0)) return { top: 100, ticks: [0, 100] }
        const raw = maxCents / 3
        const mag = Math.pow(10, Math.floor(Math.log10(raw)))
        const step = Math.max(100, [1, 2, 2.5, 5, 10].map(f => f * mag).find(st => st >= raw) || 10 * mag)
        const ticks = []
        let v = 0
        for (; v < maxCents; v += step) ticks.push(v)
        ticks.push(v)
        return { top: v, ticks: ticks }
    }
    /// How the monthly rate splits over the active plans: [{ plan, name, cents, percent }].
    function shares(d) {
        const active = []
        d.plans.forEach((p, i) => { if (p.active && p.monthly_cents > 0) active.push({ plan: i, name: p.merchant.name, cents: p.monthly_cents }) })
        const total = Math.max(active.reduce((t, x) => t + x.cents, 0), 1)
        return active.map(x => Object.assign(x, { percent: x.cents * 100 / total }))
    }
}
