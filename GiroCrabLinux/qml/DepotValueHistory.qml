pragma Singleton
import QtQuick

// DepotValueHistory.swift (#578, #761): the value history of securities depots for the chart
// (`depot_value_history`). Pure: the period filter, the segments and the coverage note live
// here, without a view. A point is { date: "YYYY-MM-DD", value_cents, covered_depots, total_depots,
// coverage_changed }.
QtObject {
    /// How far back the view asks the core; the period then cuts what it shows.
    readonly property int lookbackDays: 3650

    /// chartContent(_:period:): the header chart of all `points` cut to `period` ([from, to],
    /// ISO days, null = open), or why there is none.
    function chartContent(points, period) {
        if (!points || points.length === 0)
            return { kind: "unavailable", text: qsTr("Noch kein Verlauf: der Wert wird ab dem ersten Abruf festgehalten") }
        const from = period ? period[0] : null, to = period ? period[1] : null
        return { kind: "depot", points: inPeriod(points, from, to), from: from, to: to }
    }

    /// points(_:from:to:): the points inside from…to (ISO dates, null = open), oldest first.
    /// The core sends `YYYY-MM-DD`, so the comparison is a plain string comparison.
    function inPeriod(all, from, to) {
        return all.filter(p => (!from || p.date >= from) && (!to || p.date <= to))
    }

    /// DepotValueSegment.isPartial: not every depot had a value, the line is dashed.
    function isPartial(segment) {
        return segment.length > 0 && segment[0].covered_depots < segment[0].total_depots
    }

    /// Two points share a coverage regime when both are fully covered (even if an archived depot
    /// left `total_depots`, #2781) or have the exact same partial coverage.
    function sameCoverage(a, b) {
        const aFull = a.total_depots > 0 && a.covered_depots === a.total_depots
        const bFull = b.total_depots > 0 && b.covered_depots === b.total_depots
        if (aFull && bFull) return true
        return a.covered_depots === b.covered_depots && a.total_depots === b.total_depots
    }

    /// isBreak(_:_:): the line breaks between two consecutive points: the coverage changes (also at
    /// the same count, when other depots stand behind the sum: coverage_changed), or days are
    /// missing after a partial sum. A sum over depots has a point per day and leaves out only
    /// the days on which no depot had a value (#2781); a series that is sparse by nature (a
    /// position's history) is always fully covered and stays one line.
    function isBreak(prev, next) {
        if (next.coverage_changed || !sameCoverage(prev, next)) return true
        if (prev.covered_depots >= prev.total_depots) return false
        const day = iso => { const p = iso.split("-"); return Date.UTC(Number(p[0]), Number(p[1]) - 1, Number(p[2])) / 86400000 }
        return day(next.date) - day(prev.date) > 1
    }

    /// valued(_:): the points that have a value. A day on which no depot was covered (an unpriced
    /// crypto holding) is unknown, not 0: it is neither drawn nor read out. A covered 0 stays.
    function valued(points) {
        return points.filter(p => p.covered_depots > 0)
    }

    /// segments(_:): splits the points wherever the line breaks (isBreak). Takes every point of the
    /// period: thinning comes after it (drawnSegments), it would hide the missing days. A day
    /// without a value (valued) is in no stretch, it only ends the one before it.
    function segments(points) {
        const result = []
        let prev = null
        for (const p of points) {
            if (p.covered_depots > 0) {
                if (result.length && prev && !isBreak(prev, p)) result[result.length - 1].push(p)
                else result.push([p])
            }
            prev = p
        }
        return result
    }

    /// assetPoints(_:): value series of Sachwerte (DailyBalance) as chart points: full coverage,
    /// the leading days on which nothing was held yet (value 0) cut away.
    function assetPoints(balances) {
        const first = balances.findIndex(b => b.balance_cents !== 0)
        if (first < 0) return []
        return balances.slice(first).map(b => ({ date: b.date, value_cents: b.balance_cents, covered_depots: 1, total_depots: 1 }))
    }

    /// drawn(_:maxPoints:): equal values in a row collapse into the first of them (lossless for a
    /// step line); a series still longer than `maxPoints` keeps every n-th point. The first and the
    /// last point and both ends of every coverage run always stay: the line reaches the last day,
    /// and a dashed partial stretch keeps its length next to a full one.
    function drawn(points, maxPoints) {
        const max = maxPoints === undefined ? 900 : maxPoints
        const runEnd = i => i === points.length - 1 || !sameCoverage(points[i], points[i + 1])
        const collapsed = []
        points.forEach((p, i) => {
            const last = collapsed.length ? collapsed[collapsed.length - 1] : null
            if (last && last.value_cents === p.value_cents && sameCoverage(last, p) && !runEnd(i)) return
            collapsed.push(p)
        })
        if (collapsed.length <= max || max <= 2) return collapsed
        const boundary = i => i === 0 || i === collapsed.length - 1
                              || !sameCoverage(collapsed[i - 1], collapsed[i]) || !sameCoverage(collapsed[i], collapsed[i + 1])
        const step = Math.ceil(collapsed.length / max)
        return collapsed.filter((p, i) => i % step === 0 || boundary(i))
    }

    /// drawnSegments(_:maxPoints:): the stretches the chart draws: split first, then each one
    /// thinned on its own (drawn), so every stretch keeps its first and last day.
    function drawnSegments(points, maxPoints) {
        return segments(points).map(segment => drawn(segment, maxPoints))
    }

    /// The one note under every depot value chart (depot view and Vermögen).
    readonly property string footnote: qsTr("Wertänderung, keine Rendite: Käufe, Verkäufe und Übertragungen verändern den Wert.")

    /// value(on:in:): the point that holds on `day` (ISO): the last one up to it.
    function valueOn(day, points) {
        for (let i = points.length - 1; i >= 0; i--) if (points[i].date <= day) return points[i]
        return null
    }

    /// hoveredPoint(on:in:): null past the last point, inside an omitted gap (#2781) or on a day
    /// without a value (valued).
    function hoveredOn(day, points) {
        if (!points.length || day > points[points.length - 1].date) return null
        let idx = -1
        for (let i = points.length - 1; i >= 0; i--) if (points[i].date <= day) { idx = i; break }
        if (idx < 0) return null
        const prev = points[idx]
        if (!(prev.covered_depots > 0)) return null
        if (prev.date < day && idx + 1 < points.length && isBreak(prev, points[idx + 1])) return null
        return prev
    }

    /// change(of:since:): the change since the first point of the period, only between days with
    /// the same coverage (when another depot joined or left, the difference includes that depot's
    /// value, not a gain). { cents, percent (null when the start value is not positive) } or null.
    function change(point, first) {
        if (point.covered_depots !== first.covered_depots || point.total_depots !== first.total_depots) return null
        const cents = point.value_cents - first.value_cents
        return { cents: cents, percent: first.value_cents > 0 ? cents / first.value_cents * 100 : null }
    }

    /// change(of:in:): the change of `point` since the first of `points`, like `change`, and only
    /// within the first unbroken stretch: across days without a value (isBreak) it is no gain.
    function changeIn(point, points) {
        for (let i = 1; i < points.length && points[i - 1].date < point.date; i++)
            if (isBreak(points[i - 1], points[i])) return null
        return points.length ? change(point, points[0]) : null
    }

    /// percentChange(_:) (#2908): the change of every valued point since the first of the period, in
    /// percent, by ISO day. A new stretch (another depot joins, days without a value) continues from
    /// where the previous one ended, so a joining depot's value is no jump: the line shows how the value
    /// moved, never a return. null when a stretch starts at zero or below.
    function percentChange(points) {
        const out = {}
        let factor = 1
        for (const seg of segments(points)) {
            const base = seg[0].value_cents
            if (!(base > 0)) return null
            for (const p of seg) out[p.date] = (factor * p.value_cents / base - 1) * 100
            factor *= seg[seg.length - 1].value_cents / base
        }
        return out
    }
    /// axisDigits(_:): decimal places that tell neighbouring axis values apart (0 for whole steps, 1 for 2.5 …).
    function axisDigits(ticks) {
        if (ticks.length < 2) return 0
        const step = Math.abs(ticks[1] - ticks[0])
        for (let digits = 0; digits <= 3; digits++) {
            const scaled = step * Math.pow(10, digits)
            if (Math.abs(scaled - Math.round(scaled)) < 1e-6) return digits
        }
        return 3
    }

    /// startNote(_:from:): "Werte ab 19.07.2026" when the first value is clearly later than the
    /// start of the shown period (the left of the chart is empty then).
    function startNote(points, from) {
        if (!from || !points.length) return ""
        const start = Fmt.date(from), first = Fmt.date(points[0].date)
        if (!start || !first || first - start <= 3 * 86400000) return ""
        return qsTr("Werte ab %1").arg(Fmt.medium(points[0].date))
    }

    /// chartCurrency(_:): one depot's own currency, else EUR (the core sums only EUR depots).
    function chartCurrency(currencies) {
        return currencies.length === 1 && currencies[0] ? currencies[0] : "EUR"
    }

    /// excludedNote(_:): "Ohne Depots in anderer Währung (1)" when a sum over several depots leaves some out.
    function excludedNote(currencies) {
        if (currencies.length <= 1) return ""
        const other = currencies.filter(c => c && c !== "EUR").length
        return other > 0 ? qsTr("Ohne Depots in anderer Währung (%1)").arg(other) : ""
    }

    /// coverageNote(_:): "Teilsumme · 2 von 3 Depots" when some day of the shown period is not
    /// fully covered (the lowest coverage in it), else "".
    function coverageNote(points) {
        let worst = null
        for (const p of points)
            if (p.covered_depots < p.total_depots && (!worst || p.covered_depots < worst.covered_depots)) worst = p
        return worst ? qsTr("Teilsumme · %1 von %2 Depots").arg(worst.covered_depots).arg(worst.total_depots) : ""
    }
}
