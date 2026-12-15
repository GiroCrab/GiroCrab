import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// ChartPeriodChips.swift (#2908): the quick periods above a value chart (depot, Sachwerte, Vermögen ›
// Wertpapiere). They set the app's period like the period menu, so the figures and activities follow;
// the calendar next to them holds the rest of that menu (months, quarters, years, a custom range).
// While the period is one of the menu's own, the calendar names it.
RowLayout {
    id: pc
    /// A depot has no pay cycle: "since last salary" counts as the whole period there.
    property bool forDepot: false
    spacing: 8

    /// ChartPeriodChips.chips: YTD is the current year by name, 3J three times 365 days.
    function chips(now) {
        const year = (now || new Date()).getFullYear()
        return [
            { id: "days:30", title: qsTr("1M"), help: qsTr("Letzte 30 Tage") },
            { id: "days:90", title: qsTr("3M"), help: qsTr("Letzte 90 Tage") },
            { id: "year:" + year, title: qsTr("YTD"), help: qsTr("Seit Jahresbeginn") },
            { id: "months12", title: qsTr("1J"), help: qsTr("Letzte 12 Monate") },
            { id: "days:1095", title: qsTr("3J"), help: qsTr("Letzte 3 Jahre") },
            { id: "all", title: qsTr("Max"), help: qsTr("Gesamter Zeitraum") }]
    }
    /// ChartPeriodChips.selected: the chip that names `period` ("" = none).
    function selected(period, forDepot, now) {
        const shown = forDepot && period === "sinceSalary" ? "all" : period
        const chip = chips(now).find(c => c.id === shown)
        return chip ? chip.id : ""
    }
    /// The calendar year YTD stands for; refreshed while shown, so a view left open over New Year
    /// does not keep offering last year (a binding on `new Date()` is never re-evaluated).
    property int year: new Date().getFullYear()
    readonly property date yearStart: new Date(year, 0, 1)
    readonly property string current: selected(AppModel.period, forDepot, yearStart)
    function refreshYear() {
        const now = new Date().getFullYear()
        if (now !== year)
            year = now
    }
    Timer {
        interval: 60000; repeat: true; running: pc.visible
        onTriggered: pc.refreshYear()
    }

    Segmented {
        options: pc.chips(pc.yearStart)
        current: pc.current
        fontSize: Theme.caption
        Accessible.name: qsTr("Zeitraum")
        onActivated: id => {
            // The YTD chip always means the year it is clicked in.
            const ytd = id === "year:" + pc.year
            pc.refreshYear()
            AppModel.choosePeriod(ytd ? "year:" + pc.year : id)
        }
    }
    PeriodMenuButton {
        forDepot: pc.forDepot
        iconOnly: pc.current !== ""
        ToolTip.visible: hovered; ToolTip.delay: 600
        ToolTip.text: qsTr("Weitere Zeiträume: Monat, Quartal, Jahr oder eigener Zeitraum")
    }
}
