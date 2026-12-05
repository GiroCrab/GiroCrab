import QtQuick
import QtQuick.Layouts

// SubscriptionRow.swift › SubscriptionContractLine + SubscriptionExtraLines (#1787): the contract status
// in one line (cancelled, deadline, end), then the trial end, a booking after the end and a price rise.
ColumnLayout {
    id: lines
    property var item: null
    spacing: 3

    function day(d) { return Fmt.medium(Fmt.iso(d)) }
    /// { text, symbol, color, bold } of the contract line.
    readonly property var contract: {
        const i = item
        if (!i) return { text: "", symbol: "", color: Theme.secondary, bold: false }
        const d = i.details, s = i.status
        const line = (text, symbol, color, bold) => ({ text: text, symbol: symbol || "", color: color || Theme.secondary, bold: !!bold })
        if (s) {
            if (d.cancelled) return s.ended ? line(qsTr("Beendet am %1").arg(day(s.end)), "xmark.circle")
                                            : line(qsTr("Gekündigt · läuft bis %1").arg(day(s.end)), "checkmark.circle.fill", Theme.inflow, true)
            if (s.expired) return line(qsTr("Vertrag abgelaufen am %1").arg(day(s.end)), "exclamationmark.triangle", Theme.warning)
            if (s.deadline) {
                if (s.deadlinePassed) return line(qsTr("Kündigungsfrist am %1 verstrichen · Ende %2").arg(day(s.deadline)).arg(day(s.end)))
                if (s.daysToDeadline !== null && s.daysToDeadline <= 30)
                    return line(s.daysToDeadline === 0 ? qsTr("Kündigen nur noch heute · Ende %1").arg(day(s.end))
                                                       : qsTr("Kündigen bis %1 · noch %2 Tage").arg(day(s.deadline)).arg(s.daysToDeadline),
                                "bell.badge", Theme.warning, true)
                return line(qsTr("Kündigen bis %1 · Ende %2").arg(day(s.deadline)).arg(day(s.end)), "calendar")
            }
            return line(s.daysToEnd === 0 ? qsTr("Vertrag endet heute") : qsTr("Läuft bis %1").arg(day(s.end)))
        }
        if (d.cancelled) return line(qsTr("Gekündigt"), "xmark.circle")
        return line(i.series ? AppModel.intervalText(i.series) : Subscriptions.groupTitle(i.group))
    }
    readonly property int trialDays: item && item.trialEndDate ? Subscriptions.daysBetween(Subscriptions.today(), item.trialEndDate) : 0
    /// A booking after the end of a cancelled contract.
    readonly property string lateBooking: {
        if (!item || !item.details.cancelled || !item.status) return ""
        const end = Fmt.iso(item.status.end)
        const late = (Subscriptions.bookings[item.id] || []).map(b => b.booking_date).filter(d => d > end)
        return late.length ? late.reduce((a, b) => a > b ? a : b) : ""
    }
    readonly property var priceChange: item ? Subscriptions.priceChange(item) : null

    Line { text: lines.contract.text; symbol: lines.contract.symbol; tint: lines.contract.color; bold: lines.contract.bold }
    Line {
        visible: !!lines.item && lines.item.trialEndDate !== null
        text: lines.item && lines.item.trialEndDate
              ? qsTr("Probezeit bis %1 · danach %2 / %3").arg(lines.day(lines.item.trialEndDate))
                  .arg(Fmt.money(lines.item.amountCents, lines.item.currency)).arg(Subscriptions.perPeriod(lines.item.group)) : ""
        symbol: "gift"; tint: lines.trialDays <= 7 ? Theme.warning : Theme.secondary; bold: lines.trialDays <= 7; amounts: true
    }
    Line { visible: lines.lateBooking !== ""; text: qsTr("Nach Vertragsende noch gebucht am %1").arg(Fmt.medium(lines.lateBooking))
           symbol: "exclamationmark.triangle"; tint: Theme.warning }
    Line {
        visible: lines.priceChange !== null
        text: lines.priceChange ? qsTr("Preis erhöht: %1 → %2").arg(Fmt.money(lines.priceChange.old, lines.item.currency))
                                                               .arg(Fmt.money(lines.priceChange.new, lines.item.currency)) : ""
        symbol: "arrow.up.right.circle"; tint: Theme.warning; amounts: true
    }

    component Line: RowLayout {
        property alias text: label.text
        property string symbol: ""
        property color tint: Theme.secondary
        property bool bold: false
        property bool amounts: false
        spacing: 4
        Layout.fillWidth: true
        SFIcon { visible: parent.symbol !== ""; symbol: parent.symbol; size: Theme.caption + 1; color: parent.tint }
        Text { id: label; Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption
               font.weight: parent.bold ? Font.DemiBold : Font.Normal; color: parent.tint
               Sensitive { amounts: parent.parent.amounts; when: parent.parent.amounts } }
    }
}
