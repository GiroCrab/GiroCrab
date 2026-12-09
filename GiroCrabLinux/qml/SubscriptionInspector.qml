import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// SubscriptionInspector.swift: right column of „Abos & Verträge“ (#1787) – the selected subscription
// with its rhythm, contract fields and bookings. One detail view per subscription (Repeater keyed by
// the id, like `.id(item.id)`): drafts and pending saves never leak into the next one.
ColumnLayout {
    id: insp
    spacing: 14

    Card {
        visible: Subscriptions.selected === null
        Layout.fillWidth: true
        ColumnLayout {
            width: parent.width; spacing: 10
            RowLayout { SFIcon { symbol: "repeat.circle"; size: 16; color: Theme.text }
                Text { text: qsTr("Kein Abo ausgewählt"); font.pixelSize: Theme.body + 1; font.weight: Font.DemiBold; color: Theme.text } }
            Text { text: qsTr("Wähle ein Abo, um Vertragsdaten und Buchungen zu sehen.")
                   font.pixelSize: Theme.callout + 1; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true }
        }
    }
    Repeater {
        // the id, not the item: a save rebuilds the item, which must not recreate the editor (focus, expanded list)
        model: Subscriptions.selectedID !== null ? [Subscriptions.selectedID] : []
        SubscriptionDetail { Layout.fillWidth: true; visible: item !== null }
    }

    component SubscriptionDetail: ColumnLayout {
        id: detail
        required property string modelData
        readonly property var item: Subscriptions.items.find(i => i.id === modelData) || null
        property var draft: Subscriptions.details(item ? item.details : null)
        property var manual: item && item.manual ? Object.assign({}, item.manual) : null
        property bool pending: false
        property bool showAllBookings: false
        readonly property var allBookings: item ? Subscriptions.bookings[item.id] || [] : []
        spacing: 14

        Component.onCompleted: {
            // an older cancellation without an end: fix the assumed end (the next payment) so it stops moving
            if (draft.cancelled && draft.contractEnd === null && item && item.nextDue) change({ contractEnd: item.nextDue }, 0)
        }
        Component.onDestruction: flush()

        /// Text is saved after a pause, switches and pickers at once.
        function change(patch, delay) {
            draft = Object.assign({}, draft, patch)
            schedule(delay)
        }
        function changeManual(patch) {
            manual = Object.assign({}, manual, patch)
            schedule(400)
        }
        function schedule(delay) {
            pending = true
            if (delay === 0) flush()
            else saveTimer.restart()
        }
        /// One snapshot of both drafts, so a pending save of one never reverts the other.
        function flush() {
            saveTimer.stop()
            if (!pending || !item) return
            // a failed save keeps the draft pending: the next change or leaving the entry tries again
            pending = !(manual ? Subscriptions.updateManual(Object.assign({}, manual, { details: draft }))
                               : Subscriptions.setDetails(item, draft))
        }
        Timer { id: saveTimer; interval: 400; onTriggered: detail.flush() }

        // MARK: header
        Card {
            Layout.fillWidth: true
            RowLayout {
                width: parent.width; spacing: 12
                Item {
                    Layout.alignment: Qt.AlignTop
                    implicitWidth: Theme.scaled(44); implicitHeight: Theme.scaled(44)
                    readonly property var last: detail.allBookings[0] || null
                    MerchantSignet { visible: parent.last !== null; anchors.fill: parent; size: 44
                                     merchant: parent.last ? parent.last.merchant : null; categorySymbol: parent.last ? parent.last.category_symbol : "" }
                    Rectangle { visible: parent.last === null; anchors.fill: parent; radius: width * 0.28; color: Theme.card; border.color: Theme.border
                                SFIcon { anchors.centerIn: parent; size: parent.width * 0.45
                                         symbol: detail.item && detail.item.categorySymbol ? detail.item.categorySymbol : "repeat" } }
                }
                ColumnLayout {
                    Layout.fillWidth: true; spacing: 4
                    Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; text: detail.item ? detail.item.name : ""
                           font.pixelSize: Theme.title3; font.weight: Font.DemiBold; color: Theme.text; Sensitive {} }
                    Text { text: detail.item ? Fmt.money(detail.item.amountCents, detail.item.currency) + " / " + Subscriptions.perPeriod(detail.item.group) : ""
                           font.pixelSize: Theme.callout; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                           color: !detail.item || detail.item.isEnded ? Theme.secondary : detail.item.amountCents > 0 ? BookingPrefs.positiveColor : BookingPrefs.negativeColor
                           Sensitive { amounts: true } }
                    Text { visible: !!detail.item && detail.item.group !== "yearly"
                           text: detail.item ? Fmt.money(detail.item.yearlyCents, detail.item.currency) + " / " + qsTr("Jahr") : ""
                           font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.secondary; Sensitive { amounts: true } }
                    Text { visible: !!detail.item && detail.item.group !== "monthly"
                           text: detail.item ? Fmt.money(detail.item.monthlyCents, detail.item.currency) + " / " + qsTr("Monat") : ""
                           font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.secondary; Sensitive { amounts: true } }
                }
            }
        }

        // MARK: fields
        Card {
            Layout.fillWidth: true
            ColumnLayout {
                width: parent.width; spacing: 12
                Text { text: qsTr("Information"); font.pixelSize: Theme.callout; font.weight: Font.DemiBold; color: Theme.text }

                // a detected series (#2026): an empty name is the detected one, shown as the placeholder
                FieldRow {
                    visible: detail.manual === null && !!detail.item && !!detail.item.series; label: qsTr("Name")
                    TextField { Layout.fillWidth: true; text: detail.draft.name || ""
                                placeholderText: detail.item && detail.item.series ? detail.item.series.name : ""
                                onTextEdited: detail.change({ name: text === "" ? null : text }, 400); Sensitive {}
                                Accessible.name: qsTr("Name") }
                }
                // manual entries: name, kind, amount, one payment date
                FieldRow {
                    visible: detail.manual !== null; label: qsTr("Name")
                    TextField { Layout.fillWidth: true; text: detail.manual ? detail.manual.name : ""
                                onTextEdited: detail.changeManual({ name: text }); Sensitive {}
                                Accessible.name: qsTr("Name") }
                }
                FieldRow {
                    visible: detail.manual !== null; label: qsTr("Art")
                    Segmented {
                        options: [{ id: "expense", title: qsTr("Ausgabe") }, { id: "income", title: qsTr("Einnahme") }]
                        current: detail.manual && detail.manual.amountCents > 0 ? "income" : "expense"
                        onActivated: id => { const v = Math.abs(detail.manual.amountCents); detail.changeManual({ amountCents: id === "income" ? v : -v }) }
                    }
                }
                FieldRow {
                    visible: detail.manual !== null; label: qsTr("Betrag pro Zahlung")
                    RowLayout {
                        spacing: 6
                        TextField {
                            Layout.preferredWidth: 100; horizontalAlignment: Text.AlignRight; placeholderText: "0,00"
                            // set once and after editing, not bound: a binding would reformat every keystroke („12,3“ → „12,30“)
                            function shown() { return detail.manual ? Fmt.plain(Math.abs(detail.manual.amountCents)) : "" }
                            Component.onCompleted: text = shown()
                            onEditingFinished: text = shown()
                            Accessible.name: qsTr("Betrag pro Zahlung")
                            onTextEdited: {
                                if (text.indexOf("-") >= 0) { text = text.replace(/-/g, ""); return }
                                const c = Fmt.parseCents(text)
                                if (c !== null && c > 0) detail.changeManual({ amountCents: detail.manual.amountCents > 0 ? c : -c })
                            }
                            Sensitive { amounts: true }
                        }
                        Text { text: detail.manual ? detail.manual.currency : "EUR"; font.pixelSize: Theme.callout; color: Theme.secondary }
                    }
                }
                FieldRow {
                    visible: detail.manual !== null; label: qsTr("Symbol")
                    SubscriptionSymbolPicker { symbol: detail.manual ? detail.manual.symbol || "" : ""
                                               onPicked: s => detail.changeManual({ symbol: s || null }) }
                }
                FieldRow {
                    visible: detail.manual !== null; label: qsTr("Eine Zahlung am")
                    DateButton { date: detail.manual && Fmt.date(detail.manual.startDate) ? Fmt.date(detail.manual.startDate) : Subscriptions.today()
                                onPicked: d => detail.changeManual({ startDate: Fmt.iso(d) }) }
                }
                // a detected series changes its rhythm like in the recurring list (the fields move along)
                FieldRow {
                    label: qsTr("Turnus")
                    AppComboBox {
                        readonly property var series: detail.item ? detail.item.series : null
                        readonly property var options: series
                            ? (series.interval === "Custom" ? ["Custom"] : []).concat(["Monthly", "Quarterly", "HalfYearly", "Yearly"])
                            : ["monthly", "quarterly", "halfYearly", "yearly"]
                        Layout.preferredWidth: 180 * Theme.textScale
                        model: options.map(o => series ? (o === "Custom" ? AppModel.intervalText(series) : AppModel.intervalLabels[o]) : Subscriptions.groupTitle(o))
                        currentIndex: series ? options.indexOf(series.interval) : detail.manual ? options.indexOf(Subscriptions.groups[detail.manual.group] || "monthly") : 0
                        onActivated: i => {
                            if (series) { if (options[i] !== "Custom") { detail.flush(); Subscriptions.changeRhythm(series, options[i]) } }
                            else detail.changeManual({ group: Subscriptions.groups.indexOf(options[i]) })
                        }
                    }
                }
                FieldRow {
                    label: qsTr("Kündigungsfrist")
                    RowLayout {
                        spacing: 6
                        TextField {
                            Layout.preferredWidth: 56; horizontalAlignment: Text.AlignRight
                            validator: IntValidator { bottom: 0; top: 999 }
                            text: detail.draft.noticeValue === null ? "" : String(detail.draft.noticeValue)
                            onTextEdited: detail.change({ noticeValue: text === "" ? null : Math.abs(parseInt(text)) }, 400)
                            Accessible.name: qsTr("Kündigungsfrist")
                        }
                        AppComboBox {
                            Layout.preferredWidth: 110 * Theme.textScale
                            model: ["days", "weeks", "months"].map(u => Subscriptions.noticeUnitTitle(u))
                            currentIndex: ["days", "weeks", "months"].indexOf(detail.draft.noticeUnit)
                            onActivated: i => detail.change({ noticeUnit: ["days", "weeks", "months"][i] }, 0)
                            Accessible.name: qsTr("Einheit")
                        }
                    }
                }
                FieldRow {
                    label: qsTr("Vertragsende")
                    DateToggle { iso: detail.draft.contractEnd; fallback: detail.item ? detail.item.nextDue : null
                                 onChanged: v => detail.change({ contractEnd: v }, 0) }
                }
                FieldRow {
                    label: qsTr("Verlängerung um")
                    RowLayout {
                        spacing: 6
                        TextField {
                            Layout.preferredWidth: 56; horizontalAlignment: Text.AlignRight
                            validator: IntValidator { bottom: 0; top: 999 }
                            text: detail.draft.renewalMonths === null ? "" : String(detail.draft.renewalMonths)
                            onTextEdited: detail.change({ renewalMonths: text === "" ? null : Math.abs(parseInt(text)) }, 400)
                            Accessible.name: qsTr("Verlängerung")
                        }
                        Text { text: qsTr("Monate"); font.pixelSize: Theme.callout; color: Theme.secondary }
                    }
                }
                FieldRow {
                    label: qsTr("Gekündigt")
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 4
                        ColumnLayout {
                            spacing: 4
                            CheckBox {
                                text: qsTr("Gekündigt am")
                                checked: detail.draft.cancelled
                                onToggled: {
                                    const patch = { cancelled: checked, cancelledOn: checked ? (detail.draft.cancelledOn || Fmt.iso(new Date())) : null }
                                    // the end is fixed now: the next payment moves on with every booking, the end must not
                                    if (checked && detail.draft.contractEnd === null) patch.contractEnd = (detail.item && detail.item.nextDue) || Fmt.iso(new Date())
                                    detail.change(patch, 0)
                                }
                            }
                            DateButton { visible: detail.draft.cancelled && detail.draft.cancelledOn !== null
                                        date: detail.draft.cancelledOn ? Fmt.date(detail.draft.cancelledOn) : Subscriptions.today()
                                        onPicked: d => detail.change({ cancelledOn: Fmt.iso(d) }, 0) }
                        }
                        Text {
                            readonly property var s: detail.item ? detail.item.status : null
                            visible: detail.draft.cancelled && !!detail.item && detail.item.cancelledInTime !== null && !!s && !!s.deadline
                            Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption
                            color: detail.item && detail.item.cancelledInTime ? Theme.inflow : Theme.warning
                            text: !visible ? "" : detail.item.cancelledInTime ? qsTr("Rechtzeitig gekündigt (Frist %1)").arg(Fmt.medium(Fmt.iso(s.deadline)))
                                  : s.missedDeadline ? qsTr("Nach Fristende gekündigt (Frist %1) · Vertrag läuft bis %2").arg(Fmt.medium(Fmt.iso(s.missedDeadline))).arg(Fmt.medium(Fmt.iso(s.end))) : ""
                        }
                    }
                }
                FieldRow {
                    label: qsTr("Probezeit")
                    DateToggle { iso: detail.draft.trialEnd; fallback: detail.item ? detail.item.nextDue : null
                                 onChanged: v => detail.change({ trialEnd: v }, 0) }
                }
                FieldRow {
                    label: qsTr("Notiz")
                    TextField { Layout.fillWidth: true; text: detail.draft.note; placeholderText: qsTr("Notiz")
                                onTextEdited: detail.change({ note: text }, 400); Sensitive {} }
                }
                // below the fields: a line that appears or disappears must not push the controls above it
                SubscriptionLines { Layout.fillWidth: true; item: detail.item }
            }
        }

        // MARK: bookings
        Card {
            visible: !!detail.item && !detail.item.isManual
            Layout.fillWidth: true
            ColumnLayout {
                width: parent.width; spacing: 6
                Text { text: qsTr("Buchungen (%1)").arg(detail.allBookings.length); font.pixelSize: Theme.callout; font.weight: Font.DemiBold; color: Theme.text }
                Text { visible: detail.allBookings.length === 0; text: qsTr("Keine Buchungen gefunden."); font.pixelSize: Theme.caption; color: Theme.secondary }
                Repeater {
                    model: detail.showAllBookings ? detail.allBookings : detail.allBookings.slice(0, 6)
                    AbstractButton {
                        required property var modelData
                        Layout.fillWidth: true
                        implicitHeight: bookingRow.implicitHeight + 4
                        onClicked: AppModel.revealBooking(modelData.id)
                        ToolTip.visible: hovered; ToolTip.delay: 600; ToolTip.text: qsTr("In der Buchungsliste anzeigen")
                        HoverHandler { cursorShape: Qt.PointingHandCursor }
                        contentItem: RowLayout {
                            id: bookingRow
                            Text { text: Fmt.medium(parent.parent.modelData.booking_date); font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.secondary }
                            Item { Layout.fillWidth: true }
                            Text { text: Fmt.money(parent.parent.modelData.amount_cents, detail.item ? detail.item.currency : "EUR")
                                   font.pixelSize: Theme.caption; font.features: { "tnum": 1 }
                                   color: parent.parent.modelData.amount_cents > 0 ? BookingPrefs.positiveColor : BookingPrefs.negativeColor
                                   Sensitive { amounts: true } }
                        }
                    }
                }
                Button { flat: true
                    visible: detail.allBookings.length > 6
                    text: detail.showAllBookings ? qsTr("Weniger anzeigen") : qsTr("Alle %1 Buchungen anzeigen").arg(detail.allBookings.length)
                    onClicked: detail.showAllBookings = !detail.showAllBookings
                }
            }
        }

        // MARK: actions
        Flow {
            Layout.fillWidth: true
            spacing: 8
            Button {
                visible: !!detail.item && !!detail.item.series
                text: qsTr("Buchungen im Konto anzeigen")
                onClicked: {
                    const b = detail.allBookings[0]
                    if (b && b.merchant.key) { AppModel.choosePeriod("all"); MerchantFocus.focusMerchant(b) }
                    else AppModel.revealBooking(detail.item.series.last_booking_id)
                }
            }
            Button {
                visible: !!detail.item && !!detail.item.series
                text: qsTr("Kein Abo mehr"); palette.buttonText: Theme.negative
                onClicked: { const s = detail.item.series; Subscriptions.selectedID = null; Subscriptions.setMarked(s, false) }
            }
            Button {
                visible: !!detail.item && detail.item.isManual
                text: qsTr("Abo löschen …"); palette.buttonText: Theme.negative
                onClicked: confirmRemove.open()
            }
        }
        ConfirmDialog {
            id: confirmRemove
            heading: detail.item ? qsTr("Abo „%1“ löschen?").arg(detail.item.name) : ""
            actionTitle: qsTr("Löschen")
            onConfirmed: { const id = detail.item.manual.id; detail.pending = false; Subscriptions.selectedID = null; Subscriptions.removeManual(id) }
        }
    }

    component FieldRow: ColumnLayout {
        property string label
        default property alias content: holder.data
        Layout.fillWidth: true
        spacing: 4
        Text { text: parent.label; font.pixelSize: Theme.caption; color: Theme.secondary }
        RowLayout { id: holder; Layout.fillWidth: true; Layout.minimumHeight: 24 }
    }

    /// Toggle("Endet am") + DatePicker: an optional day.
    component DateToggle: ColumnLayout {
        property var iso: null
        property var fallback: null
        signal changed(var value)
        spacing: 4
        CheckBox { text: qsTr("Endet am"); checked: parent.iso !== null
                   onToggled: parent.changed(checked ? (parent.iso || parent.fallback || Fmt.iso(new Date())) : null) }
        DateButton { visible: parent.iso !== null; date: parent.iso ? Fmt.date(parent.iso) : Subscriptions.today()
                    onPicked: d => parent.changed(Fmt.iso(d)) }
    }

    /// The inspector is narrow: the day as a button, the three date fields in a popup.
    component DateButton: Button {
        id: db
        property date date
        signal picked(date d)
        text: Fmt.medium(Fmt.iso(date))
        onClicked: datePopup.open()
        Popup {
            id: datePopup
            y: db.height + 4
            padding: 8
            onOpened: ReportDialogs.track(datePopup)
            onClosed: ReportDialogs.untrack(datePopup)
            Component.onDestruction: ReportDialogs.untrack(datePopup)
            DateField { date: db.date; onPicked: d => { db.picked(d); datePopup.close() } }
        }
    }
}
