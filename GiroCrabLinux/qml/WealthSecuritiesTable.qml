import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// WealthSecuritiesTable.swift (#3096): Vermögen › Wertpapiere, the positions of all shown depots in
// one table with what a single depot offers: search, value histories, sold positions and the way
// into the depot. Design: docs/DEPOT_UND_VERMOEGEN_UI.md.
ColumnLayout {
    id: ws
    /// One row per security (DepotMetrics.positionsAcrossDepots).
    property var positions: []
    /// The shown depots (accounts) and their classified assets by depot id.
    property var depots: []
    property var assets: ({})
    property var sort: ({ key: "value", ascending: false })
    signal sortRequested(var sort)
    /// A Stichtag is shown: rows are what was held then, today's sold list does not belong to it.
    property bool historical: false
    /// Slice picked in the composition card (null: all).
    property var compositionFilter: null
    property bool wide: true

    property string query: ""
    /// `depot_value_positions` by depot id ([ValuePosition]).
    property var histories: ({})
    /// PositionHistoryRequest for PositionHistorySheet (null: closed).
    property var historyRequest: null
    property int generation: 0

    readonly property var shown: DepotMetrics.sortedPositions(
        DepotMetrics.filteredByQuery(DepotMetrics.filteredByKeys(positions, compositionFilter), query), sort)

    /// The depots holding the security of a row.
    function holding(p) {
        const key = DepotMetrics.compositionKey(p.holding)
        return depots.filter(d => (assets[d.id] || []).some(a => DepotMetrics.compositionKey(a.holding) === key))
    }
    /// A history belongs to one depot: a row spanning several has none, its depots do.
    function history(p) {
        const held = holding(p)
        if (held.length !== 1) return null
        let key = ""
        try { key = AppModel.core("holding_position_key", { isin: p.holding.isin, name: p.holding.name }) } catch (e) {}
        const value = key ? (histories[held[0].id] || []).find(v => v.position === key) : undefined
        return value ? { accountId: held[0].id, key: value.position, name: value.name, currency: value.currency } : null
    }
    /// Positions no longer held in any shown depot, each naming its depot, the latest sale first.
    readonly property var sold: {
        if (compositionFilter !== null || historical) return []
        const out = []
        for (const d of depots)
            for (const v of histories[d.id] || [])
                if (!v.held && DepotMetrics.matches(query, [v.name, v.position]))
                    out.push(Object.assign({ accountId: d.id, depot: d.name }, v))
        return out.sort((a, b) => a.last_date < b.last_date ? 1 : a.last_date > b.last_date ? -1 : 0)
    }
    readonly property bool hasSold: Object.keys(histories).some(id => histories[id].some(v => !v.held))

    /// Reloads the histories when a depot's value, a sync or the vault changes.
    readonly property string loadKey: depots.map(d => {
        const c = AppModel.connections.find(x => x.id === d.connection_id)
        return [d.id, d.balance_cents, d.balance_date, c && c.last_sync_unix ? c.last_sync_unix : 0].join(":")
    }).join(",") + "-" + AppModel.vaultGeneration
    onLoadKeyChanged: Qt.callLater(reload)
    function reload() {
        const ids = depots.map(d => d.id), gen = ++generation
        Promise.all(ids.map(id => AppModel.corePromise("depot_value_positions", { account_id: id }))).then(r => {
            if (gen !== generation) return
            const byId = {}
            ids.forEach((id, i) => byId[id] = r[i])
            histories = byId
        }, () => {})
    }

    spacing: 8

    Text { text: qsTr("Positionen aller Depots"); font.pixelSize: Theme.subheadline + 2; font.weight: Font.DemiBold; color: Theme.text }
    RowLayout {
        spacing: 4
        SFIcon { symbol: "magnifyingglass"; size: 13; color: Theme.secondary }
        TextField {
            id: search
            Layout.preferredWidth: 320 * Theme.textScale
            placeholderText: qsTr("Wertpapier, ISIN oder WKN")
            text: ws.query
            onTextEdited: ws.query = text
            font.pixelSize: Theme.callout
            Keys.onEscapePressed: ws.query = ""
            Sensitive { when: search.text !== "" }   // typed names (#301)
        }
    }
    Text {
        visible: ws.shown.length === 0 && ws.query !== ""
        text: qsTr("Keine Position passt zu „%1“.").arg(AppModel.redactedSearch(ws.query))
        font.pixelSize: Theme.callout; color: Theme.secondary
    }
    DepotPositionsTable {
        visible: ws.shown.length > 0
        Layout.fillWidth: true
        positions: ws.shown
        totalCount: ws.positions.length
        sort: ws.sort
        wide: ws.wide
        currency: "EUR"
        depotLabel: p => { const names = ws.holding(p).map(d => d.name); return names.length ? names.join(", ") : null }
        onSortRequested: s => ws.sortRequested(s)
        // (privacy mode or a locked vault: nothing leaves the app, AppModel.exportAllowed)
        onCopyAll: AppModel.copyHoldings(ws.positions.map(p => DepotMetrics.clipboardLine(p.holding, "EUR", p)).join("\n"))
        historyAvailable: p => ws.history(p) !== null
        onHistoryRequested: p => ws.historyRequest = ws.history(p)
        // the way into each depot that holds the row's security
        rowActions: p => ws.holding(p).map(d => ({ title: qsTr("Depot „%1“ öffnen").arg(AppModel.masking(d.name)),
                                                    action: () => AppModel.sidebarSelection = "account:" + d.id }))
    }
    SoldPositionsSection {
        visible: ws.sold.length > 0
        Layout.fillWidth: true
        positions: ws.sold
        onOpen: v => ws.historyRequest = { accountId: v.accountId, key: v.position, name: v.name, currency: v.currency }
    }
    PositionHistorySheet {
        request: ws.historyRequest
        onDismissed: ws.historyRequest = null
    }
}
