import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// PlanningUI.swift › CashflowBookingDetailSheet (#2272): a click on a cashflow bar shows the bookings
// behind it with their share of the bar, filtered by category, both lists sortable (CashflowDetail.qml).
Sheet {
    id: sheet
    sheetWidth: 760
    visible: CashflowDetail.selection !== null
    onClosed: CashflowDetail.close()
    readonly property var sel: CashflowDetail.selection
    readonly property var rows: CashflowDetail.rows
    readonly property var shown: { CashflowDetail.categoryFilter; CashflowDetail.bookingSort; return CashflowDetail.visibleRows(rows) }
    /// The popup entries are drawn outside the closed control's Sensitive boxes: they mask the sum
    /// (and a category name) as text, so amount privacy hides the sums but keeps the names.
    function label(name, list) {
        return name + " (" + list.length + " · " + AppModel.masking(CashflowDetail.formattedTotal(list), AppModel.redactAmounts) + ")"
    }
    /// The category picker: groups, names and order of the same rows in one binding.
    readonly property var categoryOptions: {
        CashflowDetail.categorySort
        const g = CashflowDetail.groups(rows), n = CashflowDetail.names(g)
        return [{ key: "all", text: label(qsTr("Alle Kategorien"), rows) }]
            .concat(CashflowDetail.sortedCategories(g, n).map(k => ({ key: k, text: label(AppModel.masking(n[k], AppModel.redactLabels), g[k]) })))
    }

    ColumnLayout {
        width: sheet.availableWidth
        spacing: 12
        RowLayout {
            Layout.fillWidth: true
            ColumnLayout {
                spacing: 4
                Text { text: sheet.sel ? sheet.sel.label : ""; font.pixelSize: Theme.body + 2; font.weight: Font.DemiBold; color: Theme.text }
                Text { text: sheet.sel && sheet.sel.income ? qsTr("Einnahmen") : qsTr("Ausgaben"); font.pixelSize: Theme.body; color: Theme.secondary }
            }
            Item { Layout.fillWidth: true }
            Button { text: qsTr("Schließen"); Layout.alignment: Qt.AlignTop; onClicked: sheet.close() }
        }
        RowLayout {
            Layout.fillWidth: true
            Text { text: qsTr("Cashflow-Summe"); font.pixelSize: Theme.body; color: Theme.text; Layout.fillWidth: true }
            Text { text: CashflowDetail.headerTotal(); font.pixelSize: Theme.body + 2; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                   color: sheet.sel && sheet.sel.income ? Theme.inflow : Theme.outflow; Sensitive { amounts: true } }
        }
        Text {
            visible: CashflowDetail.loading || CashflowDetail.failed
            text: CashflowDetail.failed ? qsTr("Buchungen nicht verfügbar") : qsTr("Buchungen werden geladen …")
            font.pixelSize: Theme.body; color: Theme.secondary
            Layout.alignment: Qt.AlignHCenter; Layout.topMargin: 40; Layout.bottomMargin: 40
        }
        ColumnLayout {
            visible: !CashflowDetail.loading && !CashflowDetail.failed
            Layout.fillWidth: true
            spacing: 10
            AppComboBox {
                Layout.fillWidth: true
                Accessible.name: qsTr("Kategorie")
                model: sheet.categoryOptions
                textRole: "text"
                currentIndex: Math.max(0, sheet.categoryOptions.findIndex(o => String(o.key) === String(CashflowDetail.categoryFilter)))
                onActivated: i => CashflowDetail.categoryFilter = sheet.categoryOptions[i].key
                // names of categories and their sums
                Sensitive { labels: true }
                Sensitive { amounts: true }
            }
            RowLayout {
                Layout.fillWidth: true
                spacing: 10
                AppComboBox {
                    Layout.fillWidth: true
                    Accessible.name: qsTr("Kategorien sortieren")
                    readonly property var keys: ["alphabetical", "amount", "count"]
                    model: [qsTr("Alphabetisch"), qsTr("Höchster Gesamtbetrag"), qsTr("Meiste Buchungen")]
                    currentIndex: keys.indexOf(CashflowDetail.categorySort)
                    onActivated: i => CashflowDetail.categorySort = keys[i]
                }
                AppComboBox {
                    Layout.fillWidth: true
                    Accessible.name: qsTr("Buchungen sortieren")
                    readonly property var keys: ["newest", "oldest", "largest", "smallest"]
                    model: [qsTr("Neueste zuerst"), qsTr("Älteste zuerst"), qsTr("Größter Betrag zuerst"), qsTr("Kleinster Betrag zuerst")]
                    currentIndex: keys.indexOf(CashflowDetail.bookingSort)
                    onActivated: i => CashflowDetail.bookingSort = keys[i]
                }
            }
            RowLayout {
                Layout.fillWidth: true
                Text { text: qsTr("%1 / %2 Buchungen").arg(sheet.shown.length).arg(sheet.rows.length); font.pixelSize: Theme.caption; color: Theme.secondary
                       Layout.fillWidth: true; Sensitive { amounts: true } }
                Text { text: qsTr("Gefilterte Summe"); font.pixelSize: Theme.caption; color: Theme.secondary }
                Text { text: CashflowDetail.formattedTotal(sheet.shown); font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.text
                       Sensitive { amounts: true } }
            }
            Text {
                visible: sheet.sel !== null && CashflowDetail.sum(sheet.rows) !== sheet.sel.expectedCents
                text: qsTr("Die Cashflow-Summe hat sich seit dem Öffnen der Übersicht geändert.")
                font.pixelSize: Theme.caption; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true
            }
            Text {
                visible: sheet.shown.length === 0
                text: qsTr("Keine passenden Buchungen")
                font.pixelSize: Theme.body; color: Theme.secondary
                Layout.alignment: Qt.AlignHCenter; Layout.topMargin: 30; Layout.bottomMargin: 30
            }
            ListView {
                id: list
                visible: sheet.shown.length > 0
                Layout.fillWidth: true
                Layout.preferredHeight: Math.min(contentHeight, Math.max(200, sheet.maxBodyHeight - 260))
                clip: true
                model: sheet.shown
                ScrollBar.vertical: ScrollBar {}
                delegate: Item {
                    required property var modelData
                    width: list.width
                    height: rowLayout.implicitHeight + 10
                    Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: 1; color: Theme.border }
                    RowLayout {
                        id: rowLayout
                        anchors.left: parent.left; anchors.right: parent.right; anchors.rightMargin: 12
                        y: 5
                        spacing: 12
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2
                            Text { text: CashflowDetail.title(modelData.booking); font.pixelSize: Theme.body; font.weight: Font.Medium; color: Theme.text
                                   elide: Text.ElideRight; Layout.fillWidth: true; Sensitive {} }
                            Text { text: Fmt.medium(modelData.booking.booking_date) + " · " + modelData.booking.account_name; font.pixelSize: Theme.caption
                                   color: Theme.secondary; elide: Text.ElideRight; Layout.fillWidth: true; Sensitive {} }
                            Text { visible: modelData.booking.category_name !== "" && BookingPrefs.showsCategoryChip(modelData.booking.account_id); text: modelData.booking.category_name; font.pixelSize: Theme.caption
                                   color: Theme.secondary; Sensitive { labels: true } }
                        }
                        Text {
                            Layout.alignment: Qt.AlignTop
                            text: Fmt.money(sheet.sel && sheet.sel.income ? modelData.contribution_cents : -modelData.contribution_cents, modelData.booking.currency)
                            font.pixelSize: Theme.body; font.features: { "tnum": 1 }
                            color: sheet.sel && sheet.sel.income ? Theme.inflow : Theme.outflow
                            Sensitive { amounts: true }
                        }
                    }
                }
            }
        }
    }
}
