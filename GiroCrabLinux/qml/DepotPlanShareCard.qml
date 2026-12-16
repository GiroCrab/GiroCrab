import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// DepotPlansHeader.swift › DepotPlanShareCard (#3019): beside the plans grid, how the monthly rate splits
// over the active plans: a bar and a list with rate and share, in the colours of the header chart.
Card {
    id: sc
    property var dashboard: null
    property string currency: "EUR"
    readonly property var shares: dashboard ? DepotPlans.shares(dashboard) : []
    ColumnLayout {
        width: parent.width
        spacing: 10
        Text { text: qsTr("Anteil an der Sparrate"); font.pixelSize: Theme.subheadline + 1; font.weight: Font.DemiBold; color: Theme.text }
        Item {
            id: bar
            Layout.fillWidth: true
            implicitHeight: 18
            Row {
                spacing: 2
                Repeater {
                    model: sc.shares
                    Rectangle {
                        required property var modelData
                        required property int index
                        width: Math.max(bar.width * modelData.percent / 100 - 2, 2); height: 18
                        // rounded only at the bar's two ends (.clipShape(RoundedRectangle(cornerRadius: 5)))
                        radius: index === 0 || index === sc.shares.length - 1 ? 5 : 0
                        color: DepotMetrics.wealthColor(modelData.plan)
                    }
                }
            }
            Sensitive { amounts: true }
        }
        Repeater {
            model: sc.shares
            RowLayout {
                required property var modelData
                Layout.fillWidth: true
                spacing: 8
                Rectangle { width: 10; height: 10; radius: 2; color: DepotMetrics.wealthColor(parent.modelData.plan) }
                Text { text: parent.modelData.name; font.pixelSize: Theme.callout; color: Theme.text; elide: Text.ElideRight
                       Layout.fillWidth: true; Sensitive { labels: true } }
                Text { text: Fmt.money(parent.modelData.cents, sc.currency) + " · " + DepotMetrics.percent(parent.modelData.percent, false, 0)
                       font.pixelSize: Theme.callout; font.features: { "tnum": 1 }; color: Theme.text
                       Sensitive { amounts: true } }
            }
        }
    }
}
