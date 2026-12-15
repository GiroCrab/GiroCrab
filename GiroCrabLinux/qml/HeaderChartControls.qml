import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// HeaderChartControls.swift (#634): the row below the header chart. Hidden, line, bars or pie
// in one segmented group, then the bar width („Balken je“). „Ausgeblendet“ folds only the
// chart (the row, balance, KPIs and filters stay) and keeps the chosen type for when the chart
// is shown again. The whole row hides only with a minimised header, not with
// „Auswertungen anzeigen“ (#1760). Same prefs as the right-click menu and Einstellungen (BalanceChartPrefs).
RowLayout {
    id: controls
    /// BarUnitMenu: the units to offer ([] = no menu), the current one and what "auto" stands for.
    property var units: []
    property string unit: ""
    property string resolved: ""
    signal unitChosen(string id)
    spacing: 8

    readonly property string choice: BalanceChartPrefs.collapsed ? "hidden" : BalanceChartPrefs.style
    readonly property var choices: [{ id: "hidden", title: qsTr("Ausgeblendet"), symbol: "eye.slash" }].concat(BalanceChartPrefs.styles)
    function choose(id) {
        if (id === "hidden") { BalanceChartPrefs.setCollapsed(true); return }
        BalanceChartPrefs.setStyle(id)
        BalanceChartPrefs.setCollapsed(false)
    }

    // Picker("Diagramm") .segmented, .controlSize(.small), icons only
    Rectangle {
        id: seg
        implicitHeight: 20
        implicitWidth: segRow.implicitWidth + 4
        radius: 5
        color: Theme.withAlpha(HeaderBand.secondary, 0.12)
        // .help("Diagrammart") on the picker; each segment names its type (.help(s.title))
        Accessible.role: Accessible.PageTabList; Accessible.name: qsTr("Diagramm"); Accessible.description: qsTr("Diagrammart")
        Row {
            id: segRow
            anchors.centerIn: parent
            Repeater {
                model: controls.choices
                Rectangle {
                    id: segment
                    required property var modelData
                    readonly property bool selected: controls.choice === modelData.id
                    width: 30; height: 16
                    radius: 4
                    color: selected ? HeaderBand.card : "transparent"
                    border.color: selected ? HeaderBand.rule : "transparent"
                    SFIcon { anchors.centerIn: parent; symbol: segment.modelData.symbol; size: 12; color: segment.selected ? HeaderBand.text : HeaderBand.secondary }
                    MouseArea { id: segArea; anchors.fill: parent; hoverEnabled: true; onClicked: controls.choose(segment.modelData.id) }
                    ToolTip.visible: segArea.containsMouse; ToolTip.delay: 600; ToolTip.text: modelData.title
                    Accessible.role: Accessible.PageTab; Accessible.name: modelData.title; Accessible.selected: selected
                    Accessible.onPressAction: controls.choose(modelData.id)
                }
            }
        }
    }

    // PieValueModeMenu (#889): share or amount in the pie's legend, right of the type picker
    Item {
        id: pieMenu
        visible: !BalanceChartPrefs.collapsed && BalanceChartPrefs.style === "pie"
        implicitWidth: pieRow.implicitWidth; implicitHeight: 20
        // a Menu on the Mac: Tab reaches it, Space / Return opens it below the label
        activeFocusOnTab: true
        Keys.onSpacePressed: modeMenu.popup(0, pieMenu.height)
        Keys.onReturnPressed: modeMenu.popup(0, pieMenu.height)
        Keys.onEnterPressed: modeMenu.popup(0, pieMenu.height)
        Rectangle { visible: pieMenu.activeFocus; anchors.fill: parent; anchors.margins: -2
                    radius: 4; color: "transparent"; border.width: 2; border.color: HeaderBand.accent }
        RowLayout {
            id: pieRow
            anchors.verticalCenter: parent.verticalCenter
            spacing: 3
            Text { text: BalanceChartPrefs.pieValueModeTitle; font.pixelSize: Theme.caption2; color: HeaderBand.secondary }
            SFIcon { symbol: "chevron.down"; size: 8; color: HeaderBand.secondary }
        }
        MouseArea { id: pieArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: modeMenu.popup() }
        ToolTip.visible: pieArea.containsMouse && !modeMenu.visible; ToolTip.delay: 600; ToolTip.text: qsTr("Kreis zeigt")
        Accessible.role: Accessible.ButtonMenu; Accessible.name: qsTr("Kreis zeigt"); Accessible.description: BalanceChartPrefs.pieValueModeTitle
        Accessible.onPressAction: modeMenu.popup()
        AppMenu {
            id: modeMenu
            Repeater {
                model: BalanceChartPrefs.pieValueModes
                AppMenuItem { required property var modelData; text: modelData.title; checkable: true
                              checked: BalanceChartPrefs.pieValueMode === modelData.id
                              onTriggered: { checked = Qt.binding(() => BalanceChartPrefs.pieValueMode === modelData.id); BalanceChartPrefs.setPieValueMode(modelData.id) } }
            }
        }
    }

    // BarUnitMenu: "Monate ⌄" / "Auto: Monate ⌄" in caption2, opens „Balken je“
    Item {
        id: unitMenu
        visible: !BalanceChartPrefs.collapsed && controls.units.length > 0
        readonly property string label: controls.resolved !== "" ? qsTr("Auto: %1").arg(BalanceChartPrefs.unitTitle(controls.resolved))
                                                                   : BalanceChartPrefs.unitTitle(controls.unit)
        implicitWidth: unitRow.implicitWidth; implicitHeight: 20
        // a Menu on the Mac: Tab reaches it, Space / Return opens it below the label
        activeFocusOnTab: true
        Keys.onSpacePressed: barMenu.popup(0, unitMenu.height)
        Keys.onReturnPressed: barMenu.popup(0, unitMenu.height)
        Keys.onEnterPressed: barMenu.popup(0, unitMenu.height)
        Rectangle { visible: unitMenu.activeFocus; anchors.fill: parent; anchors.margins: -2
                    radius: 4; color: "transparent"; border.width: 2; border.color: HeaderBand.accent }
        RowLayout {
            id: unitRow
            anchors.verticalCenter: parent.verticalCenter
            spacing: 3
            Text { text: unitMenu.label; font.pixelSize: Theme.caption2; color: HeaderBand.secondary }
            SFIcon { symbol: "chevron.down"; size: 8; color: HeaderBand.secondary }
        }
        MouseArea { id: unitArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: barMenu.popup() }
        ToolTip.visible: unitArea.containsMouse && !barMenu.visible; ToolTip.delay: 600; ToolTip.text: qsTr("Balken je")
        Accessible.role: Accessible.ButtonMenu; Accessible.name: qsTr("Balken je"); Accessible.description: label
        Accessible.onPressAction: barMenu.popup()
        AppMenu {
            id: barMenu
            Repeater {
                model: controls.units
                AppMenuItem { required property var modelData; text: modelData.title; checkable: true
                              checked: controls.unit === modelData.id
                              onTriggered: { checked = Qt.binding(() => controls.unit === modelData.id); controls.unitChosen(modelData.id) } }
            }
        }
    }
    Item { Layout.fillWidth: true }
    HeaderBandColorButton {}
}
