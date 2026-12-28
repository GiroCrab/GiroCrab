import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// AssetAccountFrame.swift › AssetValueChart: the value chart of a holdings view. It is handed
// finished data and runs no vault query. Missing valuations are never filled in: a single value
// is a sentence, not a line. `content`: { kind: "loading" } | { kind: "unavailable", text } |
// { kind: "failed", text, retry } | { kind: "depot", points, from, to } (DepotValueHistory.chartContent:
// the value history as a step line in the depots' currency, with the coverage of the sum; `from` /
// `to` are the shown period, ISO or null, and the axis spans it).
ColumnLayout {
    id: vc
    property var content: ({ kind: "loading" })
    property string currency: "EUR"
    /// Why a change in value is no return: behind the info button next to the change (#2908).
    property string footnote: ""
    property bool showsFootnote: false
    /// What a sum leaves out (depots in another currency), shown like a partial sum.
    property string excludedNote: ""
    /// AssetValueChart.PeriodControl: the period chips above the chart: "none" (the host has its own
    /// period control), "depot" (no pay cycle) or "general" (Sachwerte: the app's period as it is).
    property string periodControl: "none"
    /// Optional pinned reference date (ISO `YYYY-MM-DD`, "" = none).
    property string selectedDate: ""
    /// Enables left-click date selection (`selectDay`).
    property bool selectable: false
    signal selectDay(string day)
    readonly property var points: content.kind === "depot" ? content.points : []
    /// DepotValueHistory.valued: a period of days without any value has no valuation to show.
    readonly property bool hasValue: DepotValueHistory.valued(points).length > 0
    readonly property bool drawsChart: content.kind === "depot" && points.length > 1 && hasValue
    /// A % line needs a positive start of every stretch; without one the switch is gone.
    readonly property var percents: drawsChart ? DepotValueHistory.percentChange(points) : null
    readonly property string unit: percents !== null ? BalanceChartPrefs.store.valueChartUnit : "amount"
    /// The line above the chart (AssetAccountFrame.swift › changeLine): at rest the change since the
    /// first value of the period, while hovering the day, its value and its change up to it. The amount
    /// only between days with the same coverage (a joining depot is no gain); the percentage continues
    /// across a join (DepotValueHistory.percentChange). A hovered day without a value borrows none.
    readonly property string hoveredDay: drawsChart ? valueChart.hoveredDay : ""
    readonly property var shownPoint: {
        if (!drawsChart) return null
        if (hoveredDay !== "") return DepotValueHistory.hoveredOn(hoveredDay, points)
        const v = DepotValueHistory.valued(points)
        return v[v.length - 1]
    }
    readonly property var shownChange: shownPoint ? DepotValueHistory.changeIn(shownPoint, points) : null
    readonly property var shownPercent: shownPoint && percents ? percents[shownPoint.date] : null
    readonly property string changeText: [shownChange ? DepotMetrics.signedMoney(shownChange.cents, currency) : "",
                                          shownPercent !== null && shownPercent !== undefined ? DepotMetrics.percent(shownPercent, true, 1) : ""]
                                         .filter(s => s).join(" · ")
    spacing: 4

    // above the chart: the change on the left, the € / % switch and the period chips on the right;
    // too narrow for one line (ViewThatFits), the chips first over the full width, the rest below
    readonly property bool wideControls: width >= changeLine.implicitWidth + unitSwitch.implicitWidth + wideChips.implicitWidth + 36
    ChartPeriodChips {
        visible: !vc.wideControls && vc.periodControl !== "none"
        forDepot: vc.periodControl === "depot"
    }
    RowLayout {
        visible: vc.drawsChart || (vc.wideControls && vc.periodControl !== "none")
        Layout.fillWidth: true
        spacing: 12
        Row {
            id: changeLine
            spacing: 6
            visible: vc.drawsChart
            Text { visible: vc.hoveredDay !== ""; text: vc.hoveredDay !== "" ? Fmt.medium(vc.hoveredDay) : ""
                   font.pixelSize: Theme.caption; color: Theme.secondary; height: changeValue.height; verticalAlignment: Text.AlignBottom }
            Text { id: changeValue
                   visible: vc.hoveredDay !== ""
                   text: !vc.shownPoint ? qsTr("kein Wert bekannt") : vc.hoveredDay !== "" ? Fmt.money(vc.shownPoint.value_cents, vc.currency) : ""
                   font.pixelSize: Theme.callout; font.weight: vc.shownPoint ? Font.DemiBold : Font.Normal; font.features: { "tnum": 1 }
                   color: vc.shownPoint ? Theme.text : Theme.secondary
                   Sensitive { amounts: true } }
            Text { id: changeAmount
                   visible: vc.changeText !== ""; text: vc.changeText
                   font.pixelSize: Theme.callout; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                   color: DepotMetrics.tint(vc.shownChange ? vc.shownChange.cents : Math.round((vc.shownPercent || 0) * 100))
                   Sensitive { amounts: true } }
            Text { visible: !!vc.shownPoint
                   text: vc.hoveredDay !== "" ? qsTr("seit Beginn") : vc.drawsChart ? qsTr("seit %1").arg(Fmt.medium(DepotValueHistory.valued(vc.points)[0].date)) : ""
                   font.pixelSize: Theme.caption; color: Theme.secondary; height: changeAmount.height; verticalAlignment: Text.AlignBottom }
            IconButton {
                visible: vc.hoveredDay === "" && vc.footnote !== ""
                symbol: vc.showsFootnote ? "info.circle.fill" : "info.circle"; symbolSize: 12
                ToolTip.text: vc.footnote
                Accessible.name: qsTr("Was die Veränderung bedeutet")
                onClicked: vc.showsFootnote = !vc.showsFootnote
            }
        }
        Item { Layout.fillWidth: true }
        // ValueChartUnitPicker: amounts, or the change since the start of the period in percent
        Segmented {
            id: unitSwitch
            visible: vc.percents !== null
            fontSize: Theme.caption
            options: [{ id: "amount", title: Fmt.currencySymbol(vc.currency), help: qsTr("Betrag") },
                      { id: "percent", title: "%", help: qsTr("Veränderung seit Beginn des Zeitraums in Prozent") }]
            current: vc.unit
            Accessible.name: qsTr("Darstellung")
            onActivated: id => BalanceChartPrefs.store.valueChartUnit = id
        }
        ChartPeriodChips {
            id: wideChips
            visible: vc.wideControls && vc.periodControl !== "none"
            forDepot: vc.periodControl === "depot"
        }
    }
    BusyIndicator { visible: vc.content.kind === "loading"; running: visible; Layout.alignment: Qt.AlignHCenter
                    implicitWidth: 18; implicitHeight: 18; padding: 0 }
    Text {
        visible: vc.content.kind === "unavailable" || (vc.content.kind === "depot" && !vc.hasValue)
        Layout.fillWidth: true
        text: vc.content.kind === "unavailable" ? vc.content.text : qsTr("Keine Bewertungen im gewählten Zeitraum")
        font.pixelSize: Theme.caption; color: Theme.secondary; wrapMode: Text.WordWrap
    }
    // .failed: „Verlauf konnte nicht geladen werden“ with the message and „Erneut versuchen“
    ColumnLayout {
        visible: vc.content.kind === "failed"
        Layout.fillWidth: true
        spacing: 4
        Note { symbol: "exclamationmark.triangle"; text: qsTr("Verlauf konnte nicht geladen werden"); weight: Font.DemiBold; tint: Theme.warning
               size: Theme.caption }
        Text { Layout.fillWidth: true; text: vc.content.kind === "failed" ? vc.content.text : ""; font.pixelSize: Theme.caption2; color: Theme.tertiary
               wrapMode: Text.WordWrap; maximumLineCount: 2; elide: Text.ElideRight }
        IconButton { visible: vc.content.kind === "failed" && !!vc.content.retry; text: qsTr("Erneut versuchen"); font.pixelSize: Theme.caption
                     onClicked: vc.content.retry() }
    }
    Text {
        visible: vc.content.kind === "depot" && vc.points.length === 1 && vc.hasValue
        Layout.fillWidth: true
        text: visible ? qsTr("Nur eine Bewertung: %1 · %2").arg(Fmt.medium(vc.points[0].date)).arg(Fmt.money(vc.points[0].value_cents, vc.currency)) : ""
        font.pixelSize: Theme.caption; color: Theme.secondary; wrapMode: Text.WordWrap
        Sensitive { amounts: true }
    }
    // the whole chart is protected: the line, the axes and the hover readout alike
    DepotValueChart {
        id: valueChart
        visible: vc.drawsChart
        unit: vc.unit
        externalHover: true
        // about twice the former height, growing with the text size (#2908)
        Layout.fillWidth: true; Layout.preferredHeight: Theme.scaled(150)
        points: vc.drawsChart ? vc.points : []
        currency: vc.currency
        period: vc.content.kind === "depot" && vc.content.from
                ? [Fmt.date(vc.content.from), vc.content.to ? Fmt.date(vc.content.to) : new Date()] : null
        selectedDate: vc.selectedDate
        selectable: vc.selectable
        onSelectDay: day => vc.selectDay(day)
        Sensitive { amounts: true }
    }
    readonly property string startNote: drawsChart ? DepotValueHistory.startNote(points, content.from) : ""
    readonly property string coverageNote: drawsChart ? DepotValueHistory.coverageNote(points) : ""
    Text { visible: vc.startNote !== ""; text: vc.startNote; font.pixelSize: Theme.caption2; color: Theme.secondary }
    Note { visible: vc.coverageNote !== ""; symbol: "chart.line.uptrend.xyaxis"; text: vc.coverageNote }
    Note { visible: vc.drawsChart && vc.excludedNote !== ""; symbol: "dollarsign.circle"; text: vc.excludedNote }
    Text { visible: vc.drawsChart && vc.showsFootnote && vc.footnote !== ""; Layout.fillWidth: true; text: vc.footnote
           font.pixelSize: Theme.caption2; color: Theme.secondary; wrapMode: Text.WordWrap }

    /// Label(…, systemImage:) in the warning colour, caption2 semibold.
    component Note: RowLayout {
        id: note
        property string symbol
        property string text
        property color tint: Theme.warning
        property int weight: Font.DemiBold
        property int size: Theme.caption2
        Layout.fillWidth: true
        spacing: 4
        SFIcon { symbol: note.symbol; size: note.size; color: note.tint; Layout.alignment: Qt.AlignVCenter }
        Text { Layout.fillWidth: true; text: note.text; font.pixelSize: note.size; font.weight: note.weight; color: note.tint; wrapMode: Text.WordWrap }
    }
}
