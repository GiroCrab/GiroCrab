import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// RefundGroupSheet.swift: several selected bookings assigned to one refund (or one original)
// together (#3399). docs/ERSTATTUNGEN_UI.md
Sheet {
    id: sheet
    visible: AppModel.refundGroupIDs !== null
    sheetWidth: 620
    padding: 22
    property var bookings: []
    property var sumCents: null
    property var candidates: []
    property bool loading: true
    property string search: ""
    property string error: ""
    /// The core's answer to the last link: how many were linked and skipped.
    property var outcome: null
    readonly property bool pending: loading || AppModel.refundEditing
    /// The bookings are refunds paying back an expense (the core checks that all share one sign).
    readonly property bool paysBack: bookings.length > 0 && bookings[0].amount_cents > 0
    function reload() {
        if (AppModel.refundGroupIDs === null) return
        searchTimer.stop()
        loading = true; error = ""; candidates = []
        const ids = AppModel.refundGroupIDs, query = search
        AppModel.loadOffMain("refundGroupSheet", () => [["refund_group_sheet", { transaction_ids: ids, query: query }]], results => {
            const data = results[0]
            bookings = data.bookings; sumCents = data.sum_cents; candidates = data.candidates
            error = data.error || ""
            loading = false
        }, message => { error = message; loading = false }, true)
    }
    function link(row) {
        if (pending || error !== "" || row.open_cents === 0) return
        AppModel.changeRefundGroup({ transaction_ids: AppModel.refundGroupIDs, counterpart_id: row.transaction_id,
            counterpart_part: row.part }, "link", r => { sheet.outcome = r })
    }
    onAboutToShow: reload()
    onClosed: { searchTimer.stop(); AppModel.cancelLoad("refundGroupSheet"); AppModel.refundGroupIDs = null }
    property Timer searchTimer: Timer { interval: 200; onTriggered: sheet.reload() }
    onSearchChanged: {
        AppModel.cancelLoad("refundGroupSheet")
        loading = true; candidates = []
        searchTimer.restart()
    }
    property Connections changes: Connections {
        target: AppModel
        function onRefundLinksRevisionChanged() { sheet.reload() }
        function onBookingsChanged() { sheet.reload() }
        function onVaultGenerationChanged() { sheet.close() }
    }

    ColumnLayout {
        width: sheet.availableWidth
        spacing: 10
        RowLayout {
            id: head
            Layout.fillWidth: true
            Text { Layout.fillWidth: true; text: sheet.paysBack ? qsTr("Ursprüngliche Buchung zuordnen") : qsTr("Erstattung zuordnen"); font.pixelSize: Theme.title3; font.weight: Font.Bold; color: Theme.text }
            Button { text: qsTr("Fertig"); highlighted: true; onClicked: sheet.close() }
        }
        // below the title one scroll area, as high as the window leaves: in a small window (480 px)
        // four bookings, the hint and the outcome lines never push the list below the card
        ScrollView {
            id: scroll
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(body.implicitHeight, sheet.maxBodyHeight - head.implicitHeight - 10)
            contentWidth: availableWidth
            clip: true
            ColumnLayout {
                id: body
                width: scroll.availableWidth
                spacing: 10
                Repeater {
                    model: sheet.bookings.slice(0, 4)
                    RowLayout {
                        id: own
                        required property var modelData
                        Layout.fillWidth: true
                        spacing: 8
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2
                            Text { text: own.modelData.merchant_name || own.modelData.counterparty; textFormat: Text.PlainText; font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text; elide: Text.ElideRight; Layout.fillWidth: true; Sensitive {} }
                            Text { text: [Fmt.medium(own.modelData.booking_date), own.modelData.account_name].filter(t => t !== "").join(" · "); textFormat: Text.PlainText; font.pixelSize: Theme.caption; color: Theme.secondary; elide: Text.ElideRight; Layout.fillWidth: true; Sensitive {} }
                        }
                        Text { text: Fmt.money(own.modelData.amount_cents, own.modelData.currency); font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text; Sensitive { amounts: true } }
                    }
                }
                Text { visible: sheet.bookings.length > 4; text: qsTr("und %1 weitere").arg(sheet.bookings.length - 4); font.pixelSize: Theme.caption; color: Theme.secondary }
                // one currency only: amounts in different currencies are never added up (#569)
                Text {
                    visible: sheet.sumCents !== null && sheet.bookings.length > 0
                    text: visible ? qsTr("Summe %1").arg(Fmt.money(sheet.sumCents, sheet.bookings[0].currency)) : ""
                    font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.text
                    Sensitive { amounts: true }
                }
                Text { Layout.fillWidth: true; text: qsTr("Zugeordnet wird nach Datum, die älteste Buchung zuerst. Reicht der offene Betrag nicht für alle, bleiben die übrigen offen."); font.pixelSize: Theme.callout; color: Theme.secondary; wrapMode: Text.WordWrap }
                TextField { id: searchField; Layout.fillWidth: true; placeholderText: qsTr("Name oder Verwendungszweck suchen"); onTextEdited: sheet.search = text; Sensitive { when: searchField.text !== "" } }
                Text { Layout.fillWidth: true; visible: sheet.error !== ""; text: sheet.error; textFormat: Text.PlainText; font.pixelSize: Theme.callout; color: Theme.negative; wrapMode: Text.WordWrap }
                Text { visible: sheet.outcome !== null; text: sheet.outcome ? qsTr("Verknüpft: %1").arg(sheet.outcome.linked.length) : ""; font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.text }
                Text { visible: !!sheet.outcome && sheet.outcome.skipped.length > 0; text: sheet.outcome ? qsTr("Nicht verknüpft, weil kein Betrag mehr offen war: %1").arg(sheet.outcome.skipped.length) : ""; font.pixelSize: Theme.caption; color: Theme.warning; wrapMode: Text.WordWrap; Layout.fillWidth: true }
                BusyIndicator { running: sheet.pending; visible: running; Layout.alignment: Qt.AlignHCenter; Layout.preferredHeight: 24 }
                ScrollView {
                    Layout.fillWidth: true
                    Layout.preferredHeight: Math.max(100, Math.min(400, sheet.maxBodyHeight - 300))
                    clip: true
                    contentWidth: availableWidth
                    ColumnLayout {
                        width: parent.width
                        spacing: 2
                        Text { visible: sheet.candidates.length > 0; text: sheet.search.trim() !== "" ? qsTr("Suchergebnisse") : sheet.paysBack ? qsTr("Ursprüngliche Buchungen") : qsTr("Erstattungen"); font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.secondary }
                        Repeater {
                            model: sheet.candidates
                            ItemDelegate {
                                id: rr
                                required property var modelData
                                Layout.fillWidth: true
                                enabled: !sheet.pending && sheet.error === "" && modelData.open_cents > 0
                                opacity: enabled ? 1 : 0.45
                                padding: 7
                                onClicked: sheet.link(modelData)
                                Accessible.name: AppModel.masking(modelData.merchant_name, AppModel.redactPersonal)
                                ToolTip.visible: hovered; ToolTip.delay: 600
                                ToolTip.text: modelData.open_cents === 0 ? qsTr("Diese Buchung ist bereits vollständig erstattet.") : qsTr("Mit dieser Buchung verknüpfen")
                                contentItem: RowLayout {
                                    spacing: 10
                                    SFIcon { symbol: "circle"; size: 18; color: Theme.tertiary }
                                    ColumnLayout {
                                        Layout.fillWidth: true
                                        spacing: 2
                                        Text { text: rr.modelData.merchant_name; textFormat: Text.PlainText; font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text; elide: Text.ElideRight; Layout.fillWidth: true; Sensitive {} }
                                        Text { text: [Fmt.medium(rr.modelData.booking_date), rr.modelData.account_name, rr.modelData.part_label].filter(t => t !== "").join(" · "); textFormat: Text.PlainText; font.pixelSize: Theme.caption; color: Theme.secondary; elide: Text.ElideRight; Layout.fillWidth: true; Sensitive {} Sensitive { labels: true; when: rr.modelData.part_label !== "" } Sensitive { amounts: true; when: rr.modelData.part_label !== "" } }
                                        Text { text: rr.modelData.purpose; textFormat: Text.PlainText; visible: text !== ""; font.pixelSize: Theme.caption; color: Theme.secondary; elide: Text.ElideRight; Layout.fillWidth: true; Sensitive {} }
                                    }
                                    Text { text: Fmt.money(rr.modelData.amount_cents, rr.modelData.currency); font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text; Sensitive { amounts: true } }
                                }
                            }
                        }
                        Text { visible: !sheet.pending && sheet.error === "" && sheet.candidates.length === 0; text: qsTr("Keine passenden Buchungen"); font.pixelSize: Theme.callout; color: Theme.secondary }
                    }
                }
            }
        }
    }
}
