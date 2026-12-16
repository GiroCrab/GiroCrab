import QtQuick
import QtQuick.Controls

// IsinCopy.swift › IsinCopyButton (#3096): copies one ISIN, with a check mark for a moment as the
// answer. Like every copy of holdings it is off while privacy mode hides the screen (`exportAllowed`).
IconButton {
    id: b
    property string isin
    property bool copied: false
    symbol: copied ? "checkmark" : "doc.on.doc"; symbolSize: 11
    tint: copied ? Theme.inflow : enabled ? Theme.secondary : Theme.withAlpha(Theme.secondary, 0.4)
    implicitWidth: 18; implicitHeight: 18
    enabled: AppModel.exportAllowed
    onClicked: if (AppModel.copyHoldings(isin)) { copied = true; reset.restart() }
    Timer { id: reset; interval: 1200; onTriggered: b.copied = false }
    ToolTip.visible: hovered; ToolTip.delay: 600; ToolTip.text: qsTr("ISIN kopieren")
    Accessible.name: copied ? qsTr("Kopiert") : qsTr("ISIN kopieren")
}
