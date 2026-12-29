import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// DuplicatesUI.swift › DuplicatesSheet (#1497, #2576): pairs of a bank booking and an imported
// MoneyMoney row that may be the same booking, or the same booking fetched twice under two bank
// ids. The user clicks the entry whose texts stay (green, „bleibt“); the other is shown red
// („wird entfernt“); category, notes and tags of both are kept by the core. Nothing is merged
// without the user's click.
Sheet {
    id: sheet
    sheetWidth: 720
    visible: Duplicates.showSheet
    onClosed: { Duplicates.close(); keepsBank = ({}) }

    /// Entry whose texts stay, per pair (`true` = the bank's). Unset = the bank's: later fetches
    /// deliver its wording, and MoneyMoney's may be a raw format.
    property var keepsBank: ({})
    function keeps(pair) { const k = keepsBank[Duplicates.key(pair)]; return k === undefined ? true : k }
    function choose(pair, bank) {
        const next = Object.assign({}, keepsBank)
        next[Duplicates.key(pair)] = bank
        keepsBank = next
    }

    ColumnLayout {
        width: sheet.availableWidth
        spacing: 0
        RowLayout {
            Layout.fillWidth: true
            Text { text: qsTr("Mögliche Duplikate"); font.pixelSize: Theme.body + 2; font.weight: Font.DemiBold; color: Theme.text; Layout.fillWidth: true }
            Button { text: qsTr("Fertig"); highlighted: true; onClicked: sheet.close() }
        }
        Text {
            Layout.fillWidth: true
            Layout.topMargin: 10
            Layout.bottomMargin: 10
            wrapMode: Text.WordWrap
            font.pixelSize: Theme.caption
            color: Theme.secondary
            text: qsTr("Gleiches Konto, gleicher Betrag: ein Bankabruf und ein Eintrag aus dem Datenimport höchstens drei Tage auseinander, oder dieselbe Buchung zweimal von der Bank (gleicher Tag, gleicher Text). Tippen Sie den Eintrag an, dessen Texte bleiben sollen. Nichts, was Sie eingetragen haben, geht verloren: Eine von Hand vergebene Kategorie gewinnt, Notizen werden zusammengefügt, Tags beider bleiben. „wird übernommen“ zeigt, was vom entfernten Eintrag mitkommt.")
        }
        Rectangle { Layout.fillWidth: true; height: 1; color: Theme.border }
        ScrollView {
            id: scroll
            ScrollBar.vertical: ScrollViewBar {}
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(list.implicitHeight + 24, Math.max(200, sheet.maxBodyHeight - 140))
            contentWidth: availableWidth
            clip: true
            SettingsFormSection {
                id: list
                y: 12
                width: scroll.availableWidth - 4
                title: qsTr("Paare (%1)").arg(Duplicates.pairs.length)
                Text {
                    visible: Duplicates.pairs.length === 0
                    Layout.fillWidth: true
                    font.pixelSize: Theme.body
                    color: Theme.secondary
                    text: Duplicates.loading ? qsTr("Suchen …") : qsTr("Keine möglichen Duplikate gefunden.")
                }
                Repeater {
                    model: Duplicates.pairs
                    ColumnLayout {
                        id: row
                        required property var modelData
                        readonly property bool keepBank: sheet.keeps(modelData)
                        Layout.fillWidth: true
                        spacing: 6
                        RowLayout {
                            Layout.fillWidth: true
                            Text { text: row.modelData.account_name; font.pixelSize: Theme.caption; color: Theme.secondary
                                   elide: Text.ElideRight; Layout.fillWidth: true; Sensitive {} }
                            Text { text: Fmt.money(row.modelData.amount_cents, row.modelData.currency); font.pixelSize: Theme.body
                                   font.features: { "tnum": 1 }
                                   color: row.modelData.amount_cents < 0 ? Theme.outflow : Theme.inflow; Sensitive { amounts: true } }
                        }
                        DuplicateChoice {
                            side: row.modelData.bank
                            partner: row.modelData.imported
                            symbol: "building.columns"
                            label: qsTr("Bankabruf")
                            kept: row.keepBank
                            onChosen: sheet.choose(row.modelData, true)
                        }
                        DuplicateChoice {
                            side: row.modelData.imported
                            partner: row.modelData.bank
                            symbol: row.modelData.kind === "Bank" ? "building.columns" : "square.and.arrow.down"
                            label: row.modelData.kind === "Bank" ? qsTr("Bankabruf (zweite Kennung)") : qsTr("Aus dem Datenimport")
                            kept: !row.keepBank
                            onChosen: sheet.choose(row.modelData, false)
                        }
                        RowLayout {
                            Layout.fillWidth: true
                            Item { Layout.fillWidth: true }
                            Button { text: qsTr("Kein Duplikat"); onClicked: Duplicates.dismiss(row.modelData) }
                            Button { text: qsTr("Zusammenführen"); highlighted: true; onClicked: Duplicates.merge(row.modelData, row.keepBank) }
                        }
                    }
                }
            }
        }
    }
}
