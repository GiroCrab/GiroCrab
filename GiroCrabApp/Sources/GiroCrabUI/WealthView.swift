import SwiftUI
import Charts
import GiroCrabCore
#if os(macOS)
import AppKit
#endif

/// Where an account lands in the wealth view. THE single mapping point: later asset
/// classes (precious metals and other tangibles #87, real estate #252, crypto) become
/// new `assetBuckets` cases plus one line in `bucket(for:)`; the view lists every
/// non-empty asset bucket as its own section, no further UI work.
enum WealthBucket: CaseIterable {
    case cash, securities, tangibles, liabilities

    static let assetBuckets: [WealthBucket] = [.securities, .tangibles]

    var title: LocalizedStringKey {
        switch self {
        case .cash: "Cash"
        case .securities: "Wertpapiere"
        case .tangibles: "Sachwerte"
        case .liabilities: "Verbindlichkeiten"
        }
    }

    /// Sachwerte (property, car, gold …) are stored as a depot-like account, but they are no securities.
    static func bucket(for account: Account, tangible: Bool = false) -> WealthBucket {
        switch account.kind {
        // a Bausparvertrag is a credit, tied up but no debt (#1630)
        case .checking, .savings, .timeDeposit, .buildingSavings, .cash, .paymentService, .order: .cash
        case .brokerage: tangible ? .tangibles : .securities
        case .creditCard, .loan: .liabilities
        }
    }
}

/// Net-worth figures derived from the account list (stock, not flow). Only active,
/// EUR accounts that count towards the overall total are included.
struct WealthSummary: Equatable {
    var buckets: [WealthBucket: [Account]] = [:]
    /// Active accounts in another currency: shown as a note, not summed.
    var foreignAccounts: [Account] = []
    var foreignCurrencyCount: Int { foreignAccounts.count }

    init() {}

    init(accounts: [Account], tangibleIds: Set<Int64> = []) {
        for a in accounts where a.archivedUnix == nil && a.inTotal {
            guard a.currency == "EUR" else { foreignAccounts.append(a); continue }
            buckets[WealthBucket.bucket(for: a, tangible: tangibleIds.contains(a.id)), default: []].append(a)
        }
    }

    /// The depots the history coverage can show: every active securities depot, in any currency
    /// (the foreign-currency note above only keeps their amounts out of the totals).
    static func coverageDepotIds(_ accounts: [Account], tangibleIds: Set<Int64> = []) -> [Int64] {
        accounts.filter { $0.kind == .brokerage && $0.archivedUnix == nil && !tangibleIds.contains($0.id) }.map(\.id)
    }

    func accounts(_ b: WealthBucket) -> [Account] { buckets[b] ?? [] }
    func cents(_ b: WealthBucket) -> Int64 { accounts(b).reduce(0) { $0 + $1.balanceCents } }

    var cash: [Account] { accounts(.cash) }
    var depots: [Account] { accounts(.securities) }
    var tangibles: [Account] { accounts(.tangibles) }
    var liabilities: [Account] { accounts(.liabilities) }
    var cashCents: Int64 { cents(.cash) }
    var assetsCents: Int64 { WealthBucket.assetBuckets.reduce(0) { $0 + cents($1) } }
    /// Debts: the negative balances of cards and loans. They reduce wealth.
    var liabilitiesCents: Int64 { liabilities.reduce(0) { $0 + min($1.balanceCents, 0) } }
    /// A positive card balance (credit) is an asset: it stays when the debts are left out.
    var creditCents: Int64 { liabilities.reduce(0) { $0 + max($1.balanceCents, 0) } }
    /// Cash, assets and card credit: what the "assets" bar and the donut add up to.
    var grossCents: Int64 { cashCents + assetsCents + creditCents }
    var netCents: Int64 { netCents(includingLiabilities: true) }
    func netCents(includingLiabilities: Bool) -> Int64 {
        grossCents + (includingLiabilities ? liabilitiesCents : 0)
    }
    /// No bank has reported a balance for one of the accounts behind these sums: they are incomplete.
    var unknownGross: Bool {
        buckets.contains { $0.key != .liabilities && $0.value.contains(where: \.balanceUnknown) } || liabilities.contains(where: Self.mayHoldUnknownCredit)
    }
    /// A card can hold credit, an asset (`creditCents`); a loan only owes.
    static func mayHoldUnknownCredit(_ account: Account) -> Bool { account.balanceUnknown && account.kind == .creditCard }
    var unknownLiabilities: Bool { liabilities.contains(where: \.balanceUnknown) }
    /// The accounts that owe something, or may: nobody has reported their balance yet.
    var debtAccounts: [Account] { liabilities.filter { $0.balanceCents < 0 || $0.balanceUnknown } }
    func unknownNet(includingLiabilities: Bool) -> Bool { unknownGross || (includingLiabilities && unknownLiabilities) }

    func scoped(to scope: WealthScope) -> Self {
        guard scope != .all else { return self }
        let bucket: WealthBucket = switch scope {
        case .cash: .cash
        case .securities: .securities
        case .tangibles: .tangibles
        case .all: .cash // handled above
        }
        var filtered = Self()
        filtered.buckets[bucket] = accounts(bucket)
        return filtered
    }

    /// The cash accounts by kind (#1631), largest subtotal first like the donut; equal subtotals in
    /// the order of the "Kontoart" sidebar sections. Kinds without an account are left out.
    var cashByKind: [CashKindGroup] { cashByKind(includingMissing: []) }

    /// Like `cashByKind`, also placing missing historical cash accounts under their kind without
    /// adding their balances to subtotals. Kinds with only missing accounts sort after valued kinds.
    func cashByKind(includingMissing missing: [Account]) -> [CashKindGroup] {
        let valuedByKind = Dictionary(grouping: cash, by: \.kind)
        let missingByKind = Dictionary(grouping: missing, by: \.kind)
        let kinds = Set(valuedByKind.keys).union(missingByKind.keys)
        return kinds
            .map { CashKindGroup(kind: $0, accounts: valuedByKind[$0] ?? [], missingAccounts: missingByKind[$0] ?? []) }
            .sorted { a, b in
                if a.accounts.isEmpty != b.accounts.isEmpty { return !a.accounts.isEmpty }
                if a.cents != b.cents { return a.cents > b.cents }
                return a.section.sortOrder < b.section.sortOrder
            }
    }

    /// EUR accounts eligible for historical charts of `bucket` (#2781): active accounts and
    /// archived accounts whose own switch and group hierarchy keep them in totals (`inHistory`).
    /// `anyCurrency`: in every currency (the core keeps the currencies apart, #569).
    static func historyAccounts(in accounts: [Account], bucket: WealthBucket, tangibleIds: Set<Int64> = [], anyCurrency: Bool = false) -> [Account] {
        accounts.filter {
            $0.inHistory && (anyCurrency || $0.currency == "EUR")
                && WealthBucket.bucket(for: $0, tangible: tangibleIds.contains($0.id)) == bucket
        }
    }
}

/// The cash accounts of one kind and their subtotal; `id` is also the id of its donut slice.
struct CashKindGroup: Equatable {
    let kind: AccountKind
    let accounts: [Account]
    var missingAccounts: [Account] = []
    var id: String { "kind:\(kind)" }
    var cents: Int64 { accounts.reduce(0) { $0 + $1.balanceCents } }

    /// The kind's section of the "Kontoart" sidebar view, name and place from the core
    /// (`account_kind_section`), so both views name and order the kinds alike.
    var section: AccountKindSection { accountKindSection(kind: kind) }
    /// A heading for several accounts ("Girokonten"); `AccountKind.label` names one account's kind.
    var title: String { section.name }
}

/// One security summed over all depots.
struct WealthPosition: Identifiable, Equatable {
    let isin: String
    var name: String
    var quantity: Double
    var valueCents: Int64
    /// Change since the previous day / unrealized gain, summed over the depots that report them
    /// (nil when no depot does: not every bank delivers these fields).
    var dayChangeCents: Int64?
    var gainCents: Int64?
    /// Holdings merged into this position and how many of them report each figure; counted
    /// before merging, so a position with one reporting depot out of two is not "complete".
    var lines = 1
    var dayLines = 0
    var gainLines = 0
    /// False when a merged holding was observed without a quantity (a past day): the sum of the
    /// others is no quantity of the whole position.
    var quantityKnown = true
    var id: String { isin }

    /// Totals over all positions: holdings, with a day change, with a gain.
    static func coverage(_ positions: [WealthPosition]) -> (lines: Int, day: Int, gain: Int) {
        (positions.reduce(0) { $0 + $1.lines }, positions.reduce(0) { $0 + $1.dayLines },
         positions.reduce(0) { $0 + $1.gainLines })
    }

    private static func add(_ a: Int64?, _ b: Int64?) -> Int64? {
        switch (a, b) {
        case let (x?, y?): x + y
        case let (x?, nil): x
        case let (nil, y?): y
        default: nil
        }
    }

    /// `lacksQuantity`: whether the holding of the depot at this index was observed without a quantity.
    static func aggregate(_ perDepot: [[Holding]], lacksQuantity: (Int, Holding) -> Bool = { _, _ in false }) -> [WealthPosition] {
        var byKey: [String: WealthPosition] = [:]
        for (index, depot) in perDepot.enumerated() {
          for h in depot {
            let key = h.isin.isEmpty ? (h.wkn.isEmpty ? h.name : h.wkn) : h.isin
            let known = !lacksQuantity(index, h)
            // the same rules as the depot view: previous-day value, bank P&L or cost-price calculation
            let day = HoldingFigures.dayChange(h)?.cents
            let gain = HoldingFigures.gain(h, basis: HoldingFigures.priceBasis(h, isBond: nil))?.cents
            if var p = byKey[key] {
                p.quantity += h.quantity
                p.valueCents += h.valueCents
                p.dayChangeCents = add(p.dayChangeCents, day)
                p.gainCents = add(p.gainCents, gain)
                p.lines += 1
                p.dayLines += day == nil ? 0 : 1
                p.gainLines += gain == nil ? 0 : 1
                p.quantityKnown = p.quantityKnown && known
                byKey[key] = p
            } else {
                byKey[key] = WealthPosition(isin: key, name: h.name.isEmpty ? key : h.name,
                                            quantity: h.quantity, valueCents: h.valueCents,
                                            dayChangeCents: day, gainCents: gain,
                                            lines: 1, dayLines: day == nil ? 0 : 1, gainLines: gain == nil ? 0 : 1,
                                            quantityKnown: known)
            }
          }
        }
        return byKey.values.sorted { $0.valueCents != $1.valueCents ? $0.valueCents > $1.valueCents : $0.name < $1.name }
    }
}

/// Distributions and costs of the depots over the last twelve months (EUR only).
struct WealthIncome: Equatable {
    var dividendsCents: Int64 = 0
    var feesCents: Int64 = 0
    var taxesCents: Int64 = 0
    var isEmpty: Bool { dividendsCents == 0 && feesCents == 0 && taxesCents == 0 }

    /// Fees and taxes are positive amounts; separate fee/tax columns of trades count too.
    /// `accountIds`: only the activities of these depots (the selected owner's); nil = all.
    /// The twelve months the card covers: up to the Stichtag, else up to today. Never open-ended:
    /// an activity dated after today is no income of the last twelve months.
    static func period(stichtag: String?, today: String = DateText.iso(Date())) -> (since: String, to: String) {
        let end = stichtag ?? today
        return (WealthSnapshotViewData.oneYearBefore(end), end)
    }

    static func make(_ transactions: [SecurityTransaction], accountIds: Set<Int64>? = nil, since: String, to: String? = nil) -> WealthIncome {
        let own = accountIds.map { ids in transactions.filter { ids.contains($0.accountId) } } ?? transactions
        let t = SecurityActivityTotals.make(own, currency: "EUR", from: since, to: to)
        return WealthIncome(dividendsCents: t.distributionsCents, feesCents: t.feesCents, taxesCents: t.taxesCents)
    }
}

/// Segmented control of the wealth view: stock, not flow.
enum WealthScope: CaseIterable, Identifiable {
    case all, cash, securities, tangibles
    var id: Self { self }
    var title: LocalizedStringKey {
        switch self {
        case .all: "Alles"
        case .cash: "Cash"
        case .securities: "Wertpapiere"
        case .tangibles: "Sachwerte"
        }
    }
    /// The band's title: the view and its tab. Distributions are a page of the securities tab.
    func bandTitle(distributions: Bool) -> String {
        switch self {
        case .all: String(localized: "Vermögen – Alles")
        case .cash: String(localized: "Vermögen – Cash")
        case .securities where distributions: String(localized: "Vermögen – Ausschüttungen")
        case .securities: String(localized: "Vermögen – Wertpapiere")
        case .tangibles: String(localized: "Vermögen – Sachwerte")
        }
    }
    /// The label under the total in the header (the title on the left names the tab already).
    func totalLabel(includingLiabilities: Bool, propertyHidden: Bool) -> LocalizedStringKey {
        switch self {
        case .all where !includingLiabilities:
            propertyHidden ? "Vermögenswerte ohne Immobilien" : "Vermögenswerte"
        case .all: propertyHidden ? "Nettovermögen ohne Immobilien" : "Nettovermögen"
        case .cash: "Cash gesamt"
        case .securities: "Depotwert gesamt"
        case .tangibles: "Sachwert gesamt"
        }
    }
}

/// A slice of the donut: a bucket, an account or a position.
struct WealthSlice: Identifiable, Equatable {
    let id: String
    let label: String
    let cents: Int64
    let color: Color
    var personal = false
}

enum WealthPalette {
    /// Distinct, colour-blind friendly hues for donut slices (index wraps).
    static let hues: [Color] = [
        Color(light: "#2F6FDB", dark: "#6EA0F5"), Color(light: "#1F7A5C", dark: "#5EC79F"),
        Color(light: "#D98A00", dark: "#F5B94A"), Color(light: "#8E4FC4", dark: "#B98AE6"),
        Color(light: "#D1495B", dark: "#F27F8E"), Color(light: "#0E8FA8", dark: "#5CC6DB"),
        Color(light: "#7C9A2D", dark: "#A9C95C"), Color(light: "#B0568F", dark: "#DB8FC0"),
    ]
    static func color(_ i: Int) -> Color { hues[i % hues.count] }
    /// The folded remainder ("Sonstige"): neutral, so it never looks like one of the named slices.
    static let rest = Color(light: "#B4BEC8", dark: "#6B7785")
}

/// Toolbar control of the wealth view (replaces the booking scope there).
struct WealthScopePicker: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        let selection = Binding(get: { model.wealthScope }, set: { model.wealthScope = $0 })
        #if os(iOS)
        MobileScopePicker(title: "Ansicht", values: WealthScope.allCases, selection: selection) { Text($0.title) }
        #else
        Picker("Ansicht", selection: selection) {
            ForEach(WealthScope.allCases) { Text($0.title).tag($0) }
        }
        .modifier(ToolbarPickerStyle())
        .labelsHidden()
        .fixedSize()
        #endif
    }
}

/// "Vermögen": cash and assets (depots) at a glance, minus liabilities.
struct WealthView: View {
    @Environment(\.chartAreaHeight) private var chartAreaHeight
    @Environment(AppModel.self) private var model
    @Environment(\.textScale) private var textScale
    /// Securities activities of all depots (the tiles and the income card filter them to the shown depots).
    @State private var securityTransactions: [SecurityTransaction] = []
    @State private var archivedTransactions = ArchivedDepotTransactions()
    @State private var positionsSort = DepotSort()
    @State private var compositionFilter: Set<String>?
    /// Wide enough for the table layouts.
    @State private var wide = false
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif
    private var compactWidth: Bool {
        #if os(iOS)
        sizeClass == .compact
        #else
        false
        #endif
    }
    @State private var viewportHeight: CGFloat = 0
    @State private var bandHeight: CGFloat = 0
    @State private var filterHeight: CGFloat = 0
    @State private var compositionHeight: CGFloat = .infinity
    // Mobile chart controls have larger touch targets. Leave their space before sizing the ring.
    #if os(iOS)
    @ScaledMetric(relativeTo: .body) private var compositionControlsHeight: CGFloat = 122
    #else
    private let compositionControlsHeight: CGFloat = 54
    #endif
    @State private var classified: [Int64: [ClassifiedAsset]] = [:]
    @State private var editingClassification: ClassificationEditRequest?
    /// Yesterday's value of one piece per automatically priced Sachwert (item id): the day change.
    @State private var tangiblePreviousUnit: [Int64: Int64] = [:]
    /// "Nach Konto" keeps the cash history, gains and income cards; the class view is opt-in.
    @AppStorage("wealth.grouping") private var storedGrouping = WealthGrouping.account
    /// Cash keeps its own choice ("Nach Konto" / "Nach Kontoart", #1631): picking one there leaves
    /// the grouping of the other tabs as it was.
    @AppStorage("wealth.cashGrouping") private var cashGrouping = WealthGrouping.account
    private var grouping: WealthGrouping {
        scope == .cash ? cashGrouping.effective(in: .cash) : storedGrouping.effective(in: scope)
    }
    /// The selected donut slice: a class or instrument in the grouped view, else a section, account or position.
    @State private var classFilter = "all"
    @AppStorage("wealth.hideUnclassifiedInChart") private var hideUnclassifiedInChart = false
    @AppStorage("wealth.hideDirectProperty") private var hideDirectProperty = false
    private var scope: WealthScope { model.wealthScope }
    /// Grouped by a classification (asset class or instrument) instead of by account.
    private var classMode: Bool { grouping != .account && scope != .cash }
    /// Credit cards and loans reduce the net worth (on by default).
    @AppStorage("wealth.includeLiabilities") private var includeLiabilities = true
    @Environment(\.reportRedaction) private var redaction
    @State private var historyDays = 90
    @AppStorage(BalanceChartStyle.defaultsKey) private var cashChartStyle: BalanceChartStyle = .line
    @AppStorage(BalanceBarUnit.defaultsKey) private var cashBarUnit: BalanceBarUnit = .automatic
    @AppStorage(ViewLayout.compactHeaderKey) private var diagramHidden = false
    @Environment(\.chartAreaFits) private var chartAreaFits
    private var showsDiagrams: Bool { !diagramHidden && chartAreaFits }
    @State private var history: [DailyBalance] = []
    /// The accounts `history` belongs to: another owner drops it at once.
    @State private var historyLoadedFor: [Int64] = []
    /// The Gesamtverlauf of "Alles" and the Sachwerte history of its tab (`Vault.wealthHistory`, `assetItemsHistory`).
    /// nil until the first load ends (a spinner, not "Keine Daten").
    @State private var wealthHistory: [WealthHistoryPoint]?
    @State private var tangiblesHistory: [DailyBalance]?
    /// The Gesamtverlauf per currency other than EUR (`Vault.wealthHistoryOtherCurrencies`).
    @State private var otherWealthHistory: [CurrencyWealthHistory] = []
    /// The accounts and items the shown histories belong to: another owner or selection drops them
    /// at once (a spinner), so the card never names the previous owner's figures.
    @State private var wealthHistoryLoadedFor: String?
    @AppStorage(WealthHistoryStyle.defaultsKey) private var historyStyle = WealthHistoryStyle.total
    /// Value history of the depots shown in the securities tab (`Vault.depotValueHistory`).
    @State private var depotHistory: [DepotValuePoint] = []
    /// Active historical reference date (Stichtag, ISO `YYYY-MM-DD`, nil = today / live).
    @State private var selectedDate: String? = nil
    @State private var snapshotData: WealthSnapshotViewData? = nil
    @State private var loadingSnapshot = false
    /// Debounced spinner/dim flag: only activates when a snapshot fetch takes > 180 ms so normal
    /// 2–10 ms transitions animate smoothly without flashing loaders or opacity drops.
    @State private var showSlowLoading = false
    @State private var snapshotError: String? = nil
    @State private var snapshotRetryToken = 0
    #if os(macOS)
    @State private var escapeMonitor: Any? = nil
    @State private var hostWindow = WeakHostWindow()
    #endif

    private var hasSelection: Bool { selectedDate != nil }
    private var displayMode: WealthDisplayMode {
        WealthDisplayMode.resolve(selectedDate: selectedDate, loaded: snapshotData, error: snapshotError)
    }
    /// True once a historical snapshot is actually displayed (keeps live-only UI in lockstep with cards).
    private var isHistorical: Bool { displayMode.showsHistoricalContent }
    /// Loaded historical snapshot currently displayed (previous snapshot stays visible smoothly while switching A -> B).
    private var activeSnapshot: WealthSnapshotViewData? { displayMode.snapshot }
    /// The Stichtag of a first snapshot that takes long (> 180 ms): the cards still show today's
    /// figures, so the banner says "loading" instead of naming them historical.
    private var pendingSnapshotDate: String? {
        guard showSlowLoading, loadingSnapshot, snapshotData == nil, snapshotError == nil else { return nil }
        return selectedDate
    }
    private var effectiveAccounts: [Account] {
        switch displayMode {
        case .live: model.allAccounts
        case .historical(let snap, _): snap.accounts
        case .failedHistorical: []
        }
    }
    private var effectiveClassified: [Int64: [ClassifiedAsset]] {
        switch displayMode {
        case .live: classified
        case .historical(let snap, _): snap.classified
        case .failedHistorical: [:]
        }
    }
    private var tangibleAccountIds: Set<Int64> { Set(model.allAccounts.map(\.id).filter { model.isTangible($0) }) }
    private func effectiveAssetItems(_ accountId: Int64) -> [AssetItem] {
        switch displayMode {
        case .live: model.assetItems(accountId)
        case .historical(let snap, _): snap.tangibleItems[accountId] ?? []
        case .failedHistorical: []
        }
    }
    /// Distributions and costs of the selected owner's depots (the activities are loaded for all
    /// owners): the twelve months up to the Stichtag, else up to today. Empty while the transactions
    /// of a depot archived since are not known: a sum without them would be too low.
    private var activeIncome: WealthIncome {
        let period = WealthIncome.period(stichtag: activeSnapshot?.date)
        let accounts = (activeSnapshot?.listedAccounts ?? model.allAccounts).filter(activeOwner.keeps)
        let ids = Set(WealthSummary(accounts: accounts, tangibleIds: tangibleAccountIds).depots.map(\.id))
        let archived = archivedSnapshotDepotIds
        guard archivedTransactions.covers(ids, archived: archived) else { return WealthIncome() }
        return WealthIncome.make(archivedTransactions.feed(securityTransactions, archived: archived), accountIds: ids,
                                 since: period.since, to: period.to)
    }
    /// Nothing behind `summary` (the shown tab of `owner`, with its shown positions) has a value on
    /// the Stichtag: its total is unknown, not 0,00 €. A liability the total leaves out (debts not
    /// deducted, no credit) is no known value.
    private func lacksAllData(_ summary: WealthSummary, assets: [Int64: [ClassifiedAsset]], owner: WealthOwnerFilter) -> Bool {
        activeSnapshot?.lacksAllData(summary, assets: assets, owner: owner, scope: scope, tangibleIds: tangibleAccountIds,
                                    includingLiabilities: includeLiabilities) ?? false
    }
    /// Gross-assets variant for the class-view total (negative debt never enters gross assets).
    private func lacksAllGrossData(_ summary: WealthSummary, assets: [Int64: [ClassifiedAsset]], owner: WealthOwnerFilter) -> Bool {
        activeSnapshot?.lacksAllGrossData(summary, assets: assets, owner: owner, scope: scope, tangibleIds: tangibleAccountIds) ?? false
    }
    @State private var coverageShown = false
    /// Year of the distributions page (nil: every year), at first the running one; its own, not the depot period.
    @State private var distributionYear: Int? = DistributionData.year(of: Date())
    @State private var distributionState = DistributionsState()

    @State private var ownerFilter = WealthOwnerFilter.all
    /// Built from the counted accounts of the shown day: on a Stichtag also from those archived since.
    private var ownerOptions: [WealthOwnerFilter] {
        let accounts = activeSnapshot?.listedAccounts ?? model.allAccounts
        let counted = WealthSummary(accounts: accounts, tangibleIds: tangibleAccountIds)
        return WealthOwnerFilter.options(for: WealthBucket.allCases.flatMap { counted.accounts($0) }
                                         + (showsDistributions ? foreignDepots(in: accounts) : []))
    }
    /// An owner that no longer exists (renamed, account archived) shows everybody.
    private var activeOwner: WealthOwnerFilter { ownerOptions.contains(ownerFilter) ? ownerFilter : .all }
    /// Everything the cards derive from accounts and positions, built once per render.
    private struct Derived {
        let tangibleIds: Set<Int64>
        /// Every live counted account: what is loaded.
        let allSummary: WealthSummary
        let coverageDepotIds: [Int64]
        let ownerOptions: [WealthOwnerFilter]
        /// An owner that no longer exists (renamed, account archived) shows everybody.
        let activeOwner: WealthOwnerFilter
        /// Live accounts of the selected owner, scoped to the active tab.
        /// Effective accounts of the selected owner (live or historical snapshot); everything below derives from this.
        let fullSummary: WealthSummary
        let selection: WealthAssetSelection
        /// Limited to the selected tab.
        let summary: WealthSummary
        let positions: [WealthPosition]
        /// Class view only: the rows of the selected tab, before the class filter.
        let classRows: [WealthClassRow]
        /// Live + archived `inHistory` accounts driving the historical charts (unaffected by Stichtag snapshots).
        let cashHistory: [Account]
        let depotHistory: [Account]
        /// What the Gesamtverlauf of "Alles" and the Sachwerte history load (live accounts, not the Stichtag).
        let historyIds: WealthHistoryIds
        /// The same lists in every currency, for the "Zusätzlich" line; empty without a foreign-currency account.
        let otherHistoryIds: WealthHistoryIds
    }
    private var derived: Derived {
        let liveAccounts = model.allAccounts
        let tangibleIds = Set(liveAccounts.map(\.id).filter { model.isTangible($0) })
        let allSummary = WealthSummary(accounts: liveAccounts, tangibleIds: tangibleIds)
        let coverageDepotIds = WealthSummary.coverageDepotIds(liveAccounts, tangibleIds: tangibleIds)
        let ownerOptions = self.ownerOptions
        let activeOwner = ownerOptions.contains(ownerFilter) ? ownerFilter : .all
        let liveOwnerAccounts = activeOwner == .all ? liveAccounts : liveAccounts.filter(activeOwner.keeps)
        let liveFullSummary = WealthSummary(accounts: liveOwnerAccounts, tangibleIds: tangibleIds)
        let liveScope = liveFullSummary.scoped(to: scope)
        let effectiveSource = effectiveAccounts
        let effectiveOwnerAccounts = activeOwner == .all ? effectiveSource : effectiveSource.filter(activeOwner.keeps)
        let fullSummary = WealthSummary(accounts: effectiveOwnerAccounts, tangibleIds: tangibleIds)
        let selection = WealthAssetSelection(summary: fullSummary, assets: effectiveClassified, hideDirectProperty: hideDirectProperty)
        let summary = selection.summary.scoped(to: scope)
        let rows = classMode
            ? WealthClassRow.make(selection.summary, assets: selection.assets, unvalued: activeSnapshot?.unvaluedTangibleItemIds ?? [])
                .filter { scope == .all || $0.scope == scope }
            : []
        let depots = selection.summary.depots
        let snapshot = activeSnapshot
        let cashHistory = (scope == .all || scope == .cash)
            ? WealthSummary.historyAccounts(in: liveOwnerAccounts, bucket: .cash)
            : []
        let depotHistory: [Account] = if scope == .securities {
            liveScope.depots + WealthSummary.historyAccounts(in: liveOwnerAccounts, bucket: .securities, tangibleIds: tangibleIds)
                .filter(\.isArchived)
        } else {
            []
        }
        let historyIds = { (any: Bool) in
            WealthHistoryIds.make(accounts: liveOwnerAccounts, depots: liveScope.depots, tangibleIds: tangibleIds,
                                  items: { model.assetItems($0) }, hiddenItems: hiddenPropertyItems(classified), anyCurrency: any)
        }
        let otherHistoryIds = scope == .all && liveOwnerAccounts.contains(where: { $0.inHistory && $0.currency != "EUR" })
            ? historyIds(true) : WealthHistoryIds()
        return Derived(tangibleIds: tangibleIds, allSummary: allSummary, coverageDepotIds: coverageDepotIds,
                       ownerOptions: ownerOptions, activeOwner: activeOwner,
                       fullSummary: fullSummary, selection: selection, summary: summary,
                       positions: WealthPosition.aggregate(depots.map { (selection.assets[$0.id] ?? []).map(\.holding) },
                                                           lacksQuantity: { snapshot?.lacksQuantity(depots[$0].id, $1) ?? false }),
                       classRows: rows, cashHistory: cashHistory, depotHistory: depotHistory,
                       historyIds: scope == .all || scope == .tangibles ? historyIds(false) : WealthHistoryIds(), otherHistoryIds: otherHistoryIds)
    }
    /// The selected donut slice of the account view, applied to the lists below it.
    struct SliceFilter {
        /// nil: nothing selected, or the selected slice is gone.
        var id: String?
        /// Slices shown by name; "Sonstige" stands for everything else.
        var named: Set<String> = []
        var isActive: Bool { id != nil }
        func keeps(_ candidate: String) -> Bool {
            guard let id else { return true }
            return id == "rest" ? !named.contains(candidate) : id == candidate
        }
        /// `alsoKept`: ids that filter without a slice of today (a series of the Gesamtverlauf whose class is 0 today).
        init(selected: String, slices: [WealthSlice], alsoKept: Set<String> = []) {
            guard alsoKept.contains(selected) || slices.contains(where: { $0.id == selected }) else { return }
            id = selected
            named = Set(slices.map(\.id)).subtracting(["rest"])
        }
    }

    /// The class filter in effect: the chart filters only while it is visible and draws a slice for the class.
    private func activeFilter(_ d: Derived) -> String {
        guard showsDiagrams, classMode, classFilter != "all" else { return "all" }
        return DepotComposition.effective(classFilter, among: sharedHoldingsScope
            ? DepotComposition.groups(heldAssets(d), mode: compositionMode.wrappedValue) : compositionSlices(d.summary, d))
    }

    var body: some View {
        let d = derived
        let s = d.summary
        let distributions = showsDistributions ? distributionsPage(d) : nil
        // account view only: the grouped view filters its own cards
        // a hidden donut filters nothing
        let historySeries: Set<String> = scope == .all && historyStyle == .split
            ? Set(WealthHistorySeries.allCases.filter { $0 != .liabilities }.map(\.rawValue)) : []
        let slice = SliceFilter(selected: classMode || !showsDiagrams ? "all" : classFilter, slices: classMode ? [] : slices(s, d).slices,
                                alsoKept: historySeries)
        return ScrollView {
            VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: ViewLayout.sectionSpacing) {
                band(s, d, distributions: distributions?.bandFigure(using: model))
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { bandHeight = $0 }
                #if os(iOS)
                WealthScopePicker().padding(.horizontal, 12)
                #endif
                if scope == .securities {
                    securitiesPagePicker
                        .padding(.horizontal, ViewLayout.controlInset).padding(.vertical, ViewLayout.sectionSpacing)
                }
            }
            headDiagram(s, d)
            VStack(spacing: 0) {
                filterStrip(s, d)
            }
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { filterHeight = $0 }
            // order on every page: head, composition, filters, history, figures, list (#3728); like main, the history sits below the composition
            VStack(alignment: .leading, spacing: 16) {
                if displayMode.showsBreakdown && !showsDistributions && offersPropertyToggle(d) {
                    let properties = directPropertyCount(d)
                    propertyHint(properties: properties, hidden: hideDirectProperty && properties > 0, debts: -min(s.liabilitiesCents, 0))
                }
                snapshotBanner
                if case .failedHistorical(let message) = displayMode {
                    snapshotFailedCard(message)
                }
                if !showsDistributions {
                    historyAndFigures(s, d)
                    wealthContent(s, d, slice: slice, showsBreakdown: displayMode.showsBreakdown)
                } else if displayMode.showsBreakdown {
                    distributions
                }
            }
            .padding(.vertical, 20)
            .padding(.horizontal, ViewLayout.controlInset)
            .frame(maxWidth: .infinity, alignment: .leading)
            }
            .onGeometryChange(for: Bool.self) { [textScale] in $0.size.width >= 740 * textScale } action: { wide = $0 }
        }
        .background(Theme.canvas)
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { viewportHeight = $0 }
        #if os(macOS)
        .background(WealthWindowAnchor { hostWindow.window = $0 })
        #endif
        // positions and transactions can change while the depot total stays the same: a finished
        // sync (last sync time per login) or a new balance date reloads them as well
        // loaded for all owners: switching the owner filters what is already there
        .task(id: positionsKey(d.allSummary) + ":\(model.assetClassificationVersion)") { await loadPositions(d.allSummary.depots + foreignDepots, tangibles: d.allSummary.tangibles) }
        .task(id: archivedTransactionsKey) { await loadArchivedTransactions() }
        #if os(macOS)
        .capturableSheet(isPresented: $coverageShown) { DepotHistoryCoverageSheet(accountIds: d.coverageDepotIds).environment(model) }
        #endif
        .capturableSheet(item: $editingClassification) { request in AssetClassificationSheet(request: request).environment(model) }
        .task(id: historyKey(d.cashHistory)) { await loadHistory(d.cashHistory.map(\.id)) }
        .task(id: depotHistoryKey(d.depotHistory)) { await loadDepotHistory(d.depotHistory.map(\.id)) }
        .task(id: wealthHistoryKey(d.historyIds) + "\(d.otherHistoryIds)") { await loadWealthHistory(d.historyIds, other: d.otherHistoryIds) }
        .task(id: snapshotTaskKey) { await loadSnapshot() }
        .onAppear {
            // (developer) `--demo-filter wealth:<slice id>`: a selected donut slice for screenshots
            if model.options.demoSheetName == "datenlage-vermoegen" { coverageShown = true } // (developer) coverage of all depots
            if let wanted = model.options.demoFilter, wanted.hasPrefix("wealth:") { classFilter = String(wanted.dropFirst(7)) }
            #if os(macOS)
            watchEscapeKey()
            #endif
        }
        #if os(macOS)
        .onDisappear { unwatchEscapeKey() }
        #endif
        .onChange(of: scope) { (classFilter, compositionFilter) = ("all", nil) }
        .onChange(of: ownerFilter) { (classFilter, compositionFilter) = ("all", nil) }
        .onChange(of: storedGrouping) { (classFilter, compositionFilter) = ("all", nil) }
        .onChange(of: cashGrouping) { classFilter = "all" }
        .onChange(of: hideDirectProperty) { classFilter = "all" }
        // "Nur Summe" has no series to pick: a picked one is lifted
        .onChange(of: historyStyle) { classFilter = WealthHistoryChoice.kept(classFilter, style: historyStyle, includeLiabilities: includeLiabilities) }
        .onChange(of: includeLiabilities) { classFilter = WealthHistoryChoice.kept(classFilter, style: historyStyle, includeLiabilities: includeLiabilities) }
        .onChange(of: hideUnclassifiedInChart) {
            if hideUnclassifiedInChart && classFilter == Self.unclassifiedKey { classFilter = "all" }
        }
    }

    @ViewBuilder
    private func wealthContent(_ s: WealthSummary, _ d: Derived, slice: SliceFilter, showsBreakdown: Bool) -> some View {
        let staleOpacity: Double = (showSlowLoading && displayMode.isStale) ? 0.75 : 1
        if classMode {
            if showsBreakdown {
                HStack {
                    Text(classHeading)
                        .appFont(.subheadline, weight: .semibold)
                    Spacer()
                    classTotal(d.classRows, allMissing: lacksAllGrossData(s, assets: d.selection.assets, owner: activeOwner))
                        .contentTransition(.numericText())
                }
                .opacity(staleOpacity)
                classCards(d)
                    .opacity(staleOpacity)
                if scope == .all { incomeCard.opacity(staleOpacity) }
            }
        }
        else {
            // "Alles": a slice is a whole section; in a tab it is one account or position
            let debtsOnly = classFilter == WealthHistorySeries.liabilities.rawValue
            let section = { (id: String) in scope != .all || !showsBreakdown || (slice.keeps(id) && !debtsOnly) }
            if scope == .all || scope == .cash, section("cash") {
                if showsBreakdown {
                    let missingCash = missingAccounts(in: .cash)
                    if scope == .cash && grouping == .accountKind {
                        // one card per kind with its subtotal; a slice keeps its kind
                        ForEach(s.cashByKind(includingMissing: missingCash).filter { slice.keeps($0.id) }, id: \.id) { group in
                            listCard(Text(group.title), total: group.cents, accounts: group.accounts,
                                     missingAccounts: group.missingAccounts, tint: Theme.inflow)
                                .opacity(staleOpacity)
                        }
                    } else {
                        let cash = scope == .cash ? s.cash.filter { slice.keeps($0.id.description) } : s.cash
                        let missing = scope == .cash ? missingCash.filter { slice.keeps($0.id.description) } : missingCash
                        listCard(Text("Cash"), total: cash.reduce(0) { $0 + $1.balanceCents }, accounts: cash,
                                 missingAccounts: missing, tint: Theme.inflow, showsTotal: scope != .cash || slice.isActive)
                            .opacity(staleOpacity)
                    }
                }
            }
            if showsBreakdown, scope == .all || scope == .securities, section("\(WealthBucket.securities)") {
                listCard(Text(WealthBucket.securities.title), total: s.cents(.securities), accounts: s.depots,
                         missingAccounts: missingAccounts(in: .securities), tint: Theme.invest, showsTotal: scope != .securities)
                    .opacity(staleOpacity)
                if scope == .all {
                    incomeCard.opacity(staleOpacity)
                    positionsCard(total: s.cents(.securities), positions: d.positions)
                        .opacity(staleOpacity)
                } else {
                    securitiesTable(d)
                        .opacity(staleOpacity)
                }
            }
            if showsBreakdown, scope == .all, section("\(WealthBucket.tangibles)") {
                let unvaluedTangibles = activeSnapshot?.unvaluedOnlyTangibleIds(s, assets: d.selection.assets) ?? []
                listCard(Text(WealthBucket.tangibles.title), total: s.cents(.tangibles), accounts: s.tangibles,
                         missingAccounts: missingAccounts(in: .tangibles), unknownAccountIds: unvaluedTangibles, tint: Theme.invest)
                    .opacity(staleOpacity)
            }
            if showsBreakdown, scope == .tangibles {
                tangiblesTable(s, d, totalInBand: bandTotal(s, d))
                    .opacity(staleOpacity)
            }
        }
        if showsBreakdown {
            let debtAccounts = classMode ? s.debtAccounts : s.liabilities
            let missingDebts = missingAccounts(in: .liabilities)
            if scope == .all && (!debtAccounts.isEmpty || !missingDebts.isEmpty) {
                if classMode {
                    Text(grossNote)
                        .appFont(.caption).foregroundStyle(Theme.secondary)
                        .opacity(staleOpacity)
                }
                listCard(Text("Verbindlichkeiten"), total: debtAccounts.reduce(0) { $0 + $1.balanceCents },
                         accounts: debtAccounts, missingAccounts: missingDebts, tint: Theme.negative)
                    .opacity(staleOpacity)
            }
            // the "Zusätzlich" line under the Gesamtverlauf replaces it only where it names every such account
            let lineCovers = showsDiagrams && !d.historyIds.isEmpty
                && WealthHistoryChoice.covers(s.foreignAccounts, ids: d.otherHistoryIds, histories: otherWealthHistory,
                                              on: selectedDate, includeLiabilities: includeLiabilities)
            if scope == .all && s.foreignCurrencyCount > 0 && !lineCovers {
                Text("\(s.foreignCurrencyCount) Konten in Fremdwährung sind nicht enthalten.")
                    .appFont(.caption).foregroundStyle(Theme.secondary)
                    .opacity(staleOpacity)
            }
        }
    }

    /// The history card and the figures of the tab, below the composition and the filters, above the list.
    /// Below the composition the history no longer shares the upper half of the window with the head.
    private static let historyMaxHeight: CGFloat = 220
    private var historyChartHeight: CGFloat {
        max(ChartArea.minHeight, min(Self.historyMaxHeight, ((viewportHeight / 2) - ChartArea.reserved * textScale).rounded(.down)))
    }

    @ViewBuilder
    private func historyAndFigures(_ s: WealthSummary, _ d: Derived) -> some View {
        if !compactWidth { todaysFigures(d) }
        Group { historyCards(s, d) }
            .environment(\.chartAreaHeight, historyChartHeight)
        if compactWidth { todaysFigures(d) }
    }

    @ViewBuilder
    private func historyCards(_ s: WealthSummary, _ d: Derived) -> some View {
        switch scope {
        case .securities: securitiesHistoryCard(d)
        case .all where !d.historyIds.isEmpty && showsDiagrams: wealthHistoryCard(s, d)
        case .tangibles where !d.historyIds.items.isEmpty && showsDiagrams: tangiblesHistoryCard
        case .cash where !d.cashHistory.isEmpty && showsDiagrams: cashHistoryCard(d.cashHistory.map(\.id))
        default: EmptyView()
        }
    }

    private func snapshotFailedCard(_ message: String) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Label("Historischer Stand konnte nicht geladen werden.", systemImage: "exclamationmark.triangle.fill")
                .appFont(.callout, weight: .semibold).foregroundStyle(Theme.warning)
            Text(message)
                .appFont(.caption).foregroundStyle(Theme.secondary)
            HStack(spacing: 10) {
                Button("Erneut versuchen") { snapshotRetryToken += 1 }
                    .buttonStyle(.bordered).controlSize(.small)
                Button("Zurück zu heute") { resetSnapshot() }
                    .buttonStyle(.borderedProminent).controlSize(.small)
                    #if os(iOS)
                    .keyboardShortcut(editingClassification == nil ? .cancelAction : nil)
                    #endif
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .card(padding: 20)
    }

    // MARK: Stichtag banner & snapshot loading

    private func selectSnapshotDate(_ isoDate: String) {
        let next = WealthSnapshotViewData.toggleSelection(clicked: isoDate, current: selectedDate)
        if next == nil {
            resetSnapshot()
        } else {
            selectedDate = next
        }
    }

    private func selectSnapshotRange(_ start: Date, _ last: Date) {
        let next = WealthSnapshotViewData.toggleRangeSelection(
            start: DateText.iso(start), last: DateText.iso(last), current: selectedDate)
        if next == nil {
            resetSnapshot()
        } else {
            selectedDate = next
        }
    }

    private func resetSnapshot() {
        withAnimation(.easeInOut(duration: 0.22)) {
            selectedDate = nil
            snapshotData = nil
            snapshotError = nil
            loadingSnapshot = false
            showSlowLoading = false
        }
    }

    #if os(macOS)
    /// Esc resets an active Stichtag without stealing focus from search/text inputs, sheets, popovers
    /// or other windows (Settings, Help, Panels). Chart-focused Esc is handled by `BalanceChart.onEscape`.
    private func watchEscapeKey() {
        guard escapeMonitor == nil else { return }
        escapeMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            guard event.keyCode == 53,
                  event.modifierFlags.intersection([.command, .option, .control, .shift]).isEmpty,
                  selectedDate != nil || (scope == .all && classFilter != "all"),
                  editingClassification == nil,
                  !model.chartHasKeyboardFocus,
                  let targetWindow = hostWindow.window,
                  let window = event.window,
                  window === targetWindow,
                  window.isKeyWindow,
                  window.attachedSheet == nil,
                  !(window is NSPanel),
                  !window.className.contains("Popover"),
                  !(window.firstResponder is NSText)
            else { return event }
            classFilter = "all"
            resetSnapshot()
            return nil
        }
    }

    private func unwatchEscapeKey() {
        if let escapeMonitor { NSEvent.removeMonitor(escapeMonitor) }
        escapeMonitor = nil
    }
    #endif

    private var snapshotTaskKey: WealthSnapshotTaskKey {
        WealthSnapshotTaskKey.make(selectedDate: selectedDate, model: model, syncStamp: syncStamp, retryToken: snapshotRetryToken)
    }

    private func loadSnapshot() async {
        guard let target = selectedDate else {
            snapshotData = nil
            loadingSnapshot = false
            showSlowLoading = false
            snapshotError = nil
            return
        }
        snapshotError = nil
        loadingSnapshot = true
        let slowTask = Task {
            try? await Task.sleep(for: .milliseconds(180))
            guard !Task.isCancelled, selectedDate == target, loadingSnapshot else { return }
            withAnimation(.easeInOut(duration: 0.15)) { showSlowLoading = true }
        }
        defer { slowTask.cancel() }
        do {
            let loaded = try await WealthSnapshotViewData.load(date: target, from: model)
            guard !Task.isCancelled, selectedDate == target else { return }
            slowTask.cancel()
            withAnimation(.easeInOut(duration: 0.22)) {
                if let loaded {
                    snapshotData = loaded
                    snapshotError = nil
                } else {
                    snapshotData = nil
                    snapshotError = String(localized: "Tresor ist derzeit gesperrt oder nicht verfügbar.")
                }
                loadingSnapshot = false
                showSlowLoading = false
            }
        } catch {
            guard !Task.isCancelled, selectedDate == target else { return }
            slowTask.cancel()
            withAnimation(.easeInOut(duration: 0.22)) {
                snapshotData = nil
                loadingSnapshot = false
                showSlowLoading = false
                snapshotError = error.localizedDescription
            }
        }
    }

    /// VoiceOver hint of the cash chart: the keys on the Mac, the swipe and the named action on iOS.
    private static var stichtagAccessibilityHint: String {
        #if os(iOS)
        String(localized: "Nach oben oder unten streichen wählt einen Tag, die Aktion „Diesen Tag als Stichtag wählen“ setzt ihn als Stichtag.")
        #else
        String(localized: "Pfeiltasten wählen einen Tag, Eingabe setzt ihn als Stichtag.")
        #endif
    }

    private func missingAccounts(in bucket: WealthBucket) -> [Account] {
        activeSnapshot?.visibleMissingAccounts(owner: activeOwner, scope: .all, tangibleIds: tangibleAccountIds, bucket: bucket) ?? []
    }

    @ViewBuilder
    private var snapshotBanner: some View {
        // "Stand am …" only once a historical snapshot is loaded (never above live figures),
        // keyed to `shown.date` so switching A -> B stays completely stable until B arrives.
        if let shown = activeSnapshot {
            let shownDate = shown.date
            let tangibles = tangibleAccountIds
            let missing = shown.visibleMissingAccounts(owner: activeOwner, scope: scope, tangibleIds: tangibles)
            let unitemized = shown.visibleUnitemizedDepots(owner: activeOwner, scope: scope, tangibleIds: tangibles)
            let partial = shown.visiblePartiallyItemizedDepots(owner: activeOwner, scope: scope, tangibleIds: tangibles)
            let unvalued = shown.visiblePartiallyValuedTangibles(owner: activeOwner, scope: scope, tangibleIds: tangibles)
            snapshotBannerFrame(VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 10) {
                    Image(systemName: "calendar.badge.clock")
                        .foregroundStyle(Theme.accent)
                    Text("Stand am \(DateText.medium(shownDate))")
                        .appFont(.callout, weight: .semibold)
                        .contentTransition(.numericText())
                    if showSlowLoading && loadingSnapshot {
                        ProgressView().controlSize(.small)
                    }
                    Spacer(minLength: 8)
                    Button {
                        resetSnapshot()
                    } label: {
                        Label("Zurück zu heute", systemImage: "arrow.uturn.backward")
                            .appFont(.caption, weight: .semibold)
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                    .help("Zurück zum heutigen Stand (Esc)")
                    #if os(iOS)
                    .keyboardShortcut(editingClassification == nil ? .cancelAction : nil)
                    #endif
                }
                if showSlowLoading && displayMode.isStale {
                    Text("Zeigt noch Stand am \(DateText.medium(shownDate)) …")
                        .appFont(.caption2).foregroundStyle(Theme.secondary)
                }
                if !missing.isEmpty {
                    HStack(alignment: .top, spacing: 6) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .foregroundStyle(Theme.warning)
                            .appFont(.caption)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(missing.count == 1
                                 ? String(localized: "Für 1 Konto lagen am \(DateText.medium(shownDate)) keine historischen Daten vor (nicht in den Summen enthalten):")
                                 : String(localized: "Für \(missing.count) Konten lagen am \(DateText.medium(shownDate)) keine historischen Daten vor (nicht in den Summen enthalten):"))
                                .appFont(.caption).foregroundStyle(Theme.warning)
                            Text(missing.map(\.name).joined(separator: ", "))
                                .sensitive()
                                .appFont(.caption2).foregroundStyle(Theme.secondary)
                        }
                    }
                }
                if !unitemized.isEmpty {
                    HStack(alignment: .top, spacing: 6) {
                        Image(systemName: "info.circle")
                            .foregroundStyle(Theme.secondary)
                            .appFont(.caption)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(unitemized.count == 1
                                 ? String(localized: "Für 1 Depot liegen am \(DateText.medium(shownDate)) nur Gesamtwerte ohne Einzelpositionen vor:")
                                 : String(localized: "Für \(unitemized.count) Depots liegen am \(DateText.medium(shownDate)) nur Gesamtwerte ohne Einzelpositionen vor:"))
                                .appFont(.caption).foregroundStyle(Theme.secondary)
                            Text(unitemized.map(\.name).joined(separator: ", "))
                                .sensitive()
                                .appFont(.caption2).foregroundStyle(Theme.secondary)
                        }
                    }
                }
                if !partial.isEmpty {
                    HStack(alignment: .top, spacing: 6) {
                        Image(systemName: "info.circle")
                            .foregroundStyle(Theme.secondary)
                            .appFont(.caption)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(partial.count == 1
                                 ? String(localized: "Für 1 Depot sind die Positionsdaten am \(DateText.medium(shownDate)) unvollständig (Abweichung zum Gesamtwert):")
                                 : String(localized: "Für \(partial.count) Depots sind die Positionsdaten am \(DateText.medium(shownDate)) unvollständig (Abweichung zum Gesamtwert):"))
                                .appFont(.caption).foregroundStyle(Theme.secondary)
                            Text(partial.map(\.name).joined(separator: ", "))
                                .sensitive()
                                .appFont(.caption2).foregroundStyle(Theme.secondary)
                        }
                    }
                }
                if !unvalued.isEmpty {
                    HStack(alignment: .top, spacing: 6) {
                        Image(systemName: "info.circle")
                            .foregroundStyle(Theme.secondary)
                            .appFont(.caption)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(unvalued.count == 1
                                 ? String(localized: "Für 1 Sachwerte-Konto fehlt am \(DateText.medium(shownDate)) die Bewertung einzelner Sachwerte (ohne Wert in den Summen):")
                                 : String(localized: "Für \(unvalued.count) Sachwerte-Konten fehlt am \(DateText.medium(shownDate)) die Bewertung einzelner Sachwerte (ohne Wert in den Summen):"))
                                .appFont(.caption).foregroundStyle(Theme.secondary)
                            Text(unvalued.map(\.name).joined(separator: ", "))
                                .sensitive()
                                .appFont(.caption2).foregroundStyle(Theme.secondary)
                        }
                    }
                }
            })
        } else if let pending = pendingSnapshotDate {
            // a slow first load: the banner names what is on its way, the cards still show today
            snapshotBannerFrame(VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text("Stand am \(DateText.medium(pending)) wird geladen …")
                        .appFont(.callout, weight: .semibold)
                    Spacer(minLength: 8)
                    Button {
                        resetSnapshot()
                    } label: {
                        Label("Zurück zu heute", systemImage: "arrow.uturn.backward")
                            .appFont(.caption, weight: .semibold)
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .help("Zurück zum heutigen Stand (Esc)")
                    #if os(iOS)
                    .keyboardShortcut(editingClassification == nil ? .cancelAction : nil)
                    #endif
                }
                Text("Die Ansicht zeigt bis dahin den heutigen Stand.")
                    .appFont(.caption2).foregroundStyle(Theme.secondary)
            })
        }
    }

    /// The frame of the Stichtag banner, shared with its loading state.
    private func snapshotBannerFrame(_ content: some View) -> some View {
        content
            .padding(.horizontal, 14).padding(.vertical, 10)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.accent.opacity(0.08), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Theme.accent.opacity(0.35), lineWidth: 1))
            .transition(.opacity.combined(with: .move(edge: .top)))
    }

    // MARK: distributions

    private var showsDistributions: Bool { scope == .securities && model.wealthShowsDistributions }

    /// "Bestand" or "Ausschüttungen" in the securities tab, like the tabs of a depot.
    @ViewBuilder
    private var securitiesPagePicker: some View {
        let selection = Binding(get: { model.wealthShowsDistributions }, set: { model.wealthShowsDistributions = $0 })
        #if os(iOS)
        MobileScopePicker(title: "Seite", values: [false, true], selection: selection) {
            Text($0 ? "Ausschüttungen" : "Bestand")
        }
        #else
        Picker("Seite", selection: selection) {
            Text("Bestand").tag(false)
            Text("Ausschüttungen").tag(true)
        }
        .pickerStyle(.segmented).labelsHidden().fixedSize()
        #endif
    }

    /// Counted depots in another currency: in no total, but the distributions page needs their positions.
    private var foreignDepots: [Account] { foreignDepots(in: model.allAccounts) }
    private func foreignDepots(in accounts: [Account]) -> [Account] {
        let ids = Set(WealthSummary.coverageDepotIds(accounts, tangibleIds: tangibleAccountIds))
        return accounts.filter { ids.contains($0.id) && $0.inTotal && $0.currency != "EUR" }
    }
    /// Depots of the Stichtag archived since: the distributions page needs their transactions.
    private var archivedSnapshotDepotIds: [Int64] {
        activeSnapshot?.archivedDepots(live: model.allAccounts, tangibleIds: tangibleAccountIds).map(\.id) ?? []
    }
    private var archivedTransactionsKey: String {
        let ids = archivedSnapshotDepotIds
        return ids.isEmpty ? "" : ids.map(String.init).joined(separator: ",") + "|\(model.vaultRevision)|" + syncStamp
    }
    private func loadArchivedTransactions() async {
        let ids = archivedSnapshotDepotIds
        guard !ids.isEmpty else { return }
        let loaded = try? await model.vaultOffMain { vault in
            Dictionary(uniqueKeysWithValues: ids.compactMap { id in (try? vault.listSecurityTransactions(accountId: id)).map { (id, $0) } })
        }
        guard !Task.isCancelled else { return }
        archivedTransactions.byDepot = (loaded ?? nil) ?? [:]
    }

    /// The depots of the page, in any currency (amounts stay apart), as of the Stichtag if one is shown.
    private func distributionDepots(_ d: Derived) -> [Account] {
        let accounts = activeSnapshot.map { $0.accounts + $0.missingAccounts } ?? model.allAccounts.filter { $0.archivedUnix == nil }
        let depotIds = Set(WealthSummary.coverageDepotIds(accounts.map { var a = $0; a.archivedUnix = nil; return a },
                                                          tangibleIds: tangibleAccountIds))
        return accounts.filter { depotIds.contains($0.id) && $0.inTotal && (d.activeOwner == .all || d.activeOwner.keeps($0)) }
    }

    private func distributionsPage(_ d: Derived) -> DistributionsView {
        let depots = distributionDepots(d)
        let archived = archivedSnapshotDepotIds
        let transactions = archivedTransactions.feed(securityTransactions, archived: archived)
        // no yield before the transactions of the archived depots are known
        let complete = archivedTransactions.covers(Set(depots.map(\.id)), archived: archived)
            && DistributionYield.positionsCover(depots.map { ($0.id, $0.balanceCents) }, positions: effectiveClassified,
                                                transactions: transactions, stichtag: activeSnapshot?.date,
                                                incomplete: Set(((activeSnapshot?.partiallyItemizedDepots ?? []) + depots.filter(\.balanceUnknown)).map(\.id)))
        return DistributionsView(page: .wealth, depots: depots, stamp: DistributionData.revision(of: transactions),
                                 until: activeSnapshot?.date,
                                 assets: complete ? depots.flatMap { effectiveClassified[$0.id] ?? [] } : [],
                                 state: distributionState, listsSilent: true, wide: wide, valueInBand: true, yearPick: $distributionYear)
    }

    // MARK: owner filter

    /// One chip per owner with that owner's share of the shown total; hidden while there is nobody to tell apart.
    @ViewBuilder
    private func ownerButtons(_ d: Derived) -> some View {
        let options = d.ownerOptions
        if !options.isEmpty {
            let selected = d.activeOwner
            // Reflect the global switches in every tooltip, regardless of who holds real estate.
            let allOwned = WealthSummary(accounts: effectiveAccounts, tangibleIds: d.tangibleIds)
            let hasDirectProperty = WealthAssetSelection(summary: allOwned, assets: effectiveClassified, hideDirectProperty: false).directPropertyCount > 0
            let help = scope == .all
                ? scope.totalLabel(includingLiabilities: includeLiabilities, propertyHidden: hideDirectProperty && hasDirectProperty)
                : scope.title
            ForEach(options, id: \.self) { option in
                // the same figure as the summary card would show for this owner: it follows
                // the tab and the property switch, so the chips split what is on screen
                let accounts = effectiveAccounts.filter(option.keeps)
                let owned = WealthSummary(accounts: accounts, tangibleIds: d.tangibleIds)
                let selection = WealthAssetSelection(summary: owned, assets: effectiveClassified, hideDirectProperty: hideDirectProperty)
                let shown = selection.summary.scoped(to: scope)
                let total = shown.netCents(includingLiabilities: includeLiabilities)
                // nothing of this owner has a value on the Stichtag: no figure, not 0,00 €
                let noData = lacksAllData(shown, assets: selection.assets, owner: option)
                Button { ownerFilter = option } label: {
                    VStack(alignment: .leading, spacing: 1) {
                        Group {
                            switch option {
                            case .all: Text("Alle")
                            case .unassigned: Text("Ohne Inhaber")
                            case .owner(let name): Text(verbatim: name).sensitive()
                            }
                        }
                        .appFont(.callout, weight: .semibold)
                        if showsOwnerTotals && (option != selected || showsDistributions) {
                            Text(noData ? String(localized: "Keine Daten")
                                 : shown.unknownNet(includingLiabilities: includeLiabilities) ? "—" : Money.format(total))
                                .sensitive(.amounts)
                                .appFont(.caption).foregroundStyle(Theme.secondary).monospacedDigit()
                                .contentTransition(.numericText())
                        }
                    }
                    .padding(.horizontal, 12).padding(.vertical, 7)
                    #if os(iOS)
                    .mobileTouchTarget()
                    #endif
                    .background(option == selected ? Theme.accent.opacity(0.14) : Theme.neutralTile,
                                in: RoundedRectangle(cornerRadius: 9))
                    .overlay {
                        RoundedRectangle(cornerRadius: 9)
                            .stroke(option == selected ? Theme.accent : .clear, lineWidth: 1)
                    }
                    .contentShape(RoundedRectangle(cornerRadius: 9))
                }
                .buttonStyle(.plain)
                .help(help)
                .accessibilityAddTraits(option == selected ? .isSelected : [])
            }
        }
    }

    /// The chips' figures are depot values: on the iPhone's Ausschüttungen page they only crowd the head.
    private var showsOwnerTotals: Bool {
        #if os(iOS)
        !(showsDistributions && UIDevice.current.userInterfaceIdiom == .phone)
        #else
        true
        #endif
    }

    private struct HistoryTaskKey: Equatable {
        let cash: [WealthSnapshotViewData.AccountFingerprint]
        let inHistory: [Bool]
        let days: Int
        let offlineRevision: Int
        let totalsVersion: Int
        let vaultRevision: Int
        let syncStamp: String
    }

    /// Late bookings, archive changes or exclusion switches reload the history.
    private func historyKey(_ accounts: [Account]) -> HistoryTaskKey {
        // (with the opening balance and its date: the chart starts where a computed balance is known)
        HistoryTaskKey(cash: WealthSnapshotViewData.accountsFingerprint(accounts),
                       inHistory: accounts.map(\.inHistory),
                       days: historyDays, offlineRevision: model.offlineStore.changeRevision,
                       totalsVersion: model.totalsVersion, vaultRevision: model.vaultRevision,
                       syncStamp: syncStamp)
    }

    private var syncStamp: String {
        model.connections.map { "\($0.id):\($0.lastSyncUnix ?? 0)" }.joined(separator: ",")
    }

    private func positionsKey(_ s: WealthSummary) -> String {
        let depots = (s.depots + foreignDepots + s.tangibles).map { "\($0.id):\($0.balanceCents):\($0.balanceDate)" }.joined(separator: ",")
        return depots + "|" + syncStamp
    }

    /// Keep the chart mounted while a Stichtag loads, so the selected point remains highlighted.
    @ViewBuilder
    private func securitiesHistoryCard(_ d: Derived) -> some View {
        let currencies = d.depotHistory.map(\.currency)
        if hasDepotChart(d) {
            AssetValueChart(content: depotChartContent, currency: DepotValueHistory.chartCurrency(currencies),
                            excludedNote: DepotValueHistory.excludedNote(currencies),
                            showCoverage: offersCoverage(d) ? { coverageShown = true } : nil,
                            selectedDate: selectedDate,
                            onSelect: { selectSnapshotDate($0) },
                            // the two-line figures above it
                            givesBack: compactWidth ? 0 : 14 * textScale)
        }
    }

    /// The "Datenlage" exists on the Mac only.
    private func offersCoverage(_ d: Derived) -> Bool {
        #if os(macOS)
        !d.coverageDepotIds.isEmpty
        #else
        false
        #endif
    }

    private func bandTotal(_ s: WealthSummary, _ d: Derived) -> Int64? {
        guard displayMode.showsBreakdown, !showsDistributions,
              !lacksAllData(s, assets: d.selection.assets, owner: activeOwner) else { return nil }
        return s.netCents(includingLiabilities: includeLiabilities)
    }

    /// The band: „Vermögen“, the shown tab's total and one line about it (`docs/KOPFBAND_UI.md`).
    private func band(_ s: WealthSummary, _ d: Derived, distributions: BandFigure?) -> some View {
        let total = bandTotal(s, d)
        let properties = hideDirectProperty && directPropertyCount(d) > 0
        let extra: String? = switch scope {
        case .securities where showsDistributions: nil
        case .all:
            String(localized: "Werte \(s.unknownGross ? "—" : Money.format(max(s.grossCents, 0))) · Schulden \(s.unknownLiabilities ? "—" : Money.format(min(s.liabilitiesCents, 0)))")
        case .securities where isHistorical: DepotKPIs.gainLine(heldAssets(d), currency: "EUR")
        case .tangibles: String(localized: "\(tangibleRows(s).count) Positionen")
        default: nil
        }
        return ViewBand {
            let title = scope.bandTitle(distributions: showsDistributions)
            Text(title)
                .lineLimit(1)
                .accessibilityIdentifier("wealth.band.title")
                .accessibilityLabel(Text(title.replacingOccurrences(of: " –", with: ",")))
        } value: {
            if showsDistributions, let distributions, displayMode.showsBreakdown {
                Text(distributions.value).sensitive(.amounts).contentTransition(.numericText())
            } else if !showsDistributions && displayMode.showsBreakdown {
                let unknown = total != nil && s.unknownNet(includingLiabilities: includeLiabilities)
                let shown = unknown ? "—" : total.map { Money.format($0) } ?? String(localized: "Keine Daten")
                Text(shown)
                    .accessibilityLabel(Text(verbatim: unknown ? String(localized: "Saldo unbekannt") : shown))
                    .sensitive(.amounts)
                    .contentTransition(.numericText())
            }
        } caption: {
            if showsDistributions {
                if let distributions, displayMode.showsBreakdown { Text(distributions.caption) }
            } else {
                Text(scope.totalLabel(includingLiabilities: includeLiabilities, propertyHidden: properties))
            }
        } extra: {
            if let extra, total != nil { Text(extra).sensitive(.amounts) }
        }
    }

    private func hasDepotChart(_ d: Derived) -> Bool {
        showsDiagrams && !d.depotHistory.isEmpty
    }

    /// The band, chart and filters share half the viewport. The view switches keep their own space.
    @ViewBuilder
    private func headDiagram(_ s: WealthSummary, _ d: Derived) -> some View {
        if displayMode.showsBreakdown && showsDiagrams && !showsDistributions {
            let inset = ViewLayout.sectionSpacing
            let available = max(0, (viewportHeight / 2).rounded(.down) - bandHeight - filterHeight - inset)
            let maximum = chartAreaHeight
            ScrollView {
                compositionColumn(s, d)
                    .headDiagram()
                    .environment(\.chartAreaHeight, min(maximum, max(ChartArea.minHeight, available - compositionControlsHeight)))
                    .environment(\.compositionTotalInBand, scope == .all ? nil : bandTotal(s, d))
                    .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { compositionHeight = $0 }
            }
            .frame(height: min(available, compositionHeight))
            .accessibilityIdentifier("wealth.diagram")
            .opacity(showSlowLoading && displayMode.isStale ? 0.75 : 1)
            .padding(.horizontal, ViewLayout.controlInset).padding(.top, inset)
        }
    }

    /// Owners and controls that change the figures stay available without the diagram.
    @ViewBuilder
    private func filterStrip(_ s: WealthSummary, _ d: Derived) -> some View {
        let offerPropertySwitch = displayMode.showsBreakdown && !showsDistributions && offersPropertyToggle(d)
        let offerDebtSwitch = displayMode.showsBreakdown && !showsDistributions && !s.debtAccounts.isEmpty
        // with the chart, its card brings the period and the "Datenlage"
        let withoutChart = scope == .securities && !showsDistributions && !hasDepotChart(d)
        let offerPeriod = withoutChart
        let offerOwners = displayMode.showsBreakdown && !d.ownerOptions.isEmpty
        // with the diagram, the composition card above brings the grouping; without it, the Sachwerte keep it here
        let offerGrouping = displayMode.showsBreakdown && scope == .tangibles && !showsDiagrams
        if offerOwners || offerDebtSwitch || offerPropertySwitch || offerPeriod || offerGrouping {
            #if os(iOS)
            VStack(alignment: .leading, spacing: 0) {
                if offerOwners {
                    ScrollView(.horizontal) {
                        HStack(spacing: 8) { ownerButtons(d) }
                            .padding(.horizontal, ViewLayout.sectionInset).padding(.top, 4)
                    }
                    .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
                    .scrollIndicators(.hidden)
                    .accessibilityLabel("Inhaber")
                }
                if offerDebtSwitch || offerPropertySwitch || offerPeriod || offerGrouping {
                    ScrollView(.horizontal) {
                        HStack(spacing: 4) {
                            if offerDebtSwitch { liabilitiesToggle }
                            if offerPropertySwitch { propertyToggle }
                            if offerPeriod { PeriodMenuButton(forDepot: true) }
                            if offerGrouping {
                                groupingPicker(compact: true).mobileTouchTarget().accessibilityIdentifier("wealth.grouping")
                            }
                        }
                        .fixedSize(horizontal: true, vertical: false)
                        .padding(.horizontal, ViewLayout.sectionInset)
                    }
                    .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
                    .scrollIndicators(.hidden)
                }
            }
            .background(Theme.accent.opacity(0.1))
            .accessibilityIdentifier("wealth.filters")
            #else
            HStack(alignment: .center, spacing: 12) {
                if offerOwners {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) { ownerButtons(d) }
                    }
                    .accessibilityLabel("Inhaber")
                }
                if !offerOwners { Spacer(minLength: 0) }
                if offerPeriod { PeriodMenuButton(forDepot: true) }
                #if os(macOS)
                if withoutChart, offersCoverage(d) { coverageButton }
                #endif
                if offerGrouping { groupingPicker(compact: true) }
                if offerDebtSwitch || offerPropertySwitch {
                    VStack(alignment: .leading, spacing: 4) {
                        if offerDebtSwitch { liabilitiesToggle }
                        if offerPropertySwitch { propertyToggle }
                    }
                    .fixedSize(horizontal: false, vertical: true)
                    .layoutPriority(1)
                }
            }
            .flatSection(vertical: 8)  // brings the shared side inset itself
            .background(Theme.accent.opacity(0.1))
            .padding(.top, ViewLayout.sectionSpacing)
            #endif
        }
    }

    #if os(macOS)
    private var coverageButton: some View {
        Button { coverageShown = true } label: {
            Label("Datenlage …", systemImage: "calendar.badge.checkmark").lineLimit(1)
        }
        .buttonStyle(.borderless)
        .help("Zeigt, für welche Tage der Wertverlauf Werte hat und wo Lücken sind")
        .appFont(.caption).foregroundStyle(Theme.secondary)
    }
    #endif

    private func directPropertyCount(_ d: Derived) -> Int {
        switch scope {
        case .all: d.selection.directPropertyCount
        case .securities: d.selection.directProperty[.securities] ?? 0
        case .tangibles: d.selection.directProperty[.tangibles] ?? 0
        case .cash: 0
        }
    }

    private func offersPropertyToggle(_ d: Derived) -> Bool {
        directPropertyCount(d) > 0 || (scope != .cash && scope != .securities && !d.fullSummary.tangibles.isEmpty)
    }

    private var liabilitiesToggle: some View {
        #if os(macOS)
        Toggle("Kredite und Karten abziehen", isOn: $includeLiabilities)
            .toggleStyle(.checkbox).appFont(.callout)
        #else
        Toggle(isOn: $includeLiabilities) {
            Text("Kredite & Karten abziehen").accessibilityLabel("Kredite und Karten abziehen")
        }
        .toggleStyle(WealthCheckbox()).appFont(.caption)
        #endif
    }

    private var propertyToggle: some View {
        #if os(macOS)
        Toggle("Direkt gehaltene Immobilien ausblenden", isOn: $hideDirectProperty)
            .toggleStyle(.checkbox).appFont(.callout)
        #else
        Toggle(isOn: $hideDirectProperty) {
            Text("Immobilien ausblenden").accessibilityLabel("Direkt gehaltene Immobilien ausblenden")
        }
        .toggleStyle(WealthCheckbox()).appFont(.caption)
        #endif
    }

    @ViewBuilder
    private func propertyHint(properties: Int, hidden: Bool, debts: Int64) -> some View {
        if properties == 0 {
            Text("Gilt für Positionen mit Anlageklasse Immobilien und Instrument Direktbesitz.")
                .appFont(.caption2).foregroundStyle(Theme.secondary)
        } else if hidden && scope == .all && includeLiabilities && debts > 0 {
            // no loan is tied to a property: say so instead of showing a silent, too low figure
            Label("Immobilien sind ausgeblendet, ihre Kredite aber weiterhin abgezogen. Ohne „Kredite und Karten abziehen“ bleibt der Wert vergleichbar.",
                  systemImage: "exclamationmark.triangle.fill")
                .appFont(.caption2).foregroundStyle(Theme.warning)
        } else if hidden {
            Text("Immobilien sind aus dieser Ansicht ausgeblendet.")
                .appFont(.caption2).foregroundStyle(Theme.secondary)
        }
    }

    // MARK: composition donut

    private func slices(_ s: WealthSummary, _ d: Derived) -> (title: String, slices: [WealthSlice]) {
        if classMode {
            return (String(localized: "Zusammensetzung"), groups(d.classRows).map { group, rows in
                WealthSlice(id: group.key, label: group.title, cents: rows.reduce(0) { $0 + $1.cents },
                            color: group.unclassified ? Theme.secondary : WealthPalette.color(group.order))
            })
        }
        switch scope {
        case .all:
            // one fixed colour per bucket, so the legend colours never collide
            let colors: [WealthBucket: Color] = [.securities: WealthPalette.color(0), .tangibles: WealthPalette.color(2)]
            var out = [WealthSlice(id: "cash", label: String(localized: "Cash"), cents: s.cashCents, color: WealthPalette.color(1))]
            for b in WealthBucket.assetBuckets {
                out.append(WealthSlice(id: "\(b)", label: bucketLabel(b), cents: s.cents(b), color: colors[b] ?? WealthPalette.color(6)))
            }
            // a positive card balance is an asset too, so the donut adds up to the assets bar
            out.append(WealthSlice(id: "credit", label: String(localized: "Kartenguthaben"), cents: s.creditCents, color: WealthPalette.color(3)))
            return (String(localized: "Zusammensetzung"), out.filter { $0.cents > 0 })
        case .cash:
            if grouping == .accountKind {
                return (String(localized: "Cash nach Kontoart"), top(s.cashByKind.map { ($0.id, $0.title, $0.cents) }))
            }
            return (String(localized: "Cash nach Konto"), top(s.cash.map { ($0.id.description, $0.name, $0.balanceCents) }))
        case .securities:
            // securities only: no accounts or tangibles mixed into the positions
            // depots that only report a total (no positions): visible remainder, not 100 % of the known part
            let rest = s.cents(.securities) - d.positions.reduce(0) { $0 + $1.valueCents }
            var parts = top(d.positions.map { ($0.id, $0.name, $0.valueCents) })
            if rest > 0 {
                parts.append(WealthSlice(id: "uncovered", label: String(localized: "Ohne Positionsdaten"), cents: rest, color: Theme.neutralTile))
            }
            return (String(localized: "Wertpapiere nach Position"), parts)
        case .tangibles:
            return (String(localized: "Sachwerte nach Position"),
                    top(tangibleRows(s).map { ($0.id, $0.name, $0.valueCents) }))
        }
    }

    /// Both dimensions name their gap the same way.
    private static let unclassifiedKey = AssetClass.unclassified.key

    /// The rows of each group of the active grouping, in the fixed order of its dimension.
    private func groups(_ rows: [WealthClassRow]) -> [(group: WealthGroup, rows: [WealthClassRow])] {
        Dictionary(grouping: rows) { $0.group(by: grouping) }
            .sorted { $0.key.order < $1.key.order }
            .map { (group: $0.key, rows: $0.value) }
    }

    private func bucketLabel(_ b: WealthBucket) -> String {
        switch b {
        case .cash: String(localized: "Cash")
        case .securities: String(localized: "Wertpapiere")
        case .tangibles: String(localized: "Sachwerte")
        case .liabilities: String(localized: "Verbindlichkeiten")
        }
    }

    /// Largest seven, the rest folded into "Sonstige".
    private func top(_ rows: [(String, String, Int64)]) -> [WealthSlice] {
        let sorted = rows.filter { $0.2 > 0 }.sorted { $0.2 > $1.2 }
        var out = sorted.prefix(7).enumerated().map { WealthSlice(id: $1.0, label: $1.1, cents: $1.2, color: WealthPalette.color($0)) }
        let rest = sorted.dropFirst(7).reduce(Int64(0)) { $0 + $1.2 }
        if rest > 0 { out.append(WealthSlice(id: "rest", label: String(localized: "Sonstige"), cents: rest, color: WealthPalette.rest)) }
        return out
    }

    /// What the card of "Alles" and "Cash" draws.
    private func compositionSlices(_ s: WealthSummary, _ d: Derived) -> [DepotSlice] {
        // Only the cash tab "Nach Konto" names single accounts, and account names are personal.
        // The names of account kinds are not (Cash never has a class view, so `classMode` is no factor).
        let personal = scope == .cash && grouping == .account
        return slices(s, d).slices.filter { $0.cents > 0 && !(classMode && hideUnclassifiedInChart && $0.id == Self.unclassifiedKey) }.map {
            DepotSlice(id: $0.id, label: $0.label, cents: $0.cents, count: 1, color: $0.color,
                       unclassified: classMode && $0.id == Self.unclassifiedKey, personal: personal, memberKeys: [$0.id])
        }
    }

    /// "Alles" and "Cash": the same card as the depot and Sachwerte, drawn from the tab's slices. A click
    /// on a slice is the tab's filter (`classFilter`).
    private func compositionCard(_ s: WealthSummary, _ d: Derived) -> some View {
        let (title, allParts) = slices(s, d)
        let depotSlices = compositionSlices(s, d)
        // the ring adds up what it draws: say what its total and shares leave out
        let notes = [classMode || scope == .all ? nil : title, s.unknownGross && redaction.effective.isDisjoint(with: .amounts) ? String(localized: "Ohne Konten mit unbekanntem Saldo") : nil].compactMap { $0 }
        let filter = Binding<Set<String>?>(
            get: { depotSlices.contains { $0.id == classFilter } ? [classFilter] : nil },
            set: { classFilter = $0?.first ?? "all" })
        return SliceCompositionCard(
            slices: depotSlices, currency: "EUR", foldsRing: !classMode, filter: filter,
            expandedKey: ViewLayout.wealthCompositionKey(scope), displayKey: "wealth.\(scope)CompositionDisplay",
            note: notes.isEmpty ? nil : LocalizedStringKey(notes.joined(separator: " · ")), emptyText: "Keine Daten",
            grouping: { groupingPicker(compact: $0) },
            footer: {
                if classMode && allParts.contains(where: { $0.id == Self.unclassifiedKey }) {
                    Toggle("Nicht klassifizierte im Diagramm ausblenden", isOn: $hideUnclassifiedInChart)
                        .appFont(.caption)
                        #if os(macOS)
                        .toggleStyle(.checkbox)
                        #endif
                    if hideUnclassifiedInChart {
                        Text("Diagramm und Anteile zeigen nur zugeordnete Werte. Summen und Positionen bleiben vollständig.")
                            .appFont(.caption2).foregroundStyle(Theme.secondary)
                    }
                }
            })
    }

    private func groupingPicker(compact: Bool) -> some View {
        Picker("Gruppierung", selection: Binding(get: { grouping }, set: {
            if scope == .cash { cashGrouping = $0 } else { storedGrouping = $0 }
        })) {
            ForEach(WealthGrouping.available(in: scope)) { Text($0.title(in: scope)).tag($0) }
        }
        .labelsHidden().controlSize(.small).fixedSize()
        .modifier(GroupingStyle(compact: compact))
    }

    // MARK: lists

    @ViewBuilder
    private func listCard(_ title: Text, total: Int64, accounts: [Account], missingAccounts: [Account] = [],
                          unknownAccountIds: Set<Int64> = [], tint: Color, showsTotal: Bool = true) -> some View {
        if !accounts.isEmpty || !missingAccounts.isEmpty {
            let hasKnownTotal = accounts.contains { !unknownAccountIds.contains($0.id) }
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    title.appFont(.headline)
                    Spacer()
                    if accounts.contains(where: \.balanceUnknown) {
                        if showsTotal { Text(verbatim: "—").foregroundStyle(Theme.secondary).accessibilityLabel("Saldo unbekannt").sensitive(.amounts) }
                    } else if hasKnownTotal && showsTotal {
                        Text(Money.format(total)).sensitive(.amounts).appFont(.headline).monospacedDigit()
                            .contentTransition(.numericText())
                    } else if !hasKnownTotal {
                        Text("Keine Daten").appFont(.subheadline).foregroundStyle(Theme.secondary)
                    }
                }
                Divider()
                VStack(spacing: 0) {
                ForEach(Array(accounts.sorted { abs($0.balanceCents) > abs($1.balanceCents) }.enumerated()), id: \.element.id) { i, a in
                    Button { model.interactiveSidebarSelection = .account(a.id) } label: {
                        HStack {
                            Image(systemName: a.sfSymbol).foregroundStyle(tint).frame(width: 20)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(a.name).macRowTitle().sensitive().lineLimit(2)
                                if !a.bankName.isEmpty || !a.owner.isEmpty {
                                    HStack(spacing: 4) {
                                        if !a.bankName.isEmpty { Text(a.bankName) }
                                        if !a.bankName.isEmpty && !a.owner.isEmpty { Text(verbatim: "·") }
                                        if !a.owner.isEmpty { Text(a.owner).sensitive() }
                                    }
                                    .appFont(.caption2).foregroundStyle(Theme.secondary).lineLimit(1)
                                }
                            }
                            Spacer()
                            if a.balanceUnknown {
                                Text(verbatim: "—").foregroundStyle(Theme.secondary).accessibilityLabel("Saldo unbekannt").sensitive(.amounts)
                            } else if unknownAccountIds.contains(a.id) {
                                Text("–").foregroundStyle(Theme.tertiary)
                                    .help("Keine historischen Daten")
                            } else {
                                Text(Money.format(a.balanceCents)).macRowTitle().sensitive(.amounts).monospacedDigit()
                                    .contentTransition(.numericText())
                            }
                            Image(systemName: "chevron.right").appFont(.caption, weight: .semibold)
                                .foregroundStyle(Theme.tertiary)
                        }
                        .padding(.vertical, 5).padding(.horizontal, 6)
                        .modifier(TableRowGround(index: i, cornerRadius: 6))
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
                }
                if !missingAccounts.isEmpty {
                    if !accounts.isEmpty { Divider() }
                    ForEach(missingAccounts, id: \.id) { a in
                        HStack {
                            Image(systemName: a.sfSymbol).foregroundStyle(Theme.tertiary).frame(width: 20)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(a.name).sensitive().foregroundStyle(Theme.secondary).lineLimit(2)
                                Text("Keine historischen Daten")
                                    .appFont(.caption2).foregroundStyle(Theme.warning)
                            }
                            Spacer()
                            Text("–").foregroundStyle(Theme.tertiary)
                        }
                    }
                }
            }
            .card(padding: 18)
        }
    }

    @ViewBuilder
    private func positionsCard(total: Int64, positions: [WealthPosition]) -> some View {
        let shown = positions
        if !shown.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                Text("Positionen aller Depots").appFont(.headline)
                let day = shown.compactMap(\.dayChangeCents)
                let gain = shown.compactMap(\.gainCents)
                if !day.isEmpty || !gain.isEmpty {
                    HStack(spacing: 18) {
                        if !day.isEmpty { change("Heute", day.reduce(0, +)) }
                        if !gain.isEmpty { change("Gewinn/Verlust", gain.reduce(0, +)) }
                    }
                    let cov = WealthPosition.coverage(shown)
                    if cov.day < cov.lines || cov.gain < cov.lines {
                        // sums of the reported values only, not the whole depot value
                        Text("Nur Bestände mit verfügbaren Daten: Heute \(cov.day) von \(cov.lines), Gewinn/Verlust \(cov.gain) von \(cov.lines).")
                            .appFont(.caption).foregroundStyle(Theme.secondary)
                    }
                }
                Divider()
                ForEach(shown) { p in
                    HStack {
                        VStack(alignment: .leading, spacing: 1) {
                            Text(p.name).sensitive(.labels).lineLimit(1)
                            if !p.quantityKnown {
                                Text(p.isin)
                                    .sensitive()
                                    .appFont(.caption2).foregroundStyle(Theme.secondary).lineLimit(1)
                            } else {
                                Text("\(p.quantity.formatted(.number.precision(.fractionLength(0...4)))) · \(p.isin)")
                                    .sensitive([.personal, .amounts])
                                    .appFont(.caption2).foregroundStyle(Theme.secondary).lineLimit(1)
                            }
                        }
                        Spacer()
                        VStack(alignment: .trailing, spacing: 1) {
                            Text(Money.format(p.valueCents)).sensitive(.amounts).monospacedDigit()
                            if let d = p.dayChangeCents {
                                Text(signed(d)).sensitive(.amounts).appFont(.caption2).foregroundStyle(tone(d)).monospacedDigit()
                            }
                            if total > 0 {
                                Text((Double(p.valueCents) / Double(total)).formatted(.percent.precision(.fractionLength(1))))
                                    .sensitive(.amounts)
                                    .appFont(.caption2).foregroundStyle(Theme.secondary).monospacedDigit()
                            }
                        }
                    }
                }
            }
            .card(padding: 18)
        }
    }

    /// One row per tangible item (not sold), with a subline that is never the item's own name.
    struct TangibleRow: Identifiable, Equatable {
        let id: String
        let name: String
        let subtitle: String
        let valueCents: Int64
        /// The item behind the row: navigation, editor and context menu act on it.
        let item: AssetItem
        let symbol: String
        /// Gain or loss against the purchase price; nil while no purchase price is known.
        let gainCents: Int64?
        let gainPercent: Double?
        /// Change since the previous day; automatically priced items only.
        let dayChangeCents: Int64?
        var automatic: Bool { item.setup.priceSource != "manual" }

        init(item: AssetItem, previousUnitCents: Int64? = nil) {
            id = "i\(item.id)"
            name = item.setup.name
            subtitle = WealthView.tangibleSubtitle(item)
            valueCents = item.holding.valueCents
            self.item = item
            symbol = AssetSymbols.symbol(of: item)
            let gain = WealthView.tangibleGain(item)
            gainCents = gain?.cents
            gainPercent = gain?.percent
            dayChangeCents = WealthView.tangibleDayChange(item, previousUnitCents: previousUnitCents)
        }
    }

    /// Gain or loss of a tangible item. The total paid is exact while nothing was sold or added;
    /// after that the per-piece purchase price of the holding applies, like for securities.
    static func tangibleGain(_ item: AssetItem) -> (cents: Int64, percent: Double)? {
        let h = item.holding
        if let paid = item.setup.purchasePriceCents, paid > 0, h.valueCents >= 0,
           h.quantity > 0, h.quantity == item.setup.quantity {
            let (gain, overflow) = h.valueCents.subtractingReportingOverflow(paid)
            if !overflow { return (gain, Double(gain) / Double(paid) * 100) }
        }
        return HoldingFigures.calculatedGain(h)
    }

    /// Today's price of one piece against yesterday's, times the pieces held; manual items have no
    /// daily price. Per piece, so an unchanged price is exactly 0 (no rounding residue of the total).
    static func tangibleDayChange(_ item: AssetItem, previousUnitCents: Int64?) -> Int64? {
        let h = item.holding
        guard item.setup.priceSource != "manual", !item.sold, let previousUnitCents, previousUnitCents > 0,
              h.currentPriceCents > 0, h.quantity.isFinite, h.quantity > 0 else { return nil }
        let change = (h.quantity * Double(h.currentPriceCents - previousUnitCents)).rounded()
        guard change.isFinite, abs(change) < Double(Int64.max) else { return nil }
        return Int64(change)
    }

    /// The items of the direct property while it is hidden.
    private func hiddenPropertyItems(_ source: [Int64: [ClassifiedAsset]]) -> Set<Int64> {
        hideDirectProperty ? Set(source.values.flatMap { $0 }.filter(WealthAssetSelection.isDirectProperty).compactMap(\.assetItemId)) : []
    }

    private func tangibleRows(_ s: WealthSummary) -> [TangibleRow] {
        let hiddenIds = hiddenPropertyItems(effectiveClassified)
        return s.tangibles.flatMap { account in
            effectiveAssetItems(account.id).filter { !$0.sold && !hiddenIds.contains($0.id) }.map { item in
                TangibleRow(item: item, previousUnitCents: isHistorical ? nil : tangiblePreviousUnit[item.id])
            }
        }
        .sorted { $0.valueCents > $1.valueCents }
    }

    /// Pieces (when not exactly one), "Edelmetall" for automatically priced items, the note.
    static func tangibleSubtitle(_ item: AssetItem) -> String {
        var parts: [String] = []
        let qty = item.holding.quantity
        if qty != 1 { parts.append(String(localized: "\(qty.formatted(.number.precision(.fractionLength(0...4)))) Stück")) }
        if item.setup.priceSource != "manual" { parts.append(String(localized: "Edelmetall")) }
        if !item.setup.note.isEmpty { parts.append(item.setup.note) }
        return parts.joined(separator: " · ")
    }

    // MARK: shared holdings parts (securities and Sachwerte tabs)

    /// The securities and Sachwerte tabs use the same building blocks as the depot and Sachwerte views:
    /// the composition card, the figures and the positions table.
    private var sharedHoldingsScope: Bool { scope == .securities || scope == .tangibles }

    /// Grouping and drawing are the card's; its grouping is the wealth grouping ("by position" is the account view).
    private var compositionMode: Binding<DepotCompositionMode> {
        Binding(
            get: {
                switch grouping {
                case .account, .accountKind, .liquidity: .position
                case .assetClass: .assetClass
                case .instrument: .instrument
                }
            },
            set: {
                switch $0 {
                case .position: storedGrouping = .account
                case .assetClass: storedGrouping = .assetClass
                case .instrument: storedGrouping = .instrument
                }
            })
    }

    /// The held assets of the shown tab: the selected owner's depots, direct property as chosen, no sold Sachwerte.
    private func heldAssets(_ d: Derived) -> [ClassifiedAsset] {
        switch scope {
        case .securities:
            return d.summary.depots.flatMap { d.selection.assets[$0.id] ?? [] }
        case .tangibles:
            let assets = d.summary.tangibles.flatMap { d.selection.assets[$0.id] ?? [] }
            if activeSnapshot != nil { return assets }
            return assets.filter { $0.assetItemId.flatMap { model.assetItem($0) }.map { !$0.sold } ?? true }
        default:
            return []
        }
    }

    /// What the tables show of the card's filter; by class the cards below them filter instead.
    private func tableFilter(_ d: Derived) -> Set<String>? {
        showsDiagrams && !classMode ? DepotComposition.effective(compositionFilter, in: heldAssets(d)) : nil
    }

    /// The click filter of the composition card. By position it filters the table (`compositionFilter`); by class or
    /// instrument the class cards below read `classFilter`, so the click is translated to that class and back.
    private func compositionFilterBinding(_ d: Derived) -> Binding<Set<String>?> {
        guard classMode else { return $compositionFilter }
        let slices = DepotComposition.groups(heldAssets(d), mode: compositionMode.wrappedValue)
        return Binding(
            get: {
                let id = activeFilter(d)
                return id == "all" ? nil : slices.first { $0.id == id }?.memberKeys
            },
            set: { keys in classFilter = keys.flatMap { k in slices.first { $0.memberKeys == k }?.id } ?? "all" })
    }

    @ViewBuilder
    private func compositionColumn(_ s: WealthSummary, _ d: Derived) -> some View {
        if sharedHoldingsScope {
            AssetCompositionCard(
                assets: heldAssets(d), currency: "EUR",
                modes: scope == .securities ? [.position, .assetClass, .instrument] : [.position, .assetClass],
                mode: compositionMode, filter: compositionFilterBinding(d),
                expandedKey: scope == .securities ? ViewLayout.wealthSecuritiesCompositionKey : ViewLayout.wealthTangiblesCompositionKey,
                displayKey: scope == .securities ? "wealthSecuritiesCompositionDisplay" : "wealthTangiblesCompositionDisplay")
        } else {
            compositionCard(s, d)
        }
    }

    /// The same row as in the depot and the Sachwerte account. The figures are today's: on a Stichtag a hint takes their place, at the
    /// same height, so that the chart below does not move under the pointer that picked the day.
    @ViewBuilder
    private func todaysFigures(_ d: Derived) -> some View {
        if !sharedHoldingsScope {
            EmptyView()
        } else if !isHistorical {
            if displayMode.showsBreakdown { figureRow(d) }
        } else if !compactWidth, scope == .securities ? hasDepotChart(d) : !d.historyIds.items.isEmpty && showsDiagrams {
            figureRow(d).hidden()
                .overlay(alignment: .leading) {
                    Text("Kennzahlen gibt es nur für heute, nicht für den Stichtag.")
                        .appFont(.caption).foregroundStyle(Theme.secondary)
                }
        }
    }

    @ViewBuilder
    private func figureRow(_ d: Derived) -> some View {
        if scope == .securities {
            securitiesFigureRow(d)
        } else if scope == .tangibles {
            DepotFigureRow(figures: DepotKPIs.tangibles(items: tangibleRows(d.summary).map(\.item), previousUnits: tangiblePreviousUnit, currency: "EUR"))
        }
    }

    private func securitiesFigureRow(_ d: Derived) -> some View {
        let ids = Set(d.summary.depots.map(\.id))
        let (from, to) = model.depotPeriodRange
        return DepotFigureRow(
            figures: DepotKPIs.securities(assets: heldAssets(d), transactions: securityTransactions.filter { ids.contains($0.accountId) },
                                          currency: "EUR", periodTitle: model.depotPeriodTitle, from: from, to: to,
                                          showDistributions: { model.wealthShowsDistributions = true }))
    }

    /// Positions of all shown depots in one table; the same security in several depots is one row.
    private func securitiesTable(_ d: Derived) -> some View {
        WealthSecuritiesTable(
            positions: WealthSnapshotViewData.securitiesPositions(depots: d.summary.depots, assets: d.selection.assets, snapshot: activeSnapshot),
            depots: d.summary.depots, assets: d.selection.assets, sort: $positionsSort,
            historical: activeSnapshot != nil, compositionFilter: tableFilter(d), wide: wide, onClassify: { editingClassification = $0 })
    }

    /// Held Sachwerte in the same table; a click opens the account with the item selected, a double click the editor.
    @ViewBuilder
    private func tangiblesTable(_ s: WealthSummary, _ d: Derived, totalInBand: Int64?) -> some View {
        let items = tangibleRows(s).map(\.item)
        let positions = TangiblePositions.positions(items: items, classified: effectiveClassified.values.flatMap { $0 },
                                                    unvalued: activeSnapshot?.unvaluedTangibleItemIds ?? [])
        if !positions.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                Text("Positionen der Sachwerte").appFont(.headline)
                DepotPositionsTable(
                    positions: DepotPosition.sorted(DepotPosition.filtered(positions, keys: tableFilter(d)), by: positionsSort), totalCount: positions.count, sort: $positionsSort,
                    wide: wide, currency: "EUR", onClassify: { editingClassification = $0 },
                    copyAll: { model.copyHoldings(positions.map(\.clipboardLine).joined(separator: "\n")) },
                    notesCalculatedGain: false, countInBand: items.count, totalValueInBand: totalInBand,
                    onSelect: { p in items.first { $0.id == p.asset.assetItemId }.map(showTangible) },
                    onOpen: isHistorical ? nil : { p in
                        if let item = items.first(where: { $0.id == p.asset.assetItemId }) {
                            model.openAssetEditor(accountId: item.accountId, itemId: item.id)
                        }
                    },
                    rowMenu: { p in
                        if !isHistorical, let item = items.first(where: { $0.id == p.asset.assetItemId }) {
                            Button("Sachwert bearbeiten …") { model.openAssetEditor(accountId: item.accountId, itemId: item.id) }
                            // gold follows the price API; only manual items carry own values
                            if item.setup.priceSource == "manual" {
                                Button("Bewertungen bearbeiten …") { model.openAssetAction(.values, itemId: item.id) }
                            }
                            Button("Anzahl bearbeiten …") { model.openAssetAction(.quantities, itemId: item.id) }
                            Button("Sachwert verkaufen …") { model.openAssetAction(.sell, itemId: item.id) }
                        }
                    })
            }
        }
    }

    /// Opens the item's account with the item selected (its own value chart in the header).
    private func showTangible(_ item: AssetItem) {
        model.interactiveSidebarSelection = .account(item.accountId)
        // `selectAssetItem` toggles: an item that is still selected stays selected
        if model.assetStore.selected != item.id { model.selectAssetItem(item.id) }
    }

    /// "+12,34 € (+5,67 %)".
    static func gainText(cents: Int64, percent: Double) -> String {
        let sign = cents > 0 ? "+" : ""
        return "\(sign)\(Money.format(cents)) (\(sign)\(percent.formatted(.number.precision(.fractionLength(2)))) %)"
    }

    private var classHeading: LocalizedStringKey {
        switch grouping {
        case .instrument: "Instrumente · Vermögenswerte (brutto)"
        case .liquidity: "Liquiditätsgrade · Vermögenswerte (brutto)"
        case .account, .assetClass, .accountKind: "Anlageklassen · Vermögenswerte (brutto)"
        }
    }
    /// Under the grouped cards: they add up the assets, the debts follow in their own card.
    private var grossNote: String {
        switch (grouping == .liquidity, includeLiabilities) {
        case (true, true): String(localized: "Die Liquiditätsgrade zeigen das Bruttovermögen. Abzüglich der Verbindlichkeiten ergibt sich das Nettovermögen oben.")
        case (true, false): String(localized: "Die Liquiditätsgrade zeigen das Bruttovermögen. Verbindlichkeiten sind oben derzeit nicht abgezogen.")
        case (false, true): String(localized: "Die Anlageklassen zeigen das Bruttovermögen. Abzüglich der Verbindlichkeiten ergibt sich das Nettovermögen oben.")
        case (false, false): String(localized: "Die Anlageklassen zeigen das Bruttovermögen. Verbindlichkeiten sind oben derzeit nicht abgezogen.")
        }
    }

    /// The sum of class rows; "Keine Daten" where none of them has a value on the Stichtag.
    @ViewBuilder
    private func classTotal(_ rows: [WealthClassRow], allMissing: Bool = false) -> some View {
        if rows.contains(where: \.balanceUnknown) {
            Text(verbatim: "—").foregroundStyle(Theme.secondary).accessibilityLabel("Saldo unbekannt").sensitive(.amounts)
        } else if let cents = WealthClassRow.knownCents(rows, allMissing: allMissing) {
            Text(Money.format(cents)).sensitive(.amounts).monospacedDigit()
        } else {
            Text("Keine Daten").foregroundStyle(Theme.secondary)
        }
    }

    private func classCards(_ d: Derived) -> some View {
        let filter = activeFilter(d)
        let classRows = filter == "all" ? d.classRows : d.classRows.filter { $0.group(by: grouping).key == filter }
        return VStack(alignment: .leading, spacing: 16) {
            if classRows.isEmpty { Text("Keine Daten").foregroundStyle(Theme.secondary) }
            if classRows.contains(where: { $0.cents < 0 }) {
                Text("Negative Werte sind in den Summen enthalten, im Donut werden nur positive Klassenwerte dargestellt.")
                    .appFont(.caption).foregroundStyle(Theme.secondary)
            }
            ForEach(groups(classRows), id: \.group) { group, rows in
                Group {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            Text(group.title).appFont(.headline)
                            Spacer()
                            classTotal(rows)
                        }
                        Divider()
                        // every open position in one pass: the sheet steps through them
                        let open = ClassificationEditRequest(entries: group.unclassified ? rows.map { .init(name: $0.name, classification: $0.classification, currency: $0.currency) } : [])
                        if !open.entries.isEmpty {
                            HStack {
                                Text(open.entries.count == 1
                                     ? String(localized: "1 Position noch nicht zugeordnet")
                                     : String(localized: "\(open.entries.count) Positionen noch nicht zugeordnet"))
                                    .foregroundStyle(Theme.secondary)
                                Spacer()
                                Button("Jetzt zuordnen") { editingClassification = open }
                                    .buttonStyle(.borderless).foregroundStyle(Theme.accent)
                            }.appFont(.caption)
                        }
                        ForEach(rows) { row in
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(row.name).sensitive(row.scope == .tangibles ? .personal : .labels).lineLimit(1)
                                    Text(row.subtitle(by: grouping))
                                        .appFont(.caption).foregroundStyle(Theme.secondary).lineLimit(1)
                                        .help(row.classification.sourceDescription)
                                        .sensitive()
                                }
                                Spacer()
                                Text(row.balanceUnknown ? "—" : row.valueKnown ? Money.format(row.cents) : "–").sensitive(.amounts).monospacedDigit()
                                    .help(row.balanceUnknown ? String(localized: "Saldo unbekannt") : row.valueKnown ? "" : String(localized: "Keine historischen Daten"))
                                if row.classification.securityKey != nil {
                                    Button { editingClassification = ClassificationEditRequest(name: row.name, classification: row.classification, currency: row.currency) } label: {
                                        Image(systemName: "pencil")
                                    }.buttonStyle(.borderless).help("Stammdaten bearbeiten")
                                        .accessibilityLabel("Stammdaten bearbeiten")
                                }
                            }
                        }
                    }.card(padding: 18)
                }
            }
        }
    }

    private func signed(_ cents: Int64) -> String { (cents > 0 ? "+" : "") + Money.format(cents) }
    private func tone(_ cents: Int64) -> Color { cents > 0 ? Theme.inflow : (cents < 0 ? Theme.negative : Theme.secondary) }

    private func change(_ title: LocalizedStringKey, _ cents: Int64) -> some View {
        HStack(spacing: 6) {
            Text(title).appFont(.caption).foregroundStyle(Theme.secondary)
            Text(signed(cents)).sensitive(.amounts).appFont(.callout, weight: .medium).foregroundStyle(tone(cents)).monospacedDigit()
        }
    }

    /// Distributions, fees and taxes of the depots over the last twelve months (up to Stichtag if historical).
    @ViewBuilder
    private var incomeCard: some View {
        let inc = activeIncome
        if !inc.isEmpty {
            VStack(alignment: .leading, spacing: 8) {
                Text("Erträge und Kosten").appFont(.headline)
                if let shownDate = activeSnapshot?.date {
                    Text("12 Monate bis \(DateText.medium(shownDate)), aus den Wertpapierumsätzen der Depots.")
                        .appFont(.caption).foregroundStyle(Theme.secondary)
                } else {
                    Text("Letzte 12 Monate, aus den Wertpapierumsätzen der Depots.")
                        .appFont(.caption).foregroundStyle(Theme.secondary)
                }
                Divider()
                incomeRow("Ausschüttungen", inc.dividendsCents, Theme.inflow)
                incomeRow("Gebühren", -inc.feesCents, Theme.negative)
                incomeRow("Steuern", -inc.taxesCents, Theme.negative)
            }
            .card(padding: 18)
        }
    }

    @ViewBuilder
    private func incomeRow(_ title: LocalizedStringKey, _ cents: Int64, _ tint: Color) -> some View {
        if cents != 0 {
            HStack {
                Text(title)
                Spacer()
                Text(Money.format(cents)).sensitive(.amounts).monospacedDigit().foregroundStyle(tint)
            }
        }
    }

    // MARK: cash history (area chart, back-calculated from bookings)

    /// The period of the history cards (cash and depots).
    private var historyRange: some View {
        Picker("Zeitraum", selection: $historyDays) {
            Text("3 Monate").tag(90)
            Text("1 Jahr").tag(365)
            Text("3 Jahre").tag(1095)
            Text("5 Jahre").tag(1825)
        }
        .pickerStyle(.segmented).labelsHidden().controlSize(.small).fixedSize()
    }

    // MARK: depot value history (the values the banks reported and imported values)

    /// A new value, a sync, an import or a merge (`reloadAll`) reloads the history; the period only cuts
    /// what is shown.
    private func depotHistoryKey(_ depots: [Account]) -> String {
        let key = depots.map { "\($0.id):\($0.balanceCents):\($0.balanceDate):\($0.archivedUnix ?? 0):\($0.inHistory)" }.joined(separator: ",")
        return "\(key)|\(model.assetClassificationVersion)|\(model.totalsVersion)|\(model.vaultRevision)|" + syncStamp
    }

    /// The chart of the securities header: the period menu above steers what it shows.
    private var depotChartContent: AssetValueChart.Content {
        DepotValueHistory.chartContent(depotHistory, period: model.depotPeriodRange)
    }

    private func loadDepotHistory(_ ids: [Int64]) async {
        guard !ids.isEmpty else { depotHistory = []; return }
        let days = DepotValueHistory.lookbackDays
        let loaded = try? await model.vaultOffMain { vault in try vault.depotValueHistoryAggregate(accountIds: ids, days: days) }
        if !Task.isCancelled, let loaded { depotHistory = loaded }
    }

    private func cashHistoryCard(_ ids: [Int64]) -> some View {
        // before the reload of another owner starts, `history` still holds the previous one
        let history = historyLoadedFor == ids ? history : []
        return VStack(alignment: .leading, spacing: 10) {
            historyHead("Cash-Verlauf")
            Text("Aus den Buchungen zurückgerechnet; Depots sind nicht enthalten.")
                .appFont(.caption).foregroundStyle(Theme.secondary)
            Group {
                if history.count < 2 {
                    Text("Keine Daten").foregroundStyle(Theme.secondary).frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    BalanceChart(
                        points: history,
                        styles: BalanceChartStyle.historyStyles,
                        onSelectRange: { selectSnapshotRange($0, $1) },
                        selectedDate: selectedDate,
                        selectAccessibilityHint: Self.stichtagAccessibilityHint,
                        selectAccessibilityAction: "Diesen Tag als Stichtag wählen",
                        onEscape: hasSelection ? { resetSnapshot() } : nil
                    )
                    // also covers the chart's accessibility value, which holds balances
                    .sensitive(.amounts)
                }
            }
            .frame(height: historyChartHeight)
            HeaderChartControls(styles: BalanceChartStyle.historyStyles) { barUnitMenu(dayCount: history.count) }
        }
        .chartArea()
        .card(padding: 18)
    }

    @ViewBuilder
    private func barUnitMenu(dayCount: Int) -> some View {
        if cashChartStyle == .bars {
            BarUnitMenu(selection: $cashBarUnit, units: BalanceBarUnit.balanceCases,
                        resolved: cashBarUnit == .automatic ? cashBarUnit.resolved(dayCount: dayCount) : nil)
        }
    }

    /// Title and period of a history card; narrow (iPhone) the period goes below the title.
    private func historyHead(_ title: LocalizedStringKey) -> some View {
        let heading = Text(title).appFont(.headline).fixedSize()
        let range = historyRange
        return ViewThatFits(in: .horizontal) {
            HStack { heading; Spacer(); range }
            VStack(alignment: .leading, spacing: 8) { heading; range }
        }
    }

    /// Spinner until the first load ends (nil), "Keine Daten" below two days, else the chart.
    @ViewBuilder
    private func historyBody(_ count: Int?, @ViewBuilder chart: () -> some View) -> some View {
        switch count {
        case nil: ProgressView().controlSize(.small).frame(maxWidth: .infinity, minHeight: historyChartHeight)
        case let n? where n < 2: Text("Keine Daten").foregroundStyle(Theme.secondary).frame(maxWidth: .infinity, alignment: .leading)
        default: chart()
        }
    }

    /// Gesamtverlauf of "Alles" (`WealthHistoryChart`); the card credit is a series of its own like
    /// the donut slice "Kartenguthaben". Archived depots count as in the depot history.
    private func wealthHistoryCard(_ s: WealthSummary, _ d: Derived) -> some View {
        let points = wealthHistory ?? []
        let selected = classMode || historyStyle == .total ? "all" : WealthHistorySeries(rawValue: classFilter)?.rawValue ?? "all"
        let propertyHidden = hideDirectProperty && directPropertyCount(d) > 0
        return VStack(alignment: .leading, spacing: 10) {
            historyHead("Gesamtverlauf")
            historyBody(wealthHistory?.count) {
                WealthHistoryChart(
                    points: points, series: WealthHistoryChoice.series(style: historyStyle, selected: selected, includeLiabilities: includeLiabilities, in: points),
                    lineTitle: scope.totalLabel(includingLiabilities: includeLiabilities, propertyHidden: propertyHidden),
                    includeLiabilities: includeLiabilities, selected: selected,
                    onSelectSeries: classMode || historyStyle == .total ? nil : { classFilter = WealthHistoryChoice.toggled($0, current: classFilter) },
                    selectedDate: selectedDate, onSelectDay: { selectSnapshotRange($0, $0) },
                    onEscape: hasSelection || selected != "all" ? { classFilter = "all"; resetSnapshot() } : nil)
            }
            if let extra = WealthHistoryChoice.otherCurrencyText(otherCurrencies) {
                Text("Zusätzlich: \(extra)")
                    .appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
                    .sensitive(.amounts)
                    .help("Weitere Währungen werden nicht umgerechnet und nicht in die Summe einbezogen.")
            }
            if let coverage = DepotValueHistory.coverageNote(WealthHistoryChoice.coveragePoints(points)) {
                Text(coverage).appFont(.caption).foregroundStyle(Theme.secondary)
            }
            WealthHistoryStylePicker(style: $historyStyle)
        }
        .chartArea()
        .card(padding: 18)
    }

    /// The other currencies on the Stichtag (else the last day), as the line shows them.
    private var otherCurrencies: [CurrencyAmount] {
        WealthHistoryChoice.otherCurrencies(otherWealthHistory, on: selectedDate, includeLiabilities: includeLiabilities)
    }

    /// The Sachwerte tab: the value of the shown items per day, in the look of the cash card.
    private var tangiblesHistoryCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            historyHead("Sachwerte-Verlauf")
            historyBody(tangiblesHistory?.count) {
                BalanceChart(points: tangiblesHistory ?? [], styles: BalanceChartStyle.historyStyles, onSelectRange: { selectSnapshotRange($0, $1) }, selectedDate: selectedDate,
                             selectAccessibilityHint: Self.stichtagAccessibilityHint, selectAccessibilityAction: "Diesen Tag als Stichtag wählen",
                             onEscape: hasSelection ? { resetSnapshot() } : nil)
                    .frame(height: historyChartHeight)
                    .sensitive(.amounts)
            }
            HeaderChartControls(styles: BalanceChartStyle.historyStyles) { barUnitMenu(dayCount: tangiblesHistory?.count ?? 0) }
        }
        .chartArea()
        .card(padding: 18)
    }

    /// Late bookings, new values, archive changes and the switches reload it.
    private func wealthHistoryKey(_ ids: WealthHistoryIds) -> String {
        "\(scope)|\(ids)|\(historyDays)|\(hideDirectProperty)|\(includeLiabilities)|\(model.assetClassificationVersion)|"
            + "\(model.totalsVersion)|\(model.vaultRevision)|\(model.offlineStore.changeRevision)|" + syncStamp
    }

    /// A failed load shows "Keine Daten" instead of a spinner that never ends.
    private func loadWealthHistory(_ ids: WealthHistoryIds, other: WealthHistoryIds) async {
        let days = UInt32(historyDays)
        let request = "\(scope)|\(ids)|\(other)"
        if wealthHistoryLoadedFor != request {
            wealthHistory = nil; otherWealthHistory = []; tangiblesHistory = nil
        }
        if scope == .all {
            let loaded = ids.isEmpty ? [] : try? await model.vaultOffMain { vault in
                try vault.wealthHistory(cashIds: ids.cash, depotIds: ids.depots, itemIds: ids.items, liabilityIds: ids.liabilities, days: days)
            }
            // a missing "Zusätzlich" line is no error worth showing
            let others = other.isEmpty ? [] : try? await model.vaultOffMain { vault in
                try vault.wealthHistoryOtherCurrencies(cashIds: other.cash, depotIds: other.depots, itemIds: other.items,
                                                       liabilityIds: other.liabilities, days: days)
            }
            if !Task.isCancelled { wealthHistory = loaded ?? []; otherWealthHistory = others ?? []; wealthHistoryLoadedFor = request }
        } else if scope == .tangibles {
            let loaded = ids.items.isEmpty ? [] : try? await model.vaultOffMain { try $0.assetItemsHistory(itemIds: ids.items, days: days) }
            if !Task.isCancelled { tangiblesHistory = loaded ?? []; wealthHistoryLoadedFor = request }
        }
    }

    private func loadHistory(_ ids: [Int64]) async {
        if historyLoadedFor != ids { history = []; historyLoadedFor = ids }
        guard !ids.isEmpty else { history = []; return }
        let days = UInt32(historyDays)
        let loaded = try? await model.vaultOffMain { vault in try vault.balanceHistoryAggregate(accountIds: ids, days: days) }
        if !Task.isCancelled, let loaded { history = loaded }
    }

    private func loadPositions(_ depots: [Account], tangibles: [Account]) async {
        let ids = depots.map(\.id)
        // day change of the automatically priced Sachwerte: yesterday's value of one piece
        let yesterday = DateText.iso(Calendar.current.date(byAdding: .day, value: -1, to: Date()) ?? Date())
        let priced = tangibles.flatMap { model.assetItems($0.id) }
            .filter { !$0.sold && $0.setup.priceSource != "manual" }.map(\.id)
        let loaded = try? await model.vaultOffMain { vault in
            (try Dictionary(uniqueKeysWithValues: (depots + tangibles).map { ($0.id, try vault.classifiedAssets(accountId: $0.id)) }),
             try ids.flatMap { try vault.listSecurityTransactions(accountId: $0) },
             // a missing price leaves the day change unknown, it does not fail the load
             Dictionary(uniqueKeysWithValues: priced.compactMap { id in
                 ((try? vault.assetUnitValueOn(itemId: id, date: yesterday)) ?? nil).map { (id, $0) }
             }))
        }
        guard !Task.isCancelled else { return }
        if let (assets, transactions, previousUnits) = loaded {
            classified = assets
            tangiblePreviousUnit = previousUnits
            securityTransactions = transactions
            // (developer) `--demo-sheet classification`: the assign queue of the open positions
            if model.options.demoSheetName == "classification", editingClassification == nil {
                let open = ClassificationEditRequest(entries: assets.flatMap { id, items in
                    items.filter { $0.classification.assetClass == .unclassified }.map { item in
                        let account = model.accountsByID[id]?.currency
                        return .init(name: item.holding.name, classification: item.classification,
                                     currency: account.map { item.holding.nativeCurrency(accountCurrency: $0) ?? $0 })
                    }
                })
                if !open.entries.isEmpty { editingClassification = open }
            }
        }
    }
}

#if os(macOS)
private final class WeakHostWindow {
    weak var window: NSWindow?
}

/// Captures the `NSWindow` hosting `WealthView` so the local Esc monitor ignores other windows.
private struct WealthWindowAnchor: NSViewRepresentable {
    let onWindow: (NSWindow?) -> Void
    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        DispatchQueue.main.async { onWindow(view.window) }
        return view
    }
    func updateNSView(_ nsView: NSView, context: Context) {
        DispatchQueue.main.async { onWindow(nsView.window) }
    }
}
#endif


#if os(iOS)
private struct WealthCheckbox: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: {
            HStack(spacing: 6) {
                Image(systemName: configuration.isOn ? "checkmark.square.fill" : "square")
                    .foregroundStyle(Theme.accent)
                    .accessibilityHidden(true)
                configuration.label
            }
            .padding(.horizontal, 8)
            .mobileTouchTarget()
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(configuration.isOn ? .isSelected : [])
    }
}
#endif
