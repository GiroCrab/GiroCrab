import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// DistributionsView.swift › monthTilesCard / monthCard (#3070): January to December of one year, each
// month with its net and its payments; a click on a month lists its payments below with shares, per
// share, gross, taxes, fees, net and the change per share against a year before. Months without a
// payment, also those still to come, stay as a tile with "–": nothing is estimated. Amounts of other
// currencies stand apart with "+" (#569). Design: docs/AUSSCHUETTUNGEN_UI.md › Monate.
ColumnLayout {
    id: mo
    /// The depots' activities narrowed to the search (the months list only these).
    property var found: []
    /// Every activity: the change per share compares with all payments, not only the found ones.
    property var transactions: []
    property string currency: "EUR"
    property int year: new Date().getFullYear()
    /// `YYYY-MM` of the listed month, or null.
    property var pickedMonth: null
    property bool wide: true
    property bool searching: false
    property bool otherCurrencies: false
    signal pick(string month)
    spacing: 14

    readonly property var months: DistributionMetrics.paymentsByMonth(year, found)
    function monthSum(c) { return (c.currency === currency ? "" : "+ ") + Fmt.money(c.cents, c.currency) }
    function changeText(p) { return p.change === null ? "–" : DepotMetrics.percent(p.change, true, 1) }

    /// PaymentLogoIcon: the security's logo like in the positions table; with logos off none.
    component PaymentLogo: InstitutionLogo {
        property var t
        size: 22
        visible: MerchantLogos.positionLogos
        domain: visible ? (MerchantLogos.positionDomain({ isOwnItem: false, holding: { isin: t.isin || "", wkn: t.wkn || "", name: t.name || "" } }) || "") : ""
        symbol: MerchantLogos.positionSymbol(null)
        Sensitive { labels: true }
    }

    // MARK: tiles
    Card {
        Layout.fillWidth: true
        ColumnLayout {
            id: tiles
            width: parent.width
            spacing: 8
            /// The most columns of 6, 4, 3, 2 and 1 whose tiles stay at least 190 wide: a divisor of twelve,
            /// so every row is full.
            readonly property int columns: [6, 4, 3, 2].find(n => n * Theme.scaled(190) + (n - 1) * 8 <= width) || 1
            Text { text: qsTr("Monate %1").arg(String(mo.year)); font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text }
            Text {
                Layout.fillWidth: true; wrapMode: Text.WordWrap
                text: qsTr("Netto je Zahlung. Ein Klick auf einen Monat zeigt seine Zahlungen.")
                      + (mo.otherCurrencies ? " " + qsTr("Beträge mit + sind andere Währungen, getrennt geführt.") : "")
                font.pixelSize: Theme.caption; color: Theme.secondary
            }
            GridLayout {
                Layout.fillWidth: true
                columns: tiles.columns
                columnSpacing: 8; rowSpacing: 8
                uniformCellWidths: true
                Repeater {
                    model: 12
                    Rectangle {
                        id: tile
                        required property int index
                        readonly property var payments: mo.months[index]
                        readonly property bool paid: payments.length > 0
                        readonly property string key: DistributionMetrics.monthKey(mo.year, index + 1)
                        readonly property bool picked: paid && key === mo.pickedMonth
                        /// one column: a month without payments is only a low line, without a frame
                        readonly property bool quiet: !paid && tiles.columns === 1
                        Layout.fillWidth: true; Layout.fillHeight: true
                        implicitHeight: tileBox.implicitHeight + (quiet ? 6 : 20)
                        radius: 10
                        color: picked ? Theme.withAlpha(Theme.accent, 0.1) : paid ? Theme.neutralTile : "transparent"
                        border.width: picked ? 2 : 1
                        border.color: picked ? Theme.accent : Theme.withAlpha(Theme.border, paid ? 1 : quiet ? 0 : 0.2)
                        ColumnLayout {
                            id: tileBox
                            anchors.left: parent.left; anchors.right: parent.right; anchors.top: parent.top
                            anchors.leftMargin: 10; anchors.rightMargin: 10; anchors.topMargin: tile.quiet ? 3 : 10
                            spacing: 6
                            Flow {
                                Layout.fillWidth: true
                                spacing: 6
                                Text { text: Fmt.locale.standaloneMonthName(tile.index, Locale.LongFormat)
                                       font.pixelSize: Theme.subheadline; font.weight: Font.DemiBold; color: tile.paid ? Theme.text : Theme.tertiary }
                                Repeater {
                                    model: DistributionMetrics.netByCurrency(tile.payments, mo.currency)
                                    Text { required property var modelData
                                           text: mo.monthSum(modelData); font.pixelSize: Theme.subheadline; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                                           color: modelData.currency === mo.currency ? Theme.text : Theme.secondary
                                           Sensitive { amounts: true } }
                                }
                                Text { visible: !tile.paid; text: "–"; font.pixelSize: Theme.subheadline; color: Theme.tertiary }
                            }
                            Repeater {
                                model: tile.payments
                                RowLayout {
                                    required property var modelData
                                    Layout.fillWidth: true
                                    spacing: 6
                                    PaymentLogo { t: parent.modelData }
                                    Text { Layout.fillWidth: true; elide: Text.ElideRight
                                           text: parent.modelData.name || DistributionMetrics.securityKey(parent.modelData.isin, parent.modelData.wkn, parent.modelData.name)
                                           font.pixelSize: Theme.caption; color: Theme.secondary
                                           Sensitive { labels: true } }
                                    // the only payment: its amount is the month's sum above
                                    Text { visible: tile.payments.length > 1
                                           text: Fmt.money(DistributionMetrics.netOf(parent.modelData), parent.modelData.currency)
                                           font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.secondary
                                           Sensitive { amounts: true } }
                                }
                            }
                        }
                        MouseArea { anchors.fill: parent; enabled: tile.paid; cursorShape: Qt.PointingHandCursor; onClicked: mo.pick(tile.key) }
                        activeFocusOnTab: paid
                        Keys.onSpacePressed: mo.pick(key)
                        Keys.onReturnPressed: mo.pick(key)
                        Rectangle { visible: tile.activeFocus; anchors.fill: parent; anchors.margins: -2; radius: 12
                                    color: "transparent"; border.color: Theme.accent; border.width: 2 }
                        Accessible.role: Accessible.Button
                        Accessible.name: Fmt.locale.standaloneMonthName(index, Locale.LongFormat) + " " + mo.year
                        Accessible.selected: picked
                        Accessible.onPressAction: if (paid) mo.pick(key)
                    }
                }
            }
        }
    }

    // MARK: the chosen month
    Card {
        id: monthCard
        visible: mo.pickedMonth !== null
        Layout.fillWidth: true
        /// compared over every payment, then narrowed to the search
        readonly property var payments: {
            if (mo.pickedMonth === null) return []
            const shown = {}
            for (const t of mo.found) shown[t.id] = true
            return DistributionMetrics.monthPayments(mo.pickedMonth, mo.transactions).filter(p => shown[p.t.id])
        }
        readonly property bool fees: payments.some(p => p.t.fees_cents !== 0)
        ColumnLayout {
            width: parent.width
            spacing: 8
            RowLayout {
                Layout.fillWidth: true
                ColumnLayout {
                    spacing: 2
                    Text { text: mo.pickedMonth === null ? "" : qsTr("Gewählter Monat: %1").arg(Fmt.locale.standaloneMonthName(Number(mo.pickedMonth.slice(5, 7)) - 1, Locale.LongFormat) + " " + mo.pickedMonth.slice(0, 4))
                           font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text }
                    Text { text: qsTr("Jede Zahlung mit Stück, Brutto, Steuern und Gebühren"); font.pixelSize: Theme.caption; color: Theme.secondary }
                }
                Item { Layout.fillWidth: true }
                // a single payment shows its net in its own row
                Repeater {
                    model: monthCard.payments.length > 1 ? DistributionMetrics.netByCurrency(monthCard.payments.map(p => p.t), mo.currency) : []
                    Text { required property var modelData
                           text: mo.monthSum(modelData); font.pixelSize: Theme.body; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                           color: modelData.currency === mo.currency ? Theme.text : Theme.secondary
                           Sensitive { amounts: true } }
                }
            }
            Rectangle { Layout.fillWidth: true; height: 1; color: Theme.border }
            Text { visible: monthCard.payments.length === 0
                   text: mo.searching ? qsTr("Keine Zahlung passt zur Suche.") : qsTr("Für diesen Monat sind keine Ausschüttungen gespeichert.")
                   font.pixelSize: Theme.callout; color: Theme.secondary }
            // wide: a table; one flat list of cells, row by row (header, then each payment)
            GridLayout {
                visible: mo.wide && monthCard.payments.length > 0
                Layout.fillWidth: true
                columns: monthCard.fees ? 9 : 8
                columnSpacing: 14; rowSpacing: 6
                Repeater {
                    model: {
                        if (!mo.wide) return []
                        const head = [qsTr("Wertpapier"), qsTr("Zahltag"), qsTr("Stück"), qsTr("Je Stück"), qsTr("Brutto"), qsTr("Steuern")]
                            .concat(monthCard.fees ? [qsTr("Gebühren")] : []).concat([qsTr("Netto"), qsTr("Je Stück zum Vorjahr")])
                        const cells = head.map((h, i) => ({ text: h, head: true, first: i === 0 }))
                        for (const p of monthCard.payments) {
                            const t = p.t, c = t.currency
                            cells.push({ text: t.name || DistributionMetrics.securityKey(t.isin, t.wkn, t.name), first: true, t: t, labels: true })
                            cells.push({ text: Fmt.medium(t.booking_date) })
                            cells.push({ text: t.quantity > 0 ? DepotMetrics.quantityText(t.quantity) : "–", amounts: true })
                            cells.push({ text: p.perShare !== null ? Fmt.money(p.perShare, c) : "–", amounts: true })
                            cells.push({ text: Fmt.money(t.value_cents, c), amounts: true })
                            cells.push({ text: Fmt.money(t.taxes_cents, c), amounts: true, dim: true })
                            if (monthCard.fees) cells.push({ text: Fmt.money(t.fees_cents, c), amounts: true, dim: true })
                            cells.push({ text: Fmt.money(DistributionMetrics.netOf(t), c), amounts: true, bold: true })
                            cells.push({ text: mo.changeText(p), amounts: p.change !== null, change: p.change, noChange: p.change === null })
                        }
                        return cells
                    }
                    RowLayout {
                        id: cell
                        required property var modelData
                        readonly property var d: modelData
                        Layout.fillWidth: !!d.first
                        Layout.alignment: d.first ? Qt.AlignLeft : Qt.AlignRight
                        spacing: 6
                        PaymentLogo { visible: !!cell.d.t && MerchantLogos.positionLogos; t: cell.d.t || ({}) }
                        Text {
                            Layout.fillWidth: !!cell.d.first
                            elide: cell.d.first ? Text.ElideRight : Text.ElideNone
                            horizontalAlignment: cell.d.first ? Text.AlignLeft : Text.AlignRight
                            text: cell.d.text
                            font.pixelSize: cell.d.head ? Theme.caption : Theme.callout
                            font.weight: cell.d.head ? Font.Medium : cell.d.bold ? Font.DemiBold : Font.Normal
                            font.features: { "tnum": 1 }
                            color: cell.d.head || cell.d.dim ? Theme.secondary : cell.d.noChange ? Theme.tertiary
                                 : cell.d.change !== undefined && cell.d.change >= 0 ? Theme.inflow : Theme.text
                            Sensitive { amounts: !!cell.d.amounts; labels: !!cell.d.labels; when: !!cell.d.amounts || !!cell.d.labels }
                            HoverHandler { id: cellHover; enabled: !!cell.d.noChange }
                            ToolTip.visible: cellHover.hovered; ToolTip.delay: 600
                            ToolTip.text: qsTr("Kein Vergleich: im Vorjahr keine Zahlung oder keine Angabe je Stück")
                        }
                    }
                }
            }
            Repeater {
                model: mo.wide ? [] : monthCard.payments
                Rectangle {
                    id: narrow
                    required property var modelData
                    readonly property var t: modelData.t
                    Layout.fillWidth: true
                    implicitHeight: Math.max(44, narrowBox.implicitHeight + 16)
                    radius: 8; color: Theme.rowAlternate
                    ColumnLayout {
                        id: narrowBox
                        anchors.left: parent.left; anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
                        anchors.leftMargin: 10; anchors.rightMargin: 10
                        spacing: 2
                        RowLayout {
                            Layout.fillWidth: true
                            PaymentLogo { t: narrow.t }
                            Text { Layout.fillWidth: true; text: narrow.t.name || DistributionMetrics.securityKey(narrow.t.isin, narrow.t.wkn, narrow.t.name)
                                   wrapMode: Text.WordWrap; maximumLineCount: 2; elide: Text.ElideRight; font.pixelSize: Theme.body; color: Theme.text
                                   Sensitive { labels: true } }
                            Text { text: Fmt.money(DistributionMetrics.netOf(narrow.t), narrow.t.currency); font.pixelSize: Theme.body; font.features: { "tnum": 1 }; color: Theme.text
                                   Sensitive { amounts: true } }
                        }
                        Text {
                            Layout.fillWidth: true; wrapMode: Text.WordWrap
                            font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.secondary
                            text: {
                                const t = narrow.t, c = t.currency, parts = [Fmt.medium(t.booking_date)]
                                if (t.quantity > 0) parts.push(qsTr("Stück %1").arg(DepotMetrics.quantityText(t.quantity)))
                                if (narrow.modelData.perShare !== null) parts.push(qsTr("Je Stück %1").arg(Fmt.money(narrow.modelData.perShare, c)))
                                parts.push(qsTr("Brutto %1").arg(Fmt.money(t.value_cents, c)), qsTr("Steuern %1").arg(Fmt.money(t.taxes_cents, c)))
                                if (t.fees_cents !== 0) parts.push(qsTr("Gebühren %1").arg(Fmt.money(t.fees_cents, c)))
                                parts.push(mo.changeText(narrow.modelData))
                                return parts.join(" · ")
                            }
                            Sensitive { amounts: true }
                        }
                    }
                }
            }
        }
    }
}
