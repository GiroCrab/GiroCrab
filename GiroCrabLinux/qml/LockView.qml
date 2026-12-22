import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// RootView.swift › LockView: the vault is locked (or failed to open).
// Touch ID / Face ID become the keyring prompt (KWallet / GNOME Schlüsselbund).
// Mac window look (standardBody): MacLaunchBackground, MacHeroIcon, spacing 16, padding 40.
LaunchBackground {
    id: lock
    property string error: ""
    /// The unlock has been waiting for a while: most likely a keyring prompt the
    /// user hasn't noticed (behind the window, other screen).
    property bool waitingLong: false
    readonly property bool unlocking: AppModel.vaultState === "unlocking"
    onUnlockingChanged: { waitingLong = false; if (unlocking) waitTimer.restart() }
    Timer { id: waitTimer; interval: 5000; onTriggered: lock.waitingLong = lock.unlocking }

    // Linux: the crab, title and button stand still; what appears while unlocking (status,
    // keyring hint, error) grows below them instead of pushing the centred column up.
    ColumnLayout {
        id: main
        anchors.horizontalCenter: parent.horizontalCenter
        // centred with room for one status line below; in a low window keep a fixed 150 px for
        // the status block (spinner, keyring hint) below the 16 px gap, so it stays inside the
        // window without the column moving when that block appears. The reservation wins over
        // the top margin (at 480 px the column starts near the top edge).
        y: Math.max(0, Math.min((lock.height - implicitHeight - 40) / 2, lock.height - implicitHeight - 16 - 150))
        width: Math.min(parent.width - 80, 520)
        spacing: 16
        HeroIcon {
            Layout.alignment: Qt.AlignHCenter
            // .padding(.bottom, -22)
            Layout.preferredHeight: implicitHeight - 22
            // 270 like the Mac; smaller only when the window is too low for it
            size: Math.max(120, Math.min(270, (lock.height - 80 - 330) / 1.3))
            phase: AppModel.unlockCelebrating ? "unlocked" : lock.error !== "" ? "failed"
                 : lock.unlocking ? "unlocking" : "idle"
            busy: lock.unlocking && AppModel.unlockPhase !== "loading"
            loading: lock.unlocking && AppModel.unlockPhase === "loading"
        }
        Text { Layout.alignment: Qt.AlignHCenter; text: qsTr("GiroCrab ist gesperrt"); font.pixelSize: Theme.title + 2; font.weight: Font.Bold; color: Theme.text }
        Text {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap
            text: qsTr("Ihre Buchungen liegen in einem verschlüsselten Tresor.\nDer Schlüssel verlässt nie den Schlüsselbund dieses Geräts.")
            font.pixelSize: Theme.body + 1; color: Theme.secondary
            Layout.bottomMargin: 6
        }
        Button {
            Layout.alignment: Qt.AlignHCenter
            text: qsTr("Mit Schlüsselbund entsperren")
            icon.name: "object-unlocked"
            // Fusion draws the icon of a highlighted button white, also on its light face
            icon.color: palette.buttonText
            highlighted: true
            enabled: !lock.unlocking
            padding: 10; leftPadding: 18; rightPadding: 18
            onClicked: AppModel.unlock()
        }
    }
    ColumnLayout {
        anchors.top: main.bottom; anchors.topMargin: 16
        anchors.horizontalCenter: parent.horizontalCenter
        width: main.width
        spacing: 16
        ColumnLayout {
            visible: lock.unlocking
            Layout.alignment: Qt.AlignHCenter
            spacing: 6
            // HStack(spacing: 8) { ProgressView().controlSize(.small); Text(…).foregroundStyle(Theme.secondary) }
            RowLayout {
                Layout.alignment: Qt.AlignHCenter
                spacing: 8
                Spinner { size: 16 }
                Text {
                    text: AppModel.unlockPhase === "loading" ? qsTr("Tresor wird geöffnet – Buchungen werden geladen …")
                                                             : qsTr("Warte auf den Schlüsselbund …")
                    color: Theme.secondary; font.pixelSize: Theme.body + 1
                }
            }
            Text {
                visible: AppModel.unlockPhase === "loading"
                Layout.alignment: Qt.AlignHCenter
                text: qsTr("Bei vielen Buchungen kann das einen Moment dauern.")
                color: Theme.secondary; font.pixelSize: Theme.callout
            }
        }
        Text {
            visible: lock.unlocking && lock.waitingLong && AppModel.unlockPhase === "keyring"
            Layout.fillWidth: true; horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap
            text: qsTr("Bitte bestätigen Sie die Abfrage des Schlüsselbunds (KWallet oder GNOME Schlüsselbund). Sie kann hinter diesem Fenster oder auf einem anderen Bildschirm liegen.")
            font.pixelSize: Theme.callout + 1; color: Theme.warning
        }
        // at most four lines, so a long message stays in the reserved space; the whole text on
        // hover and, for keyboard and touch, in the error dialog
        Text {
            id: errorText
            visible: lock.error !== ""
            Layout.fillWidth: true; horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap
            maximumLineCount: 4; elide: Text.ElideRight
            text: lock.error; font.pixelSize: Theme.callout + 1; color: Theme.negative
            HoverHandler { id: errorHover }
            ToolTip.visible: errorText.truncated && errorHover.hovered
            ToolTip.text: lock.error
        }
        // side by side, so both stay inside the reserved space
        RowLayout {
            Layout.alignment: Qt.AlignHCenter
            spacing: 8
            readonly property bool showsWhole: lock.error !== "" && errorText.truncated
            readonly property bool showsBack: AppModel.lockPreview && !AppModel.vaultMayHoldRealData() && !lock.unlocking
            visible: showsWhole || showsBack
            Button {
                id: wholeMessage
                visible: parent.showsWhole
                text: qsTr("Ganze Meldung anzeigen"); flat: true
                onClicked: { AppModel.errorTitle = qsTr("GiroCrab ist gesperrt"); AppModel.errorMessage = lock.error }
            }
            Button {
                id: backToDemo
                visible: parent.showsBack
                text: qsTr("Zurück zur Demo"); flat: true
                onClicked: AppModel.endLockPreview()
            }
        }
    }
}
