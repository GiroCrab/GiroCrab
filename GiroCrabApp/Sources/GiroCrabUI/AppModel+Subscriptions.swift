import Foundation
import GiroCrabCore

/// Abo-Übersicht (GitHub #1787). The mark and the contract fields belong to the series
/// (`seriesKey`), not to the payee: two contracts with one payee (two streaming plans, several
/// in-app subscriptions) are separate series as long as their amounts differ. Manual entries are
/// stored next to them. All of it is one JSON setting in the vault: no schema step.
extension AppModel {
    /// Nothing of the previous vault stays (demo ↔ own vault, lock): data, bookings, selection, waiting reloads.
    func resetSubscriptionState() {
        subscriptionReloadTask?.cancel()
        subscriptionReloadTask = nil
        pendingSubscriptionReload = nil
        reloadsAllSubscriptionAccounts = false
        subscriptionDataLoaded = false
        subscriptionData = SubscriptionData()
        movedSubscriptionKeys = [:]
        subscriptionBookings = [:]
        selectedSubscriptionID = nil
    }

    /// Only the write path reports a failed read (`reportsFailure`): `refreshRecurring` loads on every reload,
    /// and an alert in views that have nothing to do with subscriptions would be wrong.
    /// A failed read keeps what is there and blocks writing: an unreadable setting must never be
    /// replaced by an empty snapshot that the next edit would then store over the real contracts.
    func loadSubscriptionData(reportsFailure: Bool = false) {
        guard let vault else { return }
        do {
            let current = try vault.getSetting(key: SubscriptionStore.settingKey)
            let legacy = current == nil ? try vault.getSetting(key: SubscriptionStore.legacySettingKey) : nil
            guard let loaded = SubscriptionStore.parse(current, legacy: legacy) else {
                // stored but unreadable: keep what is shown and block writing, else the next edit would
                // replace the real contracts by an empty snapshot
                subscriptionDataLoaded = false
                if reportsFailure { errorMessage = String(localized: "Die gespeicherten Abo-Daten sind nicht lesbar. Änderungen werden nicht gespeichert.") }
                return
            }
            if loaded != subscriptionData { subscriptionData = loaded }
            subscriptionDataLoaded = true
        } catch {
            // an unreadable setting blocks writing, even when an earlier read had worked:
            // the snapshot in memory may be older than what is stored
            subscriptionDataLoaded = false
            if reportsFailure { errorMessage = describe(error) }
        }
    }

    /// Mutations copy `subscriptionData` first, so it must be loaded before that copy is taken.
    private func ensureSubscriptionDataLoaded() -> Bool {
        if !subscriptionDataLoaded { loadSubscriptionData(reportsFailure: true) }
        return subscriptionDataLoaded
    }

    /// Publishes the new value only after it is stored; false when nothing was written.
    @discardableResult
    private func storeSubscriptionData(_ value: SubscriptionData) -> Bool {
        guard let vault else { return false }
        guard ensureSubscriptionDataLoaded() else { return false }
        do {
            try vault.setSetting(key: SubscriptionStore.settingKey, value: SubscriptionStore.encode(value))
        } catch {
            errorMessage = describe(error)
            return false
        }
        subscriptionData = value
        return true
    }

    private func remember(_ s: RecurringSeries, in d: inout SubscriptionDetails) {
        d.baseKey = s.baseKey
        d.lastAmountCents = s.amountCents
        d.accountId = s.accountId
        // taken once: a successor of this series (price rise) shows up next to it too, and must stay a candidate
        if d.siblingKeys == nil {
            d.siblingKeys = recurring.filter { $0.baseKey == s.baseKey && $0.seriesKey != s.seriesKey }.map(\.seriesKey)
        }
    }

    /// The base key an entry belongs to: stored, else the series key without its amount suffix (`…#1299`).
    private static func baseKey(of key: String, _ d: SubscriptionDetails) -> String {
        if let b = d.baseKey { return b }
        guard let r = key.range(of: #"#-?\d+$"#, options: .regularExpression) else { return key }
        return String(key[..<r.lowerBound])
    }

    /// The amount a series key carries (`…#1299`, the core writes it without a sign); nil for keys without one.
    private static func amount(of key: String) -> Int64? {
        guard let r = key.range(of: #"#-?\d+$"#, options: .regularExpression) else { return nil }
        return Int64(key[r].dropFirst())
    }

    /// Unmarked series that are a known sibling under a new key (its price changed too): their amount is at least
    /// as near to that vanished sibling as to the entry's own. They must stay excluded like the sibling itself.
    private func renamedSiblings(of d: SubscriptionDetails, base: String, in data: SubscriptionData) -> [String] {
        guard let own = d.lastAmountCents, let known = d.siblingKeys else { return [] }
        let live = Set(recurring.map(\.seriesKey))
        let gone = known.filter { !live.contains($0) }.compactMap(Self.amount(of:))
        return recurring.filter { s in
            s.baseKey == base && data.entries[s.seriesKey] == nil && !known.contains(s.seriesKey)
                && (d.accountId == nil || d.accountId == s.accountId)
                // magnitudes: the keys carry no sign, the amounts of expenses are negative
                && gone.contains { abs(abs(s.amountCents) - abs($0)) <= abs(abs(s.amountCents) - abs(own)) }
        }.map(\.seriesKey)
    }

    /// The series key follows the typical amount, so a price rise or a second contract of the same payee
    /// gives a marked series a new key: the entry would drop out of the list with its contract fields.
    /// Entries whose key is no longer there move to the series with the same base key, when that is
    /// unambiguous (one unmarked candidate within half of the last known amount, no marked series in that window,
    /// claimed by no other entry).
    /// Also keeps the identity fields of the live entries current. Only touches what is visible now:
    /// `recurring` covers the selected accounts, so an entry of another account is left alone.
    func reconcileSubscriptionKeys() {
        guard subscriptionDataLoaded, !recurring.isEmpty else { return }
        var data = subscriptionData
        let live = Set(recurring.map(\.seriesKey))
        // All claims first, then the moves: which entry wins must never depend on the order of the dictionary.
        var claims: [String: [RecurringSeries]] = [:]
        for (key, d) in subscriptionData.entries where !live.contains(key) {
            let base = Self.baseKey(of: key, d)
            let excluded = Set((d.siblingKeys ?? []) + renamedSiblings(of: d, base: base, in: subscriptionData))
            // Never by payee alone: a contract that ended must not hand its fields to another, never marked
            // contract of the same payee. The amount has to stay within half of the last known one
            // (12.99 → 14.99 € is a price rise, 12.99 → 2.99 € is another contract).
            guard let last = d.lastAmountCents else { continue }
            let near = recurring.filter {
                $0.baseKey == base && !excluded.contains($0.seriesKey)
                    && (d.accountId == nil || d.accountId == $0.accountId)
                    && abs($0.amountCents - last) * 2 <= abs(last)
            }
            claims[key] = near
        }
        let claimed = Dictionary(claims.values.flatMap { $0 }.map { ($0.seriesKey, 1) }, uniquingKeysWith: +)
        var moves: [String: String] = [:]
        for (key, near) in claims {
            // one candidate, and no other orphaned entry claims it; a marked series in the window makes it unclear
            // too (it may be the real successor, marked again), but the entry still counts as a claimant
            guard near.count == 1, let target = near.first, claimed[target.seriesKey] == 1,
                  data.entries[target.seriesKey] == nil,
                  var moved = data.entries[key] else { continue }
            // earlier siblings stay excluded, also those not visible right now; the current ones are added
            let history = moved.siblingKeys ?? []
            moved.siblingKeys = nil
            remember(target, in: &moved)
            moved.siblingKeys = history + (moved.siblingKeys ?? []).filter { !history.contains($0) }
            data.entries[key] = nil
            data.entries[target.seriesKey] = moved
            moves[key] = target.seriesKey
        }
        for s in recurring {
            guard var d = data.entries[s.seriesKey] else { continue }
            let before = d
            remember(s, in: &d)
            let renamed = renamedSiblings(of: d, base: s.baseKey, in: data)
            if !renamed.isEmpty { d.siblingKeys = (d.siblingKeys ?? []) + renamed }
            if d != before { data.entries[s.seriesKey] = d }
        }
        guard data != subscriptionData else { return }
        let accounts = Set(recurring.compactMap { data.entries[$0.seriesKey] != nil ? $0.accountId : nil })
        guard storeSubscriptionData(data) else { return }
        // only once stored: a failed write keeps the old keys, so the selection stays on them too
        movedSubscriptionKeys.merge(moves) { $1 }
        if let key = selectedSubscriptionID, let target = moves[key] { selectedSubscriptionID = target }
        scheduleSubscriptionBookingsReload(accounts: accounts)
    }

    /// Where an entry is stored now: a reconcile may have moved it while the inspector still shows the old key
    /// (a text edit is saved after a pause, and saved again when the inspector leaves that entry).
    private func currentSubscriptionKey(_ key: String, in data: SubscriptionData) -> String {
        var key = key, seen: Set<String> = []
        while data.entries[key] == nil, let next = movedSubscriptionKeys[key], seen.insert(key).inserted { key = next }
        return key
    }

    func isSubscription(_ s: RecurringSeries) -> Bool { subscriptionData.entries[s.seriesKey] != nil }

    /// Recurring expenses and incomes that can still be marked.
    var subscriptionCandidates: [RecurringSeries] {
        recurring.filter { !isSubscription($0) }
    }

    func setSubscription(_ s: RecurringSeries, marked: Bool) {
        guard ensureSubscriptionDataLoaded() else { return }
        var data = subscriptionData
        if marked {
            var d = data.entries[s.seriesKey] ?? SubscriptionDetails()
            remember(s, in: &d)
            data.entries[s.seriesKey] = d
        } else { data.entries[s.seriesKey] = nil }
        storeSubscriptionData(data)
        if marked { scheduleSubscriptionBookingsReload(accounts: [s.accountId]) }
    }

    func setSubscriptionDetails(_ item: SubscriptionItem, _ details: SubscriptionDetails) {
        guard ensureSubscriptionDataLoaded() else { return }
        var data = subscriptionData
        if let s = item.series {
            let key = currentSubscriptionKey(s.seriesKey, in: data)
            guard let current = data.entries[key] else { return }
            var details = details
            if key != s.seriesKey {
                // the draft carries the identity of the old key: keep what the move set
                details.baseKey = current.baseKey
                details.lastAmountCents = current.lastAmountCents
                details.accountId = current.accountId
                details.siblingKeys = current.siblingKeys
            }
            guard current != details else { return }
            data.entries[key] = details
        } else if let m = item.manual, let i = data.manual.firstIndex(where: { $0.id == m.id }) {
            guard data.manual[i].details != details else { return }
            data.manual[i].details = details
        } else { return }
        storeSubscriptionData(data)
    }

    /// `amountCents` carries the sign: negative is an expense, positive an income.
    func addManualSubscription(name: String, amountCents: Int64, group: SubscriptionGroup, currency: String, startDate: String,
                               symbol: String? = nil, details: SubscriptionDetails = SubscriptionDetails()) {
        guard ensureSubscriptionDataLoaded() else { return }
        var data = subscriptionData
        data.manual.append(ManualSubscription(
            id: UUID().uuidString, name: name, amountCents: amountCents, group: group.rawValue,
            currency: currency, startDate: startDate, symbol: symbol, details: details))
        storeSubscriptionData(data)
    }

    func updateManualSubscription(_ m: ManualSubscription) {
        guard ensureSubscriptionDataLoaded() else { return }
        var data = subscriptionData
        guard let i = data.manual.firstIndex(where: { $0.id == m.id }), data.manual[i] != m else { return }
        data.manual[i] = m
        storeSubscriptionData(data)
    }

    func removeManualSubscription(id: String) {
        guard ensureSubscriptionDataLoaded() else { return }
        var data = subscriptionData
        data.manual.removeAll { $0.id == id }
        storeSubscriptionData(data)
    }

    /// A new rhythm can give the series another key. The subscription mark and its fields follow it,
    /// else the subscription would silently vanish and could only be added again without its fields.
    func carrySubscription(from old: RecurringSeries) {
        // The series is the same payee/contract (same base key); a manual rhythm also drops the amount from
        // the key, so the latest booking and the key suffix both change. Among several contracts of one
        // payee the one with the nearest amount is the same contract.
        guard ensureSubscriptionDataLoaded(),
              let details = subscriptionData.entries[old.seriesKey],
              let now = recurring.filter({ $0.baseKey == old.baseKey })
                .min(by: { abs($0.amountCents - old.amountCents) < abs($1.amountCents - old.amountCents) }),
              now.seriesKey != old.seriesKey else { return }
        var data = subscriptionData
        // Two contracts of one payee can merge into one series when a rhythm changes: if the target is
        // already marked, the old entry stays where it is (not shown, but its fields are not lost).
        if data.entries[now.seriesKey] == nil {
            data.entries[old.seriesKey] = nil
            data.entries[now.seriesKey] = details
        }
        storeSubscriptionData(data)
        if selectedSubscriptionID == old.seriesKey { selectedSubscriptionID = now.seriesKey }
        scheduleSubscriptionBookingsReload(accounts: [now.accountId])
    }

    func changeSubscriptionRhythm(_ s: RecurringSeries, to interval: RecurrenceInterval) {
        setRecurringInterval(s, interval)
    }

    /// Demo vault only: fills the view with a few subscriptions the first time it opens, so there is
    /// something to look at (a real vault never gets entries it did not ask for).
    func seedDemoSubscriptions() {
        guard options.demoSeed, demoActive, subscriptionData == SubscriptionData() else { return }
        var data = SubscriptionData()
        let expenses = recurring.filter { $0.amountCents < 0 }
        let incomes = recurring.filter { $0.amountCents > 0 }
        for s in incomes.prefix(1) { data.entries[s.seriesKey] = SubscriptionDetails() }
        for (i, s) in expenses.prefix(6).enumerated() {
            var d = SubscriptionDetails()
            if i == 0 { d.noticeValue = 1; d.noticeUnit = .months; d.contractEnd = DateText.iso(Date().addingTimeInterval(86_400 * 50)); d.renewalMonths = 12 }
            if i == 1 { d.cancelled = true; d.note = "Zum Jahresende gekündigt" }
            if i == 2 { d.note = "Familientarif" }
            data.entries[s.seriesKey] = d
        }
        var gym = ManualSubscription(id: UUID().uuidString, name: "Fitnessstudio", amountCents: -8_970,
                                     group: SubscriptionGroup.quarterly.rawValue, currency: "EUR", startDate: "2026-01-10")
        gym.details.noticeValue = 3; gym.details.noticeUnit = .weeks
        gym.details.contractEnd = DateText.iso(Date().addingTimeInterval(86_400 * 140)); gym.details.renewalMonths = 6
        data.manual = [gym, ManualSubscription(id: UUID().uuidString, name: "Haftpflichtversicherung", amountCents: -7_480,
                                               group: SubscriptionGroup.yearly.rawValue, currency: "EUR", startDate: "2026-03-01")]
        storeSubscriptionData(data)
        selectedSubscriptionID = subscriptionItems.first?.id
    }

    private func currency(ofAccount id: Int64) -> String {
        allAccounts.first { $0.id == id }?.currency ?? "EUR"
    }

    /// Everything the list shows: marked series that are still detected, plus the manual entries.
    /// A marked series that is no longer recurring drops out but keeps its fields for when it is back.
    var subscriptionItems: [SubscriptionItem] {
        var items: [SubscriptionItem] = recurring.compactMap { s in
            guard let details = subscriptionData.entries[s.seriesKey] else { return nil }
            return SubscriptionItem(
                id: s.seriesKey, name: details.displayName(detected: s.name), amountCents: s.amountCents,
                group: SubscriptionGroup(s.interval), interval: s.interval, customCount: s.customDates.count,
                currency: currency(ofAccount: s.accountId), accountId: s.accountId,
                categorySymbol: s.categorySymbol, nextDue: s.nextDue, lastDate: s.lastDate,
                series: s, manual: nil, details: details)
        }
        items += subscriptionData.manual.map { m in
            let group = m.subscriptionGroup
            return SubscriptionItem(
                id: "manual:" + m.id, name: m.name, amountCents: m.amountCents, group: group,
                interval: RecurrenceInterval.manual(group), customCount: 0, currency: m.currency, accountId: nil,
                categorySymbol: m.symbol ?? "", nextDue: group.months.flatMap { SubscriptionContract.nextPayment(anchor: m.startDate, months: $0) },
                lastDate: nil, series: nil, manual: m, details: m.details)
        }
        return items
    }

    /// Whether `b` belongs to the series (same rule as `recurringSeries(for:)`).
    private nonisolated static func belongs(_ b: Booking, to s: RecurringSeries) -> Bool {
        b.recurrenceKey == s.baseKey
            && (!s.amountSpecific || abs(b.amountCents - s.amountCents) * 100 <= abs(s.amountCents) * 15)
    }

    /// The bookings of one series. A series whose amount varies (a phone bill) keeps its range, but a
    /// one-off with the same payee (a 2,059 € purchase next to a 0.99 € subscription) is not part of it:
    /// amounts further than a factor of 4 from the series' typical amount drop out.
    nonisolated static func seriesBookings(_ all: [Booking], of s: RecurringSeries) -> [Booking] {
        let own = all.filter { belongs($0, to: s) }
        let typical = max(abs(s.amountCents), 1)
        return own.filter { abs($0.amountCents) * 4 >= typical && abs($0.amountCents) <= typical * 4 }
    }

    /// Loads the bookings of the marked series, one query per account, off the main thread. The core
    /// enriches every row of such a query, so this runs when the view appears or the marks change, not per row.
    /// Runs one reload after the other: clicking "Hinzufügen" several times in a row must not start a
    /// query per click (each holds the vault for its whole run). Only the running one and the last one execute.
    func scheduleSubscriptionBookingsReload(accounts: Set<Int64>? = nil) {
        // requests that wait collect their accounts: a cancelled one must not take its account with it
        if let accounts { pendingSubscriptionReload = (pendingSubscriptionReload ?? []).union(accounts) }
        else { reloadsAllSubscriptionAccounts = true }
        let previous = subscriptionReloadTask
        previous?.cancel()
        subscriptionReloadTask = Task { [weak self] in
            _ = await previous?.value
            guard !Task.isCancelled, let self else { return }
            let scope = reloadsAllSubscriptionAccounts ? nil : pendingSubscriptionReload
            pendingSubscriptionReload = nil
            reloadsAllSubscriptionAccounts = false
            await reloadSubscriptionBookings(accounts: scope)
        }
    }

    /// `accounts`: only these accounts are queried again, the others keep what they have.
    func reloadSubscriptionBookings(accounts only: Set<Int64>? = nil) async {
        let allMarked = recurring.filter { subscriptionData.entries[$0.seriesKey] != nil }
        guard !allMarked.isEmpty else { subscriptionBookings = [:]; return }
        let marked = only.map { keep in allMarked.filter { keep.contains($0.accountId) } } ?? allMarked
        guard !marked.isEmpty else { return }
        let from = Calendar.current.date(byAdding: .year, value: -4, to: Date()).map(DateText.iso)
        let byAccount = Dictionary(grouping: marked, by: \.accountId)
        do {
            let result = try await vaultOffMain { vault -> [String: [Booking]] in
                var out: [String: [Booking]] = [:]
                for (account, series) in byAccount {
                    let filter = BookingFilter(
                        accountIds: [account], categoryId: nil, includeSubcategories: true, uncategorizedOnly: false,
                        search: nil, dateFrom: from, dateTo: nil, limit: 5000, offset: 0, scope: .all,
                        merchantKey: nil, direction: .all, checked: nil, wholeDays: false,
                        amountMinCents: nil, amountMaxCents: nil)
                    let bookings = try vault.listTransactions(filter: filter).transactions
                    for s in series { out[s.seriesKey] = Self.seriesBookings(bookings, of: s) }
                }
                return out
            }
            if let result {
                let live = Set(allMarked.map(\.seriesKey))
                subscriptionBookings = only == nil ? result
                    : subscriptionBookings.filter { live.contains($0.key) }.merging(result) { _, new in new }
            }
        } catch {
            errorMessage = describe(error)
        }
    }

    /// Totals per currency of the given items (#569: never one sum across currencies); EUR first.
    nonisolated static func subscriptionTotals(_ items: [SubscriptionItem], cents: (SubscriptionItem) -> Int64) -> [(currency: String, cents: Int64)] {
        var sums: [String: Int64] = [:]
        for i in items { sums[i.currency, default: 0] += cents(i) }
        return sums.map { (currency: $0.key, cents: $0.value) }
            .sorted { ($0.currency == "EUR" ? "" : $0.currency) < ($1.currency == "EUR" ? "" : $1.currency) }
    }
}
