import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtCore

// DistributionsView.swift (#3070): the booked distributions (dividends of shares, distributions of funds
// and ETFs) of the shown depots: the figures of a year with a fair comparison to the year before, the
// year × month table and the list by security. Only what the bank booked as an activity; nothing is
// estimated. The core sums (`distribution_summary`); this view only loads and lays out. Design:
// docs/AUSSCHUETTUNGEN_UI.md.
ColumnLayout {
    id: dv
    /// The depots whose payments count.
    property var depots: []          // [{ id, name, currency }]
    /// Their positions (ClassifiedAsset), for the yields.
    property var assets: []
    /// Their activities (for "Zuletzt …" and the depots without a payment).
    property var transactions: []
    /// Depots whose activities are not read (still loading, or failed): unknown, not without a payment.
    property var unreadIds: []
    property bool wide: true
    /// Loads only while shown (a hidden depot tab asks the core nothing).
    property bool active: true
    /// The depot's search (security, ISIN, WKN): narrows the list by security; the figures and the
    /// table count every payment.
    property string query: ""
    readonly property bool searching: query.trim() !== ""
    spacing: 14

    /// `@AppStorage("distributions.chartMode")`: per year or per month, for depot and Vermögen alike.
    property Settings prefs: Settings {
        category: "distributions"
        property string chartMode: "years"
    }
    readonly property string chartMode: prefs.chartMode === "months" ? "months" : "years"

    /// The view's own period: a calendar year (default: the running one) or null for every year.
    property var year: new Date().getFullYear()
    /// The Stichtag (ISO) the page shows, "" for today (#3009): nothing booked after it counts, the running
    /// year ends there and the rhythm is left out (the core reads it from every payment). The caller passes
    /// the activities and positions of that day.
    property string until: ""
    /// Today; renewed when the view is shown again and at midnight, so a view left open overnight counts
    /// the new day's payments and compares the right spans.
    property var liveToday: new Date()
    /// The reference day: the Stichtag, else today.
    readonly property var today: until !== "" ? new Date(Number(until.slice(0, 4)), Number(until.slice(5, 7)) - 1, Number(until.slice(8, 10))) : liveToday
    readonly property string todayKey: DistributionMetrics.iso(today)
    function refreshToday() {
        const now = new Date()
        if (DistributionMetrics.iso(now) !== DistributionMetrics.iso(liveToday))
            liveToday = now
    }
    Timer { interval: 60000; repeat: true; running: dv.active; onTriggered: dv.refreshToday() }
    readonly property int currentYear: today.getFullYear()
    readonly property string periodTitle: year === null ? qsTr("Alle Jahre") : String(year)

    // MARK: the month whose payments are listed (`DistributionsState.pickedMonth`)
    property var pickedMonth: null
    /// Picks `month`; picking it again clears the choice and hides its payments.
    function pick(month) { pickedMonth = pickedMonth === month ? null : month }
    // a picked month stays only while it belongs to the chosen year (the table picks month and year at once)
    onYearChanged: if (pickedMonth !== null && !(year !== null && pickedMonth.indexOf(String(year) + "-") === 0)) pickedMonth = null
    // another depot: its month of the same name may hold nothing
    onIdsChanged: pickedMonth = null
    onUntilChanged: pickedMonth = null
    /// The activities that match the search (all without one): the months list only these.
    readonly property var found: searching ? transactions.filter(t => DepotMetrics.matches(query, [t.name || "", t.isin || "", t.wkn || ""])) : transactions
    /// The year of the tiles: the chosen one; with every year that of the picked month, else the newest with payments.
    readonly property int tilesYear: year !== null ? year : pickedMonth !== null ? Number(pickedMonth.slice(0, 4))
                                                         : years.length ? years[years.length - 1] : currentYear

    // MARK: loading (all, the chosen period, and the two spans of the comparison)
    property var result: null        // { all, period, spanNow, spanBefore } for `loadedKey`
    property string loadedKey: ""
    property string failure: ""
    readonly property var ids: depots.map(d => d.id)
    /// Changes when a payment is added, removed or corrected (a sync updates a booked dividend in place).
    readonly property string paymentsRevision: transactions.filter(t => t.direction === "Dividend")
        .map(t => [t.booking_date, t.currency, t.value_cents, t.taxes_cents, t.fees_cents, t.quantity, t.isin || t.wkn || t.name, t.name].join("/")).join(";")
    readonly property string loadKey: ids.join(",") + "|" + (year === null ? "all" : year) + "|" + todayKey + "|" + Qt.md5(paymentsRevision)
    onLoadKeyChanged: Qt.callLater(load)
    Component.onCompleted: load()
    onActiveChanged: if (active) { refreshToday(); Qt.callLater(load) }
    function load() {
        if (!active || !ids.length) return
        const key = loadKey, M = DistributionMetrics
        const range = M.bounds(year, today)
        const spans = year === null ? null : M.growthSpans(year, today)
        const call = r => ["distribution_summary", { account_ids: ids, from: r.from, to: r.to }]
        failure = ""
        AppModel.loadOffMain("distributions", () => {
            const calls = [call(M.bounds(null, today)), call(range), call(M.lastTwelveMonths(today))]
            if (spans) calls.push(call(spans.now), call(spans.before))
            return { calls: calls, ctx: key }
        }, (r, ctx) => {
            result = { all: r[0], period: r[1], lastYear: r[2], spanNow: r[3] || [], spanBefore: r[4] || [] }
            loadedKey = ctx
        }, err => { failure = AppModel.parseCoreError(err).message || String(err); loadedKey = "" })
    }
    readonly property bool loaded: result !== null && loadedKey === loadKey

    readonly property var all: loaded ? result.all : []
    readonly property string currency: DistributionMetrics.currency(all)
    readonly property var years: DistributionMetrics.years(all)
    readonly property var periodAmounts: { const p = loaded ? DistributionMetrics.primary(result.period, currency) : null; return p ? p.amounts : null }
    readonly property var others: loaded ? result.period.filter(c => c.currency !== currency) : []
    readonly property var otherYears: DistributionMetrics.otherCurrencyYears(all, currency)
    // MARK: yields: positions count in their depot's currency, so only when every depot has the payments' one
    readonly property var yieldPositions: depots.every(d => (d.currency || "EUR") === currency)
                                          ? DistributionMetrics.yieldPositions(assets, a => DepotMetrics.assetGain(a)) : ({})
    readonly property var lastYear: { const p = loaded ? DistributionMetrics.primary(result.lastYear, currency) : null; return p }
    readonly property var lastYearGross: {
        const out = {}
        for (const x of lastYear ? lastYear.securities : []) out[x.key] = (out[x.key] || 0) + x.amounts.gross_cents
        return out
    }
    function pct(v) { return DepotMetrics.percent(v, false, 2) }
    /// "Gesamtrendite (12 M) 2,10 % · auf den Einstand 2,60 %", on a line of its own so it is not taken for a position's.
    readonly property string summaryYield: {
        const y = DistributionMetrics.totalYield(lastYear ? lastYear.amounts.gross_cents : 0, yieldPositions)
        if (y.current !== null && y.onCost !== null) return qsTr("Gesamtrendite (12 M) %1 · auf den Einstand %2").arg(pct(y.current)).arg(pct(y.onCost))
        if (y.current !== null) return qsTr("Gesamtrendite (12 M) %1").arg(pct(y.current))
        if (y.onCost !== null) return qsTr("Gesamtrendite auf den Einstand (12 M) %1").arg(pct(y.onCost))
        return ""
    }
    /// "Positionsrendite (12 M) 2,10 %, auf den Einstand 2,60 %" of one security of the figures' currency.
    function positionYield(key, cur) {
        const p = cur === currency ? yieldPositions[key] : undefined
        if (!p) return ""
        const y = DistributionMetrics.yieldOf(lastYearGross[key] || 0, p.value, p.cost === null ? 0 : p.cost)
        const parts = []
        if (y.current !== null) parts.push(qsTr("Positionsrendite (12 M) %1").arg(pct(y.current)))
        if (y.onCost !== null) parts.push(y.current === null ? qsTr("Positionsrendite auf den Einstand (12 M) %1").arg(pct(y.onCost))
                                                             : qsTr("auf den Einstand %1").arg(pct(y.onCost)))
        return parts.join(", ")
    }
    readonly property var growth: {
        if (!loaded || year === null) return null
        const net = list => { const p = DistributionMetrics.primary(list, currency); return p ? p.amounts.net_cents : 0 }
        return DistributionMetrics.growth(net(result.spanNow), net(result.spanBefore))
    }

    BusyIndicator { visible: !dv.loaded && dv.failure === "" && dv.ids.length > 0; running: visible
                    Layout.alignment: Qt.AlignHCenter; implicitWidth: 20; implicitHeight: 20; padding: 0 }
    ColumnLayout {
        visible: dv.failure !== ""
        Layout.fillWidth: true
        spacing: 4
        Text { text: qsTr("Ausschüttungen konnten nicht geladen werden"); font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.warning }
        Text { Layout.fillWidth: true; text: dv.failure; font.pixelSize: Theme.caption2; color: Theme.tertiary; wrapMode: Text.WordWrap }
        IconButton { text: qsTr("Erneut versuchen"); font.pixelSize: Theme.caption; onClicked: dv.load() }
    }
    // ContentUnavailableView „Keine Ausschüttungen gespeichert“
    Unavailable {
        visible: dv.loaded && dv.all.length === 0
        Layout.topMargin: 20
        symbol: "banknote"; title: qsTr("Keine Ausschüttungen gespeichert")
        message: qsTr("Für die gezeigten Depots sind keine Ausschüttungen gespeichert. Nicht jede Bank liefert sie als Wertpapieraktivität.")
    }

    // MARK: figures of the period
    Card {
        visible: dv.loaded && dv.all.length > 0
        Layout.fillWidth: true
        ColumnLayout {
            width: parent.width
            spacing: 6
            RowLayout {
                Layout.fillWidth: true
                spacing: 12
                Text { text: qsTr("Ausschüttungen"); font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text }
                Item { Layout.fillWidth: true }
                // in the place of the depot chart's €/% switch
                Segmented {
                    fontSize: Theme.caption
                    options: [{ id: "years", title: qsTr("Jahr") }, { id: "months", title: qsTr("Monat") }]
                    current: dv.chartMode
                    Accessible.name: qsTr("Darstellung")
                    onActivated: id => dv.prefs.chartMode = id
                    HoverHandler { id: modeHover }
                    ToolTip.visible: modeHover.hovered; ToolTip.delay: 600
                    ToolTip.text: qsTr("Ausschüttungen je Jahr oder je Monat")
                }
                // the period of the figures and lists: the newest years with payments and „Alle“
                Segmented {
                    fontSize: Theme.caption
                    options: DistributionMetrics.chipYears(dv.all, dv.year).map(y => ({ id: String(y), title: String(y) }))
                             .concat([{ id: "all", title: qsTr("Alle"), help: qsTr("Alle Jahre") }])
                    current: dv.year === null ? "all" : String(dv.year)
                    Accessible.name: qsTr("Zeitraum der Kennzahlen und Listen")
                    onActivated: id => dv.year = id === "all" ? null : Number(id)
                }
            }
            Flow {
                Layout.fillWidth: true
                spacing: 10
                Text { text: Fmt.money(dv.periodAmounts ? dv.periodAmounts.net_cents : 0, dv.currency)
                       font.pixelSize: Theme.title2; font.weight: Font.DemiBold; font.features: { "tnum": 1 }; color: Theme.text
                       Sensitive { amounts: true } }
                Text { text: dv.year === null ? qsTr("netto, alle Jahre") : qsTr("netto %1").arg(String(dv.year))
                       font.pixelSize: Theme.callout; color: Theme.secondary; height: parent.children[0].height; verticalAlignment: Text.AlignBottom }
                // DistributionGrowthBadge: "+10,7 % zum Vorjahr" / "… zum Vorjahreszeitraum"
                Rectangle {
                    readonly property bool toDate: dv.year === dv.currentYear
                    readonly property bool up: dv.growth !== null && dv.growth >= 0
                    visible: dv.growth !== null
                    width: badge.implicitWidth + 16; height: badge.implicitHeight + 6; radius: height / 2
                    color: up ? Theme.inflowBadge : Theme.outflowBadge
                    Text { id: badge; anchors.centerIn: parent
                           text: dv.growth === null ? "" : (parent.toDate ? qsTr("%1 zum Vorjahreszeitraum") : qsTr("%1 zum Vorjahr"))
                                 .arg(DepotMetrics.percent(dv.growth, true, 1))
                           font.pixelSize: Theme.caption; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                           color: parent.up ? Theme.inflow : Theme.charge }
                    HoverHandler { id: badgeHover }
                    ToolTip.visible: badgeHover.hovered; ToolTip.delay: 600
                    ToolTip.text: toDate ? qsTr("Netto vom 1. Januar bis zum Bezugstag gegenüber denselben Tagen des Vorjahres") : qsTr("Netto gegenüber dem ganzen Vorjahr")
                    Sensitive { amounts: true }
                }
            }
            // Brutto · Steuern · (Gebühren) · Zahlungen · Ø je Monat; each short figure stays on one line
            Text {
                Layout.fillWidth: true
                wrapMode: Text.WordWrap
                font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.secondary
                text: {
                    const a = dv.periodAmounts, c = dv.currency
                    const parts = [qsTr("Brutto %1").arg(Fmt.money(a ? a.gross_cents : 0, c)), qsTr("Steuern %1").arg(Fmt.money(a ? a.taxes_cents : 0, c))]
                    if (a && a.fees_cents !== 0) parts.push(qsTr("Gebühren %1").arg(Fmt.money(a.fees_cents, c)))
                    const count = DistributionMetrics.payments(a ? a.count : 0)
                    parts.push(dv.others.length ? qsTr("%1 in %2").arg(count).arg(c) : count)
                    const months = DistributionMetrics.monthsCovered(dv.year, dv.years.length ? dv.years[0] : null, dv.today)
                    if (months > 0) {
                        const avg = Fmt.money(Math.trunc((a ? a.net_cents : 0) / months), c)
                        parts.push(months === 1 ? qsTr("Ø %1 je Monat").arg(avg) : qsTr("Ø %1 je Monat (Monate: %2)").arg(avg).arg(months))
                    }
                    return parts.map(p => p.replace(/ /g, " ")).join(" · ")
                }
                HoverHandler { id: detailsHover }
                ToolTip.visible: detailsHover.hovered; ToolTip.delay: 600
                ToolTip.text: qsTr("Ø: netto geteilt durch die begonnenen Monate des Zeitraums. Rendite: Brutto-Ausschüttungen der letzten zwölf Monate geteilt durch den Wert zum Bezugstag (heute oder Stichtag) bzw. den Einstandswert der Positionen.")
                Sensitive { amounts: true }
            }
            Text {
                visible: dv.summaryYield !== ""
                Layout.fillWidth: true; wrapMode: Text.WordWrap
                text: dv.summaryYield
                font.pixelSize: Theme.caption; font.weight: Font.Medium; font.features: { "tnum": 1 }; color: Theme.text
                Sensitive { amounts: true }
            }
            // one line per other currency, also with 0, so the card keeps its height
            Repeater {
                model: dv.otherYears
                Text {
                    required property var modelData
                    readonly property var period: dv.others.find(c => c.currency === modelData.currency)
                    Layout.fillWidth: true; wrapMode: Text.WordWrap
                    text: qsTr("Zusätzlich in %1: %2. Nicht umgerechnet, nicht in Summe und Diagramm enthalten.")
                          .arg(modelData.currency).arg(Fmt.money(period ? period.amounts.net_cents : 0, modelData.currency))
                    font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.secondary
                    Sensitive { amounts: true }
                }
            }
            Rectangle { Layout.fillWidth: true; Layout.topMargin: 4; height: 1; color: Theme.border }
            DistributionsChart {
                Layout.fillWidth: true
                all: dv.all
                currency: dv.currency
                currentYear: dv.currentYear
                year: dv.year
                mode: dv.chartMode
                wide: dv.wide
                pickedMonth: dv.pickedMonth
                toDateLabel: dv.until === "" ? qsTr("bis heute") : qsTr("bis Stichtag")
                onChooseYear: y => dv.year = y
                onPickMonth: m => dv.pick(m)
                onChooseMode: m => dv.prefs.chartMode = m
            }
        }
    }

    // MARK: year × month table
    Card {
        id: tableCard
        visible: dv.loaded && dv.all.length > 0
        Layout.fillWidth: true
        readonly property var byMonth: DistributionMetrics.netByMonth(dv.all, dv.currency)
        readonly property real maxCell: Math.max(1, ...Object.values(byMonth))
        readonly property real cellW: 64 * Theme.textScale
        ColumnLayout {
            width: parent.width
            spacing: 8
            Text { text: qsTr("Tabelle: Jahre und Monate"); font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap
                   text: qsTr("Netto in %1. Je kräftiger die Farbe, desto höher der Betrag.").arg(dv.currency)
                   font.pixelSize: Theme.caption; color: Theme.secondary }
            // too wide for the card: the table scrolls sideways
            Flickable {
                Layout.fillWidth: true
                implicitHeight: grid.implicitHeight
                contentWidth: grid.implicitWidth; contentHeight: grid.implicitHeight
                interactive: contentWidth > width
                clip: interactive
                flickableDirection: Flickable.HorizontalFlick
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.horizontal: ScrollBar { policy: parent.interactive ? ScrollBar.AsNeeded : ScrollBar.AlwaysOff }
                GridLayout {
                    id: grid
                    columns: 14 + dv.otherYears.length
                    columnSpacing: 3; rowSpacing: 3
                    // header: months, Summe, one column per other currency
                    Text { text: "" }
                    Repeater {
                        model: 12
                        Text { required property int index
                               Layout.preferredWidth: tableCard.cellW; horizontalAlignment: Text.AlignHCenter
                               text: new Date(2000, index, 1).toLocaleDateString(Fmt.locale, "MMM")
                               font.pixelSize: Theme.caption2; font.weight: Font.Medium; color: Theme.secondary }
                    }
                    Text { Layout.alignment: Qt.AlignRight; text: qsTr("Summe"); font.pixelSize: Theme.caption2; font.weight: Font.Medium; color: Theme.secondary }
                    Repeater {
                        model: dv.otherYears
                        Text { required property var modelData
                               Layout.alignment: Qt.AlignRight; Layout.leftMargin: 8; horizontalAlignment: Text.AlignRight
                               text: qsTr("Zusätzlich") + "\n" + modelData.currency
                               font.pixelSize: Theme.caption2; font.weight: Font.Medium; color: Theme.secondary }
                    }
                    // one row per year with payments, the oldest on top; a click picks the year
                    Repeater {
                        model: dv.years
                        delegate: Repeater {
                            id: yearRow
                            required property int modelData
                            readonly property int yr: modelData
                            model: [{ kind: "year" }].concat(Array.from({ length: 12 }, (_, i) => ({ kind: "month", m: i + 1 })))
                                   .concat([{ kind: "sum" }]).concat(dv.otherYears.map(o => ({ kind: "other", o: o })))
                            Text {
                                required property var modelData
                                readonly property string key: modelData.kind === "month" ? DistributionMetrics.monthKey(yearRow.yr, modelData.m) : ""
                                readonly property var cents: modelData.kind === "month" ? tableCard.byMonth[key] : undefined
                                readonly property bool chosen: dv.year === yearRow.yr
                                Layout.preferredWidth: modelData.kind === "month" ? tableCard.cellW : -1
                                Layout.alignment: modelData.kind === "year" ? Qt.AlignLeft : Qt.AlignRight
                                Layout.leftMargin: modelData.kind === "other" ? 8 : 0
                                horizontalAlignment: modelData.kind === "month" ? Text.AlignHCenter : Text.AlignRight
                                topPadding: 3; bottomPadding: 3
                                text: modelData.kind === "year" ? String(yearRow.yr)
                                    : modelData.kind === "month" ? (cents ? Fmt.money(cents, dv.currency) : "–")
                                    : modelData.kind === "sum" ? Fmt.money(DistributionMetrics.netOfYear(tableCard.byMonth, yearRow.yr), dv.currency)
                                    : (modelData.o.byYear[String(yearRow.yr)] !== undefined ? Fmt.money(modelData.o.byYear[String(yearRow.yr)], modelData.o.currency) : "–")
                                font.pixelSize: modelData.kind === "month" ? Theme.caption2 : Theme.caption
                                font.weight: modelData.kind === "year" || modelData.kind === "sum" ? Font.DemiBold : Font.Normal
                                font.features: { "tnum": 1 }
                                color: (modelData.kind === "year" || modelData.kind === "sum") && chosen ? Theme.accent
                                     : modelData.kind === "other" || (modelData.kind === "month" && !cents) ? Theme.tertiary : Theme.text
                                // the colour strength follows the amount
                                // the picked month
                                Rectangle {
                                    visible: parent.modelData.kind === "month" && !!parent.cents && parent.key === dv.pickedMonth
                                    anchors.fill: parent; radius: 4; color: "transparent"; border.color: Theme.accent; border.width: 1.5
                                }
                                Rectangle {
                                    // hidden with the amounts: the tint would show which months paid more
                                    visible: parent.modelData.kind === "month" && !!parent.cents
                                             && (AppModel.effectiveRedaction & AppModel.redactAmounts) === 0
                                    anchors.fill: parent; z: -1; radius: 4
                                    color: Theme.withAlpha(Theme.accent, 0.08 + 0.32 * Math.min(1, (parent.cents || 0) / tableCard.maxCell))
                                }
                                MouseArea { visible: parent.modelData.kind === "year" || (parent.modelData.kind === "month" && !!parent.cents)
                                            anchors.fill: parent; cursorShape: Qt.PointingHandCursor
                                            onClicked: {
                                                if (parent.modelData.kind === "year") { dv.year = yearRow.yr; return }
                                                // the table shows every year: a month of another year chooses that year
                                                if (dv.year !== null && dv.year !== yearRow.yr) dv.year = yearRow.yr
                                                dv.pick(parent.key)
                                            } }
                                Sensitive { amounts: true; when: parent.modelData.kind !== "year" }
                            }
                        }
                    }
                }
            }
        }
    }

    /// The search narrows the list by security, never the figures.
    Text {
        visible: dv.loaded && dv.searching && dv.all.length > 0
        Layout.fillWidth: true; wrapMode: Text.WordWrap
        text: qsTr("Die Suche filtert die Zahlungen der Monate und die Liste je Wertpapier. Kennzahlen, Diagramm und Tabelle zählen alle.")
        font.pixelSize: Theme.caption; color: Theme.secondary
    }

    // MARK: months of a year and the payments of the picked month
    DistributionsMonths {
        visible: dv.loaded && dv.all.length > 0
        Layout.fillWidth: true
        found: dv.found
        transactions: dv.transactions
        currency: dv.currency
        year: dv.tilesYear
        pickedMonth: dv.pickedMonth
        wide: dv.wide
        searching: dv.searching
        otherCurrencies: dv.otherYears.length > 0
        onPick: m => dv.pick(m)
    }

    // MARK: by security
    /// The period's securities by currency, narrowed to the search: [{ currency, shown }].
    readonly property var shownGroups: {
        if (!loaded) return []
        const found = {}
        if (searching)
            for (const t of transactions)
                if (t.direction === "Dividend" && DepotMetrics.matches(query, [t.name || "", t.isin || "", t.wkn || ""]))
                    found[t.currency + "|" + DistributionMetrics.securityKey(t.isin, t.wkn, t.name)] = true
        return result.period.map(c => ({ currency: c.currency,
                                          shown: searching ? c.securities.filter(x => found[c.currency + "|" + x.key]) : c.securities }))
                            .filter(g => g.shown.length > 0)
    }
    Card {
        visible: dv.loaded && dv.all.length > 0
        Layout.fillWidth: true
        ColumnLayout {
            width: parent.width
            spacing: 8
            RowLayout {
                Layout.fillWidth: true
                Text { text: qsTr("Nach Wertpapier"); font.pixelSize: Theme.body; font.weight: Font.DemiBold; color: Theme.text }
                Item { Layout.fillWidth: true }
                Text { text: qsTr("Zeitraum: %1").arg(dv.periodTitle); font.pixelSize: Theme.caption; color: Theme.secondary }
            }
            Text { text: qsTr("Positionsrendite: Brutto der letzten zwölf Monate."); font.pixelSize: Theme.caption; color: Theme.secondary }
            Rectangle { Layout.fillWidth: true; height: 1; color: Theme.border }
            Text { visible: dv.loaded && dv.result.period.length === 0
                   text: qsTr("Für diesen Zeitraum sind keine Ausschüttungen gespeichert."); font.pixelSize: Theme.callout; color: Theme.secondary }
            Text { visible: dv.loaded && dv.searching && dv.result.period.length > 0 && dv.shownGroups.length === 0
                   text: qsTr("Kein Wertpapier passt zur Suche."); font.pixelSize: Theme.callout; color: Theme.secondary }
            Repeater {
                model: dv.shownGroups
                ColumnLayout {
                    id: group
                    required property var modelData
                    Layout.fillWidth: true
                    spacing: 0
                    Text { visible: dv.result.period.length > 1; Layout.topMargin: 4; Layout.bottomMargin: 4
                           text: group.modelData.currency === dv.currency ? qsTr("In %1").arg(dv.currency) : qsTr("Zusätzlich in %1").arg(group.modelData.currency)
                           font.pixelSize: Theme.subheadline; font.weight: Font.DemiBold; color: Theme.secondary }
                    Repeater {
                        model: group.modelData.shown
                        Rectangle {
                            id: secRow
                            required property var modelData
                            required property int index
                            readonly property string cur: group.modelData.currency
                            readonly property var newest: DistributionMetrics.newestPayment(dv.transactions, modelData.key, cur, dv.todayKey)
                            readonly property var share: newest ? DistributionMetrics.perShare(newest) : null
                            Layout.fillWidth: true
                            implicitHeight: Math.max(44, secText.implicitHeight + 12)
                            radius: 6
                            color: index % 2 === 1 ? Theme.rowAlternate : "transparent"
                            ColumnLayout {
                                id: secText
                                anchors.left: parent.left; anchors.right: parent.right; anchors.margins: 6
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 2
                                RowLayout {
                                    Layout.fillWidth: true
                                    Text { Layout.fillWidth: true; text: secRow.modelData.name || secRow.modelData.key; elide: Text.ElideRight; maximumLineCount: 2; wrapMode: Text.WordWrap
                                           font.pixelSize: Theme.body; color: Theme.text
                                           Sensitive { labels: true } }
                                    Text { text: Fmt.money(secRow.modelData.amounts.net_cents, secRow.cur)
                                           font.pixelSize: Theme.body; font.weight: Font.DemiBold; font.features: { "tnum": 1 }; color: Theme.text
                                           Sensitive { amounts: true } }
                                }
                                Text {
                                    Layout.fillWidth: true; wrapMode: Text.WordWrap
                                    font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.secondary
                                    text: {
                                        const parts = [DistributionMetrics.paymentsLine(secRow.modelData.amounts.count, dv.until === "" ? secRow.modelData.rhythm : null,
                                                                                       dv.until === "" && (dv.year === null || dv.year === dv.currentYear))]
                                        const t = secRow.newest
                                        if (t) {
                                            let last = qsTr("Zuletzt %1: %2").arg(Fmt.medium(t.booking_date))
                                                       .arg(Fmt.money(t.value_cents - t.taxes_cents - t.fees_cents, secRow.cur))
                                            if (t.quantity > 0 && secRow.share !== null)
                                                last += " · " + qsTr("%1 Stück je %2").arg(DepotMetrics.quantityText(t.quantity)).arg(Fmt.money(secRow.share, secRow.cur))
                                            parts.push(last)
                                        }
                                        const y = dv.positionYield(secRow.modelData.key, secRow.cur)
                                        if (y !== "") parts.push(y)
                                        return parts.join(dv.wide ? " · " : "\n")
                                    }
                                    Sensitive { amounts: true }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // MARK: Datenlage: depots without a stored payment
    readonly property var silent: {
        if (depots.length < 2) return []
        const paying = {}
        for (const t of transactions) if (t.direction === "Dividend") paying[t.account_id] = true
        return depots.filter(d => !paying[d.id] && unreadIds.indexOf(d.id) < 0).map(d => d.name)
    }
    readonly property var unread: depots.filter(d => unreadIds.indexOf(d.id) >= 0).map(d => d.name)
    Text { visible: dv.loaded && dv.unread.length > 0; Layout.fillWidth: true; wrapMode: Text.WordWrap
           text: qsTr("Zahlungen in den Listen unvollständig, Umsätze nicht geladen:") + " " + dv.unread.join(", ")
           font.pixelSize: Theme.caption; color: Theme.secondary
           Sensitive {} }
    Text { visible: dv.loaded && dv.silent.length > 0; Layout.fillWidth: true; wrapMode: Text.WordWrap
           text: qsTr("Keine Ausschüttungen gespeichert:") + " " + dv.silent.join(", ")
           font.pixelSize: Theme.caption; color: Theme.secondary
           Sensitive {} }
    Text { visible: dv.loaded && dv.silent.length > 0
           text: qsTr("Nicht jede Bank liefert Ausschüttungen als Wertpapieraktivität."); font.pixelSize: Theme.caption; color: Theme.tertiary }

    component Unavailable: ColumnLayout {
        id: un
        property string symbol
        property string title
        property string message
        Layout.alignment: Qt.AlignHCenter
        Layout.maximumWidth: 480
        spacing: 6
        SFIcon { Layout.alignment: Qt.AlignHCenter; symbol: un.symbol; size: 32 }
        Text { Layout.alignment: Qt.AlignHCenter; text: un.title; font.pixelSize: Theme.title2; font.weight: Font.Bold; color: Theme.text }
        Text { Layout.fillWidth: true; horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap; text: un.message; font.pixelSize: Theme.body; color: Theme.secondary }
    }
}
