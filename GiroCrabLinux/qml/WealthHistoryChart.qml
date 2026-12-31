import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// WealthView › Gesamtverlauf (#3728, docs/DEPOT_UND_VERMOEGEN_UI.md): the classes of „Vermögen › Alles“ as
// stacked areas per day, liabilities below zero, the net worth (or the assets) as a line. Every amount
// comes from the core (`wealth_history`); the stack only places the areas. A click on a day selects it
// (the Stichtag), a click on a legend entry shows that series alone, like a slice of the composition.
// The host covers nothing: the plot, its axis values and the readout are `Sensitive { amounts: true }` themselves.
ColumnLayout {
    id: chart
    /// WealthHistoryPoint, oldest first.
    property var points: []
    /// Bottom to top: { id, label, key (field of a point), color }; the series with the key `liabilities_cents` hangs below zero.
    property var series: []
    /// The id of the only series drawn ("" = all).
    property string selected: ""
    property string lineKey: "net_cents"
    property string lineLabel: ""
    property string currency: "EUR"
    /// Optional pinned reference date (ISO `YYYY-MM-DD`, "" = none).
    property string selectedDate: ""
    signal selectRange(string startDay, string endDay)
    signal seriesRequested(string id)
    property int hovered: -1
    spacing: 8

    readonly property var shown: selected === "" ? series : series.filter(s => s.id === selected)
    readonly property bool hasLine: selected === ""
    readonly property int count: points.length
    readonly property var below: shown.find(s => s.key === "liabilities_cents") || null
    /// The top of the stack of a day: the core's gross value for all series, else the one shown.
    function topOf(p) { return selected === "" ? p.gross_cents : (shown.length && shown[0] !== below ? p[shown[0].key] : 0) }
    readonly property var domain: {
        // the total alone: the range of the line with room around it (like the cash history), not from zero
        const sumOnly = shown.length === 0 && hasLine && points.length > 0
        let hi = sumOnly ? -Infinity : 0, lo = sumOnly ? Infinity : 0
        for (const p of points) {
            hi = Math.max(hi, sumOnly ? p[lineKey] : Math.max(topOf(p), hasLine ? p[lineKey] : 0))
            lo = Math.min(lo, sumOnly ? p[lineKey] : Math.min(below ? p.liabilities_cents : 0, hasLine ? p[lineKey] : 0))
            if (sumOnly) continue
            // every edge of the stack, as the canvas draws it: a negative cash day dips below zero
            let edge = 0
            for (const s of shown) {
                if (s === below) continue
                edge += p[s.key]
                hi = Math.max(hi, edge); lo = Math.min(lo, edge)
            }
        }
        const pad = Math.max((hi - lo) * (sumOnly ? 0.15 : 0.08), 100)
        const top = hi + pad, bottom = sumOnly ? lo - pad : lo < 0 ? lo - pad : 0
        const gap = (top - bottom) * 0.2
        const ticks = []
        for (const v of [0, hi, lo]) if (v >= bottom && v <= top && ticks.every(t => Math.abs(t - v) >= gap)) ticks.push(v)
        return { lo: bottom, hi: top, ticks: ticks }
    }
    function whole(cents) { return Fmt.money(Math.round(cents / 100) * 100, currency).replace(Fmt.locale.decimalPoint + "00", "") }
    FontMetrics { id: metrics; font.pixelSize: Theme.caption2; font.features: { "tnum": 1 } }
    readonly property real labelWidth: {
        let w = 50 * Theme.textScale
        for (const v of domain.ticks) w = Math.max(w, metrics.advanceWidth(whole(v)))
        return Math.ceil(w) + 6
    }
    readonly property real plotWidth: Math.max(0, width - labelWidth)
    readonly property int axisHeight: Theme.scaled(16)
    readonly property real plotHeight: Math.max(1, plot.height - axisHeight - 4)
    function xAt(i) { return count < 2 ? 0 : i / (count - 1) * plotWidth }
    /// The i-th corner of a path across the days (the first one starts it).
    function vertex(ctx, i, y) { if (i === 0) ctx.moveTo(xAt(i), y); else ctx.lineTo(xAt(i), y) }
    function yAt(c) { return 2 + plotHeight - (c - domain.lo) / (domain.hi - domain.lo) * plotHeight }
    readonly property int selectedIndex: {
        if (!selectedDate || !count || selectedDate < points[0].date || selectedDate > points[count - 1].date) return -1
        for (let i = count - 1; i >= 0; i--) if (points[i].date <= selectedDate) return i
        return 0
    }
    /// „Teilsumme · 2 von 3 Depots“ when a shown day lacks a depot's value (as in the depot chart).
    readonly property string coverageNote: DepotValueHistory.coverageNote(points)

    onPointsChanged: { hovered = -1; canvas.requestPaint() }
    onShownChanged: canvas.requestPaint()
    onDomainChanged: canvas.requestPaint()
    onHoveredChanged: canvas.requestPaint()
    onSelectedIndexChanged: canvas.requestPaint()
    Connections { target: Theme; function onDarkChanged() { canvas.requestPaint() } }

    Item {
        id: plot
        Layout.fillWidth: true
        Layout.preferredHeight: 180 * Theme.textScale
        Canvas {
            id: canvas
            anchors.fill: parent
            onWidthChanged: requestPaint()
            onHeightChanged: requestPaint()
            onPaint: {
                const ctx = getContext("2d")
                ctx.reset()
                const n = chart.count
                if (chart.plotWidth <= 0 || n < 2) return
                const base = height - chart.axisHeight
                for (const v of chart.domain.ticks) {
                    ctx.save()
                    ctx.strokeStyle = Theme.withAlpha(Theme.secondary, v === 0 ? 0.6 : 0.3); ctx.lineWidth = v === 0 ? 0.75 : 0.5
                    if (v !== 0) ctx.setLineDash([2, 3])
                    const y = Math.round(chart.yAt(v)) + 0.5
                    ctx.beginPath(); ctx.moveTo(0, y); ctx.lineTo(chart.plotWidth, y); ctx.stroke()
                    ctx.restore()
                }
                // the areas: each positive series sits on the ones before it, liabilities hang from zero
                const floor = new Array(n).fill(0)
                for (const s of chart.shown) {
                    const neg = s.key === "liabilities_cents"
                    const edge = i => neg ? chart.points[i][s.key] : floor[i] + chart.points[i][s.key]
                    ctx.beginPath()
                    for (let i = 0; i < n; i++) chart.vertex(ctx, i, chart.yAt(edge(i)))
                    for (let i = n - 1; i >= 0; i--) ctx.lineTo(chart.xAt(i), chart.yAt(neg ? 0 : floor[i]))
                    ctx.closePath()
                    ctx.fillStyle = Theme.withAlpha(s.color, 0.55); ctx.fill()
                    if (!neg) for (let i = 0; i < n; i++) floor[i] += chart.points[i][s.key]
                }
                if (chart.hasLine && chart.shown.length === 0) {
                    // only the total: a soft area under the line, like the cash history
                    ctx.beginPath()
                    for (let i = 0; i < n; i++) chart.vertex(ctx, i, chart.yAt(chart.points[i][chart.lineKey]))
                    ctx.lineTo(chart.xAt(n - 1), base); ctx.lineTo(chart.xAt(0), base); ctx.closePath()
                    ctx.fillStyle = Theme.withAlpha(Theme.accent, 0.12); ctx.fill()
                }
                if (chart.hasLine) {
                    ctx.beginPath()
                    for (let i = 0; i < n; i++) chart.vertex(ctx, i, chart.yAt(chart.points[i][chart.lineKey]))
                    ctx.strokeStyle = Theme.text; ctx.lineWidth = 1.75; ctx.stroke()
                }
                // the pinned Stichtag and the hovered day
                for (const i of [chart.selectedIndex, chart.hovered]) {
                    if (i < 0 || i >= n) continue
                    const x = chart.xAt(i)
                    ctx.strokeStyle = Theme.withAlpha(Theme.accent, i === chart.hovered ? 0.5 : 0.85); ctx.lineWidth = 1.5
                    ctx.beginPath(); ctx.moveTo(x, 0); ctx.lineTo(x, base); ctx.stroke()
                }
            }
        }
        // the plotted values are amounts too (as in the depot chart); axes and readout cover themselves
        Sensitive { amounts: true }
        Repeater {
            model: chart.count ? chart.domain.ticks : []
            Text {
                required property var modelData
                text: chart.whole(modelData)
                font.pixelSize: Theme.caption2; font.features: { "tnum": 1 }; color: Theme.secondary
                x: chart.plotWidth + 4
                y: Math.max(0, Math.min(plot.height - chart.axisHeight - height, chart.yAt(modelData) - height / 2))
                Sensitive { amounts: true }
            }
        }
        // four day labels, the first and last at the edges
        Repeater {
            model: chart.count > 1 ? [0, Math.round((chart.count - 1) / 3), Math.round((chart.count - 1) * 2 / 3), chart.count - 1] : []
            Text {
                required property var modelData
                text: Fmt.medium(chart.points[modelData].date)
                font.pixelSize: Theme.caption; color: Theme.secondary
                y: plot.height - chart.axisHeight + 2
                x: Math.max(0, Math.min(chart.plotWidth - width, chart.xAt(modelData) - width / 2))
            }
        }
        Text {
            visible: chart.count < 2
            anchors.centerIn: parent
            text: qsTr("Keine Daten"); color: Theme.secondary; font.pixelSize: Theme.body
        }
        // readout: the day, each shown series, the line, the depot coverage of the day
        Rectangle {
            id: readout
            readonly property var p: chart.hovered >= 0 && chart.hovered < chart.count ? chart.points[chart.hovered] : null
            visible: p !== null
            color: Theme.card; border.color: Theme.border; radius: 6
            width: tip.implicitWidth + 14; height: tip.implicitHeight + 8
            x: p === null ? 0 : Math.max(0, Math.min(chart.plotWidth - width, chart.hovered * 2 > chart.count ? chart.xAt(chart.hovered) - width - 4 : chart.xAt(chart.hovered) + 4))
            y: 0
            Text {
                id: tip
                anchors.centerIn: parent
                font.pixelSize: Theme.caption2; font.features: { "tnum": 1 }; color: Theme.text
                text: {
                    const p = readout.p
                    if (!p) return ""
                    const lines = [Fmt.medium(p.date)].concat(chart.shown.map(s => s.label + ": " + Fmt.money(p[s.key], chart.currency)))
                    if (chart.hasLine) lines.push(chart.lineLabel + ": " + Fmt.money(p[chart.lineKey], chart.currency))
                    if (p.covered_depots < p.total_depots) lines.push(qsTr("Teilsumme · %1 von %2 Depots").arg(p.covered_depots).arg(p.total_depots))
                    return lines.join("\n")
                }
                Sensitive { amounts: true }
            }
        }
        MouseArea {
            anchors.fill: parent
            hoverEnabled: true
            function index(x) { return chart.count < 2 ? -1 : Math.max(0, Math.min(chart.count - 1, Math.round(x / Math.max(1, chart.plotWidth) * (chart.count - 1)))) }
            onPositionChanged: m => chart.hovered = index(m.x)
            onExited: chart.hovered = -1
            onClicked: m => { const i = index(m.x); if (i >= 0) chart.selectRange(chart.points[i].date, chart.points[i].date) }
        }
    }
    Text {
        visible: chart.coverageNote !== ""
        text: chart.coverageNote; font.pixelSize: Theme.caption2; color: Theme.secondary
    }
    // legend: a button per series (Tab, Space / Return / Enter), the line only names itself
    Flow {
        Layout.fillWidth: true
        spacing: 14
        Repeater {
            model: chart.series
            AbstractButton {
                id: entry
                required property var modelData
                opacity: chart.selected === "" || chart.selected === modelData.id ? 1 : 0.4
                padding: 3; topPadding: 2; bottomPadding: 2
                checked: chart.selected === modelData.id
                text: modelData.label
                // Space is the button's own; Return and Enter (numeric pad) too
                Keys.onReturnPressed: clicked()
                Keys.onEnterPressed: clicked()
                onClicked: chart.seriesRequested(modelData.id)
                contentItem: Row {
                    spacing: 5
                    Rectangle { width: 9; height: 9; radius: 4.5; color: entry.modelData.color; anchors.verticalCenter: parent.verticalCenter }
                    Text { text: entry.text; font.pixelSize: Theme.caption; color: Theme.text }
                }
                background: Rectangle { visible: entry.visualFocus; radius: 4; color: "transparent"; border.width: 2; border.color: Theme.accent }
                HoverHandler { cursorShape: Qt.PointingHandCursor }
            }
        }
        Row {
            visible: chart.hasLine && chart.lineLabel !== ""
            spacing: 5
            Rectangle { width: 12; height: 2; color: Theme.text; anchors.verticalCenter: parent.verticalCenter }
            Text { text: chart.lineLabel; font.pixelSize: Theme.caption; color: Theme.secondary }
        }
    }
    Accessible.role: Accessible.Chart
    Accessible.name: qsTr("Gesamtverlauf")
}
