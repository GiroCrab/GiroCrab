import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// Borderless toolbar/inline button with an SF Symbol (Button { Label(…, systemImage:) }
// .buttonStyle(.borderless)); the symbol is drawn like every other icon (SFIcon).
ToolButton {
    id: b
    property string symbol
    property int symbolSize: 16
    /// on the header band: its colours (HeaderBand.qml) instead of the app's
    property bool onBand: false
    readonly property QtObject ink: onBand ? HeaderBand : Theme
    property color tint: enabled ? ink.secondary : Theme.withAlpha(ink.secondary, 0.4)
    /// Label colour (role: .destructive → Theme.negative).
    property color textColor: ink.text
    // on the band: hover and press in the band's tone, not the style's light button face
    Component { id: bandFace
        Rectangle { radius: 5; color: b.down ? Theme.withAlpha(b.ink.text, 0.18) : b.hovered || b.visualFocus ? Theme.withAlpha(b.ink.text, 0.1) : "transparent" } }
    Component.onCompleted: if (onBand) background = bandFace.createObject(b)
    implicitWidth: Math.max(28, content.implicitWidth + 12)
    implicitHeight: 26
    contentItem: Item {
        implicitWidth: content.implicitWidth; implicitHeight: content.implicitHeight
        RowLayout {
            id: content
            anchors.centerIn: parent
            spacing: 5
            SFIcon { visible: b.symbol !== ""; symbol: b.symbol; size: b.symbolSize; color: b.checked ? b.ink.accent : b.tint }
            Text { visible: b.text !== ""; text: b.text; font.pixelSize: b.font.pixelSize > 0 ? b.font.pixelSize : Theme.body; color: b.enabled ? b.textColor : b.ink.tertiary }
        }
    }
    // Label("…", systemImage:).labelStyle(.iconOnly) + .help (#571, ff91866): a symbol-only button
    // is read by its tooltip text instead of nothing; an explicit Accessible.name still wins.
    Accessible.name: text !== "" ? text : ToolTip.text
    ToolTip.visible: hovered && ToolTip.text !== ""
    ToolTip.delay: 600
}
