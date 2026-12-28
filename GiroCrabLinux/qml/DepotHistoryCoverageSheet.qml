import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// DepotHistoryCoverageSheet.swift (#2725, #2888) – "Datenlage": which days of a depot's value
// history are covered by a fetch or an import, where it has gaps, and which positions have no
// history. The numbers come from `depot_history_coverage`, the gap rule is the core's. A crypto
// depot with gaps offers "Fehlende Kurse nachladen" (Crypto.backfill). Driven by
// `AppModel.coverageAccountIds` (the depots shown, [] = all; null = closed).
Sheet {
    id: sheet
    readonly property var accountIds: AppModel.coverageAccountIds || []
    visible: AppModel.coverageAccountIds !== null
    sheetWidth: 640
    padding: 20
    onClosed: AppModel.coverageAccountIds = null

    /// { kind: "loading" } | { kind: "failed", message } | { kind: "loaded", depots }
    property var load: ({ kind: "loading" })
    property int loads: 0

    /// `showsProgress` false keeps the shown depots while the new data loads (after a backfill).
    function reload(showsProgress) {
        if (showsProgress !== false) load = { kind: "loading" }
        // each run its own channel: an older answer (a retry, an overtaken reload) publishes nothing
        const mine = ++loads
        AppModel.loadOffMain("depotCoverage", () => [["depot_history_coverage", { account_ids: sheet.accountIds }]], r => {
            if (mine !== loads) return
            load = { kind: "loaded", depots: r[0] }
            // (developer) `--demo-sheet datenlage-nachgeladen`: reloads the gaps of the crypto depot once
            if (AppModel.demoSheet === "datenlage-nachgeladen" && !demoBackfilled) {
                const crypto = r[0].find(d => d.crypto)
                if (crypto) { demoBackfilled = true; backfill(crypto.account_id) }
            }
        }, err => {
            if (mine !== loads) return
            load = { kind: "failed", message: AppModel.parseCoreError(err).message }
        })
    }
    property bool demoBackfilled: false
    onAboutToShow: reload(true)
    Connections { target: AppModel; function onVaultGenerationChanged() { if (sheet.visible) sheet.reload(true) } }

    /// Estimates the gaps of a crypto depot from daily prices, then shows the new data in place.
    function backfill(accountId) {
        // the sheet may have been closed meanwhile; reopening loads anew anyway
        Crypto.backfill(accountId, () => { if (AppModel.coverageAccountIds !== null) reload(false) })
    }

    // MARK: CoverageAxis – one time axis for every timeline: the earliest first day of any depot
    // or position (a position can start before the first depot total) up to today.
    readonly property var axis: {
        if (load.kind !== "loaded") return null
        const firsts = []
        let today = null, last = null
        for (const d of load.depots) {
            for (const s of [d.first_date].concat(d.positions.map(p => p.first_date))) { const t = Fmt.date(s); if (t) firsts.push(t.getTime()) }
            if (today === null) { const t = Fmt.date(d.today); if (t) today = t.getTime() }
            const l = Fmt.date(d.last_date)
            if (l && (last === null || l.getTime() > last)) last = l.getTime()
        }
        if (!firsts.length || today === null) return null
        // a depot whose last day is after "today" (clock skew) still fits
        return { start: Math.min.apply(null, firsts), end: Math.max(today, last === null ? today : last) }
    }
    /// Position of `day` (yyyy-MM-dd) on the axis, 0 … 1; days outside are clamped.
    function fraction(day) {
        const d = Fmt.date(day)
        if (!d || !axis) return 0
        const total = axis.end - axis.start
        return total > 0 ? Math.min(1, Math.max(0, (d.getTime() - axis.start) / total)) : 0
    }

    // MARK: DepotCoverageText
    function gapCount(n) { return n === 1 ? qsTr("1 Lücke") : qsTr("%1 Lücken").arg(n) }
    function range(from, to) { return from === to ? Fmt.medium(from) : Fmt.medium(from) + " – " + Fmt.medium(to) }
    function gapText(g, crypto) {
        const days = g.missing_days === 1 ? qsTr("1 Tag fehlt")
            : crypto ? qsTr("%1 Tage fehlen").arg(g.missing_days) : qsTr("%1 Werktage fehlen").arg(g.missing_days)
        return range(g.from, g.to) + " · " + days
    }
    function summary(d) {
        if (d.balance_only) return qsTr("Nur der gemeldete Saldo, kein Verlauf")
        if (!d.sources.length) return qsTr("Noch keine Depotwerte, nur Positionen")
        return range(d.first_date, d.last_date) + " · " + (d.gaps.length ? gapCount(d.gaps.length) : qsTr("keine Lücken"))
    }
    function sourceTitle(s) { return s === "fetch" ? qsTr("Abruf") : s === "import" ? qsTr("Import") : s === "prices" ? qsTr("Berechnet") : s }
    function sourceDetail(s) {
        if (s.source === "prices") return qsTr("%1 Tage · Tageskurs × heutige Menge").arg(s.days)
        const parts = [qsTr("%1 Tage").arg(s.days)]
        if (s.assumed_days > 0) parts.push(qsTr("%1 mit dem Abruftag als Datum angenommen").arg(s.assumed_days))
        if (s.overlap_days > 0) parts.push(s.source === "fetch" ? qsTr("%1 auch im Import").arg(s.overlap_days) : qsTr("%1 auch im Abruf").arg(s.overlap_days))
        return parts.join(" · ")
    }
    function positionText(p) {
        const parts = [qsTr("%1 Tage").arg(p.days)]
        if (p.gaps.length) parts.push(gapCount(p.gaps.length))
        if (p.stale) parts.push(qsTr("Letzter Wert veraltet"))
        return parts.join(" · ")
    }
    function endedText(p) {
        return p.sold ? qsTr("verkauft am %1").arg(Fmt.medium(p.last_date)) : qsTr("zuletzt gemeldet am %1").arg(Fmt.medium(p.last_date))
    }

    // MARK: CoverageTimeline tints (system colours of the Mac)
    readonly property color fetchTint: Theme.accent
    readonly property color importTint: Theme.c("#30B0C7", "#40C8E0")
    readonly property color foreignTint: Theme.c("#AF52DE", "#BF5AF2")
    readonly property color estimatedTint: Theme.c("#5856D6", "#5E5CE6")
    function tint(source) { return source === "import" ? importTint : source === "prices" ? estimatedTint : fetchTint }

    ColumnLayout {
        width: sheet.availableWidth
        spacing: 14
        ColumnLayout {
            spacing: 4
            Text { text: qsTr("Datenlage"); font.pixelSize: Theme.title3; font.weight: Font.DemiBold; color: Theme.text }
            Text { text: qsTr("Für welche Tage der Wertverlauf eines Depots Werte hat, woher sie stammen und wo Lücken sind.")
                   font.pixelSize: Theme.caption; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true }
        }
        Item {
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(470, sheet.maxBodyHeight - 120)
            BusyIndicator { anchors.centerIn: parent; visible: sheet.load.kind === "loading"; running: visible }
            ColumnLayout {
                visible: sheet.load.kind === "failed"
                width: parent.width; spacing: 6
                Text { text: qsTr("Datenlage konnte nicht geladen werden"); font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.warning }
                Text { text: sheet.load.message || ""; font.pixelSize: Theme.caption - 1; color: Theme.tertiary; wrapMode: Text.WordWrap; maximumLineCount: 3; Layout.fillWidth: true }
                IconButton { text: qsTr("Erneut versuchen"); font.pixelSize: Theme.caption; onClicked: sheet.reload(true) }
            }
            Text {
                visible: sheet.load.kind === "loaded" && !sheet.load.depots.length
                anchors.centerIn: parent
                text: qsTr("Keine Wertpapierdepots"); font.pixelSize: Theme.callout; color: Theme.secondary
            }
            ScrollView {
                id: scroll
                visible: sheet.load.kind === "loaded" && sheet.load.depots.length > 0
                anchors.fill: parent
                contentWidth: availableWidth
                clip: true
                ScrollBar.vertical: ScrollViewBar {}
                ColumnLayout {
                    width: scroll.availableWidth - 6
                    spacing: 10
                    RowLayout {
                        visible: sheet.axis !== null
                        Layout.fillWidth: true
                        Text { text: sheet.axis ? Fmt.medium(Fmt.iso(new Date(sheet.axis.start))) : ""; font.pixelSize: Theme.caption - 1; font.features: { "tnum": 1 }; color: Theme.tertiary }
                        Item { Layout.fillWidth: true }
                        Text { text: qsTr("Heute"); font.pixelSize: Theme.caption - 1; color: Theme.tertiary }
                    }
                    Repeater {
                        model: sheet.load.kind === "loaded" ? sheet.load.depots : []
                        DepotSection { required property var modelData; depot: modelData; Layout.fillWidth: true
                                       expanded: sheet.load.depots.length === 1 }
                    }
                    // legend
                    Flow {
                        Layout.fillWidth: true; Layout.topMargin: 4
                        spacing: 14
                        Repeater {
                            model: [[sheet.fetchTint, qsTr("Abruf")], [sheet.importTint, qsTr("Import")], [sheet.estimatedTint, qsTr("Berechnet")],
                                    [sheet.foreignTint, qsTr("Andere Währung")], [Theme.warning, qsTr("Lücke")]]
                            Row {
                                required property var modelData
                                spacing: 5
                                Rectangle { width: 12; height: 6; radius: 2; color: modelData[0]; anchors.verticalCenter: parent.verticalCenter }
                                Text { text: modelData[1]; font.pixelSize: Theme.caption - 1; color: Theme.secondary }
                            }
                        }
                    }
                }
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Item { Layout.fillWidth: true }
            Button { text: qsTr("Fertig"); highlighted: true; onClicked: sheet.close() }
        }
    }

    // MARK: DepotCoverageSection – summary line and, expanded, sources, gaps and positions
    component DepotSection: Rectangle {
        id: sec
        property var depot
        property bool expanded: false
        readonly property var held: depot.positions.filter(p => p.held)
        readonly property var ended: depot.positions.filter(p => !p.held)
        radius: 10
        color: Theme.withAlpha(Theme.secondary, 0.07)
        implicitHeight: body.implicitHeight + 24
        ColumnLayout {
            id: body
            x: 12; y: 12; width: sec.width - 24
            spacing: 12
            Item {
                id: headItem
                Layout.fillWidth: true
                implicitHeight: head.implicitHeight
                // a disclosure button: Tab reaches it, Space / Return opens and closes it
                activeFocusOnTab: true
                Keys.onSpacePressed: sec.expanded = !sec.expanded
                Keys.onReturnPressed: sec.expanded = !sec.expanded
                Keys.onEnterPressed: sec.expanded = !sec.expanded
                Accessible.onPressAction: sec.expanded = !sec.expanded
                Rectangle { visible: headItem.activeFocus; anchors.fill: parent; anchors.margins: -3
                            radius: 6; color: "transparent"; border.width: 2; border.color: Theme.accent }
                RowLayout {
                    id: head
                    width: parent.width
                    spacing: 8
                    SFIcon { symbol: "chevron.right"; size: 10; color: Theme.secondary; rotation: sec.expanded ? 90 : 0
                             Layout.alignment: Qt.AlignTop; Layout.topMargin: 4 }
                    ColumnLayout {
                        Layout.fillWidth: true; spacing: 2
                        Text { text: sec.depot.name; font.pixelSize: Theme.callout; font.weight: Font.DemiBold; color: Theme.text; elide: Text.ElideRight; Layout.fillWidth: true; Sensitive {} }
                        Text { text: sheet.summary(sec.depot); font.pixelSize: Theme.caption; color: Theme.secondary; Layout.fillWidth: true; wrapMode: Text.WordWrap }
                        Text { visible: sec.depot.stale; text: qsTr("Letzter Wert vom %1, älter als drei Werktage").arg(Fmt.medium(sec.depot.last_date))
                               font.pixelSize: Theme.caption; color: Theme.warning; Layout.fillWidth: true; wrapMode: Text.WordWrap }
                    }
                }
                MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: sec.expanded = !sec.expanded }
                Accessible.role: Accessible.Button
                Accessible.name: sec.depot.name
            }
            ColumnLayout {
                visible: sec.expanded
                Layout.fillWidth: true
                spacing: 12
                // totals
                Text { visible: sec.depot.balance_only; text: qsTr("Dieses Depot meldet nur seinen Saldo. Ein Verlauf entsteht mit den nächsten Abrufen.")
                       font.pixelSize: Theme.caption; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true }
                ColumnLayout {
                    visible: !sec.depot.balance_only && sec.depot.sources.length > 0
                    Layout.fillWidth: true; spacing: 10
                    Text { text: qsTr("Depotwert"); font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.secondary }
                    Repeater {
                        model: sec.depot.sources
                        TimelineRow { required property var modelData; Layout.fillWidth: true
                                      title: sheet.sourceTitle(modelData.source); detail: sheet.sourceDetail(modelData)
                                      spans: modelData.spans; gaps: modelData.source === "prices" ? [] : modelData.gaps; tint: sheet.tint(modelData.source) }
                    }
                    TimelineRow { visible: sec.depot.sources.length > 1; Layout.fillWidth: true
                                  title: qsTr("Zusammen"); detail: sheet.summary(sec.depot); spans: sec.depot.spans; gaps: sec.depot.gaps; tint: sheet.fetchTint }
                    ColumnLayout {
                        visible: sec.depot.gaps.length > 0
                        spacing: 3
                        Repeater {
                            model: sec.depot.gaps.slice(0, 8)
                            RowLayout {
                                required property var modelData
                                spacing: 5
                                SFIcon { symbol: "exclamationmark.circle"; size: 11; color: Theme.warning }
                                Text { text: sheet.gapText(modelData, sec.depot.crypto); font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.warning }
                            }
                        }
                        Text { visible: sec.depot.gaps.length > 8; text: qsTr("und %1 weitere").arg(sec.depot.gaps.length - 8); font.pixelSize: Theme.caption; color: Theme.secondary }
                    }
                }
                Text { visible: sec.depot.foreign_currencies.length > 0
                       text: qsTr("Werte in %1 werden getrennt geführt und nicht in die Summe gerechnet.").arg(sec.depot.foreign_currencies.join(", "))
                       font.pixelSize: Theme.caption; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true }
                ColumnLayout {
                    visible: sec.held.length > 0
                    Layout.fillWidth: true; spacing: 8
                    Text { text: qsTr("Positionen im Bestand"); font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.secondary }
                    Repeater {
                        model: sec.held
                        TimelineRow { required property var modelData; Layout.fillWidth: true
                                      name: modelData.name || modelData.position; detail: sheet.positionText(modelData)
                                      spans: modelData.spans; gaps: modelData.gaps; tint: modelData.foreign_currency ? sheet.foreignTint : sheet.fetchTint }
                    }
                }
                ColumnLayout {
                    visible: sec.depot.held_without_history.length > 0
                    Layout.fillWidth: true; spacing: 4
                    Text { text: qsTr("Im Bestand ohne Wertverlauf (%1)").arg(sec.depot.held_without_history.length); font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.secondary }
                    Repeater {
                        model: sec.depot.held_without_history
                        Text { required property var modelData; text: modelData.name || modelData.isin; font.pixelSize: Theme.caption; color: Theme.text
                               elide: Text.ElideRight; Layout.fillWidth: true; Sensitive {} }
                    }
                }
                ColumnLayout {
                    visible: sec.ended.length > 0
                    Layout.fillWidth: true; spacing: 8
                    Text { text: qsTr("Wertverlauf ohne Bestand (%1)").arg(sec.ended.length); font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: Theme.secondary }
                    Repeater {
                        model: sec.ended
                        TimelineRow { required property var modelData; Layout.fillWidth: true
                                      name: modelData.name || modelData.position; detail: sheet.endedText(modelData) + " · " + sheet.positionText(modelData)
                                      spans: modelData.spans; gaps: modelData.gaps; tint: modelData.foreign_currency ? sheet.foreignTint : sheet.fetchTint }
                    }
                }
                // backfillAction (#2888)
                ColumnLayout {
                    visible: sec.depot.crypto && sec.depot.gaps.length > 0
                    Layout.fillWidth: true; spacing: 4
                    Button { text: qsTr("Fehlende Kurse nachladen"); icon.name: SF.icon("arrow.down.circle")
                             enabled: Crypto.backfilling === null; onClicked: sheet.backfill(sec.depot.account_id) }
                    Text { text: qsTr("Lädt die Tageskurse der fehlenden Tage nach. Der Depotwert dieser Tage ergibt sich aus Kurs und heutiger Menge; hat sich der Bestand geändert, ist er nur ein Näherungswert. Abgerufene und importierte Werte bleiben unverändert.")
                           font.pixelSize: Theme.caption; color: Theme.secondary; wrapMode: Text.WordWrap; Layout.fillWidth: true }
                }
            }
        }
    }

    // a label line (title or a position's name, the detail right) over its timeline
    component TimelineRow: ColumnLayout {
        id: row
        property string title: ""
        property string name: ""
        property string detail: ""
        property var spans: []
        property var gaps: []
        property color tint: sheet.fetchTint
        spacing: 3
        // anchored, not a RowLayout: the widths follow the row's width without feeding back into it
        Item {
            Layout.fillWidth: true
            implicitHeight: label.implicitHeight
            Text { id: label; text: row.name !== "" ? row.name : row.title; font.pixelSize: Theme.caption; color: Theme.text; elide: Text.ElideRight
                   width: Math.min(implicitWidth, parent.width * 0.45)
                   Sensitive { when: row.name !== "" } }
            Text { anchors.right: parent.right; text: row.detail; font.pixelSize: Theme.caption; color: Theme.secondary; elide: Text.ElideLeft
                   width: Math.min(implicitWidth, parent.width - label.width - 8); horizontalAlignment: Text.AlignRight }
        }
        // CoverageTimeline: one segment per span, a mark per gap, on the shared axis
        Rectangle {
            id: line
            Layout.fillWidth: true
            implicitHeight: 8; radius: 4
            color: Theme.withAlpha(Theme.secondary, 0.14)
            clip: true
            /// CoverageTimeline.mark: at least `minWidth` wide and inside the line
            function mark(a, b, minWidth) {
                const w = Math.min(width, Math.max(minWidth, width * (b - a)))
                return { x: Math.min(width * a, width - w), w: w }
            }
            Repeater {
                model: sheet.axis ? row.spans : []
                Rectangle { required property var modelData; readonly property var m: line.mark(sheet.fraction(modelData.from), sheet.fraction(modelData.to), 3)
                            x: m.x; width: m.w; height: line.height; radius: 2; color: row.tint }
            }
            Repeater {
                model: sheet.axis ? row.gaps : []
                Rectangle { required property var modelData; readonly property var m: line.mark(sheet.fraction(modelData.from), sheet.fraction(modelData.to), 2)
                            x: m.x; width: m.w; height: line.height; color: Theme.warning }
            }
            Accessible.name: qsTr("%1 Abschnitte, %2 Lücken").arg(row.spans.length).arg(row.gaps.length)
        }
    }
}
