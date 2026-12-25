import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// DuplicatesUI.swift › choice(…): one entry of a pair as a large click target, green with a check
// mark when it stays, red and dimmed when it goes. Colour is never the only cue (mark + text).
// Category, note and tags are always shown: the comparison is what the user decides on; the marks
// say what moves on merge (Duplicates.marks).
AbstractButton {
    id: choice
    required property var side
    required property var partner
    property string symbol: ""
    property string label: ""
    property bool kept: false
    signal chosen()
    readonly property var marks: Duplicates.marks(side, kept, partner)

    Layout.fillWidth: true
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.RadioButton
    Accessible.checked: kept
    Accessible.name: label + ", " + (kept ? qsTr("bleibt") : qsTr("wird entfernt"))
    Accessible.description: kept ? qsTr("Dieser Eintrag bleibt") : qsTr("Antippen, um diesen Eintrag zu behalten")
    Keys.onReturnPressed: clicked()
    Keys.onEnterPressed: clicked()
    onClicked: chosen()
    opacity: kept ? 1 : 0.7
    // dimmed as one picture: per item, the text would show through the bug report's smudges
    layer.enabled: !kept
    padding: 8

    background: Rectangle {
        radius: 8
        color: Qt.rgba((choice.kept ? Theme.inflow : Theme.negative).r, (choice.kept ? Theme.inflow : Theme.negative).g,
                       (choice.kept ? Theme.inflow : Theme.negative).b, 0.12)
        border.color: choice.activeFocus ? Theme.accent : "transparent"
    }

    component Mark: Text {
        property bool carried: false
        property bool replaced: false
        visible: carried || replaced
        text: carried ? qsTr("wird übernommen") : qsTr("wird ersetzt")
        color: carried ? Theme.inflow : Theme.negative
        font.pixelSize: Theme.caption
    }

    contentItem: RowLayout {
        spacing: 8
        SFIcon { Layout.alignment: Qt.AlignTop; symbol: choice.kept ? "checkmark.circle.fill" : "circle"
                 color: choice.kept ? Theme.inflow : Theme.tertiary }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 1
            RowLayout {
                spacing: 4
                SFIcon { symbol: choice.symbol; size: 12; color: Theme.tertiary }
                Text { text: choice.label; font.pixelSize: Theme.caption; color: Theme.tertiary }
            }
            RowLayout {
                Layout.fillWidth: true
                spacing: 6
                Text { text: Fmt.medium(choice.side.booking_date); font.pixelSize: Theme.body; color: Theme.text; font.features: { "tnum": 1 } }
                Text { text: choice.side.counterparty === "" ? qsTr("Ohne Name") : choice.side.counterparty
                       font.pixelSize: Theme.body; color: Theme.text; elide: Text.ElideRight; Layout.fillWidth: true; Sensitive {} }
            }
            Text { text: choice.side.purpose; visible: text !== ""; Layout.fillWidth: true; maximumLineCount: 2; wrapMode: Text.Wrap
                   elide: Text.ElideRight; font.pixelSize: Theme.caption; color: Theme.secondary; Sensitive {} }
            RowLayout {
                Layout.topMargin: 3
                spacing: 4
                SFIcon { symbol: "folder"; size: 12 }
                Text { text: choice.side.category_name === "" ? qsTr("Ohne Kategorie") : choice.side.category_name
                       font.pixelSize: Theme.caption; color: Theme.secondary; Sensitive { labels: true } }
                Text { visible: choice.side.category_name !== ""; text: choice.side.category_by_hand ? qsTr("(von Hand)") : qsTr("(Regel)")
                       font.pixelSize: Theme.caption; color: Theme.tertiary }
                Mark { carried: choice.marks.categoryCarried; replaced: choice.marks.categoryReplaced }
            }
            RowLayout {
                visible: choice.side.note !== ""
                Layout.fillWidth: true
                spacing: 4
                SFIcon { Layout.alignment: Qt.AlignTop; symbol: "note.text"; size: 12 }
                Text { text: choice.side.note; Layout.maximumWidth: choice.availableWidth - 160; maximumLineCount: 2; wrapMode: Text.Wrap
                       elide: Text.ElideRight; font.pixelSize: Theme.caption; color: Theme.secondary; Sensitive {} }
                Mark { Layout.alignment: Qt.AlignTop; carried: choice.marks.noteCarried }
                Item { Layout.fillWidth: true }
            }
            RowLayout {
                visible: choice.side.tags.length > 0
                Layout.fillWidth: true
                spacing: 4
                SFIcon { symbol: "tag"; size: 12 }
                Text { text: choice.side.tags.join(", "); Layout.maximumWidth: choice.availableWidth - 160; elide: Text.ElideRight
                       font.pixelSize: Theme.caption; color: Theme.secondary; Sensitive { tagName: true } }
                Mark { carried: choice.marks.tagsCarried }
                Item { Layout.fillWidth: true }
            }
        }
        Text { Layout.alignment: Qt.AlignTop; text: choice.kept ? qsTr("bleibt") : qsTr("wird entfernt")
               font.pixelSize: Theme.caption; color: choice.kept ? Theme.inflow : Theme.negative }
    }
}
