import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// .confirmationDialog(title, …) { Button(role: .destructive); Button("Abbrechen", role: .cancel) } message: { … }
// HIG: "Abbrechen" stays the default; the destructive action is never triggered by Return.
Sheet {
    id: dlg
    // an alert on the Mac: never in the bug report picture (ReportDialogs.qml)
    reportCapturable: false
    property string heading
    property string message
    property string actionTitle
    /// role: .destructive (red); false = a plain action such as "Archivieren"
    property bool destructive: true
    /// Title of the cancel button (role: .cancel), e.g. "Weiter suchen".
    property string cancelTitle: qsTr("Abbrechen")
    /// Optional third, neutral button between cancel and action (empty = none),
    /// e.g. "Vorerst behalten"; emits `secondary()`.
    property string secondaryTitle: ""
    /// Opt-in: show the choices as a full-width vertical list (secondary, action,
    /// cancel) like a Mac confirmationDialog with several choices, so long titles
    /// still fit at larger text sizes. Default false = the usual button row.
    property bool stackedButtons: false
    signal confirmed()
    signal secondary()
    sheetWidth: 400
    ColumnLayout {
        width: dlg.availableWidth
        spacing: 12
        Text { id: title; text: dlg.heading; font.pixelSize: Theme.body + 2; font.weight: Font.Bold; color: Theme.text; wrapMode: Text.WordWrap; Layout.fillWidth: true }
        // a long message scrolls in a small window, so the buttons stay in reach
        ScrollView {
            id: scroll
            visible: dlg.message !== ""
            readonly property real chrome: title.height + (dlg.stackedButtons ? stack : row).implicitHeight + 2 * 12
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(body.implicitHeight, Math.max(40, dlg.maxBodyHeight - chrome))
            ScrollBar.vertical: ScrollViewBar {}
            contentWidth: availableWidth
            Text { id: body; width: scroll.availableWidth; text: dlg.message; font.pixelSize: Theme.body; color: Theme.secondary; wrapMode: Text.WordWrap }
        }
        RowLayout {
            id: row
            visible: !dlg.stackedButtons
            Layout.fillWidth: true
            Item { Layout.fillWidth: true }
            Button { text: dlg.cancelTitle; onClicked: dlg.close(); focus: !dlg.stackedButtons }
            Button {
                visible: dlg.secondaryTitle !== ""
                text: dlg.secondaryTitle
                onClicked: { dlg.close(); dlg.secondary() }
            }
            Button {
                text: AppModel.menuText(dlg.actionTitle)   // may carry names with "&"
                palette.buttonText: dlg.destructive ? Theme.negative : Theme.text
                onClicked: { dlg.close(); dlg.confirmed() }
            }
        }
        // stackedButtons: .confirmationDialog order – secondary on top, cancel last
        ColumnLayout {
            id: stack
            visible: dlg.stackedButtons
            Layout.fillWidth: true
            spacing: 6
            Button {
                visible: dlg.secondaryTitle !== ""
                text: dlg.secondaryTitle
                Layout.fillWidth: true
                onClicked: { dlg.close(); dlg.secondary() }
            }
            Button {
                text: AppModel.menuText(dlg.actionTitle)
                palette.buttonText: dlg.destructive ? Theme.negative : Theme.text
                Layout.fillWidth: true
                onClicked: { dlg.close(); dlg.confirmed() }
            }
            Button { text: dlg.cancelTitle; Layout.fillWidth: true; onClicked: dlg.close(); focus: dlg.stackedButtons }
        }
    }
}
