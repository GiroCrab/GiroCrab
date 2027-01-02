import Foundation
import GiroCrabCore

/// Display state of `WealthView`: keeps cards mounted for smooth in-place transitions while
/// guaranteeing live today's figures are never shown under a historical banner or on error.
enum WealthDisplayMode {
    /// Showing live today's figures (no Stichtag active, or initial fast snapshot load still in flight
    /// before the Stichtag banner appears).
    case live
    /// Historical snapshot loaded. `stale` is true while switching from an earlier date to a newly selected date.
    case historical(WealthSnapshotViewData, stale: Bool)
    /// Historical snapshot load failed or vault was unavailable (show error + retry/reset, never live figures).
    case failedHistorical(String)

    var snapshot: WealthSnapshotViewData? {
        if case .historical(let data, _) = self { return data }
        return nil
    }
    var isStale: Bool {
        if case .historical(_, let stale) = self { return stale }
        return false
    }
    var showsHistoricalContent: Bool {
        if case .historical = self { return true }
        return false
    }
    var showsBreakdown: Bool {
        switch self {
        case .live, .historical: true
        case .failedHistorical: false
        }
    }

    static func resolve(selectedDate: String?, loaded: WealthSnapshotViewData?, error: String?) -> Self {
        guard let selectedDate else { return .live }
        if let error, !error.isEmpty { return .failedHistorical(error) }
        if let loaded { return .historical(loaded, stale: loaded.date != selectedDate) }
        // Keep live cards mounted without showing a Stichtag banner until the first snapshot arrives
        // (typically 2–10 ms), avoiding card unmount flicker while never mislabelling live figures.
        // A load that takes longer gets a banner that says "loading" (`WealthView.pendingSnapshotDate`).
        return .live
    }
}

/// Pure transformation of a core `WealthSnapshot` into the view structures `WealthView` renders
/// (accounts, classified positions, tangible items, missing-data / unitemized / partial notices).
/// Kept free of SwiftUI / `AppModel` state so every invariant is covered by unit tests.
struct WealthSnapshotViewData {
    let date: String
    /// Accounts with historical data on `date`, carrying their reconstructed balances and valuation dates.
    /// Accounts lacking historical data (`!hasData`) are omitted here so they never enter totals or charts.
    let accounts: [Account]
    /// Accounts in the vault whose historical data was missing on `date` (`!hasData`).
    let missingAccounts: [Account]
    /// Depots whose total was known on `date`, without itemized position rows for that valuation day.
    let unitemizedDepots: [Account]
    /// Depots whose itemized positions on `date` do not fully cover the depot total beyond rounding tolerance,
    /// and Sachwerte accounts holding an item without a valuation on `date`.
    let partiallyItemizedDepots: [Account]
    /// Historical classified positions per account id (for depots and Sachwerte).
    let classified: [Int64: [ClassifiedAsset]]
    /// Historical tangible items held on `date` per tangible account id.
    let tangibleItems: [Int64: [AssetItem]]
    /// Per account id: position keys (`DepotComposition.key`) whose historical observation carried no
    /// quantity / price. Kept per account: one depot's gap says nothing about another depot's holding.
    let unknownQuantityKeys: [Int64: Set<String>]
    let unknownPriceKeys: [Int64: Set<String>]
    /// Sachwerte held on `date` without a valuation on or before it: their value is unknown, not 0.
    let unvaluedTangibleItemIds: Set<Int64>

    init(snapshot: WealthSnapshot, liveAccounts: [Account]) {
        date = snapshot.date
        let byId = Dictionary(uniqueKeysWithValues: snapshot.accounts.map { ($0.accountId, $0) })
        let unitemizedSet = Set(snapshot.unitemizedDepotIds)
        let partialSet = Set(snapshot.partiallyItemizedDepotIds)

        var resolvedAccounts: [Account] = []
        var missing: [Account] = []
        var unitemized: [Account] = []
        var partial: [Account] = []
        var assets: [Int64: [ClassifiedAsset]] = [:]
        var tangibles: [Int64: [AssetItem]] = [:]
        var noQty: [Int64: Set<String>] = [:]
        var noPrice: [Int64: Set<String>] = [:]
        var unvalued = Set<Int64>()

        for account in liveAccounts {
            guard let snap = byId[account.id] else { continue }
            // The core lists an archived account only on days it still counted (#3835): on the
            // Stichtag it is an account like any other for the totals, lists and notices.
            var live = account
            if live.archivedUnix != nil && live.inHistory {
                live.archivedUnix = nil
                live.inTotal = true
            }
            guard snap.hasData else {
                missing.append(live)
                continue
            }
            var copy = live
            copy.balanceCents = snap.balanceCents
            copy.balanceDate = snap.valuationDate
            copy.balanceUnknown = false // the day's value is known, whatever the bank reported since
            resolvedAccounts.append(copy)

            if unitemizedSet.contains(live.id) {
                unitemized.append(copy)
            } else if partialSet.contains(live.id) {
                partial.append(copy)
            }
            if !snap.tangibleItems.isEmpty {
                tangibles[live.id] = snap.tangibleItems
            }
            let tangibleById = Dictionary(uniqueKeysWithValues: snap.tangibleItems.map { ($0.id, $0) })
            if !snap.positions.isEmpty {
                assets[live.id] = snap.positions.map { pos in
                    if let itemId = pos.assetItemId, let item = tangibleById[itemId] {
                        // no price on or before the day: the item's value of 0 is unknown, not a figure
                        if pos.priceCents == nil { unvalued.insert(itemId) }
                        return ClassifiedAsset(holding: item.holding, classification: pos.classification, assetItemId: itemId)
                    }
                    let holding = Holding(
                        isin: pos.isin,
                        wkn: pos.wkn,
                        name: pos.name,
                        quantity: pos.quantity ?? 0,
                        currentPriceCents: pos.priceCents ?? 0,
                        purchasePriceCents: 0,
                        valueCents: pos.valueCents
                    )
                    let key = DepotComposition.key(holding)
                    if pos.quantity == nil { noQty[live.id, default: []].insert(key) }
                    if pos.priceCents == nil { noPrice[live.id, default: []].insert(key) }
                    return ClassifiedAsset(holding: holding, classification: pos.classification, assetItemId: nil)
                }
            }
        }

        accounts = resolvedAccounts
        missingAccounts = missing
        unitemizedDepots = unitemized
        partiallyItemizedDepots = partial
        classified = assets
        tangibleItems = tangibles
        unknownQuantityKeys = noQty
        unknownPriceKeys = noPrice
        unvaluedTangibleItemIds = unvalued
    }

    /// Every account of the day, with or without data.
    var listedAccounts: [Account] { accounts + missingAccounts }

    /// Securities depots of the day that are archived in `live` by now: today's loads leave them out.
    func archivedDepots(live: [Account], tangibleIds: Set<Int64>) -> [Account] {
        let archived = Set(live.filter(\.isArchived).map(\.id))
        return listedAccounts.filter { $0.kind == .brokerage && !tangibleIds.contains($0.id) && archived.contains($0.id) }
    }

    /// Whether the holding of this account was observed without a quantity / price.
    func lacksQuantity(_ accountId: Int64, _ holding: Holding) -> Bool {
        unknownQuantityKeys[accountId]?.contains(DepotComposition.key(holding)) ?? false
    }
    func lacksPrice(_ accountId: Int64, _ holding: Holding) -> Bool {
        unknownPriceKeys[accountId]?.contains(DepotComposition.key(holding)) ?? false
    }

    /// Positions of `depots` in one table; the same security in several depots is one row. On a past
    /// day (`snapshot`) each holding carries what its own depot knew, so a filter by owner never shows
    /// another depot's gap, and a merged row hides a figure that one of its depots lacks.
    static func securitiesPositions(depots: [Account], assets: [Int64: [ClassifiedAsset]], snapshot: Self?) -> [DepotPosition] {
        let held = depots.flatMap { depot in (assets[depot.id] ?? []).map { (depot.id, $0) } }
        var positions = DepotPosition.make(held.map(\.1))
        if let snapshot {
            for (i, (accountId, asset)) in held.enumerated() {
                positions[i].hidesQuantity = snapshot.lacksQuantity(accountId, asset.holding)
                positions[i].hidesPrice = snapshot.lacksPrice(accountId, asset.holding)
            }
        }
        return DepotPosition.merged(positions)
    }

    /// Accounts missing historical data matching the active owner, EUR total scope, and optional bucket.
    func visibleMissingAccounts(owner: WealthOwnerFilter, scope: WealthScope, tangibleIds: Set<Int64>, bucket: WealthBucket? = nil) -> [Account] {
        missingAccounts.filter { a in
            let accountBucket = WealthBucket.bucket(for: a, tangible: tangibleIds.contains(a.id))
            return a.archivedUnix == nil && a.inTotal && a.currency == "EUR" && owner.keeps(a)
                && matchesScope(accountBucket, scope: scope)
                && (bucket == nil || accountBucket == bucket)
        }
    }

    /// Depots with total-only historical data matching the active owner and EUR total scope.
    func visibleUnitemizedDepots(owner: WealthOwnerFilter, scope: WealthScope, tangibleIds: Set<Int64>) -> [Account] {
        guard scope == .all || scope == .securities else { return [] }
        return unitemizedDepots.filter { a in
            a.archivedUnix == nil && a.inTotal && a.currency == "EUR" && owner.keeps(a) && !tangibleIds.contains(a.id)
        }
    }

    /// Depots with partial position data (sum differs from depot total) matching active owner and EUR scope.
    func visiblePartiallyItemizedDepots(owner: WealthOwnerFilter, scope: WealthScope, tangibleIds: Set<Int64>) -> [Account] {
        guard scope == .all || scope == .securities else { return [] }
        return partiallyItemizedDepots.filter { a in
            a.archivedUnix == nil && a.inTotal && a.currency == "EUR" && owner.keeps(a) && !tangibleIds.contains(a.id)
        }
    }

    /// Sachwerte accounts whose sum leaves out an item without a valuation, matching active owner and EUR scope.
    func visiblePartiallyValuedTangibles(owner: WealthOwnerFilter, scope: WealthScope, tangibleIds: Set<Int64>) -> [Account] {
        guard scope == .all || scope == .tangibles else { return [] }
        return partiallyItemizedDepots.filter { a in
            a.archivedUnix == nil && a.inTotal && a.currency == "EUR" && owner.keeps(a) && tangibleIds.contains(a.id)
        }
    }

    private func matchesScope(_ bucket: WealthBucket, scope: WealthScope) -> Bool {
        switch scope {
        case .all: return true
        case .cash: return bucket == .cash
        case .securities: return bucket == .securities
        case .tangibles: return bucket == .tangibles
        }
    }

    /// Structured account identity for snapshot/history task invalidation:
    /// separate fields avoid delimiter collisions (e.g. `:` in name, owner, or bankName) and cover
    /// everything the snapshot copies from live accounts or uses for scope/filtering.
    struct AccountFingerprint: Hashable {
        let id: Int64
        let balanceCents: Int64
        let transactionCount: UInt32
        let balanceDate: String
        let openingBalanceCents: Int64?
        let openingBalanceDate: String
        let inTotal: Bool
        let inHistory: Bool
        let archivedUnix: Int64?
        let kind: AccountKind
        let userGroupUuid: String?
        let bankName: String
        let owner: String
        let name: String

        init(_ account: Account) {
            id = account.id
            balanceCents = account.balanceCents
            transactionCount = account.transactionCount
            balanceDate = account.balanceDate
            openingBalanceCents = account.openingBalanceCents
            openingBalanceDate = account.openingBalanceDate
            inTotal = account.inTotal
            inHistory = account.inHistory
            archivedUnix = account.archivedUnix
            kind = account.kind
            userGroupUuid = account.userGroupUuid
            bankName = account.bankName
            owner = account.owner
            name = account.name
        }
    }

    /// Fingerprint of account balances, booking counts and valuation dates: detects local edits/imports
    /// so an active Stichtag snapshot reloads immediately when underlying ledger data changes. It also
    /// covers what the snapshot copies from the live account or what decides its scope (name, bankName,
    /// owner, kind, group, counted in the total, archived): an edit in the account settings shows at once.
    /// The opening balance and its date decide from which day on a computed balance is known.
    static func accountsFingerprint(_ accounts: [Account]) -> [AccountFingerprint] {
        accounts.map(AccountFingerprint.init)
    }

    /// True when a Sachwerte account's shown items all lack a valuation on the Stichtag
    /// (e.g. its valued house is hidden and only unvalued gold remains).
    func isUnvaluedOnlyTangible(_ account: Account, assets: [Int64: [ClassifiedAsset]]) -> Bool {
        let items = assets[account.id] ?? []
        return !items.isEmpty && items.allSatisfy { $0.assetItemId.map(unvaluedTangibleItemIds.contains) ?? false }
    }

    /// Ids of tangible accounts in `summary` whose shown items all lack a valuation on the Stichtag.
    func unvaluedOnlyTangibleIds(_ summary: WealthSummary, assets: [Int64: [ClassifiedAsset]]) -> Set<Int64> {
        Set(summary.tangibles.filter { isUnvaluedOnlyTangible($0, assets: assets) }.map(\.id))
    }

    /// True when the Stichtag knows no value of the shown tab but misses some: the total is
    /// unknown then, not 0. `assets`: the shown positions per account (direct property may be
    /// hidden). A Sachwerte account whose shown items all lack a valuation (its valued house is
    /// hidden, the art has no value that day) contributes no known value either. So does a
    /// liability left out of the total (`includingLiabilities` false: its debt is not deducted
    /// and it holds no credit).
    func lacksAllData(_ summary: WealthSummary, assets: [Int64: [ClassifiedAsset]] = [:], owner: WealthOwnerFilter,
                      scope: WealthScope, tangibleIds: Set<Int64>, includingLiabilities: Bool = true) -> Bool {
        let unvaluedOnly = unvaluedOnlyTangibleIds(summary, assets: assets).count
        let excluded = summary.liabilities.filter { !includingLiabilities && $0.balanceCents < 0 }.count
        let known = WealthBucket.allCases.reduce(0) { $0 + summary.accounts($1).count } - unvaluedOnly - excluded
        return known == 0
            && (unvaluedOnly > 0 || !visibleMissingAccounts(owner: owner, scope: scope, tangibleIds: tangibleIds).isEmpty)
    }

    /// True when the Stichtag knows no gross-asset value (cash, securities, valued tangibles, or
    /// positive card credit) for the shown tab while at least one gross-asset account lacks data.
    /// Used by the class-view total, which always displays gross assets and never deducts debt.
    func lacksAllGrossData(_ summary: WealthSummary, assets: [Int64: [ClassifiedAsset]] = [:], owner: WealthOwnerFilter,
                           scope: WealthScope, tangibleIds: Set<Int64>) -> Bool {
        let unvaluedOnly = unvaluedOnlyTangibleIds(summary, assets: assets).count
        let known = summary.cash.count
            + summary.depots.count
            + (summary.tangibles.count - unvaluedOnly)
            + summary.liabilities.filter { $0.balanceCents > 0 }.count
        let missingGross = visibleMissingAccounts(owner: owner, scope: scope, tangibleIds: tangibleIds)
            .contains { WealthBucket.bucket(for: $0, tangible: tangibleIds.contains($0.id)) != .liabilities }
        return known == 0 && (unvaluedOnly > 0 || missingGross)
    }

    /// Clicking the already-selected date or today resets back to today (`nil`); any earlier date fixes it.
    static func toggleSelection(clicked isoDate: String, current: String?, today: String = DateText.iso(Date())) -> String? {
        if isoDate == current || isoDate >= today { return nil }
        return isoDate
    }

    /// Clicking a day (`start == last`) or aggregated bar (`start...last`): if the current selection already
    /// falls inside the highlighted bar's period, toggles off back to today (`nil`); otherwise fixes `last`.
    static func toggleRangeSelection(start: String, last: String, current: String?, today: String = DateText.iso(Date())) -> String? {
        if let current, current >= start, current <= last { return nil }
        return toggleSelection(clicked: last, current: current, today: today)
    }

    /// ISO date one Gregorian calendar year before `isoDate` (for historical 12-month income totals).
    static func oneYearBefore(_ isoDate: String) -> String {
        var gregorian = Calendar(identifier: .gregorian)
        gregorian.timeZone = .autoupdatingCurrent
        guard let d = DateText.parseISODay(isoDate),
              let prev = gregorian.date(byAdding: .year, value: -1, to: d) else { return isoDate }
        return DateText.iso(prev)
    }

    /// Production loader used by `WealthView.loadSnapshot()`: fetches the historical snapshot off
    /// the main actor and projects it against the current live accounts.
    @MainActor
    static func load(date: String, from model: AppModel) async throws -> Self? {
        let loaded = try await model.vaultOffMain { vault in
            try vault.wealthSnapshotOn(date: date, accountIds: [])
        }
        return loaded.map { Self(snapshot: $0, liveAccounts: model.allAccounts) }
    }
}

/// Transactions of the depots a Stichtag shows that are archived by now. Loaded apart from today's
/// data: a failed read leaves that untouched, and what is not loaded is unknown, not "no payments".
struct ArchivedDepotTransactions {
    /// Only depots whose transactions were read.
    var byDepot: [Int64: [SecurityTransaction]] = [:]

    /// Today's transactions followed by those of the `archived` depots. `live` can still hold rows of
    /// a depot archived a moment ago: they are left out, so nothing counts twice.
    func feed(_ live: [SecurityTransaction], archived: [Int64]) -> [SecurityTransaction] {
        guard !archived.isEmpty else { return live }
        let ids = Set(archived)
        return live.filter { !ids.contains($0.accountId) } + archived.flatMap { byDepot[$0] ?? [] }
    }
    /// Whether the transactions of every `archived` depot among `shown` are known.
    func covers(_ shown: Set<Int64>, archived: [Int64]) -> Bool {
        archived.allSatisfy { !shown.contains($0) || byDepot[$0] != nil }
    }
}

/// Production `.task(id:)` identity for `WealthView`'s pinned snapshot reload: changing any input
/// triggers a fresh `WealthSnapshotViewData.load` while `selectedDate` stays fixed.
enum WealthSnapshotTaskKey: Equatable {
    case live
    case historical(date: String, accounts: [WealthSnapshotViewData.AccountFingerprint],
                    vaultRevision: Int, classificationVersion: Int, syncStamp: String,
                    retryToken: Int, offlineRevision: Int, assetRevision: Int)

    @MainActor
    static func make(selectedDate: String?, model: AppModel, syncStamp: String, retryToken: Int) -> Self {
        guard let selectedDate else { return .live }
        // a manual booking moved to another day or an older Sachwert valuation changes neither
        // balance nor count: their own revisions
        return .historical(
            date: selectedDate,
            accounts: WealthSnapshotViewData.accountsFingerprint(model.allAccounts),
            vaultRevision: model.vaultRevision,
            classificationVersion: model.assetClassificationVersion,
            syncStamp: syncStamp,
            retryToken: retryToken,
            offlineRevision: model.offlineStore.changeRevision,
            assetRevision: model.assetStore.changeRevision
        )
    }
}
