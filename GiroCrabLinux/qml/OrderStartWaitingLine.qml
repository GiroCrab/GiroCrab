import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// TransferSheetView.swift › OrderStartWaitingLine: above the buttons of the order sheets while a click
// on „freigeben“ waits for the banking policy (AppModel.startOrder).
RowLayout {
    visible: AppModel.orderStartWaiting
    Layout.fillWidth: true
    Layout.leftMargin: 20; Layout.rightMargin: 20; Layout.topMargin: 8
    spacing: 8
    BusyIndicator { running: parent.visible; implicitWidth: 18; implicitHeight: 18 }
    Text { text: qsTr("Sicherheitssperre wird geprüft …"); font.pixelSize: Theme.callout; color: Theme.secondary; elide: Text.ElideRight; Layout.fillWidth: true }
}
