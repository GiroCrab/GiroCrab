import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtCore

// WealthView.swift: „Vermögen“ – cash and assets (depots, Sachwerte) at a glance, minus
// liabilities. The scope picker (Alles / Cash / Wertpapiere / Sachwerte) sits in the toolbar
// (Main.qml), like on the Mac. Since #351 (AssetClassificationUI.swift) the values can be
// grouped by asset class or instrument instead of by account, the donut and its legend
// filter the cards below, direct property can be left out, and with several account owners
// chips filter the whole view by owner.
Rectangle {
    id: wv
    color: Theme.canvas
    readonly property string scope: AppModel.wealthScope
    /// @AppStorage("wealth.includeLiabilities") / ("wealth.grouping") / ("wealth.hideUnclassifiedInChart") /
    /// ("wealth.hideDirectProperty"). „Nach Konto“ keeps the cash history, gains and income cards; the class view is opt-in.
    Settings {
        id: prefs
        category: "wealth"
        property bool includeLiabilities: true
        property string grouping: "account"
        property bool hideUnclassifiedInChart: false
        property bool hideDirectProperty: false
        /// What the Gesamtverlauf draws: "sum" (only the total line, default) or "split" (stacked classes).
        property string historyStyle: "sum"
    }
    property int historyDays: 90
    property var history: []
    /// Value history of the depots shown in the securities tab (`depot_value_history`, #578).
    property var depotHistory: []
    /// The Sachwerte history of the items (`asset_items_history`, #3728).
    property var tangibleHistory: []
    /// Gesamtverlauf of „Alles“ (`wealth_history`).
    property var wealthHistory: []
    /// `wealth_history_other_currencies`: one history per currency other than EUR, never added to the EUR one.
    property var otherHistory: []
    /// ClassifiedAsset lists per depot / Sachwerte account id (loaded for all owners).
    property var classified: ({})
    /// Securities activities of all depots (the tiles and the income card filter them to the shown depots).
    property var securityTransactions: []
    /// Depot id → transactions, for the depots of the Stichtag archived since. Loaded apart from
    /// today's data: a failed read leaves that untouched, and what is missing here is unknown.
    property var archivedTransactions: ({})
    property int archivedTransactionsGeneration: 0
    /// Yesterday's value of one piece per automatically priced Sachwert (item id): the day change.
    property var tangiblePreviousUnit: ({})
    property var positionsSort: ({ key: "value", ascending: false })
    /// The positions behind the slice clicked in the composition card of the securities / Sachwerte tab (null: all).
    property var compositionFilter: null
    /// Active historical reference date (Stichtag, ISO `YYYY-MM-DD`, "" = today / live).
    property string selectedDate: ""
    property var snapshotData: null
    property bool loadingSnapshot: false
    property bool showSlowLoading: false
    property string snapshotError: ""
    property int snapshotGeneration: 0
    property int snapshotRetryToken: 0
    Timer { id: slowLoadingTimer; interval: 180; onTriggered: if (wv.loadingSnapshot) wv.showSlowLoading = true }
    readonly property bool hasSnapshot: snapshotData !== null
    readonly property bool showSnapshotFailed: selectedDate !== "" && snapshotError !== ""
    /// True once a historical snapshot is actually displayed (keeps cards mounted during fast loads).
    readonly property bool isHistorical: selectedDate !== "" && hasSnapshot && !showSnapshotFailed
    readonly property bool snapshotStale: isHistorical && snapshotData.date !== selectedDate
    readonly property bool showMainContent: !showSnapshotFailed
    /// Loaded snapshot currently rendered (stays visible smoothly while switching A -> B; never falls back to live on error).
    readonly property var activeSnapshot: isHistorical ? snapshotData : null
    /// The Stichtag of a first snapshot that takes long (> 180 ms): the cards still show today's
    /// figures, so the banner says "loading" instead of naming them historical ("" otherwise).
    readonly property string pendingSnapshotDate: showSlowLoading && loadingSnapshot && !hasSnapshot && snapshotError === "" ? selectedDate : ""
    readonly property var effectiveAccounts: showSnapshotFailed ? [] : (activeSnapshot ? activeSnapshot.accounts : AppModel.allAccounts)
    readonly property var effectiveClassified: showSnapshotFailed ? ({}) : (activeSnapshot ? activeSnapshot.classified : classified)
    function effectiveAssetItems(accountId) {
        return showSnapshotFailed ? [] : (activeSnapshot ? (activeSnapshot.tangibleItems[accountId] || []) : AppModel.assetItems(accountId))
    }
    function oneYearBefore(iso) {
        const d = Fmt.date(iso)
        if (!d) return iso
        const m = d.getMonth()
        d.setFullYear(d.getFullYear() - 1)
        if (d.getMonth() !== m) d.setDate(0)
        return Fmt.iso(d)
    }
    /// Distributions and costs of the selected owner's depots (the activities are loaded for all
    /// owners): the twelve months up to the Stichtag, else up to today. Never open-ended: an
    /// activity dated after today is no income of the last twelve months. Empty while the transactions
    /// of a depot archived since are not known: a sum without them would be too low.
    readonly property var activeIncome: { void AppModel.tangibleAccountIDs
        const accounts = activeSnapshot ? activeSnapshot.accounts.concat(activeSnapshot.missingAccounts) : AppModel.allAccounts
        const ids = makeSummary(accounts.filter(a => ownerKeeps(activeOwner, a))).securities.map(a => a.id)
        const to = activeSnapshot ? activeSnapshot.date : Fmt.iso(new Date())
        const known = transactionsKnown(ids, archivedSnapshotDepotIds, archivedTransactions)
        return makeIncome(known ? transactionsOf(ids, shownTransactions) : [], oneYearBefore(to), to)
    }
    readonly property bool incomeEmpty: activeIncome.dividends === 0 && activeIncome.fees === 0 && activeIncome.taxes === 0
    readonly property bool textInputFocused: {
        const w = wv.Window.window
        const f = w ? w.activeFocusItem : null
        return !!f && (f instanceof TextInput || f instanceof TextEdit)
    }

    Shortcut {
        sequences: ["Esc"]
        enabled: wv.visible && (wv.selectedDate !== "" || wv.historySeries.some(s => s.id === wv.classFilter)) && !wv.textInputFocused
        onActivated: {
            if (wv.selectedDate !== "") wv.resetSnapshot()
            if (wv.historySeries.some(s => s.id === wv.classFilter)) wv.classFilter = "all"
        }
    }

    // MARK: WealthGrouping
    /// The wrapper (ETF, single security, fund) only tells securities apart.
    /// The liquidity grade only groups "Alles" (#1632).
    readonly property var groupings: scope === "securities" ? ["account", "assetClass", "instrument"]
                                   : scope === "all" ? ["account", "assetClass", "liquidity"] : ["account", "assetClass"]
    /// The stored choice, or the class view where the stored one is not offered; the liquidity is no
    /// classification and falls back to the account view.
    readonly property string grouping: groupings.indexOf(prefs.grouping) >= 0 ? prefs.grouping
                                     : prefs.grouping === "liquidity" ? "account" : "assetClass"
    /// Inside one account type the "account" grouping lists the single positions, so it says so.
    function groupingTitle(g) {
        if (g === "account") return scope === "securities" || scope === "tangibles" ? qsTr("Nach Position") : qsTr("Nach Konto")
        if (g === "liquidity") return qsTr("Nach Liquidität")
        return g === "assetClass" ? qsTr("Nach Anlageklasse") : qsTr("Nach Instrument")
    }

    // MARK: LiquidityGrade (#1632)
    /// How fast and without loss a value turns into money: 0 sofort, 1 kurzfristig, 2 langfristig, 3 illiquide.
    /// Grade 0 of the account kinds is what AppModel.liquidAccounts adds up as „Verfügbar“.
    readonly property var liquidityTitles: [qsTr("Sofort verfügbar"), qsTr("Kurzfristig verfügbar"), qsTr("Langfristig gebunden"), qsTr("Illiquide")]
    /// An account's money; null where its positions decide (depot) or it is a debt (loan).
    function liquidityOfKind(kind) {
        switch (kind) {
        case "Checking": case "Savings": case "PaymentService": case "CreditCard": case "Cash": return 0
        // without a maturity (#810) every Festgeld counts as short-term
        case "TimeDeposit": return 1
        case "BuildingSavings": return 2
        default: return null
        }
    }
    /// One position: securities sell within days, money-market funds are cash, Sachwerte and directly
    /// held property take a long sale; crypto sells within days wherever it is kept.
    function liquidityOfClassification(c, tangible) {
        if (c.asset_class === "crypto") return 1
        if (tangible || AssetClassification.isTangible(c) || c.instrument === "direct") return 3
        return c.asset_class === "cash" ? 0 : 1
    }
    function liquidityOf(row) {
        const k = row.kind ? liquidityOfKind(row.kind) : null
        return k !== null ? k : liquidityOfClassification(row.classification, row.scope === "tangibles")
    }
    function kindLabel(kind) { const k = AppModel.accountKindChoices.find(x => x.id === kind); return k ? k.text : "" }
    /// Grouped by a classification (asset class or instrument) instead of by account.
    readonly property bool classMode: grouping !== "account" && scope !== "cash"
    /// The selected donut slice: a class or instrument in the grouped view, else a section, account or position.
    property string classFilter: "all"
    /// WealthOwnerFilter: "all", "owner:<name>" or "unassigned".
    property string ownerFilter: "all"

    onScopeChanged: { classFilter = "all"; compositionFilter = null }
    onOwnerFilterChanged: { classFilter = "all"; compositionFilter = null }
    Connections {
        target: prefs
        function onGroupingChanged() { wv.classFilter = "all"; wv.compositionFilter = null }
        function onHideDirectPropertyChanged() { wv.classFilter = "all"; wv.compositionFilter = null }
        function onIncludeLiabilitiesChanged() { if (wv.classFilter === "liabilities") wv.classFilter = "all" }
        function onHideUnclassifiedInChartChanged() { if (prefs.hideUnclassifiedInChart && wv.classFilter === "unclassified") wv.classFilter = "all" }
    }

    // MARK: WealthSummary / WealthBucket
    /// Only active EUR accounts that count towards the total; other currencies are a note.
    function makeSummary(accounts) {
        const b = { cash: [], securities: [], tangibles: [], liabilities: [] }
        let foreign = 0
        for (const a of accounts) {
            if (a.archived_unix !== null || !a.in_total) continue
            if (a.currency !== "EUR") { foreign++; continue }
            b[bucket(a)].push(a)
        }
        return summarize(b, foreign)
    }
    function summarize(b, foreign) {
        const sum = list => list.reduce((t, a) => t + a.balance_cents, 0)
        const s = { cash: b.cash, securities: b.securities, tangibles: b.tangibles, liabilities: b.liabilities, foreign: foreign }
        s.cashCents = sum(s.cash)
        s.securitiesCents = sum(s.securities)
        s.tangiblesCents = sum(s.tangibles)
        s.assetsCents = s.securitiesCents + s.tangiblesCents
        /// Debts: the negative balances of cards and loans.
        s.liabilitiesCents = s.liabilities.reduce((t, a) => t + Math.min(a.balance_cents, 0), 0)
        /// A positive card balance (credit) is an asset.
        s.creditCents = s.liabilities.reduce((t, a) => t + Math.max(a.balance_cents, 0), 0)
        s.grossCents = s.cashCents + s.assetsCents + s.creditCents
        /// Sums with an account whose balance no bank has reported yet are incomplete.
        s.unknownGross = [s.cash, s.securities, s.tangibles, s.liabilities.filter(mayHoldCredit)].some(list => Fmt.hasUnknown(list, "EUR"))
        s.unknownLiabilities = Fmt.hasUnknown(s.liabilities, "EUR")
        /// The accounts that owe something, or may: nobody has reported their balance yet.
        s.debtAccounts = s.liabilities.filter(a => a.balance_cents < 0 || a.balance_unknown)
        return s
    }
    /// A card can hold credit, an asset (`creditCents`); a loan only owes.
    function mayHoldCredit(a) { return a.kind === "CreditCard" }
    /// WealthSummary.scoped(to:): only the bucket of the selected tab.
    function scoped(s, sc) {
        if (sc === "all") return s
        const b = { cash: [], securities: [], tangibles: [], liabilities: [] }
        b[sc] = s[sc]
        return summarize(b, 0)
    }
    /// WealthBucket.bucket(for:tangible:): Sachwerte are depot-like accounts, but no securities.
    function bucket(a) {
        switch (a.kind) {
        case "Brokerage": return AppModel.isTangible(a.id) ? "tangibles" : "securities"
        case "CreditCard": case "Loan": return "liabilities"
        default: return "cash"
        }
    }
    function netCents(s) { return s.grossCents + (prefs.includeLiabilities ? s.liabilitiesCents : 0) }
    function netText(s) { return s.unknownGross || (prefs.includeLiabilities && s.unknownLiabilities) ? "—" : Fmt.money(netCents(s)) }

    // MARK: WealthOwnerFilter
    function ownerName(a) { return (a.owner || "").trim() }
    function ownerKeeps(option, a) {
        if (option === "all") return true
        if (option === "unassigned") return ownerName(a) === ""
        return ownerName(a) === option.slice(6)
    }
    function accountsOf(option) { return option === "all" ? AppModel.allAccounts : AppModel.allAccounts.filter(a => ownerKeeps(option, a)) }
    function effectiveAccountsOf(option) { return option === "all" ? effectiveAccounts : effectiveAccounts.filter(a => ownerKeeps(option, a)) }
    /// Every live counted account: what is loaded.
    readonly property var allSummary: { void AppModel.tangibleAccountIDs; return makeSummary(AppModel.allAccounts) }
    /// The choices worth offering: nothing while all accounts belong to at most one person.
    /// Built from the counted accounts of the shown day: on a Stichtag also from those archived since.
    readonly property var ownerOptions: { void AppModel.tangibleAccountIDs
        return makeOwnerOptions(activeSnapshot ? activeSnapshot.accounts.concat(activeSnapshot.missingAccounts) : AppModel.allAccounts, showsDistributions) }
    function makeOwnerOptions(accounts, withForeignDepots) {
        const s = makeSummary(accounts)
        const names = {}
        // the distributions page also counts the depots in another currency
        const foreign = withForeignDepots ? accounts.filter(isForeignDepot) : []
        for (const a of [].concat(s.cash, s.securities, s.tangibles, s.liabilities, foreign)) names[ownerName(a)] = true
        const owners = Object.keys(names).filter(n => n !== "").sort((x, y) => x.toLowerCase().localeCompare(y.toLowerCase()))
        if (owners.length <= 1) return []
        return ["all"].concat(owners.map(o => "owner:" + o)).concat(names[""] ? ["unassigned"] : [])
    }
    /// An owner that no longer exists (renamed, account archived) shows everybody.
    readonly property string activeOwner: ownerOptions.indexOf(ownerFilter) >= 0 ? ownerFilter : "all"
    /// Live accounts of the selected owner: history charts always query against live accounts so
    /// clicking a historical date never reloads or shrinks the chart series.
    readonly property var liveFullSummary: { void AppModel.tangibleAccountIDs; return makeSummary(accountsOf(activeOwner)) }
    readonly property var liveSummary: scoped(liveFullSummary, scope)
    /// Effective accounts of the selected owner (live or historical snapshot); everything below derives from this.
    readonly property var fullSummary: { void AppModel.tangibleAccountIDs; return makeSummary(effectiveAccountsOf(activeOwner)) }
    /// Currencies of the depots makeSummary leaves out (not EUR): the value chart names them.
    readonly property var foreignDepotCurrencies: { void AppModel.tangibleAccountIDs
        return accountsOf(activeOwner).filter(a => a.archived_unix === null && a.in_total && a.currency !== "EUR" && bucket(a) === "securities").map(a => a.currency) }

    // MARK: distributions (#3070): „Bestand | Ausschüttungen“ in the securities tab, like the tabs of a depot
    readonly property bool showsDistributions: scope === "securities" && AppModel.wealthShowsDistributions
    // the tile below the chart opens the page: start it at its top
    onShowsDistributionsChanged: if (showsDistributions) flick.contentY = 0
    /// Counted open depots in another currency (makeSummary leaves them out).
    readonly property var foreignDepotIds: { void AppModel.tangibleAccountIDs
        return AppModel.allAccounts.filter(isForeignDepot).map(a => a.id) }
    function isForeignDepot(a) {
        return a.kind === "Brokerage" && !AppModel.isTangible(a.id) && a.archived_unix === null && a.in_total && a.currency !== "EUR"
    }
    /// Depots of the Stichtag archived since: the distributions page needs their transactions.
    readonly property var archivedSnapshotDepotIds: { void AppModel.tangibleAccountIDs; return archivedDepotIds(activeSnapshot, AppModel.allAccounts) }
    function archivedDepotIds(snapshot, liveAccounts) {
        if (!snapshot) return []
        const archived = Object.create(null)
        for (const a of liveAccounts) if (a.archived_unix !== null) archived[a.id] = true
        return snapshot.accounts.concat(snapshot.missingAccounts)
            .filter(a => a.kind === "Brokerage" && !AppModel.isTangible(a.id) && archived[a.id]).map(a => a.id)
    }
    readonly property string archivedTransactionsKey: archivedSnapshotDepotIds.length === 0 ? ""
                                                      : archivedSnapshotDepotIds.join(",") + "|" + AppModel.vaultGeneration + "|" + syncStamp
    onArchivedTransactionsKeyChanged: Qt.callLater(loadArchivedTransactions)
    function loadArchivedTransactions() {
        const ids = archivedSnapshotDepotIds, gen = ++archivedTransactionsGeneration
        if (!ids.length) return
        // a depot whose read fails stays out: unknown
        Promise.all(ids.map(id => AppModel.corePromise("list_security_transactions", { account_id: id }).then(v => v, () => null))).then(r => {
            if (gen !== archivedTransactionsGeneration) return
            const map = {}
            ids.forEach((id, i) => { if (r[i]) map[id] = r[i] })
            archivedTransactions = map
        })
    }
    /// Today's transactions followed by those of the depots archived since. Today's can still hold rows
    /// of a depot archived a moment ago: they are left out, so nothing counts twice.
    readonly property var shownTransactions: withArchived(securityTransactions, archivedSnapshotDepotIds, archivedTransactions)
    function withArchived(transactions, archivedIds, byDepot) {
        if (!archivedIds.length) return transactions
        return transactions.filter(t => archivedIds.indexOf(t.account_id) < 0).concat(...archivedIds.map(id => byDepot[id] || []))
    }
    /// Whether the transactions of every archived depot among `ids` are known.
    function transactionsKnown(ids, archivedIds, byDepot) {
        return archivedIds.every(id => ids.indexOf(id) < 0 || !!byDepot[id])
    }
    function transactionsOf(ids, transactions) {
        const own = Object.create(null)
        for (const id of ids) own[id] = true
        return transactions.filter(t => own[t.account_id] === true)
    }
    onForeignDepotIdsChanged: Qt.callLater(loadPositions)
    /// The depots of the page, in any currency (amounts stay apart), as of the Stichtag if one is shown.
    readonly property var distributionDepots: { void AppModel.tangibleAccountIDs
        const accounts = activeSnapshot ? activeSnapshot.accounts.concat(activeSnapshot.missingAccounts) : AppModel.allAccounts.filter(a => a.archived_unix === null)
        return accounts.filter(a => a.kind === "Brokerage" && !AppModel.isTangible(a.id) && a.in_total && ownerKeeps(activeOwner, a)) }
    readonly property string distributionsUntil: activeSnapshot ? activeSnapshot.date : ""
    /// Of the depots of the page only. Nothing booked after the Stichtag counts, also not in the lists.
    readonly property var distributionTransactions: {
        const own = transactionsOf(distributionDepots.map(a => a.id), shownTransactions)
        return distributionsUntil === "" ? own : own.filter(t => t.booking_date <= distributionsUntil)
    }
    /// The positions for the yields: only when they stand for every depot of the page.
    readonly property var distributionAssets: {
        const depots = distributionDepots
        // no yield before the transactions of the archived depots are known
        if (!transactionsKnown(depots.map(d => d.id), archivedSnapshotDepotIds, archivedTransactions)) return []
        const incomplete = {}
        for (const d of activeSnapshot ? activeSnapshot.partiallyItemizedDepots : []) incomplete[d.id] = true
        for (const d of depots) if (d.balance_unknown) incomplete[d.id] = true
        if (!DistributionMetrics.positionsCover(depots, effectiveClassified, distributionTransactions, distributionsUntil, incomplete)) return []
        return [].concat(...depots.map(d => effectiveClassified[d.id] || []))
    }

    // MARK: WealthAssetSelection
    /// One view-level selection, shared by totals, charts and both position presentations.
    /// Removing a property subtracts its value once; a missing-position remainder stays intact.
    function select(s, assets, hideDirectProperty) {
        const out = { assets: Object.assign({}, assets), directProperty: { securities: 0, tangibles: 0 } }
        const b = { cash: s.cash, securities: s.securities, tangibles: s.tangibles, liabilities: s.liabilities }
        for (const k of ["securities", "tangibles"]) {
            b[k] = s[k].map(account => {
                const items = assets[account.id] || []
                const properties = items.filter(AssetClassification.isDirectProperty)
                // counted whether hidden or not (the switch must stay reachable)
                out.directProperty[k] += properties.length
                if (!hideDirectProperty || !properties.length) return account
                const kept = items.filter(x => !AssetClassification.isDirectProperty(x))
                out.assets[account.id] = kept
                const adjusted = Object.assign({}, account, { balance_cents: account.balance_cents - properties.reduce((t, p) => t + p.holding.value_cents, 0) })
                // the 0 of an unread balance does not contain them, and it stays unread without them
                if (account.balance_unknown) return account
                return kept.length === 0 && adjusted.balance_cents === 0 ? null : adjusted
            }).filter(a => a !== null)
        }
        out.summary = summarize(b, s.foreign)
        out.directPropertyCount = out.directProperty.securities + out.directProperty.tangibles
        return out
    }
    readonly property var selection: select(fullSummary, effectiveClassified, prefs.hideDirectProperty)
    /// Limited to the selected tab.
    readonly property var summary: scoped(selection.summary, scope)
    readonly property var positions: {
        const depots = selection.summary.securities, snap = activeSnapshot
        return aggregate(depots.map(a => (selection.assets[a.id] || []).map(x => x.holding)),
                         snap ? ((i, h) => DepotMetrics.lacksField(snap.unknownQuantityKeys, depots[i].id, DepotMetrics.compositionKey(h))) : null)
    }
    /// Class view only: the rows of the selected tab, before the class filter.
    readonly property var classRows: classMode ? makeRows(selection.summary, selection.assets, activeSnapshot ? activeSnapshot.unvaluedTangibleItemIds : null)
                                                     .filter(r => scope === "all" || r.scope === scope) : []

    // MARK: WealthClassRow
    function rowClassification(assetClass, source) {
        return { security_key: null, asset_class: assetClass, asset_class_source: source || "Rule", instrument: "unclassified", instrument_source: "Unknown" }
    }
    /// `unvalued` (optional, item id → true): Sachwerte without a valuation on the shown past day.
    function makeRows(s, assets, unvalued) {
        const accountRow = (prefix, a) => ({ id: prefix + a.id, name: a.name, accountName: a.bank_name, cents: a.balance_cents, scope: "cash",
                                             classification: rowClassification("cash"), quantity: null, identifier: "", kind: a.kind,
                                             balanceUnknown: !!a.balance_unknown })
        const rows = s.cash.map(a => accountRow("cash:", a))
            .concat(s.liabilities.filter(a => a.balance_cents > 0 || (a.balance_unknown && mayHoldCredit(a))).map(a => accountRow("credit:", a)))
        for (const [list, sc] of [[s.securities, "securities"], [s.tangibles, "tangibles"]]) {
            for (const account of list) {
                const items = assets[account.id] || []
                items.forEach((item, i) => rows.push({
                    id: "asset:" + account.id + ":" + i, name: item.holding.name, accountName: account.name, cents: item.holding.value_cents,
                    scope: sc, classification: item.classification, quantity: item.holding.quantity,
                    identifier: item.holding.isin || item.holding.wkn,
                    valueUnknown: !!unvalued && DepotMetrics.has(item.asset_item_id) && !!unvalued[item.asset_item_id],
                    balanceUnknown: !!account.balance_unknown && item.holding.value_cents === 0 && item.holding.current_price_cents === 0 }))
                // without the depot's total there is no difference to its positions, only an open rest
                const remainder = account.balance_unknown ? 0 : account.balance_cents - items.reduce((t, x) => t + x.holding.value_cents, 0)
                if (remainder !== 0 || account.balance_unknown)
                    rows.push({ id: "rest:" + account.id, name: qsTr("Ohne Positionsdaten / Bewertungsdifferenz"), accountName: account.name,
                                cents: remainder, scope: sc, classification: rowClassification("unclassified", "Unknown"), quantity: null, identifier: "",
                                balanceUnknown: !!account.balance_unknown })
            }
        }
        return rows
    }
    /// Under an instrument heading the class is the missing half, and the other way round.
    function rowSubtitle(row) {
        const c = row.classification
        // under a liquidity grade the kind or class says why the row is there
        const last = grouping === "liquidity"
            ? (row.kind ? kindLabel(row.kind) : c.asset_class === "unclassified" ? AssetClassification.instrumentTitleOf(c) : AssetClassification.classTitle(c.asset_class))
            : grouping === "instrument"
            ? (c.asset_class === "unclassified" ? null : AssetClassification.classTitle(c.asset_class))
            : AssetClassification.instrumentTitleOf(c)
        const q = row.quantity
        // one piece of a Sachwert is the normal case, not information
        const units = q !== null && isFinite(q) && q > 0 && !(AssetClassification.isTangible(c) && q === 1) ? qsTr("%1 Stück").arg(NumberText.format(q)) : null
        return [units, row.identifier || null, row.accountName, last].filter(x => x).join(" · ")
    }
    /// WealthGroup: key, title, order (stable colours and card order), unclassified.
    function groupOf(row) {
        if (grouping === "liquidity") {
            const g = liquidityOf(row)
            return { key: "liquidity:" + g, title: liquidityTitles[g], order: g, unclassified: false }
        }
        if (grouping === "instrument") {
            const k = row.classification.instrument
            return { key: k, title: AssetClassification.instrumentTitle(k), order: AssetClassification.instrumentIndex(k), unclassified: k === "unclassified" }
        }
        const k = row.classification.asset_class
        return { key: k, title: AssetClassification.classTitle(k), order: AssetClassification.classIndex(k), unclassified: k === "unclassified" }
    }
    /// The rows of each group of the active grouping, in the fixed order of its dimension.
    function groups(rows) {
        const by = {}
        for (const r of rows) {
            const g = groupOf(r)
            if (!by[g.key]) by[g.key] = { group: g, rows: [] }
            by[g.key].rows.push(r)
        }
        return Object.values(by).sort((x, y) => x.group.order - y.group.order)
    }
    /// A filter whose class no longer exists (last position reassigned) shows everything.
    readonly property string activeFilter: classRows.some(r => groupOf(r).key === classFilter) ? classFilter : "all"

    /// EUR accounts eligible for historical charts of `wantBucket` (#2781): active accounts and
    /// archived accounts whose own switch and group hierarchy keep them in totals (`in_history`).
    /// `foreign`: the accounts in another currency instead (only the line under the Gesamtverlauf uses them, #569).
    function historyAccounts(accounts, wantBucket, foreign) {
        return accounts.filter(a => a.in_history && (a.currency === "EUR") !== !!foreign && bucket(a) === wantBucket)
    }
    readonly property var ownerHistoryCash: { void AppModel.tangibleAccountIDs; return historyAccounts(accountsOf(activeOwner), "cash") }
    readonly property var ownerHistorySecurities: { void AppModel.tangibleAccountIDs; return historyAccounts(accountsOf(activeOwner), "securities") }
    readonly property var ownerHistoryTangibles: { void AppModel.tangibleAccountIDs; return historyAccounts(accountsOf(activeOwner), "tangibles") }
    readonly property var ownerHistoryLiabilities: { void AppModel.tangibleAccountIDs; return historyAccounts(accountsOf(activeOwner), "liabilities") }
    /// The items of the Sachwerte accounts, without the direct property when it is hidden (like `selection`).
    function itemIDsOf(accounts) {
        const hidden = {}
        if (prefs.hideDirectProperty)
            for (const id in classified)
                for (const a of classified[id])
                    if (AssetClassification.isDirectProperty(a) && DepotMetrics.has(a.asset_item_id)) hidden[a.asset_item_id] = true
        return [].concat(...accounts.map(a => AppModel.assetItems(a.id))).map(i => i.id).filter(id => !hidden[id])
    }
    readonly property var historyItemIDs: itemIDsOf(ownerHistoryTangibles)
    /// The accounts in another currency, per list of `wealth_history_other_currencies`: cash, depots, liabilities (no Sachwerte in another currency).
    readonly property var otherCurrencyAccounts: { void AppModel.tangibleAccountIDs
        const own = accountsOf(activeOwner)
        return ["cash", "securities", "liabilities"].map(b => historyAccounts(own, b, true)) }
    /// True when the line „Zusätzlich“ stands for every counted account in another currency (else the note stays).
    /// Its currency must have a value on the shown day with every depot valued: a cash amount does not stand for a depot without values.
    readonly property bool otherCoversAll: {
        const asked = {}
        for (const list of otherCurrencyAccounts) for (const a of list) asked[a.id] = true
        const day = selectedDate
        const covered = currency => {
            const h = otherHistory.find(x => x.currency === currency)
            const p = h ? h.points.filter(x => day === "" || x.date <= day).pop() : null
            return !!p && (prefs.includeLiabilities ? p.net_cents : p.gross_cents) !== 0 && p.covered_depots >= p.total_depots
        }
        return !accountsOf(activeOwner).some(a => a.archived_unix === null && a.in_total && a.currency !== "EUR" && (!asked[a.id] || !covered(a.currency)))
    }
    readonly property bool showsGesamtverlauf: !classMode && scope === "all" && cashHistoryAccounts.length + ownerHistorySecurities.length + historyItemIDs.length + ownerHistoryLiabilities.length > 0
    /// „1.200,00 $ · 300,00 CHF“: each currency's value on the Stichtag (else the last day), as the core sums it.
    readonly property string otherCurrenciesText: {
        const day = selectedDate
        const parts = []
        for (const h of otherHistory) {
            const p = h.points.filter(x => day === "" || x.date <= day).pop()
            if (p) parts.push(Fmt.money(prefs.includeLiabilities ? p.net_cents : p.gross_cents, h.currency))
        }
        return parts.join(" · ")
    }
    readonly property var cashHistoryAccounts: (scope === "all" || scope === "cash") ? ownerHistoryCash : []
    readonly property var depotHistoryAccounts: scope === "securities"
        ? liveSummary.securities.concat(ownerHistorySecurities.filter(a => a.archived_unix !== null))
        : []

    // MARK: loading (.task(id:))
    readonly property string syncStamp: AppModel.connections.map(c => c.id + ":" + (c.last_sync_unix || 0)).join(",")
    /// Positions and transactions can change while the depot total stays the same; loaded for all
    /// owners (switching the owner filters what is already there).
    readonly property string positionsKey: allSummary.securities.concat(allSummary.tangibles).map(a => a.id + ":" + a.balance_cents + ":" + a.balance_date).join(",")
                                           + "|" + syncStamp + "|" + AssetClassification.version
    /// Late bookings, archive changes or exclusion switches reload the history.
    /// (With the opening balance and its date: the chart starts where a computed balance is known.)
    readonly property string historyKey: accountsFingerprint(cashHistoryAccounts)
                                         + "|" + cashHistoryAccounts.map(a => a.in_history).join(",")
                                         + "|" + historyDays + "|" + OfflineAccounts.changeRevision + "|" + AppModel.vaultGeneration + "|" + syncStamp
    /// Late bookings, new values or prices, a sync or another vault, the owner, the period and the shown
    /// property reload the Sachwerte history.
    readonly property string tangibleHistoryKey: scope + "|" + accountsFingerprint(ownerHistoryTangibles) + "|" + historyItemIDs.join(",")
                                                 + "|" + historyDays + "|" + AppModel.vaultGeneration + "|" + syncStamp + "|" + AppModel.assetsRevision
    onTangibleHistoryKeyChanged: Qt.callLater(loadTangibleHistory)
    /// The same for the Gesamtverlauf (the liabilities switch only changes what is drawn).
    readonly property string wealthHistoryKey: scope + "|" + accountsFingerprint(ownerHistoryCash.concat(ownerHistorySecurities, ownerHistoryTangibles, ownerHistoryLiabilities, ...otherCurrencyAccounts))
                                               + "|" + historyItemIDs.join(",") + "|" + historyDays + "|" + OfflineAccounts.changeRevision
                                               + "|" + AppModel.vaultGeneration + "|" + syncStamp + "|" + AppModel.assetsRevision + "|" + Crypto.revision
    onWealthHistoryKeyChanged: Qt.callLater(loadWealthHistory)
    onPositionsKeyChanged: Qt.callLater(loadPositions)
    onHistoryKeyChanged: Qt.callLater(loadHistory)
    /// depotHistoryKey: a new value, a sync, an import or another vault reloads the history; the
    /// period only cuts what is shown.
    readonly property string depotHistoryKey: depotHistoryAccounts.map(a => a.id + ":" + a.balance_cents + ":" + a.balance_date + ":" + (a.archived_unix || 0) + ":" + a.in_history).join(",")
                                              + "|" + AssetClassification.version + "|" + AppModel.vaultGeneration + "|" + syncStamp
                                              + "|" + Crypto.revision // backfilled crypto days (#2888) change no balance
    onDepotHistoryKeyChanged: Qt.callLater(loadDepotHistory)
    /// WealthSnapshotViewData.accountsFingerprint: balances, booking counts and valuation dates, and
    /// what the snapshot copies from the live account or what decides its scope (name, owner, kind,
    /// group, counted in the total, archived), so an edit in the account settings shows at once.
    function accountsFingerprint(accounts) {
        // (the opening balance and its date decide from which day on a computed balance is known)
        return accounts.map(a => [a.id, a.balance_cents, a.transaction_count, a.balance_date,
                                  DepotMetrics.has(a.opening_balance_cents) ? a.opening_balance_cents : "-", a.opening_balance_date || "",
                                  a.in_total, a.in_history, a.archived_unix || 0,
                                  a.kind, a.user_group_uuid || "", a.owner || "", a.name].join(":")).join(",")
    }
    /// Stichtag snapshot reload key (#2782): includes account balances/counts so local edits refresh immediately.
    /// A manual booking moved to another day or an older Sachwert valuation changes neither balance
    /// nor count: their own revisions.
    readonly property string snapshotTaskKey: selectedDate === "" ? "live"
                                              : selectedDate + "|" + accountsFingerprint(AppModel.allAccounts)
                                                + "|" + AppModel.vaultGeneration + "|" + AssetClassification.version + "|" + syncStamp + "|" + snapshotRetryToken
                                                + "|" + OfflineAccounts.changeRevision + "|" + AppModel.assetsRevision + "|" + Crypto.revision
    onSnapshotTaskKeyChanged: Qt.callLater(loadSnapshot)
    property int depotHistoryGeneration: 0
    /// The depots `depotHistory` belongs to: another selection never shows the previous one's line.
    property string depotHistoryIDs: ""
    function loadDepotHistory() {
        const ids = depotHistoryAccounts.map(a => a.id)
        const gen = ++depotHistoryGeneration
        if (ids.join(",") !== depotHistoryIDs) { depotHistory = []; depotHistoryIDs = ids.join(",") }
        if (!ids.length) return
        AppModel.coreAsync("depot_value_history_aggregate", { account_ids: ids, days: DepotValueHistory.lookbackDays }, pts => {
            if (gen === depotHistoryGeneration) depotHistory = pts
        }, () => { if (gen === depotHistoryGeneration) depotHistory = [] })
    }
    property int tangibleHistoryGeneration: 0
    /// The owner and items `tangibleHistory` / `wealthHistory` belong to: another selection drops them at once.
    property string tangibleHistoryIDs: ""
    property string wealthHistoryIDs: ""
    function loadTangibleHistory() {
        const gen = ++tangibleHistoryGeneration
        if (scope !== "tangibles") return
        const request = activeOwner + "|" + historyItemIDs.join(",")
        if (request !== tangibleHistoryIDs) { tangibleHistory = []; tangibleHistoryIDs = request }
        AppModel.coreAsync("asset_items_history", { item_ids: historyItemIDs, days: historyDays }, pts => {
            if (gen === tangibleHistoryGeneration) tangibleHistory = pts
        }, () => { if (gen === tangibleHistoryGeneration) tangibleHistory = [] })
    }
    property int wealthHistoryGeneration: 0
    function loadWealthHistory() {
        const gen = ++wealthHistoryGeneration
        if (scope !== "all") return
        const ids = list => list.map(a => a.id)
        const request = [activeOwner, ids(ownerHistoryCash), ids(ownerHistorySecurities), historyItemIDs, ids(ownerHistoryLiabilities),
                         ...otherCurrencyAccounts.map(ids)].join("|")
        if (request !== wealthHistoryIDs) { wealthHistory = []; otherHistory = []; wealthHistoryIDs = request }
        AppModel.coreAsync("wealth_history", { cash_ids: ids(ownerHistoryCash), depot_ids: ids(ownerHistorySecurities), item_ids: historyItemIDs,
                                               liability_ids: ids(ownerHistoryLiabilities), days: historyDays }, pts => {
            if (gen === wealthHistoryGeneration) wealthHistory = pts
        }, () => { if (gen === wealthHistoryGeneration) wealthHistory = [] })
        const other = otherCurrencyAccounts
        AppModel.coreAsync("wealth_history_other_currencies", { cash_ids: ids(other[0]), depot_ids: ids(other[1]), item_ids: [],
                                                                liability_ids: ids(other[2]), days: historyDays }, res => {
            if (gen === wealthHistoryGeneration) otherHistory = res
        }, () => { if (gen === wealthHistoryGeneration) otherHistory = [] })
    }
    function selectSnapshotDate(iso) {
        if (!iso) return
        const today = Fmt.iso(new Date())
        const next = (iso === selectedDate || iso >= today) ? "" : iso
        if (next === "") { snapshotData = null; snapshotError = "" }
        selectedDate = next
    }
    function selectSnapshotRange(startDay, endDay) {
        if (!endDay) return
        if (selectedDate !== "" && selectedDate >= startDay && selectedDate <= endDay) {
            resetSnapshot()
            return
        }
        selectSnapshotDate(endDay)
    }
    function resetSnapshot() {
        slowLoadingTimer.stop()
        selectedDate = ""
        snapshotData = null
        snapshotError = ""
        loadingSnapshot = false
        showSlowLoading = false
    }
    function buildSnapshotViewData(snap, liveAccounts) {
        const byId = Object.create(null)
        for (const a of snap.accounts || []) byId[a.account_id] = a
        const unitemizedSet = Object.create(null)
        for (const id of snap.unitemized_depot_ids || []) unitemizedSet[id] = true
        const partialSet = Object.create(null)
        for (const id of snap.partially_itemized_depot_ids || []) partialSet[id] = true
        const accounts = [], missingAccounts = [], unitemizedDepots = [], partiallyItemizedDepots = []
        const assets = {}, tangibleItems = {}
        // per account id: one depot's gap says nothing about another depot's holding
        const unknownQuantityKeys = Object.create(null), unknownPriceKeys = Object.create(null)
        const unvaluedTangibleItemIds = Object.create(null)
        const note = (map, id, key) => { (map[id] = map[id] || Object.create(null))[key] = true }
        for (const account of liveAccounts) {
            const s = byId[account.id]
            if (!s) continue
            // The core lists an archived account only on days it still counted (#3835): on the
            // Stichtag it is an account like any other for the totals, lists and notices.
            const live = account.archived_unix !== null && account.in_history
                       ? Object.assign({}, account, { archived_unix: null, in_total: true }) : account
            if (!s.has_data) { missingAccounts.push(live); continue }
            const copy = Object.assign({}, live, { balance_cents: s.balance_cents, balance_date: s.valuation_date, balance_unknown: false })
            accounts.push(copy)
            if (unitemizedSet[live.id]) unitemizedDepots.push(copy)
            else if (partialSet[live.id]) partiallyItemizedDepots.push(copy)
            const tItems = s.tangible_items || []
            if (tItems.length) tangibleItems[live.id] = tItems
            const tangibleById = Object.create(null)
            for (const it of tItems) tangibleById[it.id] = it
            const posList = s.positions || []
            if (posList.length) {
                assets[live.id] = posList.map(pos => {
                    if (DepotMetrics.has(pos.asset_item_id) && tangibleById[pos.asset_item_id]) {
                        // no price on or before the day: the item's value of 0 is unknown, not a figure
                        if (!DepotMetrics.has(pos.price_cents)) unvaluedTangibleItemIds[pos.asset_item_id] = true
                        return { holding: tangibleById[pos.asset_item_id].holding, classification: pos.classification, asset_item_id: pos.asset_item_id }
                    }
                    const h = {
                        isin: pos.isin || "", wkn: pos.wkn || "", name: pos.name || "",
                        quantity: DepotMetrics.has(pos.quantity) ? pos.quantity : 0,
                        current_price_cents: DepotMetrics.has(pos.price_cents) ? pos.price_cents : 0,
                        purchase_price_cents: 0, value_cents: pos.value_cents,
                        prev_day_price_cents: null, prev_day_value_cents: null,
                        profit_loss_purchase_cents: null, profit_loss_purchase_rel: null,
                        profit_loss_prev_day_cents: null, profit_loss_prev_day_rel: null,
                        custody_type: "", currency: "", native_price_cents: null,
                        native_purchase_price_cents: null, native_value_cents: null
                    }
                    const k = DepotMetrics.compositionKey(h)
                    if (!DepotMetrics.has(pos.quantity)) note(unknownQuantityKeys, live.id, k)
                    if (!DepotMetrics.has(pos.price_cents)) note(unknownPriceKeys, live.id, k)
                    return { holding: h, classification: pos.classification, asset_item_id: null }
                })
            }
        }
        return { date: snap.date, accounts: accounts, missingAccounts: missingAccounts, unitemizedDepots: unitemizedDepots,
                 partiallyItemizedDepots: partiallyItemizedDepots, classified: assets, tangibleItems: tangibleItems,
                 unknownQuantityKeys: unknownQuantityKeys, unknownPriceKeys: unknownPriceKeys,
                 unvaluedTangibleItemIds: unvaluedTangibleItemIds }
    }
    function loadSnapshot() {
        const target = selectedDate
        const gen = ++snapshotGeneration
        slowLoadingTimer.stop()
        if (target === "") {
            snapshotData = null; loadingSnapshot = false; showSlowLoading = false; snapshotError = ""
            return
        }
        loadingSnapshot = true; showSlowLoading = false
        slowLoadingTimer.restart()
        AppModel.coreAsync("wealth_snapshot_on", { date: target, account_ids: [] }, snap => {
            if (gen !== snapshotGeneration || selectedDate !== target) return
            slowLoadingTimer.stop()
            snapshotData = buildSnapshotViewData(snap, AppModel.allAccounts)
            snapshotError = ""
            loadingSnapshot = false
            showSlowLoading = false
        }, err => {
            if (gen !== snapshotGeneration || selectedDate !== target) return
            slowLoadingTimer.stop()
            snapshotData = null
            loadingSnapshot = false
            showSlowLoading = false
            snapshotError = String(err || qsTr("Historischer Stand konnte nicht geladen werden."))
        })
    }
    /// `owner`: an owner chip's own accounts; else those of the selected owner.
    function filterMissingAccounts(snap, targetScope, targetBucket, owner) {
        if (!snap) return []
        return snap.missingAccounts.filter(a => a.archived_unix === null && a.in_total && a.currency === "EUR"
                                                && ownerKeeps(owner || activeOwner, a)
                                                && (targetScope === "all" || bucket(a) === targetScope)
                                                && (!targetBucket || bucket(a) === targetBucket))
    }
    function missingAccountsIn(targetBucket) {
        return filterMissingAccounts(activeSnapshot, "all", targetBucket)
    }
    readonly property var visibleMissingAccounts: filterMissingAccounts(activeSnapshot, scope, "")
    readonly property var visibleUnitemizedDepots: {
        if (!activeSnapshot || (scope !== "all" && scope !== "securities")) return []
        return activeSnapshot.unitemizedDepots.filter(a => a.archived_unix === null && a.in_total && a.currency === "EUR"
                                                          && ownerKeeps(activeOwner, a) && !AppModel.isTangible(a.id))
    }
    readonly property var visiblePartiallyItemizedDepots: {
        if (!activeSnapshot || (scope !== "all" && scope !== "securities")) return []
        return activeSnapshot.partiallyItemizedDepots.filter(a => a.archived_unix === null && a.in_total && a.currency === "EUR"
                                                                 && ownerKeeps(activeOwner, a) && !AppModel.isTangible(a.id))
    }
    /// Sachwerte accounts whose sum leaves out an item without a valuation on the Stichtag.
    readonly property var visiblePartiallyValuedTangibles: {
        if (!activeSnapshot || (scope !== "all" && scope !== "tangibles")) return []
        return activeSnapshot.partiallyItemizedDepots.filter(a => a.archived_unix === null && a.in_total && a.currency === "EUR"
                                                                 && ownerKeeps(activeOwner, a) && AppModel.isTangible(a.id))
    }
    Component.onCompleted: {
        loadPositions(); loadHistory(); loadDepotHistory(); loadTangibleHistory(); loadWealthHistory()
        // (developer) `--demo-filter wealth:<slice id>`: a selected donut slice for screenshots
        const f = AppModel.launchValue("--demo-filter")
        if (f.startsWith("wealth:")) demoFilter = f.slice(7)
    }
    /// The launch value comes lower-cased: picked once the slice it names exists (positions load late).
    property string demoFilter: ""
    onCompositionChanged: {
        if (demoFilter === "") return
        const hit = composition.slices.find(p => p.id.toLowerCase() === demoFilter)
        if (hit) { demoFilter = ""; Qt.callLater(() => wv.classFilter = hit.id) }
    }
    property int historyGeneration: 0
    property int positionsGeneration: 0
    property bool demoQueueShown: false

    function loadHistory() {
        const ids = cashHistoryAccounts.map(a => a.id)
        const gen = ++historyGeneration
        if (!ids.length) { history = []; return }
        AppModel.coreAsync("balance_history_aggregate", { account_ids: ids, days: historyDays }, pts => {
            if (gen === historyGeneration) history = pts
        }, () => {})
    }
    function loadPositions() {
        // with the depots in another currency: in no total, but the distributions page needs their activities and positions
        const depots = allSummary.securities.map(a => a.id).concat(foreignDepotIds)
        const all = depots.concat(allSummary.tangibles.map(a => a.id))
        const gen = ++positionsGeneration
        const y = new Date(); y.setDate(y.getDate() - 1)
        const yesterday = Fmt.iso(y)
        const priced = [].concat(...allSummary.tangibles.map(a => AppModel.assetItems(a.id)))
            .filter(i => !i.sold && i.setup.price_source !== "manual").map(i => i.id)
        Promise.all([
            Promise.all(all.map(id => AppModel.corePromise("classified_assets", { account_id: id }))),
            Promise.all(depots.map(id => AppModel.corePromise("list_security_transactions", { account_id: id }))),
            // a missing price leaves the day change unknown, it does not fail the load
            Promise.all(priced.map(id => AppModel.corePromise("asset_unit_value_on", { item_id: id, date: yesterday }).then(v => v, () => null)))
        ]).then(r => {
            if (gen !== positionsGeneration) return
            const map = {}
            all.forEach((id, i) => map[id] = r[0][i])
            classified = map
            const units = {}
            priced.forEach((id, i) => { if (r[2][i] !== null && r[2][i] !== undefined) units[id] = r[2][i] })
            tangiblePreviousUnit = units
            securityTransactions = [].concat(...r[1])
            // (developer) `--demo-sheet classification`: the assign queue of the open positions
            if (AppModel.demoSheet === "classification" && !demoQueueShown) {
                demoQueueShown = true
                AssetClassification.editAll([].concat(...Object.values(map))
                    .filter(a => a.classification.asset_class === "unclassified")
                    .map(a => ({ name: a.holding.name, classification: a.classification })))
            }
        }, () => {})
    }

    // MARK: WealthPosition.aggregate
    function addOpt(a, b) { return a === null ? b : b === null ? a : a + b }
    /// `lacksQuantity(index, holding)` (optional): the holding of the depot at this index was
    /// observed without a quantity (a past day); the sum of the others is no quantity of the position.
    function aggregate(perDepot, lacksQuantity) {
        // keyed by name when there is no ISIN/WKN: no prototype ("constructor" is a name too)
        const byKey = Object.create(null)
        perDepot.forEach((depot, index) => { for (const h of depot) {
            const key = h.isin ? h.isin : (h.wkn ? h.wkn : h.name)
            const known = !(lacksQuantity && lacksQuantity(index, h))
            // the same rules as the depot view: previous-day value, bank P&L or cost-price calculation
            const d = DepotMetrics.dayChange(h)
            const day = d ? d.cents : null
            const g = DepotMetrics.gainOf(h, DepotMetrics.priceBasis(h, false))
            const gain = g ? g.cents : null
            const p = byKey[key]
            if (p) {
                p.quantity += h.quantity; p.valueCents += h.value_cents
                p.dayChangeCents = addOpt(p.dayChangeCents, day); p.gainCents = addOpt(p.gainCents, gain)
                p.lines += 1; p.dayLines += day === null ? 0 : 1; p.gainLines += gain === null ? 0 : 1
                p.quantityKnown = p.quantityKnown && known
            } else {
                byKey[key] = { id: key, name: h.name || key, quantity: h.quantity, valueCents: h.value_cents,
                               dayChangeCents: day, gainCents: gain, lines: 1, dayLines: day === null ? 0 : 1, gainLines: gain === null ? 0 : 1,
                               quantityKnown: known }
            }
        } })
        return Object.values(byKey).sort((a, b) => a.valueCents !== b.valueCents ? b.valueCents - a.valueCents : a.name.localeCompare(b.name))
    }
    // MARK: WealthIncome.make
    /// WealthClassRow.knownCents: the sum of the rows, null when there are rows and none of them has
    /// a known value (a group of unvalued Sachwerte has no total, a genuine 0 stays a figure).
    /// `allMissing`: every account behind the rows is missing on the shown past day, so there are
    /// no rows and no total either.
    function knownCents(rows, allMissing) {
        if (allMissing) return null
        return rows.length === 0 || rows.some(r => !r.valueUnknown) ? rows.reduce((t, r) => t + r.cents, 0) : null
    }
    function totalText(cents) { return cents === null ? qsTr("Keine Daten") : Fmt.money(cents) }
    /// The total of class rows: "—" while a balance behind them has not been reported yet.
    function rowsText(rows, allMissing) { return rows.some(r => r.balanceUnknown) ? "—" : totalText(knownCents(rows, allMissing)) }
    /// WealthSnapshotViewData.lacksAllData: the Stichtag knows no value of `s` (a tab of one owner)
    /// but misses some (`missing`): its total is unknown, not 0. `assets`: the shown positions per
    /// account (direct property may be hidden), `unvalued`: item id → true. A Sachwerte account
    /// whose shown items all lack a valuation (its valued house is hidden, the art has no value
    /// that day) contributes no known value either. So does a liability left out of the total
    /// (`includingLiabilities` false: its debt is not deducted and it holds no credit).
    function lacksAll(s, missing, assets, unvalued, includingLiabilities = true) {
        const unvaluedOnly = s.tangibles.filter(a => {
            const items = (assets && assets[a.id]) || []
            return items.length > 0 && items.every(x => DepotMetrics.has(x.asset_item_id) && !!unvalued && unvalued[x.asset_item_id] === true)
        }).length
        const excluded = s.liabilities.filter(a => !includingLiabilities && a.balance_cents < 0).length
        const known = s.cash.length + s.securities.length + s.tangibles.length + s.liabilities.length - unvaluedOnly - excluded
        return known === 0 && (unvaluedOnly > 0 || missing.length > 0)
    }
    readonly property var unvaluedItems: activeSnapshot ? activeSnapshot.unvaluedTangibleItemIds : null
    readonly property bool lacksAllData: lacksAll(summary, visibleMissingAccounts, selection.assets, unvaluedItems, prefs.includeLiabilities)
    function makeIncome(txs, since, to) {
        const t = DepotMetrics.activityTotals(txs, "EUR", since, to || null)
        return { dividends: t.distributionsCents, fees: t.feesCents, taxes: t.taxesCents }
    }

    // MARK: Sachwerte rows
    /// One row per tangible item (not sold), with a subline that is never the item's own name;
    /// hidden direct property stays out.
    readonly property var tangibleRows: {
        const hidden = {}
        if (prefs.hideDirectProperty)
            for (const id in effectiveClassified)
                for (const a of effectiveClassified[id])
                    if (AssetClassification.isDirectProperty(a) && a.asset_item_id !== null && a.asset_item_id !== undefined) hidden[a.asset_item_id] = true
        const out = []
        for (const a of summary.tangibles)
            for (const item of effectiveAssetItems(a.id))
                if (!item.sold && !hidden[item.id]) out.push({ id: "i" + item.id, item: item, name: item.setup.name, subtitle: tangibleSubtitle(item), valueCents: item.holding.value_cents })
        return out.sort((a, b) => b.valueCents - a.valueCents)
    }
    /// WealthView.tangibleSubtitle: pieces (when not exactly one), „Edelmetall“, the note.
    function tangibleSubtitle(item) {
        const parts = []
        const q = item.holding.quantity
        if (q !== 1) parts.push(qsTr("%1 Stück").arg(qty(q)))
        if (item.setup.price_source !== "manual") parts.push(qsTr("Edelmetall"))
        if (item.setup.note) parts.push(item.setup.note)
        return parts.join(" · ")
    }

    // MARK: formatting
    function qty(q) { return Number(q).toLocaleString(Qt.locale(), "f", 4).replace(/[.,]?0+$/, "") }
    /// .percent.precision(.fractionLength(1))
    function percent(x) {
        const n = Number(x * 100).toLocaleString(Qt.locale(), "f", 1)
        return Fmt.english ? n + "%" : n + " %"
    }
    function tone(c) { return c > 0 ? Theme.inflow : c < 0 ? Theme.negative : Theme.secondary }

    // MARK: WealthPalette
    /// Distinct, colour-blind friendly hues for donut slices (index wraps).
    readonly property var hues: [Theme.c("#2F6FDB", "#6EA0F5"), Theme.c("#1F7A5C", "#5EC79F"), Theme.c("#D98A00", "#F5B94A"),
                                 Theme.c("#8E4FC4", "#B98AE6"), Theme.c("#D1495B", "#F27F8E"), Theme.c("#0E8FA8", "#5CC6DB"),
                                 Theme.c("#7C9A2D", "#A9C95C"), Theme.c("#B0568F", "#DB8FC0")]
    function hue(i) { return hues[i % hues.length] }
    /// The folded remainder („Sonstige“): neutral, so it never looks like one of the named slices.
    readonly property color restColor: Theme.c("#B4BEC8", "#6B7785")
    /// Largest seven, the rest folded into „Sonstige“.
    function topSlices(rows) {
        const sorted = rows.filter(r => r.cents > 0).sort((a, b) => b.cents - a.cents)
        const out = sorted.slice(0, 7).map((r, i) => ({ id: r.id, label: r.label, cents: r.cents, color: hue(i) }))
        const rest = sorted.slice(7).reduce((t, r) => t + r.cents, 0)
        if (rest > 0) out.push({ id: "rest", label: qsTr("Sonstige"), cents: rest, color: restColor })
        return out
    }
    /// The donut: a class or instrument in the grouped view, else a bucket, an account or a position per slice.
    readonly property var composition: {
        const s = summary
        if (classMode)
            return { title: qsTr("Zusammensetzung"), slices: groups(classRows).map(g => ({
                id: g.group.key, label: g.group.title, cents: g.rows.reduce((t, r) => t + r.cents, 0),
                color: g.group.unclassified ? Theme.secondary : hue(g.group.order) })) }
        switch (scope) {
        case "cash":
            return { title: qsTr("Cash nach Konto"), slices: topSlices(s.cash.map(a => ({ id: String(a.id), label: a.name, cents: a.balance_cents }))) }
        case "securities": {
            // depots that only report a total (no positions): visible remainder
            const rest = s.securitiesCents - positions.reduce((t, p) => t + p.valueCents, 0)
            const parts = topSlices(positions.map(p => ({ id: p.id, label: p.name, cents: p.valueCents })))
            if (rest > 0) parts.push({ id: "uncovered", label: qsTr("Ohne Positionsdaten"), cents: rest, color: Theme.neutralTile })
            return { title: qsTr("Wertpapiere nach Position"), slices: parts }
        }
        case "tangibles":
            return { title: qsTr("Sachwerte nach Position"), slices: topSlices(tangibleRows.map(r => ({ id: r.id, label: r.name, cents: r.valueCents }))) }
        default: {
            // one fixed colour per bucket, so the legend colours never collide
            const out = [
                { id: "cash", label: qsTr("Cash"), cents: s.cashCents, color: hue(1) },
                { id: "securities", label: qsTr("Wertpapiere"), cents: s.securitiesCents, color: hue(0) },
                { id: "tangibles", label: qsTr("Sachwerte"), cents: s.tangiblesCents, color: hue(2) },
                // a positive card balance is an asset too, so the donut adds up to the assets bar
                { id: "credit", label: qsTr("Kartenguthaben"), cents: s.creditCents, color: hue(3) }
            ]
            return { title: qsTr("Zusammensetzung"), slices: out.filter(x => x.cents > 0) }
        }
        }
    }
    /// The Gesamtverlauf's series, with the colours of the composition: each one with a value in the period (the
    /// liabilities only while they are deducted), also when its class is 0 today; `sliceFilter` filters the lists by it then.
    readonly property var historyAvailable: [
        { id: "cash", label: qsTr("Cash"), key: "cash_cents", color: hue(1) },
        { id: "securities", label: qsTr("Wertpapiere"), key: "securities_cents", color: hue(0) },
        { id: "tangibles", label: qsTr("Sachwerte"), key: "tangibles_cents", color: hue(2) },
        { id: "credit", label: qsTr("Kartenguthaben"), key: "card_credit_cents", color: hue(3) },
        { id: "liabilities", label: qsTr("Verbindlichkeiten"), key: "liabilities_cents", color: Theme.negative }
    ].filter(s => (s.id !== "liabilities" || prefs.includeLiabilities) && wealthHistory.some(p => p[s.key] !== 0))
    /// What the Gesamtverlauf draws (pure, `test-wealth-history.mjs`): „Nur Summe“ is the total line alone, with no
    /// series, legend or filter; „Aufgeteilt“ adds the stacked series. The line is the net worth (`net_cents`) with the
    /// liabilities, else the assets (`gross_cents`), named like the summary card.
    function historyPlan(split, liabilities, noProperty, available) {
        return { series: split ? available : [],
                 lineKey: liabilities ? "net_cents" : "gross_cents",
                 lineLabel: liabilities ? (noProperty ? qsTr("Nettovermögen ohne Immobilien") : qsTr("Nettovermögen"))
                                        : (noProperty ? qsTr("Vermögenswerte ohne Immobilien") : qsTr("Vermögenswerte")) }
    }
    readonly property var historyShown: historyPlan(prefs.historyStyle === "split", prefs.includeLiabilities,
                                                    prefs.hideDirectProperty && selection.directPropertyCount > 0, historyAvailable)
    readonly property var historySeries: historyShown.series
    /// A selected series that falls out (another period, no value left) no longer filters the lists.
    onHistorySeriesChanged: {
        if (scope === "all" && !classMode && wealthHistory.length > 0 && ["cash", "securities", "tangibles", "credit", "liabilities"].indexOf(classFilter) >= 0
                && !historySeries.some(s => s.id === classFilter)) classFilter = "all"
    }
    function toggleClassFilter(id) { classFilter = classFilter === id ? "all" : id }

    // MARK: SliceFilter – the selected donut slice of the account view, applied to the lists below it
    readonly property var sliceFilter: {
        const slices = classMode ? [] : composition.slices
        // the liabilities are no slice, but a series of the Gesamtverlauf with a list of its own; in „Aufgeteilt“
        // a series filters the lists also when its class has no slice today
        const own = scope === "all" && !classMode ? ["liabilities"].concat(prefs.historyStyle === "split" ? ["cash", "securities", "tangibles", "credit"] : []) : []
        if (!slices.some(p => p.id === classFilter) && own.indexOf(classFilter) < 0) return { id: null, named: [] }
        return { id: classFilter, named: slices.map(p => p.id).filter(i => i !== "rest") }
    }
    /// „Sonstige“ stands for everything not shown by name.
    function keeps(candidate) {
        const f = sliceFilter
        if (f.id === null) return true
        return f.id === "rest" ? f.named.indexOf(candidate) < 0 : f.id === candidate
    }
    /// "Alles": a slice is a whole section; in a tab it is one account or position.
    function section(id) { return scope !== "all" || keeps(id) }
    readonly property bool showCash: !classMode && (scope === "all" || scope === "cash") && section("cash")
    readonly property var cashAccounts: scope === "cash" ? summary.cash.filter(a => keeps(String(a.id))) : summary.cash
    readonly property bool showSecurities: !classMode && (scope === "all" || scope === "securities") && section("securities")
    readonly property var shownPositions: scope === "securities" ? positions.filter(p => keeps(p.id)) : positions
    readonly property var debtAccounts: classMode ? summary.debtAccounts : summary.liabilities

    // MARK: shared holdings parts (securities and Sachwerte tabs, #564)
    /// The securities and Sachwerte tabs use the same building blocks as the depot and Sachwerte views:
    /// the composition card, the figure tiles and the positions table.
    readonly property bool sharedHoldingsScope: scope === "securities" || scope === "tangibles"
    readonly property bool wide: content.width >= 740 * Theme.textScale
    /// Grouping and drawing are the card's; its grouping is the wealth grouping ("by position" is the account view).
    readonly property string compositionMode: grouping === "account" ? "position" : grouping
    /// The held assets of the shown tab: the selected owner's depots, direct property as chosen, no sold Sachwerte.
    readonly property var heldAssets: {
        if (scope === "securities") return [].concat(...selection.summary.securities.map(a => selection.assets[a.id] || []))
        if (scope === "tangibles") {
            const list = [].concat(...selection.summary.tangibles.map(a => selection.assets[a.id] || []))
            if (activeSnapshot) return list
            return list.filter(a => { const it = DepotMetrics.has(a.asset_item_id) ? AppModel.assetItem(a.asset_item_id) : null; return it ? !it.sold : true })
        }
        return []
    }
    /// The four figures of the tab, the same tiles as in the depot (securities) or for the Sachwerte.
    readonly property var figureTiles: {
        if (isHistorical) return []
        if (scope === "securities") {
            const ids = selection.summary.securities.map(a => a.id)
            const r = DepotState.depotPeriodRange
            return DepotMetrics.securitiesTiles(heldAssets, securityTransactions.filter(t => ids.indexOf(t.account_id) >= 0), "EUR",
                                                DepotState.depotPeriodTitle, r[0], r[1], () => AppModel.wealthShowsDistributions = true)
        }
        if (scope === "tangibles") return DepotMetrics.tangibleTiles(tangibleRows.map(r => r.item), tangiblePreviousUnit, "EUR")
        return []
    }
    /// Positions of all shown depots in one table; the same security in several depots is one row.
    readonly property var securitiesPositions: {
        if (scope !== "securities") return []
        return DepotMetrics.positionsAcrossDepots(selection.summary.securities, selection.assets, activeSnapshot)
    }
    readonly property var tangibleItems: tangibleRows.map(r => r.item)
    readonly property var tangibleTablePositions: scope === "tangibles"
        ? DepotMetrics.tangiblePositions(tangibleItems, [].concat(...Object.values(effectiveClassified)),
                                         activeSnapshot ? activeSnapshot.unvaluedTangibleItemIds : null) : []
    /// The click filter of the composition card: by position it filters the table, by class or instrument
    /// the class cards below (`classFilter`).
    readonly property var holdingsSlices: DepotMetrics.compositionGroups(heldAssets, compositionMode)
    readonly property var holdingsFilter: {
        if (!classMode) return compositionFilter
        const hit = activeFilter === "all" ? null : holdingsSlices.find(sl => sl.id === activeFilter)
        return hit ? hit.memberKeys : null
    }
    function requestHoldingsFilter(keys) {
        if (!classMode) { compositionFilter = keys; return }
        const hit = keys ? holdingsSlices.find(sl => DepotMetrics.sameKeys(sl.memberKeys, keys)) : null
        classFilter = hit ? hit.id : "all"
    }
    /// A click opens the account with the item selected.
    function showTangible(item) {
        AppModel.sidebarSelection = "account:" + item.account_id
        // `selectAssetItem` toggles: an item that is still selected stays selected
        if (AppModel.selectedAssetItemID !== item.id) AppModel.selectAssetItem(item.id)
    }

    Flickable {
        id: flick
        anchors.fill: parent
        contentWidth: width
        contentHeight: content.implicitHeight + 40
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: AppScrollBar {}

        ColumnLayout {
            id: content
            x: 20; y: 20
            width: flick.width - 40
            spacing: 16

            RowLayout {
                Layout.fillWidth: true
                Text { text: qsTr("Vermögen"); font.pixelSize: Theme.title2; font.weight: Font.DemiBold; color: Theme.text }
                Item { Layout.fillWidth: true }
                // „Bestand“ or „Ausschüttungen“ in the securities tab, like the tabs of a depot
                Segmented {
                    visible: wv.scope === "securities"
                    options: [{ id: "holdings", title: qsTr("Bestand") }, { id: "distributions", title: qsTr("Ausschüttungen") }]
                    current: AppModel.wealthShowsDistributions ? "distributions" : "holdings"
                    Accessible.name: qsTr("Seite")
                    onActivated: id => AppModel.wealthShowsDistributions = id === "distributions"
                }
            }
            OwnerChips { visible: wv.ownerOptions.length > 0 && wv.showMainContent; Layout.fillWidth: true }
            SnapshotBanner { visible: wv.activeSnapshot !== null; Layout.fillWidth: true }
            SnapshotPendingBanner { visible: wv.pendingSnapshotDate !== ""; Layout.fillWidth: true }

            Card {
                visible: wv.showSnapshotFailed
                Layout.fillWidth: true
                padding: 20
                ColumnLayout {
                    width: parent.width; spacing: 10
                    RowLayout {
                        Layout.fillWidth: true; spacing: 6
                        SFIcon { symbol: "exclamationmark.triangle.fill"; size: 14; color: Theme.warning }
                        Text {
                            Layout.fillWidth: true; wrapMode: Text.Wrap
                            text: qsTr("Historischer Stand konnte nicht geladen werden.")
                            font.pixelSize: Theme.callout + 1; font.weight: Font.DemiBold; color: Theme.warning
                        }
                    }
                    Text {
                        visible: wv.snapshotError !== ""
                        Layout.fillWidth: true; wrapMode: Text.Wrap
                        text: wv.snapshotError
                        font.pixelSize: Theme.caption; color: Theme.secondary
                    }
                    RowLayout {
                        spacing: 10
                        IconButton { text: qsTr("Erneut versuchen"); font.pixelSize: Theme.caption; onClicked: wv.snapshotRetryToken++ }
                        IconButton { text: qsTr("Zurück zu heute"); textColor: Theme.accent; font.pixelSize: Theme.caption; onClicked: wv.resetSnapshot() }
                    }
                }
            }

            // Keep SummaryCard (when securities chart is present) and CashHistoryCard mounted as single
            // instances so clicking a point updates figures smoothly in place without unmounting charts.
            // MARK: Vermögen › Wertpapiere › Ausschüttungen: the depots of the selected owner
            DistributionsView {
                visible: wv.showsDistributions && wv.showMainContent
                active: visible
                Layout.fillWidth: true
                depots: wv.distributionDepots.map(a => ({ id: a.id, name: a.name, currency: a.currency || "EUR" }))
                transactions: wv.distributionTransactions
                unreadIds: wv.archivedSnapshotDepotIds.filter(id => !wv.archivedTransactions[id])
                assets: wv.distributionAssets
                until: wv.distributionsUntil
                wide: wv.wide
            }

            SummaryCard {
                visible: !wv.showsDistributions && (wv.showMainContent || (wv.scope === "securities" && wv.depotHistoryAccounts.length > 0))
                opacity: wv.showMainContent && wv.showSlowLoading && wv.snapshotStale ? 0.75 : 1.0
                Behavior on opacity { NumberAnimation { duration: 150 } }
                Layout.fillWidth: true
            }

            ColumnLayout {
                visible: wv.showMainContent && !wv.showsDistributions
                opacity: wv.showSlowLoading && wv.snapshotStale ? 0.75 : 1.0
                Behavior on opacity { NumberAnimation { duration: 150 } }
                Layout.fillWidth: true
                spacing: 16

                CompositionCard { visible: !wv.sharedHoldingsScope; Layout.fillWidth: true }
                AssetCompositionCard {
                    visible: wv.sharedHoldingsScope
                    Layout.fillWidth: true
                    assets: wv.heldAssets
                    currency: "EUR"
                    modes: wv.scope === "securities" ? ["position", "assetClass", "instrument"] : ["position", "assetClass"]
                    mode: wv.compositionMode
                    filter: wv.holdingsFilter
                    expandedKey: wv.scope === "securities" ? "wealthSecuritiesCompositionExpanded" : "wealthTangiblesCompositionExpanded"
                    displayKey: wv.scope === "securities" ? "wealthSecuritiesCompositionDisplay" : "wealthTangiblesCompositionDisplay"
                    onModeRequested: m => prefs.grouping = m === "position" ? "account" : m
                    onFilterRequested: keys => wv.requestHoldingsFilter(keys)
                }

                // the four figures of the securities and Sachwerte tabs: before the classes, the depot list or the table
                DepotMetricGrid {
                    visible: !wv.isHistorical && wv.sharedHoldingsScope && (wv.classMode || wv.scope === "tangibles" || wv.showSecurities)
                    Layout.fillWidth: true
                    wide: wv.wide
                    tiles: wv.figureTiles
                }

                // MARK: grouped by class or instrument
                RowLayout {
                    visible: wv.classMode
                    Layout.fillWidth: true
                    Text { text: wv.grouping === "instrument" ? qsTr("Instrumente · Vermögenswerte (brutto)")
                               : wv.grouping === "liquidity" ? qsTr("Liquiditätsgrade · Vermögenswerte (brutto)") : qsTr("Anlageklassen · Vermögenswerte (brutto)")
                           font.pixelSize: Theme.subheadline + 1; font.weight: Font.DemiBold; color: Theme.text; Layout.fillWidth: true; elide: Text.ElideRight }
                    Text { readonly property var cents: wv.knownCents(wv.classRows, wv.lacksAllData)
                           text: wv.rowsText(wv.classRows, wv.lacksAllData); font.pixelSize: Theme.body; font.features: { "tnum": 1 }
                           color: cents === null ? Theme.secondary : Theme.text; Sensitive { amounts: true } }
                }
                ClassCards { visible: wv.classMode; Layout.fillWidth: true }
                // after the classes, where cash and property are listed too
                IncomeCard { visible: wv.classMode && wv.scope === "all" && !wv.incomeEmpty; Layout.fillWidth: true }
            }

            // MARK: history — the cash history (the Gesamtverlauf on Alles) stays mounted during snapshot loading/error;
            // the securities tab's depot history sits in SummaryCard
            CashHistoryCard {
                visible: !wv.classMode && wv.scope === "cash" && (!wv.showMainContent || wv.section("cash")) && wv.cashHistoryAccounts.length > 0
                Layout.fillWidth: true
            }
            CashHistoryCard {
                visible: wv.showsGesamtverlauf
                Layout.fillWidth: true
                gesamt: true
                title: qsTr("Gesamtverlauf")
                note: prefs.historyStyle === "split" ? qsTr("Aus Buchungen, Depotwerten und Bewertungen; Verbindlichkeiten unter der Nulllinie. Ein Klick auf die Legende zeigt nur diese Reihe.")
                                                     : qsTr("Aus Buchungen, Depotwerten und Bewertungen.")
            }
            // Vermögen › Sachwerte: the items' own history from the core
            CashHistoryCard {
                visible: wv.scope === "tangibles" && wv.historyItemIDs.length > 0
                Layout.fillWidth: true
                title: qsTr("Sachwerte-Verlauf")
                note: qsTr("Aus den Käufen, Mengen und Bewertungen der Sachwerte.")
                values: wv.tangibleHistory
                masksChart: true
            }

            ColumnLayout {
                visible: wv.showMainContent && !wv.showsDistributions
                opacity: wv.showSlowLoading && wv.snapshotStale ? 0.75 : 1.0
                Behavior on opacity { NumberAnimation { duration: 150 } }
                Layout.fillWidth: true
                spacing: 16

                ListCard { shown: wv.showCash; Layout.fillWidth: true
                           title: qsTr("Cash"); total: wv.cashAccounts.reduce((t, a) => t + a.balance_cents, 0); accounts: wv.cashAccounts; tint: Theme.inflow }
                ListCard { shown: wv.showSecurities; Layout.fillWidth: true
                           title: qsTr("Wertpapiere"); total: wv.summary.securitiesCents; accounts: wv.summary.securities; missingAccounts: wv.missingAccountsIn("securities"); tint: Theme.invest }
                IncomeCard { visible: wv.showSecurities && wv.scope === "all" && !wv.incomeEmpty; Layout.fillWidth: true }
                PositionsCard { visible: wv.showSecurities && wv.scope === "all" && wv.shownPositions.length > 0; Layout.fillWidth: true }
                // Vermögen › Wertpapiere (#3096): the positions of all shown depots, with search, histories and sold positions
                WealthSecuritiesTable {
                    id: securitiesTable
                    visible: wv.showSecurities && wv.scope === "securities" && (positions.length > 0 || hasSold)
                    Layout.fillWidth: true
                    positions: wv.securitiesPositions
                    // only while shown: the histories are loaded per depot
                    depots: wv.scope === "securities" ? wv.selection.summary.securities : []
                    assets: wv.selection.assets
                    historical: wv.activeSnapshot !== null
                    compositionFilter: wv.compositionFilter
                    sort: wv.positionsSort
                    wide: wv.wide
                    onSortRequested: s => wv.positionsSort = s
                }
                ListCard { shown: !wv.classMode && wv.scope === "all" && wv.section("tangibles"); Layout.fillWidth: true
                           title: qsTr("Sachwerte"); total: wv.summary.tangiblesCents; accounts: wv.summary.tangibles; missingAccounts: wv.missingAccountsIn("tangibles"); tint: Theme.invest }
                // held Sachwerte in the same table; a click opens the account with the item selected, a double click the editor
                ColumnLayout {
                    visible: !wv.classMode && wv.scope === "tangibles" && wv.tangibleTablePositions.length > 0
                    Layout.fillWidth: true
                    spacing: 8
                    Text { text: qsTr("Positionen der Sachwerte"); font.pixelSize: Theme.subheadline + 2; font.weight: Font.DemiBold; color: Theme.text }
                    DepotPositionsTable {
                        Layout.fillWidth: true
                        positions: DepotMetrics.sortedPositions(DepotMetrics.filteredByKeys(wv.tangibleTablePositions, wv.compositionFilter), wv.positionsSort)
                        totalCount: wv.tangibleTablePositions.length
                        sort: wv.positionsSort
                        wide: wv.wide
                        currency: "EUR"
                        notesCalculatedGain: false
                        selectable: true
                        onSortRequested: s => wv.positionsSort = s
                        onCopyAll: AppModel.copyHoldings(wv.tangibleTablePositions.map(p => DepotMetrics.clipboardLine(p.holding, "EUR", p)).join("\n"))
                        onSelected: p => { const it = wv.tangibleItems.find(i => i.id === p.asset.asset_item_id); if (it) wv.showTangible(it) }
                        onOpened: p => { if (wv.isHistorical) return; const it = wv.tangibleItems.find(i => i.id === p.asset.asset_item_id); if (it) AppModel.openAssetEditor(it.account_id, it.id) }
                        rowActions: p => {
                            if (wv.isHistorical) return []
                            const it = wv.tangibleItems.find(i => i.id === p.asset.asset_item_id)
                            if (!it) return []
                            const out = [{ title: qsTr("Sachwert bearbeiten …"), action: () => AppModel.openAssetEditor(it.account_id, it.id) }]
                            // gold follows the price API; only manual items carry own values
                            if (it.setup.price_source === "manual") out.push({ title: qsTr("Bewertungen bearbeiten …"), action: () => AppModel.openAssetAction("values", it.id) })
                            out.push({ title: qsTr("Anzahl bearbeiten …"), action: () => AppModel.openAssetAction("quantities", it.id) })
                            out.push({ title: qsTr("Sachwert verkaufen …"), action: () => AppModel.openAssetAction("sell", it.id) })
                            return out
                        }
                    }
                }

                Text {
                    visible: wv.classMode && wv.scope === "all" && wv.debtAccounts.length > 0
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: prefs.includeLiabilities
                          ? (wv.grouping === "liquidity" ? qsTr("Die Liquiditätsgrade zeigen das Bruttovermögen. Abzüglich der Verbindlichkeiten ergibt sich das Nettovermögen oben.")
                                                         : qsTr("Die Anlageklassen zeigen das Bruttovermögen. Abzüglich der Verbindlichkeiten ergibt sich das Nettovermögen oben."))
                          : (wv.grouping === "liquidity" ? qsTr("Die Liquiditätsgrade zeigen das Bruttovermögen. Verbindlichkeiten sind oben derzeit nicht abgezogen.")
                                                         : qsTr("Die Anlageklassen zeigen das Bruttovermögen. Verbindlichkeiten sind oben derzeit nicht abgezogen."))
                    font.pixelSize: Theme.caption; color: Theme.secondary
                }
                // „Kartenguthaben“: the positive card balances are in this list too
                ListCard { shown: wv.section("liabilities") || (wv.scope === "all" && wv.sliceFilter.id === "credit"); Layout.fillWidth: true
                           title: qsTr("Verbindlichkeiten"); total: wv.debtAccounts.reduce((t, a) => t + a.balance_cents, 0); accounts: wv.debtAccounts; missingAccounts: wv.missingAccountsIn("liabilities"); tint: Theme.negative }
                Text {
                    visible: wv.scope === "all" && wv.summary.foreign > 0 && !(wv.showsGesamtverlauf && wv.otherCurrenciesText !== "" && wv.otherCoversAll)
                    text: qsTr("%1 Konten in Fremdwährung sind nicht enthalten.").arg(wv.summary.foreign)
                    font.pixelSize: Theme.caption; color: Theme.secondary
                }
            }
        }
    }

    // MARK: Stichtag banner (#2782)
    component SnapshotBanner: Rectangle {
        id: sb
        radius: 12
        color: Theme.withAlpha(Theme.accent, 0.08)
        border.color: Theme.withAlpha(Theme.accent, 0.35)
        implicitHeight: bannerCol.implicitHeight + 20
        ColumnLayout {
            id: bannerCol
            anchors.left: parent.left; anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
            anchors.leftMargin: 14; anchors.rightMargin: 14
            spacing: 8
            RowLayout {
                Layout.fillWidth: true
                spacing: 10
                SFIcon { symbol: "calendar.badge.clock"; size: 15; color: Theme.accent }
                Text {
                    text: wv.activeSnapshot ? qsTr("Stand am %1").arg(Fmt.medium(wv.activeSnapshot.date)) : ""
                    font.pixelSize: Theme.callout + 1; font.weight: Font.DemiBold; color: Theme.text
                }
                BusyIndicator { visible: wv.showSlowLoading && wv.loadingSnapshot; running: visible; implicitWidth: 16; implicitHeight: 16; padding: 0 }
                Item { Layout.fillWidth: true }
                Rectangle {
                    id: resetBtn
                    radius: 7
                    color: Theme.accent
                    implicitWidth: resetRow.implicitWidth + 18; implicitHeight: resetRow.implicitHeight + 8
                    activeFocusOnTab: true
                    Keys.onReturnPressed: wv.resetSnapshot()
                    Keys.onSpacePressed: wv.resetSnapshot()
                    Rectangle { visible: resetBtn.activeFocus; anchors.fill: parent; anchors.margins: -2
                                radius: 9; color: "transparent"; border.width: 2; border.color: Theme.text }
                    RowLayout {
                        id: resetRow
                        anchors.centerIn: parent
                        spacing: 5
                        SFIcon { symbol: "arrow.uturn.backward"; size: 11; color: "#ffffff" }
                        Text { text: qsTr("Zurück zu heute"); font.pixelSize: Theme.caption; font.weight: Font.DemiBold; color: "#ffffff" }
                    }
                    MouseArea {
                        id: resetArea
                        anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                        onClicked: wv.resetSnapshot()
                    }
                    ToolTip.visible: resetArea.containsMouse; ToolTip.delay: 600; ToolTip.text: qsTr("Zurück zum heutigen Stand (Esc)")
                    Accessible.role: Accessible.Button; Accessible.name: qsTr("Zurück zu heute")
                }
            }
            Text {
                visible: wv.showSlowLoading && wv.snapshotStale && wv.activeSnapshot !== null
                Layout.fillWidth: true; wrapMode: Text.Wrap
                text: wv.showSlowLoading && wv.snapshotStale && wv.activeSnapshot !== null ? qsTr("Zeigt noch Stand am %1 …").arg(Fmt.medium(wv.activeSnapshot.date)) : ""
                font.pixelSize: Theme.caption2; color: Theme.secondary
            }
            RowLayout {
                visible: wv.visibleMissingAccounts.length > 0
                Layout.fillWidth: true; spacing: 6
                SFIcon { symbol: "exclamationmark.triangle.fill"; size: 12; color: Theme.warning; Layout.alignment: Qt.AlignTop }
                ColumnLayout {
                    Layout.fillWidth: true; spacing: 2
                    Text {
                        Layout.fillWidth: true; wrapMode: Text.Wrap
                        text: wv.activeSnapshot
                              ? (wv.visibleMissingAccounts.length === 1
                                 ? qsTr("Für 1 Konto lagen am %1 keine historischen Daten vor (nicht in den Summen enthalten):").arg(Fmt.medium(wv.activeSnapshot.date))
                                 : qsTr("Für %1 Konten lagen am %2 keine historischen Daten vor (nicht in den Summen enthalten):").arg(wv.visibleMissingAccounts.length).arg(Fmt.medium(wv.activeSnapshot.date)))
                              : ""
                        font.pixelSize: Theme.caption; color: Theme.warning
                    }
                    Text {
                        Layout.fillWidth: true; wrapMode: Text.Wrap
                        text: wv.visibleMissingAccounts.map(a => a.name).join(", ")
                        font.pixelSize: Theme.caption2; color: Theme.secondary
                        Sensitive {}
                    }
                }
            }
            RowLayout {
                visible: wv.visibleUnitemizedDepots.length > 0
                Layout.fillWidth: true; spacing: 6
                SFIcon { symbol: "info.circle"; size: 12; color: Theme.secondary; Layout.alignment: Qt.AlignTop }
                ColumnLayout {
                    Layout.fillWidth: true; spacing: 2
                    Text {
                        Layout.fillWidth: true; wrapMode: Text.Wrap
                        text: wv.activeSnapshot
                              ? (wv.visibleUnitemizedDepots.length === 1
                                 ? qsTr("Für 1 Depot liegen am %1 nur Gesamtwerte ohne Einzelpositionen vor:").arg(Fmt.medium(wv.activeSnapshot.date))
                                 : qsTr("Für %1 Depots liegen am %2 nur Gesamtwerte ohne Einzelpositionen vor:").arg(wv.visibleUnitemizedDepots.length).arg(Fmt.medium(wv.activeSnapshot.date)))
                              : ""
                        font.pixelSize: Theme.caption; color: Theme.secondary
                    }
                    Text {
                        Layout.fillWidth: true; wrapMode: Text.Wrap
                        text: wv.visibleUnitemizedDepots.map(a => a.name).join(", ")
                        font.pixelSize: Theme.caption2; color: Theme.secondary
                        Sensitive {}
                    }
                }
            }
            RowLayout {
                visible: wv.visiblePartiallyItemizedDepots.length > 0
                Layout.fillWidth: true; spacing: 6
                SFIcon { symbol: "info.circle"; size: 12; color: Theme.secondary; Layout.alignment: Qt.AlignTop }
                ColumnLayout {
                    Layout.fillWidth: true; spacing: 2
                    Text {
                        Layout.fillWidth: true; wrapMode: Text.Wrap
                        text: wv.activeSnapshot
                              ? (wv.visiblePartiallyItemizedDepots.length === 1
                                 ? qsTr("Für 1 Depot sind die Positionsdaten am %1 unvollständig (Abweichung zum Gesamtwert):").arg(Fmt.medium(wv.activeSnapshot.date))
                                 : qsTr("Für %1 Depots sind die Positionsdaten am %2 unvollständig (Abweichung zum Gesamtwert):").arg(wv.visiblePartiallyItemizedDepots.length).arg(Fmt.medium(wv.activeSnapshot.date)))
                              : ""
                        font.pixelSize: Theme.caption; color: Theme.secondary
                    }
                    Text {
                        Layout.fillWidth: true; wrapMode: Text.Wrap
                        text: wv.visiblePartiallyItemizedDepots.map(a => a.name).join(", ")
                        font.pixelSize: Theme.caption2; color: Theme.secondary
                        Sensitive {}
                    }
                }
            }
            RowLayout {
                visible: wv.visiblePartiallyValuedTangibles.length > 0
                Layout.fillWidth: true; spacing: 6
                SFIcon { symbol: "info.circle"; size: 12; color: Theme.secondary; Layout.alignment: Qt.AlignTop }
                ColumnLayout {
                    Layout.fillWidth: true; spacing: 2
                    Text {
                        Layout.fillWidth: true; wrapMode: Text.Wrap
                        text: wv.activeSnapshot
                              ? (wv.visiblePartiallyValuedTangibles.length === 1
                                 ? qsTr("Für 1 Sachwerte-Konto fehlt am %1 die Bewertung einzelner Sachwerte (ohne Wert in den Summen):").arg(Fmt.medium(wv.activeSnapshot.date))
                                 : qsTr("Für %1 Sachwerte-Konten fehlt am %2 die Bewertung einzelner Sachwerte (ohne Wert in den Summen):").arg(wv.visiblePartiallyValuedTangibles.length).arg(Fmt.medium(wv.activeSnapshot.date)))
                              : ""
                        font.pixelSize: Theme.caption; color: Theme.secondary
                    }
                    Text {
                        Layout.fillWidth: true; wrapMode: Text.Wrap
                        text: wv.visiblePartiallyValuedTangibles.map(a => a.name).join(", ")
                        font.pixelSize: Theme.caption2; color: Theme.secondary
                        Sensitive {}
                    }
                }
            }
        }
    }

    /// A slow first load (> 180 ms): the banner names what is on its way, the cards still show today.
    component SnapshotPendingBanner: Rectangle {
        radius: 12
        color: Theme.withAlpha(Theme.accent, 0.08)
        border.color: Theme.withAlpha(Theme.accent, 0.35)
        implicitHeight: pendingCol.implicitHeight + 20
        ColumnLayout {
            id: pendingCol
            anchors.left: parent.left; anchors.right: parent.right; anchors.verticalCenter: parent.verticalCenter
            anchors.leftMargin: 14; anchors.rightMargin: 14
            spacing: 4
            RowLayout {
                Layout.fillWidth: true
                spacing: 10
                BusyIndicator { running: wv.pendingSnapshotDate !== ""; implicitWidth: 16; implicitHeight: 16; padding: 0 }
                Text {
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: wv.pendingSnapshotDate !== "" ? qsTr("Stand am %1 wird geladen …").arg(Fmt.medium(wv.pendingSnapshotDate)) : ""
                    font.pixelSize: Theme.callout + 1; font.weight: Font.DemiBold; color: Theme.text
                }
                IconButton { text: qsTr("Zurück zu heute"); textColor: Theme.accent; font.pixelSize: Theme.caption; onClicked: wv.resetSnapshot() }
            }
            Text {
                Layout.fillWidth: true; wrapMode: Text.Wrap
                text: qsTr("Die Ansicht zeigt bis dahin den heutigen Stand.")
                font.pixelSize: Theme.caption2; color: Theme.secondary
            }
        }
    }

    // MARK: owner filter
    /// One chip per owner with that owner's share of the shown total (the same figure as the
    /// summary card would show for this owner: it follows the tab and the property switch).
    component OwnerChips: Flickable {
        implicitHeight: chipRow.implicitHeight
        contentWidth: chipRow.implicitWidth
        flickableDirection: Flickable.HorizontalFlick
        boundsBehavior: Flickable.StopAtBounds
        clip: true
        Accessible.name: qsTr("Inhaber")
        RowLayout {
            id: chipRow
            spacing: 8
            Repeater {
                model: wv.ownerOptions
                Rectangle {
                    id: chip
                    required property string modelData
                    readonly property bool selected: wv.activeOwner === modelData
                    readonly property var owned: {
                        void AppModel.tangibleAccountIDs
                        return wv.select(wv.makeSummary(wv.effectiveAccountsOf(modelData)), wv.effectiveClassified, prefs.hideDirectProperty)
                    }
                    readonly property var shown: wv.scoped(owned.summary, wv.scope)
                    /// Nothing of this owner has a value on the Stichtag: no figure, not 0,00 €.
                    readonly property bool noData: wv.lacksAll(shown, wv.filterMissingAccounts(wv.activeSnapshot, wv.scope, "", modelData),
                                                               owned.assets, wv.unvaluedItems, prefs.includeLiabilities)
                    implicitWidth: chipCol.implicitWidth + 24
                    implicitHeight: chipCol.implicitHeight + 14
                    radius: 9
                    color: selected ? Theme.withAlpha(Theme.accent, 0.14) : Theme.neutralTile
                    border.color: selected ? Theme.accent : "transparent"
                    ColumnLayout {
                        id: chipCol
                        anchors.centerIn: parent
                        spacing: 1
                        Text {
                            text: chip.modelData === "all" ? qsTr("Alle") : chip.modelData === "unassigned" ? qsTr("Ohne Inhaber") : chip.modelData.slice(6)
                            font.pixelSize: Theme.callout + 1; font.weight: Font.DemiBold; color: Theme.text
                            Sensitive { when: chip.modelData.startsWith("owner:") }
                        }
                        Text { text: chip.noData ? qsTr("Keine Daten") : wv.netText(chip.shown); font.pixelSize: Theme.caption; font.features: { "tnum": 1 }; color: Theme.secondary; Sensitive { amounts: true } }
                    }
                    TapHandler { cursorShape: Qt.PointingHandCursor; onTapped: wv.ownerFilter = chip.modelData }
                    Accessible.role: Accessible.Button
                    Accessible.checked: selected
                }
            }
        }
    }

    // MARK: summary (net worth + assets / liabilities bars)
    component SummaryCard: Card {
        id: sc
        padding: 18
        readonly property var s: wv.summary
        readonly property real assets: Math.max(s.grossCents, 0)
        readonly property real debts: -Math.min(s.liabilitiesCents, 0)
        readonly property real maxCents: Math.max(assets, debts, 1)
        /// Direct property of the selected tab; the switch is offered where it can have an effect.
        readonly property int properties: wv.scope === "all" ? wv.selection.directPropertyCount
            : wv.scope === "securities" ? wv.selection.directProperty.securities
            : wv.scope === "tangibles" ? wv.selection.directProperty.tangibles : 0
        readonly property bool offerPropertySwitch: properties > 0 || (wv.scope !== "cash" && wv.scope !== "securities" && wv.fullSummary.tangibles.length > 0)
        readonly property bool propertyHidden: prefs.hideDirectProperty && properties > 0
        /// No loan is tied to a property: say so instead of showing a silent, too low figure.
        readonly property bool loanWarning: propertyHidden && wv.scope === "all" && prefs.includeLiabilities && debts > 0
        ColumnLayout {
            width: parent.width; spacing: 14
            // title (and the period of the securities tab) on the left, the total right-aligned with its label under it
            RowLayout {
                Layout.fillWidth: true
                spacing: 16
                ColumnLayout {
                    Layout.alignment: Qt.AlignTop
                    spacing: 6
                    Text { visible: wv.scope !== "all"; text: wv.scope === "cash" ? qsTr("Cash") : wv.scope === "securities" ? qsTr("Wertpapiere") : qsTr("Sachwerte")
                           font.pixelSize: Theme.title3 + 2; font.weight: Font.DemiBold; color: Theme.text }
                    // with depots, the chart's period chips choose the period
                    PeriodMenuButton { visible: wv.scope === "securities" && wv.depotHistoryAccounts.length === 0; forDepot: true }
                    // WealthView.swift › coverageDepotIds (#2725): open depots, no tangible-asset accounts
                    IconButton {
                        readonly property var depots: { void AppModel.tangibleAccountIDs
                            return AppModel.allAccounts.filter(a => a.kind === "Brokerage" && a.archived_unix === null && !AppModel.isTangible(a.id)).map(a => a.id) }
                        visible: wv.scope === "securities" && depots.length > 0
                        symbol: "calendar.badge.checkmark"; symbolSize: 13; text: qsTr("Datenlage …"); font.pixelSize: Theme.caption
                        ToolTip.text: qsTr("Zeigt, für welche Tage der Wertverlauf Werte hat und wo Lücken sind"); ToolTip.visible: hovered; ToolTip.delay: 600
                        onClicked: AppModel.coverageAccountIds = depots
                        // (developer) `--demo-sheet datenlage-vermoegen`: coverage of all depots, once
                        property bool demoShown: false
                        onVisibleChanged: if (visible && !demoShown && AppModel.demoSheet === "datenlage-vermoegen") { demoShown = true; Qt.callLater(() => AppModel.coverageAccountIds = depots) }
                    }
                }
                Item { Layout.fillWidth: true }
                ColumnLayout {
                    visible: wv.showMainContent
                    Layout.alignment: Qt.AlignTop
                    spacing: 2
                    Text {
                        Layout.alignment: Qt.AlignRight
                        text: wv.lacksAllData ? qsTr("Keine Daten") : wv.netText(sc.s)
                        font.pixelSize: Theme.largeTitle + 4; font.weight: Font.DemiBold; font.features: { "tnum": 1 }
                        color: Theme.text
                        Sensitive { amounts: true }
                    }
                    Text {
                        Layout.alignment: Qt.AlignRight
                        // without liabilities the total is the assets, not the net worth (#1861)
                        text: {
                            if (wv.scope === "all") {
                                if (prefs.includeLiabilities)
                                    return sc.propertyHidden ? qsTr("Nettovermögen ohne Immobilien") : qsTr("Nettovermögen")
                                return sc.propertyHidden ? qsTr("Vermögenswerte ohne Immobilien") : qsTr("Vermögenswerte")
                            }
                            return wv.scope === "cash" ? qsTr("Cash gesamt") : wv.scope === "securities" ? qsTr("Depotwert gesamt") : qsTr("Sachwert gesamt")
                        }
                        font.pixelSize: Theme.caption; color: Theme.secondary
                    }
                }
            }
            // under the title and the total over the full width, as in the depot header (735f8de)
            AssetValueChart {
                // the excluded depots count too, so the note can name them
                readonly property var currencies: wv.depotHistoryAccounts.map(a => a.currency).concat(wv.foreignDepotCurrencies)
                visible: wv.scope === "securities" && wv.depotHistoryAccounts.length > 0
                Layout.fillWidth: true
                content: DepotValueHistory.chartContent(wv.depotHistory, DepotState.depotPeriodRange)
                currency: DepotValueHistory.chartCurrency(currencies)
                footnote: DepotValueHistory.footnote
                excludedNote: DepotValueHistory.excludedNote(currencies)
                periodControl: "depot"
                selectedDate: wv.selectedDate
                selectable: true
                onSelectDay: day => wv.selectSnapshotDate(day)
            }
            Bar { visible: wv.showMainContent && wv.scope === "all"; title: qsTr("Vermögenswerte"); cents: sc.assets; unknown: sc.s.unknownGross; fraction: sc.assets / sc.maxCents; tint: Theme.accent }
            Bar { visible: wv.showMainContent && wv.scope === "all"; title: qsTr("Verbindlichkeiten"); cents: -sc.debts; unknown: sc.s.unknownLiabilities; fraction: sc.debts / sc.maxCents; tint: Theme.negative
                  opacity: prefs.includeLiabilities ? 1 : 0.45 }
            CheckBox {
                visible: wv.showMainContent && sc.s.debtAccounts.length > 0
                text: qsTr("Kredite und Karten abziehen")
                font.pixelSize: Theme.callout + 1
                checked: prefs.includeLiabilities
                onToggled: prefs.includeLiabilities = checked
                leftPadding: 0
            }
            ColumnLayout {
                visible: wv.showMainContent && sc.offerPropertySwitch
                Layout.fillWidth: true
                spacing: 4
                CheckBox {
                    text: qsTr("Direkt gehaltene Immobilien ausblenden")
                    font.pixelSize: Theme.callout + 1
                    checked: prefs.hideDirectProperty
                    onToggled: prefs.hideDirectProperty = checked
                    leftPadding: 0
                }
                Text {
                    visible: sc.properties === 0
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: qsTr("Gilt für Positionen mit Anlageklasse Immobilien und Instrument Direktbesitz.")
                    font.pixelSize: Theme.caption2; color: Theme.secondary
                }
                RowLayout {
                    visible: sc.properties > 0 && sc.loanWarning
                    Layout.fillWidth: true
                    spacing: 6
                    SFIcon { symbol: "exclamationmark.triangle.fill"; size: 12; color: Theme.warning; Layout.alignment: Qt.AlignTop }
                    Text {
                        Layout.fillWidth: true; wrapMode: Text.Wrap
                        text: qsTr("Immobilien sind ausgeblendet, ihre Kredite aber weiterhin abgezogen. Ohne „Kredite und Karten abziehen“ bleibt der Wert vergleichbar.")
                        font.pixelSize: Theme.caption2; color: Theme.warning
                    }
                }
                Text {
                    visible: sc.properties > 0 && sc.propertyHidden && !sc.loanWarning
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    text: qsTr("Immobilien sind aus dieser Ansicht ausgeblendet.")
                    font.pixelSize: Theme.caption2; color: Theme.secondary
                }
            }
        }
    }
    component Bar: ColumnLayout {
        id: bar
        property string title
        property real cents
        property bool unknown: false
        property real fraction
        property color tint
        Layout.fillWidth: true
        spacing: 4
        RowLayout {
            Layout.fillWidth: true
            Text { text: bar.title; font.pixelSize: Theme.subheadline + 1; font.weight: Font.Medium; color: Theme.text; Layout.fillWidth: true }
            Text { text: bar.unknown ? "—" : Fmt.money(bar.cents); font.pixelSize: Theme.subheadline + 1; font.features: { "tnum": 1 }; color: Theme.text; Sensitive { amounts: true } }
        }
        Item {
            Layout.fillWidth: true; implicitHeight: 6
            Rectangle { anchors.fill: parent; radius: 3; color: Theme.neutralTile }
            Rectangle { height: parent.height; radius: 3; color: bar.tint
                        width: Math.max(parent.width * bar.fraction, bar.fraction > 0 ? 4 : 0) }
            Sensitive { amounts: true }
        }
    }

    // MARK: composition („Alles“ and „Cash“): the same card as the depot and Sachwerte, drawn from the
    // tab's slices; a click on a slice is the tab's filter (`classFilter`)
    component CompositionCard: SliceCompositionCard {
        id: cc
        readonly property var allParts: wv.composition.slices
        readonly property var parts: wv.classMode && prefs.hideUnclassifiedInChart ? allParts.filter(p => p.id !== "unclassified") : allParts
        slices: parts.filter(p => p.cents > 0).map(p => ({ id: p.id, label: p.label, cents: p.cents, count: 1, color: p.color,
                                                          unclassified: wv.classMode && p.id === "unclassified",
                                                          personal: !wv.classMode && wv.scope === "cash", memberKeys: [p.id] }))
        currency: "EUR"
        foldsRing: !wv.classMode
        filter: parts.some(p => p.id === wv.classFilter) ? [wv.classFilter] : null
        onFilterRequested: keys => wv.classFilter = keys ? keys[0] : "all"
        expandedKey: "wealth." + wv.scope + "CompositionExpanded"
        displayKey: "wealth." + wv.scope + "CompositionDisplay"
        // the ring adds up what it draws: say what its total and shares leave out
        note: [wv.classMode || wv.scope === "all" ? "" : wv.composition.title, wv.summary.unknownGross && (AppModel.effectiveRedaction & AppModel.redactAmounts) === 0 ? qsTr("Ohne Konten mit unbekanntem Saldo") : ""]
              .filter(t => t !== "").join(" · ")
        emptyText: qsTr("Keine Daten")
        // always names the active grouping; one more grouping is one more entry
        grouping: Segmented {
            visible: wv.scope !== "cash"
            fontSize: Theme.caption
            options: wv.groupings.map(g => ({ id: g, title: wv.groupingTitle(g) }))
            current: wv.grouping
            onActivated: id => prefs.grouping = id
        }
        footer: [
            CheckBox {
                visible: wv.classMode && cc.allParts.some(p => p.id === "unclassified")
                text: qsTr("Nicht klassifizierte im Diagramm ausblenden")
                font.pixelSize: Theme.caption + 1
                checked: prefs.hideUnclassifiedInChart
                onToggled: prefs.hideUnclassifiedInChart = checked
                leftPadding: 0
            },
            Text {
                visible: wv.classMode && prefs.hideUnclassifiedInChart && cc.allParts.some(p => p.id === "unclassified")
                Layout.fillWidth: true; wrapMode: Text.Wrap
                text: qsTr("Diagramm und Anteile zeigen nur zugeordnete Werte. Summen und Positionen bleiben vollständig.")
                font.pixelSize: Theme.caption2; color: Theme.secondary
            }
        ]
    }

    // MARK: class cards
    component ClassCards: ColumnLayout {
        id: cards
        spacing: 16
        readonly property var rows: wv.activeFilter === "all" ? wv.classRows : wv.classRows.filter(r => wv.groupOf(r).key === wv.activeFilter)
        Text { visible: cards.rows.length === 0; text: qsTr("Keine Daten"); color: Theme.secondary; font.pixelSize: Theme.body }
        Text {
            visible: cards.rows.some(r => r.cents < 0)
            Layout.fillWidth: true; wrapMode: Text.Wrap
            text: qsTr("Negative Werte sind in den Summen enthalten, im Donut werden nur positive Klassenwerte dargestellt.")
            font.pixelSize: Theme.caption; color: Theme.secondary
        }
        Repeater {
            model: wv.groups(cards.rows)
            Card {
                id: groupCard
                required property var modelData
                /// Every open position in one pass: the sheet steps through them.
                readonly property var open: modelData.group.unclassified
                    ? AssetClassification.storable(modelData.rows.map(r => ({ name: r.name, classification: r.classification }))) : []
                padding: 18
                Layout.fillWidth: true
                ColumnLayout {
                    width: parent.width; spacing: 10
                    RowLayout {
                        Layout.fillWidth: true
                        Text { text: groupCard.modelData.group.title; font.pixelSize: Theme.subheadline + 2; font.weight: Font.DemiBold; color: Theme.text; Layout.fillWidth: true }
                        Text { readonly property var cents: wv.knownCents(groupCard.modelData.rows)
                               text: wv.rowsText(groupCard.modelData.rows); font.pixelSize: Theme.body; font.features: { "tnum": 1 }
                               color: cents === null ? Theme.secondary : Theme.text; Sensitive { amounts: true } }
                    }
                    Divider {}
                    RowLayout {
                        visible: groupCard.open.length > 0
                        Layout.fillWidth: true
                        Text {
                            Layout.fillWidth: true
                            text: groupCard.open.length === 1 ? qsTr("1 Position noch nicht zugeordnet") : qsTr("%1 Positionen noch nicht zugeordnet").arg(groupCard.open.length)
                            font.pixelSize: Theme.caption; color: Theme.secondary
                        }
                        IconButton {
                            text: qsTr("Jetzt zuordnen"); textColor: Theme.accent; font.pixelSize: Theme.caption
                            onClicked: AssetClassification.editAll(groupCard.open)
                        }
                    }
                    Repeater {
                        model: groupCard.modelData.rows
                        RowLayout {
                            id: classRow
                            required property var modelData
                            Layout.fillWidth: true
                            ColumnLayout { spacing: 2; Layout.fillWidth: true
                                Text { text: classRow.modelData.name; font.pixelSize: Theme.body; color: Theme.text; elide: Text.ElideRight; Layout.fillWidth: true
                                       Sensitive { labels: classRow.modelData.scope !== "tangibles" } }
                                Text { text: wv.rowSubtitle(classRow.modelData); font.pixelSize: Theme.caption; color: Theme.secondary; elide: Text.ElideRight; Layout.fillWidth: true
                                       ToolTip.visible: subtitleHover.hovered; ToolTip.delay: 600; ToolTip.text: AssetClassification.sourceDescription(classRow.modelData.classification)
                                       HoverHandler { id: subtitleHover }
                                       Sensitive {} } }
                            Text { text: classRow.modelData.balanceUnknown ? "—" : classRow.modelData.valueUnknown ? "–" : Fmt.money(classRow.modelData.cents); font.pixelSize: Theme.body; font.features: { "tnum": 1 }
                                   color: classRow.modelData.valueUnknown ? Theme.tertiary : Theme.text; Sensitive { amounts: true } }
                            IconButton {
                                visible: !!classRow.modelData.classification.security_key
                                symbol: "pencil"; symbolSize: 14
                                ToolTip.text: qsTr("Klassifizierung bearbeiten")
                                Accessible.name: qsTr("Klassifizierung bearbeiten")
                                onClicked: AssetClassification.edit(classRow.modelData.name, classRow.modelData.classification)
                            }
                        }
                    }
                }
            }
        }
    }

    // MARK: lists
    component CardTitle: RowLayout {
        property string title
        property var total: null
        property bool unknown: false
        Layout.fillWidth: true
        Text { text: parent.title; font.pixelSize: Theme.subheadline + 2; font.weight: Font.DemiBold; color: Theme.text; Layout.fillWidth: true }
        Text { visible: parent.total !== null; text: parent.total === null ? "" : parent.unknown ? "—" : Fmt.money(parent.total)
               font.pixelSize: Theme.subheadline + 2; font.weight: Font.DemiBold; font.features: { "tnum": 1 }; color: Theme.text; Sensitive { amounts: true } }
    }
    component Divider: Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.border }

    component ListCard: Card {
        id: lc
        property string title
        property real total
        property var accounts: []
        property var missingAccounts: []
        property color tint
        property bool shown: true
        padding: 18
        visible: shown && (accounts.length > 0 || missingAccounts.length > 0)
        ColumnLayout {
            width: parent.width; spacing: 8
            CardTitle { title: lc.title; total: lc.accounts.length > 0 ? lc.total : null; unknown: Fmt.hasUnknown(lc.accounts, "EUR") }
            Divider {}
            Repeater {
                model: lc.accounts.slice().sort((a, b) => Math.abs(b.balance_cents) - Math.abs(a.balance_cents))
                RowLayout {
                    required property var modelData
                    Layout.fillWidth: true
                    spacing: 8
                    SFIcon { symbol: modelData.sf_symbol; size: 15; color: lc.tint; Layout.preferredWidth: 20 }
                    ColumnLayout { spacing: 1; Layout.fillWidth: true
                        // the name in up to two lines, below „Bank · Inhaber“ (#587)
                        Text { text: modelData.name; font.pixelSize: Theme.body; color: Theme.text; Layout.fillWidth: true
                               wrapMode: Text.Wrap; maximumLineCount: 2; elide: Text.ElideRight; Sensitive {} }
                        RowLayout {
                            visible: modelData.bank_name !== "" || modelData.owner !== ""
                            Layout.fillWidth: true; spacing: 4
                            Text { visible: modelData.bank_name !== ""; text: modelData.bank_name; font.pixelSize: Theme.caption2; color: Theme.secondary
                                   elide: Text.ElideRight; Layout.fillWidth: modelData.owner === ""; Layout.minimumWidth: 0 }
                            Text { visible: modelData.bank_name !== "" && modelData.owner !== ""; text: "·"; font.pixelSize: Theme.caption2; color: Theme.secondary }
                            Text { visible: modelData.owner !== ""; text: modelData.owner; font.pixelSize: Theme.caption2; color: Theme.secondary
                                   elide: Text.ElideRight; Layout.fillWidth: true; Layout.minimumWidth: 0; Sensitive {} }
                        } }
                    Text { text: Fmt.balance(modelData); font.pixelSize: Theme.body; font.features: { "tnum": 1 }; color: Theme.text; Sensitive { amounts: true } }
                    SFIcon { symbol: "chevron.right"; size: 10; color: Theme.tertiary }
                    TapHandler { cursorShape: Qt.PointingHandCursor; onTapped: AppModel.sidebarSelection = "account:" + modelData.id }
                }
            }
            Divider { visible: lc.accounts.length > 0 && lc.missingAccounts.length > 0 }
            Repeater {
                model: lc.missingAccounts
                RowLayout {
                    required property var modelData
                    Layout.fillWidth: true
                    spacing: 8
                    SFIcon { symbol: modelData.sf_symbol; size: 15; color: Theme.tertiary; Layout.preferredWidth: 20 }
                    ColumnLayout { spacing: 1; Layout.fillWidth: true
                        Text { text: modelData.name; font.pixelSize: Theme.body; color: Theme.secondary; Layout.fillWidth: true
                               wrapMode: Text.Wrap; maximumLineCount: 2; elide: Text.ElideRight; Sensitive {} }
                        Text { text: qsTr("Keine historischen Daten"); font.pixelSize: Theme.caption2; color: Theme.warning }
                    }
                    Text { text: "–"; font.pixelSize: Theme.body; color: Theme.tertiary }
                }
            }
        }
    }

    component PositionsCard: Card {
        id: pc
        padding: 18
        readonly property var shown: wv.shownPositions
        readonly property var day: shown.filter(p => p.dayChangeCents !== null)
        readonly property var gain: shown.filter(p => p.gainCents !== null)
        readonly property var cov: ({ lines: shown.reduce((t, p) => t + p.lines, 0), day: shown.reduce((t, p) => t + p.dayLines, 0),
                                      gain: shown.reduce((t, p) => t + p.gainLines, 0) })
        readonly property real total: wv.summary.securitiesCents
        ColumnLayout {
            width: parent.width; spacing: 8
            CardTitle { title: qsTr("Positionen aller Depots") }
            RowLayout {
                visible: pc.day.length > 0 || pc.gain.length > 0
                spacing: 18
                Change { visible: pc.day.length > 0; title: qsTr("Heute"); cents: pc.day.reduce((t, p) => t + p.dayChangeCents, 0) }
                Change { visible: pc.gain.length > 0; title: qsTr("Gewinn/Verlust"); cents: pc.gain.reduce((t, p) => t + p.gainCents, 0) }
            }
            // sums of the reported values only, not the whole depot value
            Text {
                visible: (pc.day.length > 0 || pc.gain.length > 0) && (pc.cov.day < pc.cov.lines || pc.cov.gain < pc.cov.lines)
                Layout.fillWidth: true; wrapMode: Text.Wrap
                text: qsTr("Nur Bestände mit verfügbaren Daten: Heute %1 von %2, Gewinn/Verlust %3 von %4.")
                      .arg(pc.cov.day).arg(pc.cov.lines).arg(pc.cov.gain).arg(pc.cov.lines)
                font.pixelSize: Theme.caption; color: Theme.secondary
            }
            Divider {}
            Repeater {
                model: pc.shown
                RowLayout {
                    required property var modelData
                    Layout.fillWidth: true
                    ColumnLayout { spacing: 1; Layout.fillWidth: true
                        Text { text: modelData.name; font.pixelSize: Theme.body; color: Theme.text; elide: Text.ElideRight; Layout.fillWidth: true; Sensitive { labels: true } }
                        Text { text: modelData.quantityKnown ? wv.qty(modelData.quantity) + " · " + modelData.id : modelData.id; font.pixelSize: Theme.caption2; color: Theme.secondary
                               elide: Text.ElideRight; Layout.fillWidth: true; Sensitive { amounts: true } } }
                    ColumnLayout { spacing: 1
                        Text { Layout.alignment: Qt.AlignRight; text: Fmt.money(modelData.valueCents); font.pixelSize: Theme.body; font.features: { "tnum": 1 }; color: Theme.text; Sensitive { amounts: true } }
                        Text { Layout.alignment: Qt.AlignRight; visible: modelData.dayChangeCents !== null
                               text: modelData.dayChangeCents !== null ? Fmt.signed(modelData.dayChangeCents) : ""
                               font.pixelSize: Theme.caption2; font.features: { "tnum": 1 }; color: wv.tone(modelData.dayChangeCents); Sensitive { amounts: true } }
                        Text { Layout.alignment: Qt.AlignRight; visible: pc.total > 0; text: wv.percent(modelData.valueCents / Math.max(pc.total, 1))
                               font.pixelSize: Theme.caption2; font.features: { "tnum": 1 }; color: Theme.secondary; Sensitive { amounts: true } } }
                }
            }
        }
    }
    component Change: RowLayout {
        property string title
        property real cents
        spacing: 6
        Text { text: parent.title; font.pixelSize: Theme.caption; color: Theme.secondary }
        Text { text: Fmt.signed(parent.cents); font.pixelSize: Theme.callout + 1; font.weight: Font.Medium; font.features: { "tnum": 1 }; color: wv.tone(parent.cents); Sensitive { amounts: true } }
    }

    /// Distributions, fees and taxes of the depots over the last twelve months (up to Stichtag if historical).
    component IncomeCard: Card {
        padding: 18
        ColumnLayout {
            width: parent.width; spacing: 8
            CardTitle { title: qsTr("Erträge und Kosten") }
            Text { text: wv.activeSnapshot
                         ? qsTr("12 Monate bis %1, aus den Wertpapierumsätzen der Depots.").arg(Fmt.medium(wv.activeSnapshot.date))
                         : qsTr("Letzte 12 Monate, aus den Wertpapierumsätzen der Depots.")
                   font.pixelSize: Theme.caption; color: Theme.secondary
                   Layout.fillWidth: true; wrapMode: Text.Wrap }
            Divider {}
            IncomeRow { title: qsTr("Ausschüttungen"); cents: wv.activeIncome.dividends; tint: Theme.inflow }
            IncomeRow { title: qsTr("Gebühren"); cents: -wv.activeIncome.fees; tint: Theme.negative }
            IncomeRow { title: qsTr("Steuern"); cents: -wv.activeIncome.taxes; tint: Theme.negative }
        }
    }
    component IncomeRow: RowLayout {
        property string title
        property real cents
        property color tint
        visible: cents !== 0
        Layout.fillWidth: true
        Text { text: parent.title; font.pixelSize: Theme.body; color: Theme.text; Layout.fillWidth: true }
        Text { text: Fmt.money(parent.cents); font.pixelSize: Theme.body; font.features: { "tnum": 1 }; color: parent.tint; Sensitive { amounts: true } }
    }

    // MARK: cash history (interactive BalanceChart, line or bars, back-calculated from bookings); also the Sachwerte history
    component CashHistoryCard: Card {
        id: hc
        padding: 18
        property string title: qsTr("Cash-Verlauf")
        property string note: qsTr("Aus den Buchungen zurückgerechnet; Depots sind nicht enthalten.")
        property var values: wv.history
        property bool gesamt: false
        /// The Sachwerte history covers its whole chart in privacy mode (as the Gesamtverlauf and the depot chart).
        property bool masksChart: false
        ColumnLayout {
            width: parent.width; spacing: 10
            RowLayout {
                Layout.fillWidth: true
                ColumnLayout { spacing: 1; Layout.fillWidth: true
                    Text { text: hc.title; font.pixelSize: Theme.subheadline + 2; font.weight: Font.DemiBold; color: Theme.text }
                    Text { text: hc.note; font.pixelSize: Theme.caption; color: Theme.secondary
                           Layout.fillWidth: true; wrapMode: Text.Wrap } }
                Segmented {
                    options: [{ id: "90", title: qsTr("3 Monate") }, { id: "365", title: qsTr("1 Jahr") },
                              { id: "1095", title: qsTr("3 Jahre") }, { id: "1825", title: qsTr("5 Jahre") }]
                    current: String(wv.historyDays)
                    onActivated: id => wv.historyDays = Number(id)
                }
            }
            // „Alles“: stacked classes with the net line (the legend filters like the composition)
            WealthHistoryChart {
                visible: hc.gesamt
                Layout.fillWidth: true
                points: wv.wealthHistory
                series: wv.historySeries
                selected: wv.historySeries.some(s => s.id === wv.classFilter) ? wv.classFilter : ""
                lineKey: wv.historyShown.lineKey
                lineLabel: wv.historyShown.lineLabel
                selectedDate: wv.selectedDate
                onSelectRange: (startDay, endDay) => wv.selectSnapshotRange(startDay, endDay)
                onSeriesRequested: id => wv.toggleClassFilter(id)
            }
            // foot of the card: the other currencies, and how the history is drawn (like the type picker of the header chart)
            RowLayout {
                visible: hc.gesamt
                Layout.fillWidth: true
                Text {
                    Layout.fillWidth: true; wrapMode: Text.Wrap
                    visible: wv.otherCurrenciesText !== ""
                    text: qsTr("Zusätzlich: %1").arg(wv.otherCurrenciesText)
                    font.pixelSize: Theme.caption; color: Theme.secondary
                    Sensitive { amounts: true }
                }
                Item { Layout.fillWidth: true; visible: wv.otherCurrenciesText === "" }
                Segmented {
                    fontSize: Theme.caption
                    options: [{ id: "sum", title: qsTr("Nur Summe"), help: qsTr("Nur die Gesamtlinie") },
                              { id: "split", title: qsTr("Aufgeteilt"), help: qsTr("Nach Anlageklasse aufgeteilt, mit Legende als Filter") }]
                    current: prefs.historyStyle
                    Accessible.name: qsTr("Diagramm")
                    onActivated: id => prefs.historyStyle = id
                }
            }
            Text { visible: !hc.gesamt && hc.values.length < 2; text: qsTr("Keine Daten"); color: Theme.secondary; font.pixelSize: Theme.body
                   Layout.fillWidth: true; Layout.minimumHeight: 120; horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter }
            BalanceChart {
                visible: !hc.gesamt && hc.values.length >= 2
                points: hc.values
                follows: false
                publishesHover: false
                selectedDate: wv.selectedDate
                onSelectRange: (startDay, endDay) => wv.selectSnapshotRange(startDay, endDay)
                Layout.fillWidth: true
                Layout.preferredHeight: 160
                Sensitive { amounts: true; when: hc.masksChart }
            }
        }
    }
}
