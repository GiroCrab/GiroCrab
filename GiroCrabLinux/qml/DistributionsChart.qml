import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// DistributionsView.swift › yearsChart / monthsChart (#3070): net per year stacked by security, or per
// month with one bar per year. A click on a year bar chooses that year and opens its months; the year
// chips above the months chart switch years on and off. Euro (or the page's one currency) only: other
// currencies never join the bars (#569). Design: docs/AUSSCHUETTUNGEN_UI.md › Jahr / Monat.
ColumnLayout {
    id: ch
    /// [DistributionCurrency] of every payment (`distribution_summary` without bounds).
    property var all: []
    property string currency: "EUR"
    property int currentYear: new Date().getFullYear()
    /// The view's year (null: every year).
    property var year: null
    /// "years" or "months" (`distributions.chartMode`).
    property string mode: "years"
    property bool wide: true
    /// The years drawn in the months chart as the user picked them (null: the newest three).
    property var shownPick: null
    /// `YYYY-MM` of the month listed below, or null: its month stands out at the axis.
    property var pickedMonth: null
    /// "bis heute", or "bis Stichtag" on a past day: behind the running year.
    property string toDateLabel: qsTr("bis heute")
    signal chooseYear(var year)
    signal pickMonth(string month)
    signal chooseMode(string mode)
    spacing: 10

    /// The year the window of five follows: the chosen one, kept while a year chip only clears the choice,
    /// so the other shown years stay in the window.
    property var anchorYear: year
    property var keepAnchor: null
    onYearChanged: { anchorYear = year !== null ? year : keepAnchor; keepAnchor = null }
    readonly property var spanYears: DistributionMetrics.span(DistributionMetrics.years(all), currentYear, anchorYear)
    readonly property var byMonth: DistributionMetrics.netByMonth(all, currency)
    readonly property var names: {
        const out = {}
        const p = DistributionMetrics.primary(all, currency)
        for (const s of p ? p.securities : []) out[s.key] = s.name || s.key
        return out
    }

    // MARK: per year
    readonly property var stacked: DistributionMetrics.yearBars(all, currency, spanYears)
    readonly property bool hasRest: stacked.bars.some(b => b.parts.some(p => p.key === DistributionMetrics.restKey))
    readonly property var series: stacked.named.concat(hasRest ? [DistributionMetrics.restKey] : [])
    function seriesColor(key) {
        const i = stacked.named.indexOf(key)
        return i < 0 ? DepotMetrics.restColor : DepotMetrics.wealthColor(i)
    }

    // MARK: per month
    readonly property var shownYears: DistributionMetrics.shownYears(shownPick, spanYears, year)
    /// The picked month's number when its year is drawn, else 0.
    readonly property int selectedMonth: pickedMonth !== null && shownYears.indexOf(Number(pickedMonth.slice(0, 4))) >= 0 ? Number(pickedMonth.slice(5, 7)) : 0
    readonly property int newest: spanYears.length ? spanYears[spanYears.length - 1] : currentYear
    /// DistributionYears.hues: cool tones of the app palette, the newest year blue.
    readonly property var hues: [Theme.c("#2F6FDB", "#6EA0F5"), Theme.c("#0E8FA8", "#5CC6DB"), Theme.c("#1F7A5C", "#5EC79F"),
                                 Theme.c("#7C9A2D", "#A9C95C"), Theme.c("#5B6B7C", "#9AA8B6"), Theme.c("#B0568F", "#DB8FC0")]
    function yearColor(y) { return hues[DistributionMetrics.yearHue(y, newest, hues.length)] }
    function toggleYear(y) {
        const next = DistributionMetrics.toggledYears(shownYears, y)
        if (next.indexOf(y) < 0 && year === y) { keepAnchor = y; chooseYear(null) }
        shownPick = next
    }

    /// The sum of a bar's parts of one sign: positive parts stack up from zero, negative ones (a fee above
    /// the payment) down from it, like signed stacking at the Mac.
    function stackOf(parts, positive) { return parts.reduce((t, p) => (p.cents > 0) === positive ? t + p.cents : t, 0) }
    function monthCents(y, k) { return byMonth[DistributionMetrics.monthKey(y, k)] || 0 }
    readonly property int maxCents: mode === "years"
        ? stacked.bars.reduce((m, b) => Math.max(m, stackOf(b.parts, true)), 0)
        : shownYears.reduce((m, y) => { for (let k = 1; k <= 12; k++) m = Math.max(m, monthCents(y, k)); return m }, 0)
    readonly property int minCents: mode === "years"
        ? stacked.bars.reduce((m, b) => Math.min(m, stackOf(b.parts, false)), 0)
        : shownYears.reduce((m, y) => { for (let k = 1; k <= 12; k++) m = Math.min(m, monthCents(y, k)); return m }, 0)
    readonly property var axis: DistributionMetrics.axisTicks(maxCents, minCents)
    function whole(cents) { return Fmt.money(Math.round(cents / 100) * 100, currency).replace(Fmt.locale.decimalPoint + "00", "") }

    // MARK: legend (securities, or the years with their net that switch on and off)
    Flow {
        Layout.fillWidth: true
        Layout.minimumHeight: Theme.scaled(26)
        spacing: ch.mode === "years" ? 12 : 6
        Repeater {
            model: ch.mode === "years" ? ch.series : []
            Row {
                required property string modelData
                spacing: 5
                height: Theme.scaled(26)
                Rectangle { width: 8; height: 8; radius: 4; anchors.verticalCenter: parent.verticalCenter; color: ch.seriesColor(parent.modelData) }
                Text { anchors.verticalCenter: parent.verticalCenter
                       text: parent.modelData === DistributionMetrics.restKey ? qsTr("Übrige") : (ch.names[parent.modelData] || parent.modelData)
                       font.pixelSize: Theme.caption; color: Theme.secondary
                       Sensitive { labels: true } }
            }
        }
        Repeater {
            model: ch.mode === "months" ? ch.spanYears : []
            Rectangle {
                id: yearChip
                required property int modelData
                readonly property bool on: ch.shownYears.indexOf(modelData) >= 0
                height: Theme.scaled(24); width: chipRow.implicitWidth + 18; radius: height / 2
                color: on ? Theme.rowAlternate : "transparent"
                border.color: on ? "transparent" : Theme.withAlpha(Theme.tertiary, 0.5); border.width: 1
                Row {
                    id: chipRow
                    anchors.centerIn: parent
                    spacing: 5
                    Rectangle { width: 8; height: 8; radius: 4; anchors.verticalCenter: parent.verticalCenter
                                color: yearChip.on ? ch.yearColor(yearChip.modelData) : Theme.withAlpha(Theme.tertiary, 0.4) }
                    Text { anchors.verticalCenter: parent.verticalCenter; text: String(yearChip.modelData)
                           font.pixelSize: Theme.caption; font.weight: yearChip.modelData === ch.year ? Font.DemiBold : Font.Medium
                           color: yearChip.on ? Theme.text : Theme.tertiary }
                    Text { anchors.verticalCenter: parent.verticalCenter
                           text: Fmt.money(DistributionMetrics.netOfYear(ch.byMonth, yearChip.modelData), ch.currency)
                           font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: yearChip.on ? Theme.text : Theme.tertiary
                           Sensitive { amounts: true } }
                    Text { visible: yearChip.modelData === ch.currentYear; anchors.verticalCenter: parent.verticalCenter
                           text: ch.toDateLabel; font.pixelSize: Theme.caption2; color: yearChip.on ? Theme.text : Theme.tertiary }
                }
                MouseArea { id: chipArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                            onClicked: ch.toggleYear(yearChip.modelData) }
                activeFocusOnTab: true
                Keys.onSpacePressed: ch.toggleYear(modelData)
                Keys.onReturnPressed: ch.toggleYear(modelData)
                Rectangle { visible: parent.activeFocus; anchors.fill: parent; radius: parent.radius
                            color: "transparent"; border.color: Theme.accent; border.width: 2 }
                ToolTip.visible: chipArea.containsMouse; ToolTip.delay: 600
                ToolTip.text: on ? qsTr("Jahr im Diagramm ausblenden") : qsTr("Jahr im Diagramm einblenden")
                Accessible.role: Accessible.CheckBox
                Accessible.name: String(modelData)
                Accessible.checked: on
                Accessible.onPressAction: ch.toggleYear(modelData)
            }
        }
    }

    // MARK: the plot: bars on the left, a scale in whole units on the right with dashed guide lines
    Item {
        id: plot
        Layout.fillWidth: true
        Layout.preferredHeight: Theme.scaled(ch.wide ? 200 : 170)
        Accessible.role: Accessible.Chart
        Accessible.name: ch.mode === "years" ? qsTr("Ausschüttungen je Jahr") : qsTr("Ausschüttungen je Monat, ein Balken je Jahr")
        readonly property real axisWidth: {
            let w = 0
            for (const v of ch.axis.ticks) w = Math.max(w, axisMetrics.advanceWidth(ch.whole(v)))
            return w + 8
        }
        readonly property real labelHeight: Theme.scaled(ch.mode === "years" ? 30 : 18)
        readonly property real sumHeight: ch.mode === "years" ? Theme.scaled(18) : 4
        readonly property real plotWidth: Math.max(0, width - axisWidth)
        readonly property real plotHeight: Math.max(0, height - labelHeight - sumHeight)
        function yOf(cents) { return sumHeight + plotHeight * (ch.axis.top - cents) / (ch.axis.top - ch.axis.bottom) }
        FontMetrics { id: axisMetrics; font.pixelSize: Theme.caption2 }

        Repeater {
            model: ch.axis.ticks
            Item {
                required property var modelData
                x: 0; width: plot.width; y: plot.yOf(modelData); height: 1
                Row {
                    spacing: 3
                    Repeater { model: Math.ceil(plot.plotWidth / 5)
                               Rectangle { width: 2; height: 0.5; color: Theme.withAlpha(Theme.tertiary, 0.45) } }
                }
                Text { x: plot.plotWidth + 6; anchors.verticalCenter: parent.verticalCenter
                       text: ch.whole(parent.modelData); font.pixelSize: Theme.caption2; font.features: { "tnum": 1 }; color: Theme.tertiary
                       Sensitive { amounts: true } }
            }
        }

        // per year: one column per year of the span, its securities stacked, the sum above
        Repeater {
            model: ch.mode === "years" ? ch.stacked.bars : []
            Item {
                id: yearSlot
                required property var modelData
                required property int index
                readonly property real slot: plot.plotWidth / Math.max(1, ch.stacked.bars.length)
                readonly property bool strong: ch.year === null || ch.year === modelData.year
                x: index * slot; width: slot; height: plot.height
                Item {
                    id: column
                    width: Math.min(yearSlot.slot * 0.5, Theme.scaled(56)); anchors.horizontalCenter: parent.horizontalCenter
                    y: 0; height: plot.sumHeight + plot.plotHeight
                    opacity: yearSlot.strong ? 1 : 0.35
                    Repeater {
                        model: yearSlot.modelData.parts
                        Rectangle {
                            required property var modelData
                            required property int index
                            // the earlier parts of the same sign
                            readonly property int below: ch.stackOf(yearSlot.modelData.parts.slice(0, index), modelData.cents > 0)
                            width: column.width
                            y: plot.yOf(Math.max(below, below + modelData.cents)); height: Math.abs(plot.yOf(below + modelData.cents) - plot.yOf(below))
                            color: ch.seriesColor(modelData.key)
                        }
                    }
                    // the year's net above the upward stack
                    Text { visible: yearSlot.modelData.total !== 0; anchors.horizontalCenter: parent.horizontalCenter
                           y: plot.yOf(ch.stackOf(yearSlot.modelData.parts, true)) - height - 2
                           text: ch.whole(yearSlot.modelData.total); font.pixelSize: Theme.caption; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                           color: yearSlot.strong ? Theme.text : Theme.tertiary
                           Sensitive { amounts: true } }
                }
                Column {
                    anchors.horizontalCenter: parent.horizontalCenter
                    y: plot.sumHeight + plot.plotHeight + 4
                    Text { anchors.horizontalCenter: parent.horizontalCenter; text: yearSlot.modelData.id
                           font.pixelSize: Theme.caption; font.weight: ch.year === yearSlot.modelData.year ? Font.DemiBold : Font.Normal
                           color: ch.year === yearSlot.modelData.year ? Theme.text : Theme.secondary }
                    Text { visible: yearSlot.modelData.year === ch.currentYear; anchors.horizontalCenter: parent.horizontalCenter
                           text: ch.toDateLabel; font.pixelSize: Theme.caption2; color: Theme.tertiary }
                }
                MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor
                            onClicked: { ch.chooseYear(yearSlot.modelData.year); ch.chooseMode("months") } }
            }
        }

        // per month: twelve groups, one bar per shown year in that year's colour
        Repeater {
            model: ch.mode === "months" ? 12 : 0
            Item {
                id: monthSlot
                required property int index
                readonly property real slot: plot.plotWidth / 12
                x: index * slot; width: slot; height: plot.height
                Row {
                    id: group
                    readonly property real barWidth: Math.min(Theme.scaled(14), monthSlot.slot * 0.8 / Math.max(1, ch.shownYears.length))
                    anchors.horizontalCenter: parent.horizontalCenter
                    height: plot.sumHeight + plot.plotHeight
                    spacing: 1
                    Repeater {
                        model: ch.shownYears
                        Item {
                            required property int modelData
                            readonly property int cents: ch.monthCents(modelData, monthSlot.index + 1)
                            width: group.barWidth; height: group.height
                            Rectangle { width: parent.width; y: plot.yOf(Math.max(0, parent.cents)); height: Math.abs(plot.yOf(parent.cents) - plot.yOf(0))
                                        radius: 1.5; color: ch.yearColor(parent.modelData)
                                        opacity: (ch.year === null || ch.year === parent.modelData)
                                                 && (ch.pickedMonth === null || Number(ch.pickedMonth.slice(5, 7)) === monthSlot.index + 1) ? 1 : 0.4 }
                        }
                    }
                }
                Text { anchors.horizontalCenter: parent.horizontalCenter; y: plot.sumHeight + plot.plotHeight + 3
                       text: Fmt.locale.monthName(monthSlot.index, Locale.ShortFormat).replace(".", "")
                       font.pixelSize: Theme.caption2; font.weight: ch.selectedMonth === monthSlot.index + 1 ? Font.Bold : Font.Normal
                       color: ch.selectedMonth === monthSlot.index + 1 ? Theme.text : Theme.tertiary }
                MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor
                            onClicked: { const m = DistributionMetrics.pickedInChart(monthSlot.index + 1, ch.year, ch.shownYears, ch.byMonth); if (m) ch.pickMonth(m) } }
            }
        }
        // the bar heights are amounts too
        Sensitive { amounts: true }
    }

    // the hint of the shown mode; the other one lies invisibly under it, so switching keeps the height
    Item {
        Layout.fillWidth: true
        implicitHeight: Math.max(yearsHint.implicitHeight, monthsHint.implicitHeight)
        Text { id: yearsHint; width: parent.width; wrapMode: Text.WordWrap; visible: ch.mode === "years"
               text: qsTr("Gebuchte Ausschüttungen, netto in %1. Ein Klick auf ein Jahr zeigt seine Monate.").arg(ch.currency)
               font.pixelSize: Theme.caption; color: Theme.tertiary }
        Text { id: monthsHint; width: parent.width; wrapMode: Text.WordWrap; visible: ch.mode === "months"
               text: qsTr("Netto je Monat in %1. Ein Klick auf ein Jahr blendet es ein oder aus, auf einen Monat zeigt die Zahlungen.").arg(ch.currency)
               font.pixelSize: Theme.caption; color: Theme.tertiary }
    }
}
