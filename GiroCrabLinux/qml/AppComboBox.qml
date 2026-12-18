import QtQuick
import QtQuick.Controls

// ComboBox whose popup entries show their text literally (AppMenuItem): the stock
// delegate reads "&" as a mnemonic, so "Wohnen & Energie" became "Wohnen _Energie".
// Entries `{ header: true, … }` are section titles that cannot be chosen, `{ separator: true }`
// a divider (Picker › Divider).
ComboBox {
    id: control
    /// Index from which the entries are personal (account names) and covered in privacy mode and reports;
    /// -1: none. Entries before it (e.g. „Alle Konten“) stay readable.
    property int sensitiveFrom: -1
    // The shown value ends in "…" when it does not fit (Fusion's read-only text field cut it off
    // mid-word, e.g. an IBAN after the account name). No AppComboBox is editable.
    // Wrapped in an Item: its implicit width stays 0 like Fusion's text field, so the box keeps
    // its width instead of growing with the text.
    contentItem: Item {
        implicitHeight: label.implicitHeight
        Text {
            id: label
            anchors.fill: parent
            leftPadding: 4 - control.padding
            rightPadding: 4 - control.padding
            topPadding: 4; bottomPadding: 4
            text: control.displayText
            textFormat: Text.PlainText   // a name like "<b>Miete</b>" is shown literally
            font: control.font
            color: control.palette.buttonText
            verticalAlignment: Text.AlignVCenter
            elide: Text.ElideRight
        }
        Rectangle {   // keyboard focus ring (Fusion draws it in its text field)
            x: 1 - control.leftPadding; y: 1
            width: control.width - 2; height: control.height - 2
            radius: 1.7
            color: "transparent"
            border.color: Theme.withAlpha(Theme.accent, 0.4)
            visible: control.visualFocus
        }
    }
    delegate: AppMenuItem {
        required property var model
        required property var modelData
        required property int index
        /// `{ header: true, title }`: a section title (Picker › Section), not choosable
        readonly property bool isHeader: !!(modelData && modelData.header)
        readonly property bool isSeparator: !!(modelData && modelData.separator)
        width: ListView.view ? ListView.view.width : implicitWidth
        implicitHeight: isSeparator ? 9 : Math.max(28, implicitContentHeight + topPadding + bottomPadding)
        text: isSeparator ? "" : (control.textRole ? model[control.textRole] : model.modelData)
        enabled: !isHeader && !isSeparator
        Rectangle { visible: parent.isSeparator; anchors.centerIn: parent; width: parent.width - 12; height: 1; color: Theme.border }
        font.pixelSize: isHeader ? Theme.caption : Theme.body
        font.weight: isHeader ? Font.DemiBold : Font.Normal
        highlighted: control.highlightedIndex === index && !isHeader
        hoverEnabled: control.hoverEnabled
        Sensitive { when: control.sensitiveFrom >= 0 && index >= control.sensitiveFrom }
    }
}
