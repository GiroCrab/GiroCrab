import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// DepotPlansHeader.swift › DepotPlansChart (#3019): the header of Depot › Sparpläne below the depot's name and
// value: what was paid in over the period, the period chips and the paid-in amount of each month, stacked by
// plan in the colours of the share card. Layout: docs/DEPOT_UND_VERMOEGEN_UI.md › Sparpläne.
ColumnLayout {
    id: pc
    /// InvestmentDashboard of the depot's plans for the period (null while loading).
    property var dashboard: null
    property string currency: "EUR"
    spacing: 10

    readonly property var f: dashboard ? DepotPlans.figures(dashboard) : null
    readonly property var bars: dashboard ? DepotPlans.monthBars(dashboard) : []
    readonly property var axis: DepotPlans.axis(bars.reduce((m, b) => Math.max(m, b.total), 0))
    function whole(cents) { return Fmt.money(Math.round(cents / 100) * 100, currency).replace(Fmt.locale.decimalPoint + "00", "") }

    // summary and chips side by side, or the chips above the summary where they do not fit (ViewThatFits)
    GridLayout {
        id: top
        Layout.fillWidth: true
        readonly property bool side: width >= summary.implicitWidth + chips.implicitWidth + 20
        columns: side ? 3 : 1
        columnSpacing: 12; rowSpacing: 8
        ChartPeriodChips { id: chips; forDepot: true; visible: !top.side }
        ColumnLayout {
            id: summary
            spacing: 3
            Layout.fillWidth: !top.side
            Flow {
                Layout.fillWidth: true
                spacing: 6
                Text { id: investedText; text: pc.f ? qsTr("%1 eingezahlt").arg(Fmt.money(pc.f.investedCents, pc.currency)) : " "
                       font.pixelSize: Theme.title3 + 2; font.weight: Font.DemiBold; font.features: { "tnum": 1 }; color: Theme.invest
                       Sensitive { amounts: true } }
                Text { text: DepotState.depotPeriodTitle; font.pixelSize: Theme.callout; color: Theme.secondary
                       height: investedText.height; verticalAlignment: Text.AlignBottom; bottomPadding: 3 }
            }
            Text { visible: pc.f !== null; Layout.fillWidth: true; Layout.maximumWidth: implicitWidth; wrapMode: Text.WordWrap
                   text: pc.f ? DepotPlans.detail(pc.f, c => Fmt.money(c, pc.currency)) : ""
                   font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.secondary
                   Sensitive { amounts: true } }
        }
        Item { visible: top.side; Layout.fillWidth: true }
        ChartPeriodChips { forDepot: true; visible: top.side }
    }

    // the paid-in amount of each month, stacked by plan; a scale in whole units on the right
    Item {
        id: plot
        visible: pc.dashboard !== null && pc.dashboard.plans.length > 0
        Layout.fillWidth: true
        Layout.preferredHeight: 140
        Accessible.role: Accessible.Chart
        Accessible.name: qsTr("Eingezahlt je Monat")
        readonly property real axisWidth: {
            let w = 0
            for (const v of pc.axis.ticks) w = Math.max(w, axisMetrics.advanceWidth(pc.whole(v)))
            return w + 8
        }
        readonly property real labelHeight: 16
        readonly property real plotWidth: Math.max(0, width - axisWidth)
        readonly property real plotHeight: Math.max(0, height - labelHeight - 4)
        function yOf(cents) { return 4 + plotHeight * (1 - cents / pc.axis.top) }
        FontMetrics { id: axisMetrics; font.pixelSize: Theme.caption2 }
        Repeater {
            model: pc.axis.ticks
            Item {
                required property var modelData
                width: plot.width; height: 1; y: plot.yOf(modelData)
                Rectangle { width: plot.plotWidth; height: 1; color: Theme.border }
                Text { x: plot.plotWidth + 6; anchors.verticalCenter: parent.verticalCenter
                       text: pc.whole(parent.modelData); font.pixelSize: Theme.caption2; font.features: { "tnum": 1 }; color: Theme.tertiary }
            }
        }
        Repeater {
            model: pc.bars
            Item {
                id: slot
                required property var modelData
                required property int index
                readonly property real step: plot.plotWidth / Math.max(1, pc.bars.length)
                x: index * step; width: step; height: plot.height
                Repeater {
                    model: slot.modelData.parts
                    Rectangle {
                        required property var modelData
                        required property int index
                        readonly property int below: slot.modelData.parts.slice(0, index).reduce((t, p) => t + p.cents, 0)
                        width: Math.max(2, Math.min(slot.step * 0.7, 28)); anchors.horizontalCenter: parent.horizontalCenter
                        y: plot.yOf(below + modelData.cents); height: Math.max(0, plot.yOf(below) - y)
                        color: DepotMetrics.wealthColor(modelData.plan)
                    }
                }
                // a label every few months, so they never overlap
                Text { visible: slot.index % Math.max(1, Math.ceil(pc.bars.length * 48 / Math.max(1, plot.plotWidth))) === 0
                       anchors.horizontalCenter: parent.horizontalCenter; y: plot.plotHeight + 6
                       text: Fmt.monthLabel(slot.modelData.month); font.pixelSize: Theme.caption2; color: Theme.tertiary }
            }
        }
        // the bar heights and the scale are amounts too
        Sensitive { amounts: true }
    }
}
