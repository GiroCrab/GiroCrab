import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// InvestmentDashboardView.swift › PlanGrid: one row per savings plan with a dot per month (filled: run)
// and its monthly rate, the sum of the active plans below. In „Sparpläne & Investitionen“ and in Depot › Sparpläne (#3019).
Card {
    id: grid
    /// InvestmentDashboard (or the depot's plans, their months cut to one page).
    property var dashboard: null
    property string currency: "EUR"
    /// "Ausführungen der letzten n Monate" (off in the depot, which names its months above the grid).
    property bool showsCaption: true
    readonly property var d: dashboard
    FontMetrics { id: sumMetrics; font.pixelSize: Theme.callout + 1; font.weight: Font.DemiBold; font.features: { "tnum": 1 } }
    readonly property real sumColumnWidth: {
        let w = 0
        if (d) for (const c of d.plans.map(p => p.monthly_cents).concat([d.total_monthly_cents])) w = Math.max(w, sumMetrics.advanceWidth(Fmt.money(c, currency)))
        return Math.ceil(w)
    }
    ColumnLayout {
        width: parent.width; spacing: 0
        RowLayout { Layout.bottomMargin: 10
            Text { text: qsTr("Monatliche Sparpläne"); font.pixelSize: Theme.subheadline + 1; font.weight: Font.DemiBold; color: Theme.text; Layout.fillWidth: true }
            Text { visible: grid.showsCaption; text: grid.d ? qsTr("Ausführungen der letzten %1 Monate").arg(grid.d.months.length) : ""; font.pixelSize: Theme.caption; color: Theme.secondary } }
        // Grid: header, then per plan a divider and the row (.padding(.vertical, 7)), divider, sum.
        RowLayout {
            Layout.fillWidth: true; Layout.bottomMargin: 6
            spacing: 10
            Text { text: qsTr("Plan"); font.pixelSize: Theme.caption2; color: Theme.tertiary; Layout.fillWidth: true }
            Repeater { model: grid.d ? grid.d.months : []
                Text { required property string modelData; text: Fmt.monthLabel(modelData); font.pixelSize: Theme.caption2; color: Theme.tertiary; Layout.preferredWidth: 40; horizontalAlignment: Text.AlignHCenter } }
            Text { text: qsTr("pro Monat"); font.pixelSize: Theme.caption2; color: Theme.tertiary; horizontalAlignment: Text.AlignRight; Layout.minimumWidth: grid.sumColumnWidth }
        }
        Repeater {
            model: grid.d ? grid.d.plans : []
            ColumnLayout {
                id: planItem
                required property var modelData
                Layout.fillWidth: true
                spacing: 0
                Rectangle { Layout.fillWidth: true; height: 1; color: Theme.border }
                RowLayout {
                    Layout.fillWidth: true; Layout.topMargin: 7; Layout.bottomMargin: 7
                    spacing: 10
                    RowLayout {
                        Layout.fillWidth: true; spacing: 8
                        // names and initials of securities: hidden when the report asks for labels; the ISIN is personal
                        MerchantSignet { merchant: planItem.modelData.merchant; size: 28; Sensitive { labels: true } }
                        ColumnLayout { spacing: 1; Layout.fillWidth: true
                            Text { text: planItem.modelData.merchant.name; font.pixelSize: Theme.callout + 1; font.weight: Font.Medium; color: Theme.text; elide: Text.ElideRight; Layout.fillWidth: true
                                   Sensitive { labels: true } }
                            Text { font.family: "monospace"; font.pixelSize: Theme.caption2; color: Theme.secondary; elide: Text.ElideRight; Layout.fillWidth: true
                                   text: { const p = planItem.modelData
                                           const parts = []; if (p.merchant.isin) parts.push(p.merchant.isin); if (p.merchant.wkn) parts.push("WKN " + p.merchant.wkn)
                                           if (!parts.length) parts.push(p.merchant.asset_class || qsTr("Sparplan"))
                                           parts.push(qsTr("am %1.").arg(p.day_of_month)); return parts.join(" · ") }
                                   Sensitive {} Sensitive { labels: true } } }
                    }
                    Repeater {
                        model: grid.d ? grid.d.months : []
                        Item {
                            required property string modelData
                            readonly property var exec: planItem.modelData.executions.find(x => x.month === modelData)
                            readonly property int cents: exec ? exec.amount_cents : 0
                            Layout.preferredWidth: 40; implicitHeight: 12
                            Rectangle {
                                anchors.centerIn: parent; width: 12; height: 12; radius: 6
                                color: parent.cents > 0 ? Theme.withAlpha(Theme.invest, 0.85) : "transparent"
                                border.color: parent.cents > 0 ? "transparent" : Theme.border; border.width: 1.5
                            }
                            ToolTip.visible: tipArea.containsMouse
                            ToolTip.text: cents > 0 ? Fmt.monthLabel(modelData) + ": " + AppModel.masking(Fmt.money(cents, grid.currency), AppModel.redactAmounts) : qsTr("nicht ausgeführt")
                            MouseArea { id: tipArea; anchors.fill: parent; hoverEnabled: true }
                        }
                    }
                    Text { text: Fmt.money(planItem.modelData.monthly_cents, grid.currency); font.pixelSize: Theme.callout + 1; font.features: { "tnum": 1 }
                           horizontalAlignment: Text.AlignRight; Layout.minimumWidth: grid.sumColumnWidth
                           color: planItem.modelData.active ? Theme.text : Theme.tertiary; Sensitive { amounts: true } }
                }
            }
        }
        Rectangle { Layout.fillWidth: true; height: 1; color: Theme.border }
        RowLayout { Layout.topMargin: 8
            Text { text: qsTr("Summe aktive Pläne"); font.pixelSize: Theme.callout + 1; font.weight: Font.DemiBold; color: Theme.text; Layout.fillWidth: true }
            Text { text: grid.d ? Fmt.money(grid.d.total_monthly_cents, grid.currency) : ""; font.pixelSize: Theme.callout + 1; font.weight: Font.DemiBold; font.features: { "tnum": 1 }; color: Theme.text
                   horizontalAlignment: Text.AlignRight; Layout.minimumWidth: grid.sumColumnWidth; Sensitive { amounts: true } } }
    }
}
