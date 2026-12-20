import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// SavingsInterestUI.swift › SavingsInterestCard (#1785): terms, credited total, accrued interest and
// the next credit of an offline savings account with automatic interest.
Rectangle {
    id: card
    property var account: null
    property bool compact: false
    /// in the stream header (compact, on the header band): its colours (HeaderBand.qml) instead of the app's
    property bool onBand: false
    readonly property QtObject ink: onBand ? HeaderBand : Theme
    readonly property var info: account ? SavingsInterest.info(account.id) : null
    function money(cents) { return Fmt.money(cents, account ? account.currency : "EUR") }

    color: compact ? "transparent" : card.ink.card
    radius: 12
    border.color: compact ? "transparent" : card.ink.border
    implicitHeight: col.implicitHeight + (compact ? 0 : 32)
    ColumnLayout {
        id: col
        anchors.left: parent.left; anchors.right: parent.right; anchors.top: parent.top
        anchors.margins: card.compact ? 0 : 16
        spacing: 8
        RowLayout {
            Layout.fillWidth: true
            SFIcon { symbol: "percent"; size: 15; color: card.ink.text }
            Text { text: qsTr("Zinsen"); font.pixelSize: Theme.body + 1; font.weight: Font.DemiBold; color: card.ink.text }
            Text {
                text: card.info ? SavingsInterest.terms(card.info.setup) : ""
                horizontalAlignment: Text.AlignRight; elide: Text.ElideRight; Layout.fillWidth: true
                font.pixelSize: Theme.callout + 1; font.weight: Font.DemiBold; color: card.ink.secondary
                Sensitive { amounts: true }
            }
        }
        RowLayout {
            visible: card.compact
            Layout.fillWidth: true
            Text {
                text: card.info ? qsTr("Gutgeschrieben: %1").arg(card.money(card.info.status.credited_cents)) : ""
                elide: Text.ElideRight; Layout.fillWidth: true
                font.pixelSize: Theme.callout + 1; font.features: { "tnum": 1 }; color: card.ink.text
                Sensitive { amounts: true }
            }
            IconButton { onBand: card.onBand; text: qsTr("Zinsen …"); font.pixelSize: Theme.caption
                         onClicked: SavingsInterest.openEditor(card.account.id) }
        }
        Line { label: qsTr("Gutgeschrieben"); value: card.info ? card.money(card.info.status.credited_cents) : "" }
        Line { shown: card.info !== null && card.info.status.accrued_cents !== 0
               label: qsTr("Seit letzter Gutschrift"); value: card.info ? card.money(card.info.status.accrued_cents) : "" }
        Line { shown: card.info !== null && card.info.status.next_credit_date !== ""
               label: qsTr("Nächste Gutschrift")
               value: card.info ? Fmt.medium(card.info.status.next_credit_date) + " · " + card.money(card.info.status.next_credit_cents) : "" }
        Flow {
            visible: !card.compact
            Layout.fillWidth: true; Layout.topMargin: 2
            spacing: 8
            Button { text: qsTr("Jetzt buchen"); font.pixelSize: Theme.caption
                     enabled: card.info !== null && card.info.status.accrued_cents !== 0 && !SavingsInterest.booking
                     onClicked: SavingsInterest.bookNow(card.account.id) }
            Button { text: qsTr("Zinsen bearbeiten …"); font.pixelSize: Theme.caption; onClicked: SavingsInterest.openEditor(card.account.id) }
        }
    }

    component Line: RowLayout {
        id: line
        property string label
        property string value
        property bool shown: true
        visible: shown && !card.compact
        Layout.fillWidth: true
        Text { text: line.label; font.pixelSize: Theme.callout + 1; color: card.ink.secondary; elide: Text.ElideRight; Layout.fillWidth: true }
        Text { text: line.value; font.pixelSize: Theme.callout + 1; font.features: { "tnum": 1 }; color: card.ink.text; Sensitive { amounts: true } }
    }
}
