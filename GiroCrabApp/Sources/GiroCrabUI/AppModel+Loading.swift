import Foundation
import SwiftUI
import GiroCrabCore

extension AppModel {
    // MARK: - Loading

    /// A totals reload supersedes category snapshots and refreshes the cashflow
    /// card even when the proof list keeps exactly the same bookings.
    func invalidateTotals() {
        categoryRefreshTask?.cancel()
        categoryRefreshTask = nil
        totalsVersion += 1
    }

    func reloadAll() {
        invalidateTotals()
        assetClassificationVersion += 1
        merchantSettingsRevision += 1
        let all = Perf.signposter.beginInterval("reloadAll")
        defer { Perf.signposter.endInterval("reloadAll", all) }
        reloadAccounts()
        reloadSecuritySymbols()
        refreshSidebarCounts()
        refreshSalaryCycle()
        refreshRecurring()
        mirrorDocumentsIfEnabled()
        reloadHistory()
        reloadCategories()
        reloadBookings()
        reloadRules()
        reloadTags()
        reloadSettings()
        reloadDashboard()
        // a sync can bring scheduled transfers: an open „Geplant“ page reloads via its task key (#1745)
        plannedVersion += 1
    }

    /// `reloadAll` for changes that come from outside the UI (bank sync, iCloud merge, local
    /// interface): the small lookups reload at once, everything that scans the bookings loads in
    /// the background and replaces the shown data in one go.
    func reloadAllInBackground() {
        guard isUnlocked else { return }
        advanziaHoldRevision &+= 1
        // a sync can change the effective total set: supersede edit snapshots
        // that still carry the pre-sync totals (#337), like `reloadAll` does
        invalidateTotals()
        assetClassificationVersion += 1
        merchantSettingsRevision += 1
        reloadAccounts()
        reloadSecuritySymbols()
        refreshSidebarCounts()
        // a merge can bring a collection submitted on another device: an open „Lastschriften“ page
        // would offer those mandates again. Not by `mandatesVersion`: that resets a creditor ID being typed.
        if sidebarSelection == .directDebits { Task { await reloadMandates() } }
        mirrorDocumentsIfEnabled()
        reloadRules()
        reloadTags()
        reloadSettings()
        reloadDashboard()
        // Cached merchant totals are stale whatever the load's outcome; a scan still
        // running from before the change must not write back. The selected booking's
        // history restarts once the selection load has published the new page:
        // started now, it would read the booking's old row.
        merchantStatsTask?.cancel()
        merchantStatsCache = [:]
        // iCloud may bring only a new scheduled transfer: reload an open „Geplant“ page (#1745)
        plannedVersion += 1
        // a merge can bring or delete stored documents (#2124): reload an open list
        documentsVersion += 1
        // the contracts `refreshRecurring` reads besides the series (a setting, no booking scan)
        loadSubscriptionData()
        startSelectionLoad(keepingShown: true)
        // merchant settings from another device may leave the merchant filter empty (#1373)
        if merchantFocus != nil { Task { [weak self] in await self?.leaveStaleMerchantFocus() } }
    }

    func reloadAccounts() {
        guard let vault else { return }
        runCore {
            applyAccountGroups(try vault.listAccountGroups(), try vault.listUserGroups())
            connections = try vault.listBankConnections()
            connectionKeys = Dictionary(uniqueKeysWithValues: connections.compactMap { c in
                (try? vault.connectionKey(connectionId: c.id)).map { (c.id, $0) }
            })
        }
    }

    /// Badge counts of „Geplant“, „Lastschriften“ and the unread documents: `COUNT(*)`s off the main thread.
    func refreshSidebarCounts() {
        guard isUnlocked else { return }
        sidebarCountsGeneration &+= 1
        let generation = sidebarCountsGeneration
        Task { [weak self] in
            guard let self,
                  let r = try? await self.vaultOffMain({ v in
                      (Int(try v.countPlannedPayments()), Int(try v.countActiveMandates()), Int(try v.unseenDocumentCount()),
                       Set(try v.documentAccountIds()))
                  }) else { return }
            guard self.sidebarCountsGeneration == generation else { return }
            if self.plannedCount != r.0 { self.plannedCount = r.0 }
            if self.mandateCount != r.1 { self.mandateCount = r.1 }
            if self.unseenDocumentCount != r.2 { self.unseenDocumentCount = r.2 }
            if self.documentAccountIDs != r.3 { self.documentAccountIDs = r.3 }
        }
    }

    func reloadCategories() {
        settlePendingSelectionLoad()
        guard let vault else { return }
        // `categories` are the rows the individual queries name; they are read for the request first
        let request = categorySumsRequest
        runCore {
            publish(try vault.categorySums(request))
            // the first load of a launch or vault knows no categories, so no pinned query: with them, load once more
            let known = categorySumsRequest
            if known != request { publish(try vault.categorySums(known)) }
            categoryTree = Self.buildTree(categories)
            // also clears a set left from another scope or vault
            loadScopeCategories()
            uncategorizedFilteredCount = Int(try vault.countTransactions(filter: uncategorizedCountFilter(request)))
            uncategorizedPillCounted = try Self.countUncategorizedPill(vault, uncategorizedPillFilter)
        }
        dropVanishedCategories()
    }

    /// A selected category is gone (deleted, with its main category or on another device): title and sum would no longer match.
    func dropVanishedCategories() {
        if let ids = sidebarSelection?.categoryIDs, !ids.allSatisfy({ categoryTree.node($0) != nil }) {
            showAllAccountsBeforeReload()  // should the reload below fail
            sidebarSelection = .allAccounts
        }
        dropVanishedGroups()
    }

    /// All categories picked together with their main categories, as the title names two or how many; nil for any other selection.
    var pickedCategoryNames: String? {
        guard case .categories(let ids) = shownSelection else { return nil }
        return categories.filter { ids.contains($0.id) }.map(\.path).joined(separator: ", ")
    }

    func applyAccountGroups(_ groups: [AccountGroup], _ userGroups: [UserGroup]) {
        self.groups = groups
        if !isDemo && !options.freshVault {
            UsedCreditDisplay.migrateAmazonVisa(accounts: allAccounts, defaults: AppDefaults.store)
        }
        self.userGroups = userGroups
        // a group removed or combined (also via sync) can't stay selected
        if case .userGroup(let u) = sidebarSelection, !userGroups.contains(where: { $0.uuid == u }) {
            sidebarSelection = .allAccounts
        }
        // `allAccounts` holds the incoming ones; the index behind `account(for:)` is rebuilt below
        if case .accounts(let ids) = sidebarSelection, !Set(ids).isSubset(of: allAccounts.map(\.id)) {
            sidebarSelection = .allAccounts
        }
        if case .bank(let key) = sidebarSelection, bankGroup(for: key) == nil {
            sidebarSelection = .allAccounts
        }
        // a section whose last account left (another kind, #1630): no account ids would filter
        // as "all accounts" while the sidebar still names the section
        if case .group(let id) = sidebarSelection, groups.first(where: { $0.id == id })?.accounts.isEmpty ?? true {
            sidebarSelection = .allAccounts
        }
        rebuildAccountIndex()
        dropVanishedGroups()
        accountsLoaded = true
        // After unlocking or a sync: a transfer link that came meanwhile.
        resumePaymentLink()
    }

    func reloadDashboard() {
        guard vault != nil else { return }
        // Only the Investments scope shows it (~180 ms on 30k bookings): load it in
        // the background there, otherwise when the scope is opened (`dashboardStale`).
        // The KPI tiles fall back to it while `selectionFlow` is nil, so a first load is not skipped.
        if scope == .investments || dashboard == nil { loadDashboard() } else { dashboardTask?.cancel(); dashboardStale = true }
    }

    /// The investment dashboard reads every booking (~150 ms on 30k): off the
    /// main thread when it only follows an edit or a scope switch.
    func loadDashboard() {
        dashboardTask?.cancel()
        guard let vault else { return }
        dashboardStale = false
        dashboardTask = Task { [weak self] in
            do {
                let d = try await Self.offMain { try vault.investmentDashboard(months: 6) }
                guard !Task.isCancelled, let self, self.vault === vault else { return }
                self.dashboard = d
            } catch {
                guard !Task.isCancelled, !(error is CancellationError), let self else { return }
                self.errorMessage = describe(error)
            }
        }
    }

    /// The categories of the booking filter for the sidebar (`scopeCategoryIDs`); the core reads
    /// every booking for it, so it runs off the main thread. Scope changes and edit refreshes call
    /// it always, the background selection load after a sync or merge and when the set of category
    /// ids changed: a category assigned meanwhile must not stay hidden, but a plain period or
    /// account change (only the amounts differ) must not scan every booking again.
    /// A failed load keeps the list empty (no fallback to every category) and reports the error.
    func loadScopeCategories() {
        scopeCategoriesAwaitRefresh = false
        scopeCategoryTask?.cancel()
        let scope = scope
        guard scope != .all, let vault else {
            if scopeCategoryIDs != nil { scopeCategoryIDs = nil }
            return
        }
        scopeCategoryTask = Task { [weak self] in
            do {
                let ids = try await Self.offMain { try vault.categoriesInScope(scope: scope) }
                guard !Task.isCancelled, let self, self.vault === vault, self.scope == scope else { return }
                let next = Set(ids)
                if self.scopeCategoryIDs != next { self.scopeCategoryIDs = next }
            } catch {
                guard !Task.isCancelled, !(error is CancellationError), let self,
                      self.vault === vault, self.scope == scope else { return }
                self.errorMessage = describe(error)
            }
        }
    }

    /// After an edit that can change a merchant's history: drop the cache, load again.
    func reloadMerchantStats() {
        merchantStatsCache = [:]
        loadMerchantStats()
    }

    /// Merchant history of the selected booking. The core scans every booking
    /// once for it (total and own account together), so it runs off the main
    /// thread and is cached per merchant; the short delay keeps arrow-key
    /// navigation from queueing one scan per row.
    /// `keepShown`: after a data change the shown history of the same merchant
    /// stays until the fresh one arrives (no flicker).
    func loadMerchantStats(keepShown: Bool = false) {
        merchantStatsTask?.cancel()
        guard let vault, let booking = selectedBooking else {
            merchantStats = nil; merchantAccountStats = nil; merchantStatsKey = nil; return
        }
        let key = booking.merchant.key, accountId = booking.accountId
        // the account's own history lives in the same cache under a composite key
        let ownKey = "\(accountId)|\(key)"
        if let cached = merchantStatsCache[key], let own = merchantStatsCache[ownKey] {
            merchantStats = cached; merchantAccountStats = (accountId, own); merchantStatsKey = key; return
        }
        if !(keepShown && merchantStatsKey == key) { merchantStats = nil; merchantAccountStats = nil; merchantStatsKey = nil }
        merchantStatsTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(80))
            guard !Task.isCancelled else { return }
            let stats = await Task.detached(priority: .userInitiated) {
                Perf.interval("merchantStats") {
                    guard let h = try? vault.merchantHistory(merchantKey: key, accountId: accountId)
                    else { return nil as (MerchantStats, MerchantStats)? }
                    return (h.all, h.account)
                }
            }.value
            // A vault switch or data change in the meantime cancels this task.
            guard !Task.isCancelled, let self, let (all, own) = stats else { return }
            self.merchantStatsCache[key] = all
            self.merchantStatsCache[ownKey] = own
            if let now = self.selectedBooking, now.merchant.key == key {
                self.merchantStats = all; self.merchantStatsKey = key
                self.merchantAccountStats = now.accountId == accountId ? (accountId, own) : nil
            }
        }
    }

    /// The loaded history at the merchant of `booking`, nil until it is there. `all` counts euros only (#569): for an
    /// account in another currency its own figures lead when there are none in euros.
    func merchantFigures(for booking: Booking) -> MerchantFigures? {
        guard let all = merchantStats, all.key == booking.merchant.key else { return nil }
        let own = merchantAccountStats.flatMap { $0.accountId == booking.accountId && $0.stats.key == all.key ? $0.stats : nil }
        let currency = sumCurrency(forAccounts: [booking.accountId])
        guard currency != "EUR" else {
            return MerchantFigures(all: all, account: own.flatMap { $0.count < all.count ? $0 : nil }, accountCurrency: currency)
        }
        guard let own else { return nil }
        return MerchantFigures(all: all.count > 0 || own.count == 0 ? all : nil, account: own.count > 0 ? own : nil, accountCurrency: currency)
    }

    /// Category suggestion from the history (#664) for the selected booking; the
    /// core decides which bookings get one (as in "Ohne Kategorie"). It keeps the
    /// history until the data changes; the first call after a change scans it, so
    /// off the main thread and after the same short delay as the merchant history.
    /// `keepShown`: as in `loadMerchantStats`.
    func loadCategorySuggestion(keepShown: Bool = false) {
        categorySuggestionTask?.cancel()
        // a categorised booking needs no call (and loses a shown suggestion at once)
        guard let booking = selectedBooking, booking.categoryId == nil else {
            categorySuggestion = nil; return
        }
        let id = booking.id
        if !(keepShown && categorySuggestion?.bookingId == id) { categorySuggestion = nil }
        categorySuggestionTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(80))
            guard !Task.isCancelled, let self else { return }
            // nil when the call failed or the vault changed: no stale suggestion stays
            let found = try? await self.vaultOffMain { vault in
                try Perf.interval("categorySuggestion") { try vault.suggestCategories(bookingIds: [id]).first }
            }
            guard !Task.isCancelled, self.selectedBooking?.id == id else { return }
            self.categorySuggestion = found ?? nil
        }
    }

    /// Suggestions for the uncategorised rows of the list (#664): one background
    /// call after each change of `bookings` (reload, paging, an edit's patch); the
    /// shown ones stay until the new set arrives. The core decides which rows get one
    /// and keeps the history until the data changes, so an unchanged vault costs
    /// about 1.5 ms per 100 rows.
    func loadListSuggestions() {
        listSuggestionsTask?.cancel()
        let ids = bookings.filter { $0.categoryId == nil }.map(\.id)
        guard !ids.isEmpty else {
            if !listSuggestions.isEmpty { listSuggestions = [:] }
            return
        }
        listSuggestionsTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(80))
            guard !Task.isCancelled, let self else { return }
            let found = try? await self.vaultOffMain { vault in
                try Perf.interval("listSuggestions") { try vault.suggestCategories(bookingIds: ids) }
            }
            guard !Task.isCancelled else { return }
            // a failed call or a swapped vault leaves no stale suggestions
            self.listSuggestions = Dictionary(((found ?? nil) ?? []).map { ($0.bookingId, $0) }, uniquingKeysWith: { a, _ in a })
        }
    }

    static func buildTree(_ flat: [GiroCrabCore.Category]) -> [CategoryNode] {
        func children(of parent: Int64?) -> [CategoryNode] {
            flat.filter { $0.parentId == parent }.map { c in
                let kids = children(of: c.id)
                return CategoryNode(category: c, children: kids.isEmpty ? nil : kids)
            }
        }
        return children(of: nil)
    }

    /// The stream starts with the newest bookings (one page, rounded up to whole
    /// days) and appends further pages while the user scrolls. A click on an
    /// older day in the balance chart raises the limit until that day is loaded.
    static let defaultListLimit: UInt32 = 300

    /// Every full reload calls this first: a page still on its way belongs to the old list.
    func dropPendingPage() {
        refundRevision &+= 1
        listGeneration += 1
        loadMoreTask?.cancel()
        loadMoreTask = nil
        isLoadingMoreBookings = false
        isSelectingAllBookings = false
        // Ende's load is cancelled with the page: its completion never clears the flag
        pendingEndMove = false
    }

    /// More bookings match the current filter than are loaded (list limit reached).
    var hasMoreBookings: Bool {
        // the previous selection's page may still show during a selection load
        guard selectionLoadTask == nil, let total = page?.totalCount else { return false }
        return UInt32(loadedMatchingCount) < total
    }

    var remainingBookingCount: Int {
        max(0, Int(page?.totalCount ?? 0) - loadedMatchingCount)
    }

    /// The lingering row, when it is on screen without matching the filter.
    var lingeringRowOutsideFilterID: Booking.ID? {
        guard lingeringRowOutsideFilter, let id = lingeringBookingID, booking(withID: id) != nil else { return nil }
        return id
    }

    /// Loaded bookings that match the filter: the core's offset counts only those.
    var loadedMatchingCount: Int {
        bookings.count - (lingeringRowOutsideFilterID == nil ? 0 : 1)
    }

    /// Fetches the next page off the main thread and appends it. Nothing loaded
    /// so far is fetched again, so scrolling stays smooth.
    func loadMoreBookings() {
        guard !isLoadingMoreBookings else { return }
        appendBookings(limit: appendPageSize)
    }

    /// A row of the stream was built (scrolled into view): within a third of a page of the end
    /// of the loaded rows, the next page starts, so scrolling on does not stop at the page
    /// boundary (#2372). `ordinal`: the row's position in the stream.
    func bookingRowAppeared(_ ordinal: Int) {
        guard ordinal >= bookings.count - Int(appendPageSize / 3) else { return }
        loadMoreBookings()
    }

    /// The user scrolled to the very end of the stream while more bookings exist. Rows near
    /// the end fetch the next page early, so only a jump gets here (scroll bar dragged down,
    /// a fast swipe): load the whole rest, replacing a page on its way, and stay at the end
    /// (`streamEndRequest`) instead of leaving the user in the middle of the longer list (#2372).
    func loadRestOfStream() {
        // a new list on its way drops the page anyway; „Neue Umsätze“ sorts appended bookings
        // into its account cards, not below them, and keeps loading page by page (footer);
        // a pending ⌘A or Ende loads the rest already: replacing its load would lose its
        // selection (#2436)
        guard !isReloadingList, !showsNewBookings, !isSelectingAllBookings, !pendingEndMove else { return }
        appendBookings(limit: UInt32(remainingBookingCount)) { [weak self] error in
            if error == nil { self?.streamEndRequest &+= 1 }
        }
    }

    /// Appends up to `limit` further bookings in the background, then runs `done` with
    /// the error, if any (only when the page belongs to the list still on screen).
    /// False: nothing to fetch.
    @discardableResult
    func appendBookings(limit: UInt32, then done: (@MainActor (Error?) -> Void)? = nil) -> Bool {
        guard let vault, hasMoreBookings, selectionLoadTask == nil, let shown = shownListFilter else { return false }
        // a page still on its way would only fetch part of the rest again
        loadMoreTask?.cancel()
        // the offset counts the list on screen: page on with its filter, never with a newer one
        var next = shown
        next.offset = UInt32(loadedMatchingCount)
        next.limit = limit
        let filter = next
        let generation = listGeneration
        isLoadingMoreBookings = true
        loadMoreTask = Task { [weak self] in
            let result: Result<BookingPage, Error>
            do {
                result = .success(try await Self.offMain {
                    try Perf.interval("listTransactions") { try vault.listTransactions(filter: filter) }
                })
            } catch {
                result = .failure(error)
            }
            // A full reload in the meantime has replaced the list this page belongs to.
            guard let self, !Task.isCancelled, generation == self.listGeneration else { return }
            self.loadMoreTask = nil
            self.isLoadingMoreBookings = false
            if case .success(let next) = result, !next.transactions.isEmpty {
                // the lingering row was put in place without being on the loaded pages: when
                // it matches after all, its own place in the list takes over (#1696)
                if let id = self.lingeringRowOutsideFilterID, next.transactions.contains(where: { $0.id == id }) {
                    self.bookings.removeAll { $0.id == id }
                    self.lingeringRowOutsideFilter = false
                    // the row is a regular one now: a later selection change must not remove it
                    self.lingeringBookingID = nil
                }
                Perf.interval("publishBookings") {
                    self.listBalances.merge(next)
                    self.bookings.append(contentsOf: next.transactions)
                }
                // an edit reloads exactly what is on screen
                self.listLimit = UInt32(self.bookings.count)
            }
            if case .failure(let error) = result { done?(error) } else { done?(nil) }
        }
        return true
    }

    /// Loads the list in the background far enough back to contain `day` (plus some older context),
    /// then runs `done`. False: it is loaded already, or nothing can be fetched now.
    private func loadBookings(through day: String, then done: @escaping @MainActor () -> Void) -> Bool {
        guard let vault, hasMoreBookings, var f = shownListFilter else { return false }
        // loaded, with a screenful of older rows below it: without them it cannot reach the top edge
        if let row = bookings.suffix(50).first, row.bookingDate < day { return false }
        // count the bookings from that day on
        if f.dateFrom.map({ $0 < day }) ?? true { f.dateFrom = day }
        guard let newer = try? vault.countTransactions(filter: f) else { return false }
        let missing = max(0, Int(newer) - loadedMatchingCount)
        guard appendBookings(limit: UInt32(missing + 200), then: { _ in done() }) else { return false }
        // their load is cancelled, its completion never clears the flags
        pendingEndMove = false
        isSelectingAllBookings = false
        return true
    }

    /// Raises the list limit to everything matching the current filter.
    func loadAllBookings() {
        listLimit = max(listLimit, page?.totalCount ?? listLimit)
        reloadBookings()
    }

    /// The list offers the account filter (#357): the category views, „Alle Konten“, account
    /// groups and „Neue Umsätze“. A single account has nothing to choose from.
    var showsAccountFilter: Bool { Self.offersAccountFilter(shownSelection) }

    /// The account menu needs a choice, or a filter in effect: hiding archived accounts can leave only the
    /// chosen one, and the menu must still show and clear it. A sole account is a choice too where "no filter"
    /// lists more than it, e.g. hidden archived accounts in a category (#4427).
    var offersAccountMenu: Bool {
        guard showsAccountFilter else { return false }
        let candidates = accountFilterCandidates
        if candidates.count > 1 || !categoryAccountIDs.isEmpty { return true }
        return candidates.contains { !normalizedAccountFilter([$0.id]).isEmpty }
    }

    /// The switch „Filter auch in den Kategorien anwenden“ (#1469) is offered wherever the sums do not follow the
    /// filters by themselves: „Alle Konten“, groups, banks, accounts and „Neue Umsätze“.
    var showsCategorySumsSwitch: Bool {
        switch shownSelection {
        case .account, .accounts, .allAccounts, .group, .bank, .userGroup, .newBookings: true
        default: false
        }
    }

    /// The pin (#1469) sits in the filter row of the category views.
    /// Several categories picked together and tags have no filters of their own.
    var showsCategorySumsPin: Bool { Self.isCategoryView(shownSelection) && Self.categoryFilterKey(shownSelection) != Self.sharedFilterKey }

    static func offersAccountFilter(_ selection: SidebarItem?) -> Bool {
        switch selection {
        case .category, .categories, .uncategorized, .tag, .allAccounts, .group, .bank, .userGroup, .accounts, .newBookings: true
        case .account, .documents, .planned, .directDebits, .subscriptions, .wealth, .none: false
        }
    }

    /// The tiles of a category view („Ohne Kategorie“, a category, a tag) count what the list shows: the
    /// category and every list filter (accounts, status, type, amount, search) narrow them. So do those below an
    /// opened group. Elsewhere they keep summing the whole selection and period.
    var kpiFollowsList: Bool {
        if listsOpenedGroup { return true }
        switch sidebarSelection {
        case .category, .categories, .uncategorized, .tag: return true
        default: return false
        }
    }

    /// The accounts the filter chooses from: those of the selected group, otherwise all. While the sidebar
    /// hides archived accounts, "all" offers them only when chosen (#4427). A group keeps its archived
    /// accounts: its sums are built from this list (`liveSumFilter`).
    var accountFilterCandidates: [Account] {
        let ids: [Int64]?
        switch sidebarSelection {
        case .group(let gid): ids = groups.first(where: { $0.id == gid })?.accounts.map(\.id)
        case .bank(let key): ids = bankGroup(for: key)?.accounts.map(\.id)
        case .userGroup(let uuid): ids = userGroupAccountIDs(uuid)
        case .accounts(let picked): ids = picked
        default: ids = nil
        }
        guard let ids else {
            return allAccounts.filter { showArchivedAccounts || !$0.isArchived || categoryAccountFilter.contains($0.id) }
        }
        return allAccounts.filter { ids.contains($0.id) }
    }

    /// The chosen accounts that still exist and belong to the selection, in sidebar order;
    /// empty = all of them.
    var categoryAccountIDs: [Int64] {
        guard !categoryAccountFilter.isEmpty else { return [] }
        return accountFilterCandidates.map(\.id).filter(categoryAccountFilter.contains)
    }

    /// Adds or removes one account; choosing every account is the same as no filter.
    func toggleCategoryAccount(_ id: Int64) {
        var next = Set(categoryAccountIDs)
        if !next.insert(id).inserted { next.remove(id) }
        categoryAccountFilter = normalizedAccountFilter(next)
    }

    /// Choosing every account means no filter, but only where "no filter" covers the same accounts (#4427):
    /// „Alle Konten“ and „Ohne Kategorie“ leave hidden archived accounts out (`shownAccountScope`), the other
    /// views without a sidebar restriction, such as categories and „Neue Umsätze“, include them.
    private func normalizedAccountFilter(_ chosen: Set<Int64>) -> Set<Int64> {
        let every: [Account]
        if accountFilterIsRestrictedBySidebar {
            every = accountFilterCandidates
        } else if !showArchivedAccounts, sidebarSelection == .allAccounts || sidebarSelection == .uncategorized {
            every = allAccounts.filter { !$0.isArchived }
        } else {
            every = allAccounts
        }
        return chosen == Set(every.map(\.id)) ? [] : chosen
    }

    /// The account filter's choices grouped like the sidebar's account section (#357):
    /// by user group (top-level groups with their subgroups, then "Ohne Gruppe"), by
    /// bank or by account type. Only groups that hold accounts the filter offers; empty
    /// while a sidebar group, bank or user group is selected (the menu stays flat).
    var accountFilterGroups: [AccountFilterGroup] {
        if accountFilterIsRestrictedBySidebar { return [] }
        let offered = accountFilterCandidates
        let offeredIDs = Set(offered.map(\.id))
        // the candidates' order (sidebar order) inside every group
        func pick(_ ids: [Int64]) -> [Account] {
            let wanted = Set(ids).intersection(offeredIDs)
            return offered.filter { wanted.contains($0.id) }
        }
        let groups: [AccountFilterGroup]
        switch accountView {
        case .byGroup:
            groups = userGroups.filter { $0.depth == 0 }.map { g in
                AccountFilterGroup(
                    id: "group:" + g.uuid,
                    name: g.name.isEmpty ? String(localized: "Ohne Gruppe") : g.name,
                    symbol: g.sfSymbol.isEmpty ? "folder" : g.sfSymbol,
                    accounts: pick(userGroupAccountIDs(g.uuid)))
            }
        case .byBank:
            groups = bankGroups.map {
                AccountFilterGroup(id: "bank:" + $0.id, name: $0.name, symbol: $0.sfSymbol,
                                   accounts: pick($0.accounts.map(\.id)))
            }
        case .byKind:
            groups = self.groups.map {
                AccountFilterGroup(id: "kind:\($0.id)", name: $0.name, symbol: $0.sfSymbol,
                                   accounts: pick($0.accounts.map(\.id)))
            }
        }
        return groups.filter { !$0.accounts.isEmpty }
    }

    /// The sidebar selection already limits the filter to one group, bank or user group
    /// (`accountFilterCandidates`), so the filter menu does not group its accounts again.
    private var accountFilterIsRestrictedBySidebar: Bool {
        switch sidebarSelection {
        case .group, .bank, .userGroup, .accounts: true
        default: false
        }
    }

    /// Every account of the group is chosen (an empty filter, "Alle Konten", chooses none
    /// on its own, like the single accounts).
    func isCategoryGroupChosen(_ group: AccountFilterGroup) -> Bool {
        let chosen = Set(categoryAccountIDs)
        return !chosen.isEmpty && Set(group.accountIDs).isSubset(of: chosen)
    }

    /// Adds all accounts of the group, or removes them when all of them are chosen
    /// already; like `toggleCategoryAccount`, choosing every account means no filter.
    func toggleCategoryGroup(_ group: AccountFilterGroup) {
        var next = Set(categoryAccountIDs)
        // only accounts the filter still offers: a menu built before a reload may hold stale ids
        let ids = Set(group.accountIDs).intersection(accountFilterCandidates.map(\.id))
        if !next.isEmpty && ids.isSubset(of: next) { next.subtract(ids) } else { next.formUnion(ids) }
        categoryAccountFilter = normalizedAccountFilter(next)
    }

    static let categorySumsFollowAccountFilterKey = "sidebar.categorySumsFollowAccountFilter"
    static let pinnedCategoryKeysKey = "sidebar.pinnedCategoryKeys"

    /// The list filters as they are now: status, type, amount and tags, and the chosen accounts (a single account
    /// counts as its own filter). Search, merchant focus and scope never narrow the sums (#1469).
    var liveSumFilter: CategorySumFilter {
        var accounts = categoryAccountIDs
        switch sidebarSelection {
        case .account(let id)?: accounts = [id]
        // an empty picker means every account of the group, bank or user group, as in the list
        case .group?, .bank?, .userGroup?, .accounts?: if accounts.isEmpty { accounts = accountFilterCandidates.map(\.id) }
        default: break
        }
        return CategorySumFilter(accounts: accounts, status: statusFilter, direction: directionFilter, amount: amountFilter, tags: tagFilter)
    }

    /// The filters the sums of the selected row count by (#621, #1469): in the category views the current filters
    /// of the list, in the account views none (with the pin each category counts by its own, see `categorySumsRequest`).
    var categorySumFilter: CategorySumFilter {
        showsCategoryView || categorySumsFollowAccountFilter ? liveSumFilter : .unfiltered
    }

    /// The switch applies the account's filters to the sums: in the account views while it is on.
    var sumsFollowAccountFilter: Bool { !showsCategoryView && categorySumsFollowAccountFilter }

    /// The list filters as one set.
    var currentFilterSet: ListFilterSet {
        ListFilterSet(status: statusFilter, direction: directionFilter, amount: amountFilter, tags: tagFilter,
                      accounts: categoryAccountFilter, period: period,
                      customFrom: period == .custom ? customPeriodFrom : nil, customTo: period == .custom ? customPeriodTo : nil)
    }

    /// Date range the sums count: the period of the filters, else the period shown now.
    func sumsRange(_ sums: CategorySumFilter) -> (String?, String?) {
        (sums.period ?? requestedPeriod).range(salaryCycle: salaryCycle)
    }

    /// Several categories picked together and tags always use the filters all categories share.
    static let sharedFilterKey = "shared"

    /// Key of a category view in the saved filters: „Ohne Kategorie“, one category or the shared ones; nil for every other row.
    static func categoryFilterKey(_ selection: SidebarItem?) -> String? {
        switch selection {
        case .category(let id): "c\(id)"
        case .uncategorized: "u"
        case .categories, .tag: sharedFilterKey
        default: nil
        }
    }

    /// The filters of each category, saved (#1469); the shown category's live ones are in `currentFilterSet`.
    static let categorySetsKey = "sidebar.categoryFilterSets"

    static func loadCategorySets() -> [String: ListFilterSet] {
        guard let data = AppDefaults.store.data(forKey: categorySetsKey),
              let stored = try? JSONDecoder().decode([String: StoredFilterSet].self, from: data) else { return [:] }
        return stored.mapValues(\.set)
    }

    /// The shown category is pinned: its filters are its own (#1469).
    var shownCategoryPinned: Bool {
        Self.categoryFilterKey(sidebarSelection).map(pinnedCategoryKeys.contains) ?? false
    }

    /// The pinned category whose filters count for `key`: the category itself, else the nearest pinned main category
    /// (a main category's filters also act on its subcategories until one is pinned itself); nil = the global ones.
    func governingKey(for key: String) -> String? {
        if pinnedCategoryKeys.contains(key) { return key }
        guard key.hasPrefix("c"), var id = Int64(key.dropFirst()) else { return nil }
        let parents = Dictionary(uniqueKeysWithValues: categories.map { ($0.id, $0.parentId) })
        while let parent = parents[id] ?? nil {
            if pinnedCategoryKeys.contains("c\(parent)") { return "c\(parent)" }
            id = parent
        }
        return nil
    }

    /// Where the shown category's filters come from: its own pin, a pinned main category, or the global ones.
    enum FilterOrigin { case own, mainCategory, global }
    var shownFilterOrigin: FilterOrigin {
        guard let key = Self.categoryFilterKey(sidebarSelection) else { return .global }
        guard let governing = governingKey(for: key) else { return .global }
        return governing == key ? .own : .mainCategory
    }

    /// Keeps the shown category's filters (called after each change in a category view): in the set that governs
    /// the category (its own, its main category's or the global one).
    func persistCategorySet() {
        guard !suspendsFilterReloads, !suspendsPeriodReload, let key = Self.categoryFilterKey(sidebarSelection) else { return }
        store(currentFilterSet, forKey: key)
    }

    private func store(_ set: ListFilterSet, forKey key: String) {
        if let governing = governingKey(for: key) {
            categorySets[governing] = set
            saveCategorySets()
        } else {
            globalCategoryFilters = set
        }
    }

    func saveCategorySets() {
        let stored = categorySets.mapValues(StoredFilterSet.init)
        if let data = try? JSONEncoder().encode(stored) { AppDefaults.store.set(data, forKey: Self.categorySetsKey) }
    }

    /// The filters of a category: those of the pin that governs it, else the global ones.
    func filterSet(forKey key: String) -> ListFilterSet {
        governingKey(for: key).map { categorySets[$0] ?? ListFilterSet() } ?? globalCategoryFilters
    }

    /// The criteria of a filter set for hints: status, type, amount, tags, accounts and the period.
    func filterCriteria(_ sums: CategorySumFilter) -> [String] {
        var parts: [String] = []
        if let checked = sums.checked { parts.append(String(localized: "Status: \((checked ? StatusFilter.checked : StatusFilter.new).title)")) }
        if sums.direction != .all { parts.append(sums.direction == .income ? String(localized: "Einnahmen") : String(localized: "Ausgaben")) }
        if sums.amount.isActive { parts.append(String(localized: "Betrag")) }
        if sums.untaggedOnly || !sums.tagIDs.isEmpty { parts.append(String(localized: "Tags")) }
        if !sums.accounts.isEmpty { parts.append(String(localized: "Konten: \(sums.accounts.count) von \(allAccounts.count)")) }
        return parts
    }

    /// The query counts by a criterion or by a period other than „Gesamter Zeitraum“.
    func isNarrowed(_ query: CategorySumQuery) -> Bool {
        !filterCriteria(query.filter).isEmpty || (query.filter.period ?? requestedPeriod).period != .all
    }

    /// Hover text of the pin symbol in the sidebar: the criteria of the category's own filters.
    func pinnedFilterSummary(forKey key: String) -> String {
        let set = Self.categoryFilterKey(sidebarSelection) == key ? currentFilterSet : filterSet(forKey: key)
        let sums = sumFilter(of: set)
        let parts = filterCriteria(sums) + [String(localized: "Zeitraum: \((sums.period ?? requestedPeriod).title)")]
        return String(localized: "Eigene Filter: \(parts.joined(separator: " · "))")
    }

    /// The pin of the shown category (#1469): pinned, its filters become its own (they start as the ones shown);
    /// released, it follows its main category's or the global filters again.
    func toggleCategoryPin() {
        guard let key = Self.categoryFilterKey(sidebarSelection), key != Self.sharedFilterKey else { return }
        if pinnedCategoryKeys.contains(key) {
            pinnedCategoryKeys.remove(key)
            categorySets[key] = nil
            saveCategorySets()
            apply(filterSet(forKey: key))
        } else {
            let shown = currentFilterSet
            pinnedCategoryKeys.insert(key)
            categorySets[key] = shown
            saveCategorySets()
        }
        reloadCategorySums()
    }

    /// Shows a filter set in the list header; one reload covers all of it.
    private func apply(_ next: ListFilterSet) {
        let changesPeriod = next.period != period
            || (next.period == .custom && (next.customFrom != customPeriodFrom || next.customTo != customPeriodTo))
        suspendsFilterReloads = true
        statusFilter = next.status
        directionFilter = next.direction
        amountFilter = next.amount
        tagFilter = next.tags
        categoryAccountFilter = next.accounts
        suspendsFilterReloads = false
        if let from = next.customFrom, let to = next.customTo { customPeriodFrom = from; customPeriodTo = to }
        listLimit = Self.defaultListLimit
        if changesPeriod { period = next.period } else { reloadAfterFilterChange() }
    }

    /// The sum filters of a saved filter set (accounts in sidebar order, its own period).
    func sumFilter(of set: ListFilterSet) -> CategorySumFilter {
        var sums = CategorySumFilter(accounts: allAccounts.map(\.id).filter(set.accounts.contains), status: set.status,
                                     direction: set.direction, amount: set.amount, tags: set.tags)
        sums.period = PeriodSetting(set.period, customFrom: set.customFrom, customTo: set.customTo)
        return sums
    }

    /// Shows the filters that `selection` belongs to (#1469): the account views have their own set; a pinned category
    /// has its own; every other category shares the global ones, which are reset when an account view is chosen. The
    /// caller's selection change reloads the list and the sums.
    func switchFilterSet(to selection: SidebarItem?) {
        let oldKey = Self.categoryFilterKey(sidebarSelection)
        let newKey = Self.categoryFilterKey(selection)
        guard oldKey != newKey else { return }
        let shown = currentFilterSet
        if let oldKey {
            store(shown, forKey: oldKey)
            if newKey == nil { globalCategoryFilters = ListFilterSet() }
        } else {
            parkedAccountFilters = shown
        }
        let next = newKey.map(filterSet) ?? parkedAccountFilters
        suspendsFilterReloads = true
        defer { suspendsFilterReloads = false }
        statusFilter = next.status
        directionFilter = next.direction
        amountFilter = next.amount
        tagFilter = next.tags
        categoryAccountFilter = next.accounts
        // the selection change that follows reloads with the period of the set
        suspendsPeriodReload = true
        if let from = next.customFrom, let to = next.customTo { customPeriodFrom = from; customPeriodTo = to }
        // A caller that keeps the period (the natural reading without a date, the
        // budget drilldown) must not get the set's period instead.
        if !keepsPeriodOnCategorySelection {
            period = next.period
        }
        suspendsPeriodReload = false
    }

    /// „Ohne Kategorie“, a category or a tag is chosen: these views share their filters.
    var showsCategoryView: Bool { Self.isCategoryView(sidebarSelection) }

    static func isCategoryView(_ selection: SidebarItem?) -> Bool {
        switch selection {
        case .category, .categories, .uncategorized, .tag: true
        default: false
        }
    }

    /// Reloads the sidebar's sums after a switch changed which filters apply (#1469).
    func reloadCategorySums() {
        guard vault != nil, categoriesRequest != categorySumsRequest else { return }
        reloadCategories()
    }

    /// What the sidebar sums load for now: `categorySumFilter` for the selected row; every other row counts by the
    /// filters of its category: its own when pinned, else the global ones (empty in the account views, #1469).
    var categorySumsRequest: CategorySumsRequest {
        let sums = categorySumFilter
        let (from, to) = sumsRange(sums)
        var request = CategorySumsRequest(base: CategorySumQuery(from: from, to: to, filter: sums))
        for category in categories { request.perCategory[category.id] = sumQuery(forKey: "c\(category.id)", base: request.base) }
        request.uncategorized = sumQuery(forKey: "u", base: request.base)
        return request
    }

    private func sumQuery(forKey key: String, base: CategorySumQuery) -> CategorySumQuery {
        // the account's filters count for every category without pinned filters of its own or its main category's (#1469)
        if key == Self.categoryFilterKey(sidebarSelection) || sumsFollowAccountFilter && governingKey(for: key) == nil { return base }
        let filter = sumFilter(of: filterSet(forKey: key))
        let (from, to) = sumsRange(filter)
        return CategorySumQuery(from: from, to: to, filter: filter)
    }

    /// What the sidebar's tag sums count: the same as the sums of the categories without own filters.
    var tagSumsQuery: CategorySumQuery {
        let sums = categorySumFilter
        let (from, to) = sumsRange(sums)
        return sumQuery(forKey: Self.sharedFilterKey, base: CategorySumQuery(from: from, to: to, filter: sums))
    }

    /// Hint under the sidebar's „Kategorien“ header while a filter narrows the sums; nil = none. Names the
    /// criteria and whose filter they are (the account's or the category's, #1469), never an account itself
    /// (the sidebar is part of bug report screenshots).
    var categorySumNote: String? {
        // account views without the switch: only pinned categories count by filters, their own
        if !showsCategoryView, !sumsFollowAccountFilter {
            let request = categorySumsRequest
            let own = pinnedCategoryKeys.contains { key in
                let query = key == "u" ? request.uncategorized : Int64(key.dropFirst()).flatMap { request.perCategory[$0] }
                return query.map(isNarrowed) ?? false
            }
            return own ? String(localized: "Summen gefiltert (Filter der Kategorien) – je Kategorie individuell") : nil
        }
        let sums = categorySumFilter
        var parts: [String]
        if sumsFollowAccountFilter, case .account? = sidebarSelection {
            // the selected account is no filter the user chose: it is named as such
            var named = sums
            named.accounts = []
            parts = filterCriteria(named) + [String(localized: "Aktuelles Konto")]
        } else {
            parts = filterCriteria(sums)
        }
        // with the switch on, the note shows even without a filter: it tells the account's filters reach the sums
        // a period alone is a filter, too
        guard !parts.isEmpty || sumsFollowAccountFilter || (sums.period ?? requestedPeriod).period != .all else { return nil }
        parts.append(String(localized: "Zeitraum: \((sums.period ?? requestedPeriod).title)"))
        let origin: String
        if sumsFollowAccountFilter {
            origin = String(localized: "Filter des Kontos")
        } else {
            switch shownFilterOrigin {
            case .own: origin = String(localized: "Filter dieser Kategorie, individuell")
            case .mainCategory: origin = String(localized: "Filter der Hauptkategorie")
            case .global: origin = String(localized: "Filter der Kategorien, global")
            }
        }
        return String(localized: "Summen gefiltert (\(origin)) – \(parts.joined(separator: " · "))")
    }

    /// Label of the account menu; never names an account (the header is part of bug report screenshots).
    var categoryAccountFilterTitle: String {
        let chosen = categoryAccountIDs.count
        return chosen == 0
            ? String(localized: "Konten: Alle")
            : String(localized: "Konten: \(chosen) von \(accountFilterCandidates.count)")
    }

    /// A merchant's list, the new bookings, the investments (they have their own chart) a folder of depots
    /// and orders know no groups: a path opened before does not narrow their list, as nothing there shows it.
    var listsOpenedGroup: Bool {
        !grouping.path.isEmpty && merchantFocus == nil && sidebarSelection != .newBookings && scope != .investments
            && !listsDepotFolder && orderSelectionAccountIDs(of: sidebarSelection) == nil
    }

    /// The list on screen is that of an opened group; the next one may load already.
    /// `page` first: views observe it, not the filter, and draw again with the next list.
    var showsOpenedGroup: Bool { page != nil && shownListFilter?.side != nil }

    private var listsDepotFolder: Bool {
        #if os(macOS)
        securitiesDepots(of: sidebarSelection) != nil
        #else
        false
        #endif
    }

    var currentFilter: BookingFilter {
        guard listsOpenedGroup else { return selectionFilter }
        return Self.open(grouping.path, in: selectionFilter, side: grouping.place.side)
    }

    /// The sidebar selection with the list filters, without the opened groups.
    var selectionFilter: BookingFilter {
        let (from, to) = periodRange
        var accountIDs: [Int64] = []
        var category: Int64?
        var tagIDs = tagFilter.untagged ? [] : tagFilter.tagIDs
        var categories: [Int64] = []
        var uncategorized = false
        var excludeArchivedAccounts = false
        // Chosen accounts (#357); within a group they narrow its accounts, empty = all of them.
        let chosen = categoryAccountIDs
        switch sidebarSelection {
        case .account(let id): accountIDs = [id]
        case .group(let gid): accountIDs = chosen.isEmpty ? groups.first(where: { $0.id == gid })?.accounts.map(\.id) ?? [] : chosen
        case .bank(let key): accountIDs = chosen.isEmpty ? bankGroup(for: key)?.accounts.map(\.id) ?? [] : chosen
        case .userGroup(let uuid): accountIDs = chosen.isEmpty ? userGroupAccountIDs(uuid) : chosen
        case .accounts(let ids): accountIDs = chosen.isEmpty ? ids : chosen
        case .category(let id): category = id; accountIDs = chosen
        case .categories(let ids): categories = ids; accountIDs = chosen
        case .tag(let id): tagIDs.insert(id); accountIDs = chosen // the tag filter narrows further
        case .uncategorized:
            uncategorized = true
            (accountIDs, excludeArchivedAccounts) = shownAccountScope(chosen)
        case .allAccounts: (accountIDs, excludeArchivedAccounts) = shownAccountScope(chosen)
        case .documents, .newBookings, .planned, .directDebits, .subscriptions, .wealth, .none: break
        }
        // Everything new, whatever the other list filters say; only the account and amount filters narrow it.
        if sidebarSelection == .newBookings {
            return BookingFilter(
                accountIds: chosen, categoryId: nil, includeSubcategories: true, uncategorizedOnly: false,
                search: nil, dateFrom: nil, dateTo: nil, limit: listLimit, offset: 0, scope: .all,
                merchantKey: nil, direction: .all, checked: false, wholeDays: true,
                amountMinCents: amountFilter.minCents, amountMaxCents: amountFilter.maxCents
            )
        }
        return BookingFilter(
            accountIds: accountIDs,
            categoryId: category,
            includeSubcategories: category == nil && categories.isEmpty || includeSubcategories,
            uncategorizedOnly: uncategorized,
            search: coreSearchText.isEmpty ? nil : coreSearchText,
            dateFrom: from,
            dateTo: to,
            limit: listLimit,
            offset: 0,
            scope: scope,
            merchantKey: merchantFocus?.key,
            direction: directionFilter,
            checked: statusFilter == .all ? nil : statusFilter == .checked,
            wholeDays: true,
            tagIds: tagIDs.sorted(),
            untaggedOnly: tagFilter.untagged,
            amountMinCents: amountFilter.minCents,
            amountMaxCents: amountFilter.maxCents,
            // Overall money contexts (#337) — overview, kind / bank / user
            // group, also with exactly one account — sum the effective total
            // set; single account, category and proof views keep their sums.
            respectInTotal: sidebarSelection?.usesTotalsContext ?? true,
            excludeArchivedAccounts: excludeArchivedAccounts,
            categoryIds: categories
        )
    }

    /// `currentFilter` for the list's own pages: with the running balances it shows (#577).
    /// Other callers (print, counts, exports) use `currentFilter` and skip that work.
    var listFilter: BookingFilter {
        var f = currentFilter
        f.withBalances = listHasBalances
        return f
    }

    /// Whether bookings may be exported now: not in privacy mode (it hides amounts and personal data, so an export
    /// must not write them to a file) and not with a locked vault. Checked when the dialog opens and again right
    /// before the file is handed to the save panel or share sheet (CWE-200).
    var exportAllowed: Bool {
        !AppDefaults.store.bool(forKey: PrivacyMode.enabledKey) && isUnlocked
    }

    /// Puts holdings (positions of a depot, Sachwerte) on the clipboard under the rule of an export
    /// (`exportAllowed`): what privacy mode hides on screen must not leave the app as text either.
    /// False when nothing was copied.
    @discardableResult
    func copyHoldings(_ text: @autoclosure () -> String, to write: (String) -> Void = copyToPasteboard) -> Bool {
        guard exportAllowed else { return false }
        write(text())
        return true
    }

    /// Opens the compact export dialog (PDF / CSV / XML).
    /// - Parameter selection: use the current multi-/single selection (context menu).
    func openBookingExport(selection: Bool = false) {
        guard exportAllowed else {
            #if os(macOS)
            NSSound.beep()
            #endif
            return
        }
        exportAccountScope = nil
        if selection {
            if selectedBookingIDs.isEmpty, let id = selectedBookingID {
                exportBookingIDs = [id]
            } else {
                exportBookingIDs = selectedBookingIDs
            }
            exportPreferSelection = !(exportBookingIDs ?? []).isEmpty
        } else {
            exportBookingIDs = nil
            exportPreferSelection = false
        }
        showExportSheet = true
    }

    /// Opens the export dialog for a sidebar item (#2400): its accounts are ticked, and
    /// only those (a group is not shrunk to the last saved account choice).
    /// - Parameter item: account, group, bank or „Alle Konten“ of the sidebar.
    func openBookingExport(for item: SidebarItem) {
        guard exportAllowed else {
            #if os(macOS)
            NSSound.beep()
            #endif
            return
        }
        exportBookingIDs = nil
        exportPreferSelection = false
        let ids = accountIDs(for: item)
        guard !ids.isEmpty else { return }
        exportAccountScope = ids
        showExportSheet = true
    }

    // MARK: - Booking list, KPIs & history

    func reloadBookings() {
        // A synchronous refresh (account, period, edit, vault change) supersedes
        // any scope request still running in the background.
        settlePendingSelectionLoad()
        scopeLoadTask?.cancel()
        dropPendingPage()
        guard let vault else { return }
        runCore {
            let filter = listFilter
            let held = heldReadRequest
            let p = try Perf.interval("listTransactions") { try vault.listTransactions(filter: filter) }
            let read = Self.readHeld(held, in: vault)
            Perf.interval("publishBookings") { publish(p, filter: filter, held: read) }
        }
        // a failed reload ends a ⌘A waiting for it (#1696); on success `publish` has taken it
        selectAllAfterReload = false
        if loadMoreTask == nil { pendingDayJump = nil }
        // a failed load published nothing: the switch is over (#1808)
        viewSwitchPending = false
        reloadSelectionKPIs()
        reloadCategoryHistory()
        // Every edit, sync and import ends up here: cached merchant histories may be
        // stale, and so may a scan still running from before the change. Restart it,
        // also when a history is on screen (it would otherwise keep the old numbers).
        refreshSelectedBookingHistory()
    }

    /// After a data change: the selected booking's merchant history and category
    /// suggestion again, keeping the shown ones until the fresh ones arrive.
    func refreshSelectedBookingHistory() {
        merchantStatsCache = [:]
        loadMerchantStats(keepShown: true)
        loadCategorySuggestion(keepShown: true)
    }

    /// After a reload, an edit or a click: the multiple selection keeps only bookings the list still shows. Any other would be
    /// deleted or exported with them, unseen. The inspector's own booking, which may be sticky, stays only alone.
    func pruneMultiSelection() {
        guard !selectedBookingIDs.isEmpty else { return }
        let visible = Set(visibleBookings.map(\.id))
        var kept = selectedBookingIDs.intersection(visible)
        if let id = selectedBookingID, !visible.contains(id), selectedBookingIDs.contains(id) {
            if kept.isEmpty {
                kept = [id]
            } else {
                // before the others go: of a multiple selection the auto review checks nothing
                selectedBookingID = visibleBookings.first { kept.contains($0.id) }?.id
            }
        }
        if kept.count != selectedBookingIDs.count { selectedBookingIDs = kept }
    }

    /// Shows a freshly loaded list page. A selected booking the page no longer
    /// contains falls back to the first row, unless it is sticky (kept in the
    /// inspector after an edit moved it out of the filter). `held`: the held bookings
    /// read in the same load; a read taken since the load started stays (#2710).
    func publish(_ p: BookingPage, filter: BookingFilter, held: HeldRead) {
        // a waiting day belongs to the list wanted at the click; more rows or balances are still that list
        if var list = pendingDayJump?.list {
            (list.limit, list.offset, list.withBalances) = (filter.limit, filter.offset, filter.withBalances)
            if list != filter { pendingDayJump = nil }
        }
        shownListFilter = filter
        if let found = held.found, held.generation == heldReadGeneration {
            applyHeldBookings(ids: held.ids, found: found)
            // a background read that started before a write this load already shows is older
            heldReadGeneration &+= 1
        }
        // taken first: the fallback selection below would otherwise cancel it
        let (selectAll, jump) = (selectAllAfterReload, pendingDayJump)
        selectAllAfterReload = false
        page = p
        if viewSwitchPending {
            // a booking kept in the inspector after an edit belongs to the list it left: the other
            // view neither shows nor selects it (#1808)
            let shown = Set(p.transactions.map(\.id))
            if let id = lingeringBookingID, !shown.contains(id) { lingeringBookingID = nil }
            if let sticky = stickyBookingID, !shown.contains(sticky) { stickyBookingID = nil }
        }
        if filter.excludeArchivedAccounts, let sticky = stickyBooking, account(for: sticky.accountId)?.isArchived == true {
            // A row kept after an edit still has to respect archived account visibility.
            if lingeringBookingID == sticky.id { lingeringBookingID = nil }
            stickyBookingID = nil
        }
        // an opened account shows its own balance
        var balances = ListBalances(currency: filter.openedAccount.map { sumCurrency(forAccounts: [$0]) } ?? balanceCurrency)
        balances.merge(p)
        listBalances = balances
        bookings = keepingLingeringRow(p.transactions)
        if let id = selectedBookingID, booking(withID: id) == nil, stickyBookingID != id {
            // what the new list still shows of a multiple selection stays selected; otherwise a switch, „Neue Umsätze“
            // and the list of a tag, which bookings leave with their tag, select nothing: a booking chosen unasked
            // would start the auto review (#1808)
            let kept = bookings.first { selectedBookingIDs.contains($0.id) }?.id
            let selectsNothing = viewSwitchPending || isTagSelected || sidebarSelection == .newBookings
            selectedBookingID = kept ?? (selectsNothing ? nil : p.transactions.first?.id)
        }
        viewSwitchPending = false
        pruneMultiSelection()
        if selectAll { selectAllShownBookings() } else if let jump { goToDay(jump.day, in: jump.list) }
    }

    /// Running balances (#577) fit only a selection of accounts (one account, a
    /// group, all accounts), not a category or „Neue Umsätze“, whose rows come
    /// from accounts the view does not name. The list and the CSV export share it.
    var selectionHasBalances: Bool {
        switch sidebarSelection {
        case .account, .accounts, .group, .bank, .userGroup, .allAccounts: true
        default: false
        }
    }

    /// The list shows running balances: „Saldo anzeigen“ and a selection of accounts.
    var listHasBalances: Bool {
        AppDefaults.store.bool(forKey: ViewLayout.runningBalanceKey) && selectionHasBalances
    }

    /// Currency the core sums a selection of accounts in (#1049, as `counts_in_sums`): exactly one
    /// account its own, otherwise (none, several, all) EUR only.
    func sumCurrency(forAccounts ids: [Int64]) -> String {
        if ids.count == 1, let a = account(for: ids[0]), !a.currency.isEmpty { return a.currency.uppercased() }
        return "EUR"
    }

    /// Currency of the cashflow. A loan without bookings of its own counts the rates paid from other
    /// accounts, whose currency the core does not tell: EUR, as in the other apps.
    func flowCurrency(forAccounts ids: [Int64]) -> String {
        ids.count == 1 && account(for: ids[0])?.kind == .loan ? "EUR" : sumCurrency(forAccounts: ids)
    }

    /// Currency the tag choice over `filter` names first. The bookings of an opened group are in the one of the groups, also
    /// for a loan (core: `net_currency`).
    func tagSumCurrency(_ filter: BookingFilter) -> String {
        filter.side == nil ? flowCurrency(forAccounts: filter.accountIds) : sumCurrency(forAccounts: filter.accountIds)
    }

    /// Currency of the sidebar's category sums: they follow the account filter of the category views.
    var categorySumCurrency: String { sumCurrency(forAccounts: categorySumFilter.accounts) }

    /// Currency of the running balances and KPIs (also as a pie): that of the accounts the list shows
    /// (one account, also a group or filter that narrows to one, its own; else the EUR sum).
    /// The balance chart has its own accounts and currency, `historyCurrency`.
    var balanceCurrency: String {
        switch sidebarSelection {
        case .documents, .planned, .directDebits, .subscriptions, .wealth, .none: return "EUR"
        default: return sumCurrency(forAccounts: currentFilter.accountIds)
        }
    }

    /// Currency of the figures loaded with the list on screen (tiles, pie, the sum of categories). While the next
    /// selection loads, `balanceCurrency` is already its currency.
    var shownCurrency: String {
        guard page != nil, let shown = shownListFilter else { return balanceCurrency }
        return sumCurrency(forAccounts: shown.accountIds)
    }

    /// „Saldo anzeigen“ changed (also from the settings window): switching it on
    /// reloads a list that can show balances; switching it off only drops them.
    func runningBalanceSettingChanged(on: Bool) {
        if on, selectionHasBalances {
            reloadBookings()
        } else {
            listBalances = ListBalances()
        }
    }

    /// The lingering booking (checked while selected) at its old place in a
    /// new page that no longer contains it: before the row that followed it.
    private func keepingLingeringRow(_ rows: [Booking]) -> [Booking] {
        lingeringRowOutsideFilter = false
        guard let id = lingeringBookingID, let kept = stickyBooking, kept.id == id,
              !rows.contains(where: { $0.id == id }),
              let old = bookings.firstIndex(where: { $0.id == id }) else { return rows }
        lingeringRowOutsideFilter = true
        let ids = Set(rows.map(\.id))
        let next = bookings[(old + 1)...].first { ids.contains($0.id) }
        var out = rows
        out.insert(kept, at: next.flatMap { n in out.firstIndex { $0.id == n.id } } ?? out.endIndex)
        return out
    }

    /// A status / direction change: from a header menu the list, KPIs and sidebar sums load in
    /// the background (the menu closes at once, the old list stays until the new one is in);
    /// set from code it stays synchronous, callers read the list right after.
    func reloadAfterFilterChange() {
        let inBackground = loadsFilterInBackground && vault != nil
        // rows chosen in the previous list would stay selected without being shown, like a
        // sidebar or period change (#1696); a ⌘A pressed before waits for the new list
        dropMultiSelection(keepingPendingSelectAll: inBackground)
        if inBackground {
            startSelectionLoad(keepingShown: true)
        } else {
            reloadBookings()
            reloadCategories()
        }
    }

    /// The search text only narrows the list, and the KPIs where they count it (`kpiFollowsList`): the
    /// history and merchant data do not depend on it, so just the page reloads, in the background.
    /// `withTiles`: they follow the list only before or only after the change, so everything reloads.
    func reloadListInBackground(withTiles: Bool = false) {
        // another search: same rule as a status change (#1696)
        dropMultiSelection(keepingPendingSelectAll: true)
        if withTiles || selectionLoadTask != nil { startSelectionLoad() } else { reloadScopeBookings() }
    }

    /// Let the segmented control finish updating immediately. Database work
    /// and UniFFI conversion must not run inside its selection setter.
    func reloadScopeBookings() {
        scopeLoadTask?.cancel()
        dropPendingPage()
        guard let vault else { return }
        let filter = listFilter
        let held = heldReadRequest
        scopeLoadTask = Task { [weak self] in
            // a newer request cancels this one first: not cancelled = still the current task
            defer { if !Task.isCancelled { self?.scopeLoadTask = nil } }
            guard !Task.isCancelled else { return }
            let load = Task.detached(priority: .userInitiated) {
                try Task.checkCancellation()
                return (try vault.listTransactions(filter: filter), Self.readHeld(held, in: vault))
            }
            do {
                let (p, read) = try await withTaskCancellationHandler {
                    try await load.value
                } onCancel: {
                    load.cancel()
                }
                // Rapid switches or a different vault/filter must never publish
                // a result from an older request, including an older error.
                guard !Task.isCancelled, let self else { return }
                // a page requested while this scope was loading belongs to no list
                self.dropPendingPage()
                self.scopeLoadTask = nil // done: a ⌘A taken over by `publish` may load the rest
                self.publish(p, filter: filter, held: read)
                if self.kpiFollowsList { // a search or a tag edit changes the list the tiles count
                    self.selectionFlow = (p.flow.consumptionCents, p.flow.investedCents, p.flow.incomeCents)
                }
                // elsewhere selectionFlow uses scope .all and is unchanged here
            } catch {
                guard !Task.isCancelled, let self else { return }
                // no new list: a ⌘A waiting for it ends with the error (#1696)
                self.selectAllAfterReload = false
                self.pendingDayJump = nil
                self.errorMessage = describe(error)
            }
        }
    }

    /// Reads what the EUR-only sums leave out (#1049) for the current selection: the KPI tiles per
    /// further currency and the sidebar totals per category. Runs after every reload of the sums; a newer
    /// call cancels an older one, and both queries return at once while no booking has another currency.
    func refreshOtherCurrencies() {
        otherCurrenciesTask?.cancel()
        guard vault != nil else {
            if !otherCurrencyFlows.isEmpty { otherCurrencyFlows = [] }
            if !categoryOtherTotals.isEmpty { categoryOtherTotals = [:] }
            return
        }
        let (from, to) = periodRange
        let filter = currentFilter
        let followsList = filter.listHasFlow || kpiFollowsList
        // one merchant's bookings or an opened group are not the whole selection
        let isWhole = filter.listHasFlow && filter.merchantKey == nil && filter.side == nil
        let sumsRequest = categorySumsRequest
        otherCurrenciesTask = Task { [weak self] in
            guard let self else { return }
            do {
                let loaded = try await self.vaultOffMain { vault -> ([CurrencyFlow], [CategoryCurrencyAmount]) in
                    let flows = followsList && !isWhole
                        ? try vault.flowOtherCurrencies(filter: filter)
                        : try vault.selectionFlowOtherCurrencies(accountIds: filter.accountIds, dateFrom: from, dateTo: to, respectInTotal: filter.respectInTotal)
                    let totals = try vault.categoryOtherSums(sumsRequest)
                    return (flows, totals)
                }
                guard !Task.isCancelled, let loaded else { return }
                if self.otherCurrencyFlows != loaded.0 { self.otherCurrencyFlows = loaded.0 }
                let grouped = Dictionary(grouping: loaded.1, by: \.categoryId).mapValues { $0.map { CurrencyAmount(currency: $0.currency, cents: $0.cents) } }
                if self.categoryOtherTotals != grouped { self.categoryOtherTotals = grouped }
            } catch {
                // a missing "Zusätzlich" line is not worth an error alert
            }
        }
    }

    /// "Zusätzlich: −30,00 $ · …" for one KPI tile (nil: nothing in other currencies); `pick` reads the tile's value.
    func otherCurrencyText(_ pick: (CurrencyFlow) -> Int64) -> String? {
        let parts = otherCurrencyFlows.compactMap { f -> String? in
            let cents = pick(f)
            return cents == 0 ? nil : Money.format(cents, currency: f.currency)
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    /// KPI tiles: same flow rules as the dashboard, but for the selected
    /// period and account/group (no account selected = all accounts). A pure
    /// order selection shows order evidence instead (#337): no money KPIs.
    func reloadSelectionKPIs() {
        guard let vault else { selectionFlow = nil; orderCurrencySummaries = []; return }
        let (from, to) = periodRange
        if let ids = orderSelectionAccountIDs {
            runCore {
                orderCurrencySummaries = try vault.orderSelectionSummary(accountIds: ids, dateFrom: from, dateTo: to)
                selectionFlow = nil // evidence tiles, not money KPIs
            }
            return
        }
        orderCurrencySummaries = []
        let filter = currentFilter
        // The list query already summed the same bookings unless it is narrowed further.
        if let page, filter.listHasFlow || kpiFollowsList {
            selectionFlow = (page.flow.consumptionCents, page.flow.investedCents, page.flow.incomeCents)
            return
        }
        let ids = filter.accountIds
        let forTotals = filter.respectInTotal
        runCore {
            // the fallback must run in the filter's own calculation context
            // (#337): overall figures respect the effective total set
            let f = try (forTotals
                ? vault.selectionFlowForTotals(accountIds: ids, dateFrom: from, dateTo: to)
                : vault.selectionFlow(accountIds: ids, dateFrom: from, dateTo: to))
            selectionFlow = (f.consumptionCents, f.investedCents, f.incomeCents)
        }
    }

    /// Bar width actually used: own choice (also quarters, #634), else the global setting, else months.
    var effectiveCategoryBarUnit: BalanceBarUnit {
        if categoryBarUnit != .automatic { return categoryBarUnit }
        let global = BalanceBarUnit(rawValue: AppDefaults.store.string(forKey: BalanceBarUnit.defaultsKey) ?? "") ?? .automatic
        return global == .automatic ? .month : global
    }

    /// Request for the category chart: nil unless a category is selected.
    var categoryHistoryRequest: (id: Int64, accounts: [Int64], from: String?, to: String?, keyLength: UInt32)? {
        guard case .category(let id) = sidebarSelection else { return nil }
        let (from, to) = periodRange
        return (id, categoryAccountIDs, from, to, UInt32(effectiveCategoryBarUnit.keyLength))
    }

    /// Reloads the monthly sums of the selected category (cheap SQL aggregate).
    func reloadCategoryHistory() {
        guard let vault, let r = categoryHistoryRequest else {
            if !categoryHistory.isEmpty { categoryHistory = [] }
            if !categoryOtherCurrencies.isEmpty { categoryOtherCurrencies = [] }
            return
        }
        runCore {
            categoryHistory = try vault.categoryHistoryByUnit(categoryId: r.id, accountIds: r.accounts, dateFrom: r.from, dateTo: r.to, keyLength: r.keyLength)
            categoryHistoryCurrency = sumCurrency(forAccounts: r.accounts)
            categoryOtherCurrencies = try vault.categoryOtherCurrencies(categoryId: r.id, accountIds: r.accounts, dateFrom: r.from, dateTo: r.to)
        }
    }

    func reloadHistory() {
        reloadCategoryHistory()
        settlePendingSelectionLoad()
        guard let vault else { return }
        let (ids, days, aggregate) = historyRequest
        let credit = historyCreditContext(for: ids)
        let (from, to) = periodRange
        runCore {
            let pts = try vault.balanceHistoryWithVisa(accountIds: ids, days: days, aggregate: aggregate)
            publishHistory(pts, accounts: ids, from: from, to: to, credit: credit)
        }
    }

    /// The chart's points and their currency change together: the currency is that of the series
    /// the core returned for `ids` (one account its own, several the EUR sum), never that of a
    /// selection whose points are still loading (#2781).
    func publishHistory(_ response: BalanceHistoryWithVisa, accounts ids: [Int64], from: String?, to: String?,
                        credit: UsedCreditDisplay.HistorySnapshot? = nil) {
        history = Self.trimmedHistory(response.points, from: from, to: to)
        historyCurrency = credit?.currency ?? sumCurrency(forAccounts: ids)
        // The display selection can change after publication. Validate issuer values at display time.
        if let credit, credit.matchesSelection(historyCreditContext(for: historyRequest.ids)) {
            historyCreditSnapshot = .init(context: credit, core: response)
        } else {
            historyCreditSnapshot = nil
        }
    }

    func historyCreditContext(for ids: [Int64]) -> UsedCreditDisplay.HistorySnapshot {
        UsedCreditDisplay.HistorySnapshot(ids: ids, currency: sumCurrency(forAccounts: ids),
                                          date: DateText.iso(Date()), accounts: allAccounts)
    }

    /// Accounts, day count and aggregate flag of the balance chart for the current selection and period.
    var historyRequest: (ids: [Int64], days: UInt32, aggregate: Bool) {
        let ids = historyAccountIDs(sidebarSelection)
        let aggregate: Bool
        if case .account = sidebarSelection { aggregate = false } else { aggregate = true }
        // The chart follows the selected period. "Gesamter Zeitraum": 0 = from the oldest
        // booking on (#2685), then the flat lead-in before the first change is cut off.
        guard let start = periodRange.0.flatMap(DateText.date) else { return (ids, 0, aggregate) }
        let today = Calendar.current.startOfDay(for: Date())
        let days = max(2, (Calendar.current.dateComponents([.day], from: start, to: today).day ?? 120) + 1)
        return (ids, UInt32(days), aggregate)
    }

    /// Picks the account IDs for a group/bank/overview balance history (#2781): the active EUR
    /// accounts as in the group sum plus the archived EUR accounts. The core plots another currency
    /// only for exactly one account, so only a group with one active account, in another currency,
    /// keeps that account; several of them would all be dropped and take the archived EUR history
    /// with them. `allowForeignFallback` is false for the EUR overview: it takes EUR accounts only,
    /// so no other currency is drawn under its EUR label.
    static func historySelectionIDs(active: [Account], historyEligible: [Account], allowForeignFallback: Bool = true) -> [Int64] {
        if allowForeignFallback, active.count == 1, active[0].currency != "EUR" { return [active[0].id] }
        let activeIDs = active.filter { $0.currency == "EUR" }.map(\.id)
        let archivedEUR = historyEligible.filter { $0.isArchived && $0.currency == "EUR" }.map(\.id)
        if activeIDs.isEmpty && archivedEUR.isEmpty {
            return allowForeignFallback && historyEligible.count == 1 ? [historyEligible[0].id] : []
        }
        return activeIDs + archivedEUR
    }

    /// Accounts behind the balance history chart of a selection (#2781): keeps history-eligible
    /// archived accounts (`inHistory`) so closing an account leaves no retroactive hole.
    private func historyAccountIDs(_ selection: SidebarItem?) -> [Int64] {
        let ids: [Int64]
        switch selection {
        case .account(let id): ids = [id]
        case .group(let gid):
            let accs = groups.first(where: { $0.id == gid })?.accounts ?? []
            ids = Self.historySelectionIDs(active: accs.filter(\.inTotal), historyEligible: accs.filter(\.inHistory))
        case .bank(let key):
            let accs = bankGroup(for: key)?.accounts ?? []
            ids = Self.historySelectionIDs(active: accs.filter(\.inTotal), historyEligible: accs.filter(\.inHistory))
        case .userGroup(let uuid):
            let g = userGroupHistoryAccounts(uuid)
            ids = Self.historySelectionIDs(active: g.active, historyEligible: g.eligible)
        case .accounts(let picked):
            let accs = picked.compactMap { account(for: $0) }
            ids = Self.historySelectionIDs(active: accs, historyEligible: accs.filter(\.inHistory))
        default:
            ids = Self.historySelectionIDs(
                active: liquidAccounts,
                historyEligible: allAccounts.filter { $0.inHistory && LiquidityGrade.of($0.kind) == .immediate },
                allowForeignFallback: false
            )
        }
        return ids.isEmpty ? [-1] : ids
    }

    /// Accounts behind the header chart (balance history, expense pie #634) of a selection.
    private func chartAccountIDs(_ selection: SidebarItem?) -> [Int64] {
        let ids: [Int64]
        switch selection {
        case .account(let id): ids = [id]
        // same accounts as the group's sum in the header (#208), and like that
        // sum only the effectively included ones (#337; `inTotal` also covers
        // archiving and the account's own switch)
        case .group(let gid): ids = groups.first(where: { $0.id == gid })?.accounts.filter(\.inTotal).map(\.id) ?? []
        case .bank(let key): ids = bankGroup(for: key)?.accounts.filter(\.inTotal).map(\.id) ?? []
        case .userGroup(let uuid): ids = userGroupBalanceAccountIDs(uuid)
        case .accounts(let picked): ids = picked
        default: ids = liquidAccounts.map(\.id)
        }
        return ids.isEmpty ? [-1] : ids
    }

    /// Accounts behind the header's expense pie: those of the selection shown (#1413).
    var headerChartAccountIDs: [Int64] { chartAccountIDs(shownSelection) }

    /// The accounts of a selected group when all of them are live securities depots; nil otherwise.
    func securitiesDepots(of selection: SidebarItem?) -> [Account]? {
        switch selection {
        case .group, .bank, .userGroup: break
        default: return nil
        }
        let accounts = chartAccountIDs(selection).compactMap { account(for: $0) }
        guard !accounts.isEmpty, accounts.allSatisfy({ depotKind(of: $0.id) == .securities }) else { return nil }
        return accounts
    }

    static func trimmedHistory(_ all: [DailyBalance], from: String?, to: String?) -> [DailyBalance] {
        var points = all
        if let to { points = points.filter { $0.date <= to } }
        if from == nil,
           let firstChange = points.indices.dropFirst().first(where: { points[$0].balanceCents != points[$0 - 1].balanceCents }) {
            // keep one point before the first change
            points = Array(points[(firstChange - 1)...])
        } else if from == nil, points.count > 366 {
            // nothing ever changed (e.g. a depot without bookings): the last year is enough
            points = Array(points.suffix(366))
        }
        return points
    }

    func reloadRules() {
        guard let vault else { return }
        rulesStale = false
        runCore { rules = try vault.listRules() }
    }

    func reloadSettings() {
        guard let vault else { return }
        runCore {
            settings = try vault.listSettings()
            logoProvider = try vault.onlineLogoProvider()
            merchantRecognitionEnabled = try vault.merchantRecognitionEnabled()
            netRefundsInStats = try vault.netRefundsInStats()
        }
        reloadProductIDState(vault)
    }

    // MARK: - Derived

    /// The loaded bookings; every filter of the list is applied by the core.
    /// „Neue Umsätze“ shows the bookings per account: ↑/↓ and ranges follow the cards.
    var visibleBookings: [Booking] {
        shownSelection == .newBookings ? newBookingSections.flatMap(\.bookings) : bookings
    }

    /// „Neue Umsätze“: the loaded bookings as one card per account.
    var newBookingSections: [NewBookingsSection] { NewBookings.sections(bookings: bookings, accounts: allAccounts, keeping: lingeringBookingID) }

    /// Jump to `date` in the booking stream: that day, or the nearest earlier
    /// day with bookings (the balance of a quiet day comes from there). A day further back than the
    /// loaded pages follows once they are in, unless the user did something else meanwhile.
    func jumpToDay(_ date: Date) { goToDay(DateText.iso(date), in: listFilter) }

    private func goToDay(_ day: String, in list: BookingFilter) {
        pendingDayJump = (day, list)
        let loading = loadBookings(through: day) { [weak self] in
            guard let self, self.pendingDayJump?.day == day, !self.isReloadingList else { return }
            self.scrollToLoadedDay(day)
        }
        // a new list on its way replaces the fetched bookings again: `publish` goes on from there
        if loading || isReloadingList && dayGroups.last.map({ $0.date > day }) ?? true { return }
        scrollToLoadedDay(day)
    }

    private func scrollToLoadedDay(_ day: String) {
        pendingDayJump = nil
        let groups = dayGroups // newest first
        guard let target = groups.first(where: { $0.date <= day }) ?? groups.last else { return }
        scrollToDay = DayJump(day: target.date)
    }

    /// The stream day the chart marker points to: the hovered chart day (or the nearest earlier day
    /// with bookings), else the day at the top of the scrolled list.
    func updateStreamHighlight() {
        let target = (chartHoverDay ?? scrollFocusDay).flatMap { day in
            dayGroups.first(where: { $0.date <= day })?.date // newest first
        }
        if streamHighlightDay != target { streamHighlightDay = target }
    }

    func rebuildBookingIndex() {
        var index: [Booking.ID: Int] = [:]
        index.reserveCapacity(bookings.count)
        for (i, b) in bookings.enumerated() { index[b.id] = i }
        bookingIndexByID = index
        rebuildDayGroups()
    }

    func rebuildDayGroups() {
        var out: [DayGroup] = []
        var current: [Booking] = []
        var day = ""
        for b in visibleBookings {
            if b.bookingDate != day, !current.isEmpty {
                out.append(DayGroup(date: day, bookings: current))
                current = []
            }
            day = b.bookingDate
            current.append(b)
        }
        if !current.isEmpty { out.append(DayGroup(date: day, bookings: current)) }
        dayGroups = out
    }

    func booking(withID id: Booking.ID) -> Booking? {
        bookingIndexByID[id].map { bookings[$0] }
    }

    /// The read of the selected booking by its id is newer than its row (#2710): it comes after
    /// every write in `runCore` and with every list load, and takes the rows' optimistic patches
    /// (`patchLoadedRows`), so both show an edit whose write still runs. The copy stands in for
    /// the row or for a booking kept in the inspector; without either the booking left the list
    /// (placeholder of a selection load, failed period change) and is not shown, as before.
    var selectedBooking: Booking? {
        guard let id = selectedBookingID else { return nil }
        let row = booking(withID: id)
        guard row != nil || stickyBookingID == id else { return nil }
        return goneBookingIDs.contains(id) ? row : heldBookings[id] ?? row
    }

    /// The booking kept in the inspector after it left the list; setting it holds its id (#2710).
    var stickyBooking: Booking? {
        get { stickyBookingID.flatMap { heldBookings[$0] } }
        set {
            stickyBookingID = newValue?.id
            if let b = newValue { heldBookings[b.id] = b }
        }
    }

    /// Keeps the selected booking `b` in the inspector after it leaves the list. Its read after
    /// the write stays; without one (the read failed), `b` stands in until the next read.
    func keepSticky(_ b: Booking) {
        stickyBookingID = b.id
        holdBooking(b)
    }

    /// `b` (a row, the inspector's booking) stands in for a booking held from now on until it is read.
    func holdBooking(_ b: Booking) {
        if heldBookings[b.id] == nil { heldBookings[b.id] = b }
    }

    /// A held booking: its latest read, else its row in the list (#2710).
    func heldBooking(_ id: Booking.ID) -> Booking? { heldBookings[id] ?? booking(withID: id) }

    /// The booking of the open SplitSheet; setting it opens or closes the sheet and holds the id (#2710).
    var splitBooking: Booking? {
        get { splitBookingID.flatMap { heldBooking($0) } }
        set {
            splitBookingID = newValue?.id
            if let b = newValue { holdBooking(b) }
        }
    }

    /// The booking whose custom recurrence dates are being edited, held by its id (#2710).
    var customRecurringBooking: Booking? {
        get { customRecurringBookingID.flatMap { heldBooking($0) } }
        set {
            customRecurringBookingID = newValue?.id
            if let b = newValue { holdBooking(b) }
        }
    }

    /// The booking of the open refund picker, held by its id (#2710).
    var refundPickerBooking: Booking? {
        get { refundPickerBookingID.flatMap { heldBooking($0) } }
        set {
            refundPickerBookingID = newValue?.id
            if let b = newValue { holdBooking(b) }
        }
    }

    /// Split, Custom Dates, a mandate and a collection can defer adoption of the synced vault until the sheet closes.
    func bookingWindowDismissed() {
        adoptPopulatedOwnVaultIfDeferred()
    }

    /// The bookings of the open windows (#2710).
    var windowBookingIDs: Set<Booking.ID> {
        Set([splitBookingID, customRecurringBookingID, refundPickerBookingID].compactMap { $0 })
    }

    /// The bookings read again by their id (#2710): the selected one (the sticky one is always
    /// selected too) and those of the open windows.
    var heldBookingIDs: [Booking.ID] {
        var ids: [Booking.ID] = []
        for id in [selectedBookingID, splitBookingID, customRecurringBookingID, refundPickerBookingID] {
            if let id, !ids.contains(id) { ids.append(id) }
        }
        return ids
    }

    /// Drops the reads and „gone“ marks of bookings no longer held (selection changed, window closed).
    func pruneHeldBookings() {
        let ids = Set(heldBookingIDs)
        if heldBookings.keys.contains(where: { !ids.contains($0) }) { heldBookings = heldBookings.filter { ids.contains($0.key) } }
        if goneBookingIDs.contains(where: { !ids.contains($0) }) { goneBookingIDs = goneBookingIDs.filter { ids.contains($0) } }
    }

    /// What a list load reads of the held bookings, taken on the main thread when it starts.
    var heldReadRequest: HeldRead { HeldRead(ids: heldBookingIDs, generation: heldReadGeneration) }

    /// Reads the held bookings of `request` in a list load; a failed read leaves the shown ones.
    nonisolated static func readHeld(_ request: HeldRead, in vault: Vault) -> HeldRead {
        var read = request
        if request.ids.isEmpty { read.found = [] } else { read.found = try? vault.listBookingsByIds(ids: request.ids) }
        return read
    }

    /// Runs `body` (synchronous core calls); when they wrote, reads the held bookings again right
    /// away, also when `body` throws (a loop may have written part of its changes). The core
    /// counts only this thread's writes: a sync in the background does not count (#2710).
    func rereadingHeld<T>(_ body: () throws -> T) rethrows -> T {
        let before = threadWriteCount()
        let vaultBefore = vault
        // a body that swapped the vault leaves the held ids of the one before: nothing to read
        defer {
            if threadWriteCount() != before, let vaultBefore, vault === vaultBefore { refreshHeldBookings() }
        }
        return try body()
    }

    /// Reads the held bookings again: after a write in `runCore` or `rereadingHeld`, and after
    /// writes that run off the main thread. One row while the data is unchanged (#2712); right
    /// after a write it rebuilds what the next list read would rebuild anyway (the finisher,
    /// with refund links in the vault their projection over every booking), so it runs off the
    /// main thread: the edit shows at once through the optimistic patches (`patchLoadedRows`),
    /// the derived fields follow from the read. A read of a vault that was locked or swapped
    /// meanwhile, or that a later write's read superseded, is dropped (`publishHeldRead`).
    func refreshHeldBookings() {
        advanziaHoldRevision &+= 1
        let ids = heldBookingIDs
        guard !ids.isEmpty else { return }
        heldReadGeneration &+= 1
        let read = HeldRead(ids: ids, generation: heldReadGeneration)
        heldReadTask?.cancel()   // superseded: its result would be dropped anyway
        heldReadTask = Task { [weak self] in
            guard let self, !Task.isCancelled,
                  let found = try? await self.vaultOffMain({ try $0.listBookingsByIds(ids: ids) }) else { return }
            self.publishHeldRead(HeldRead(ids: read.ids, generation: read.generation, found: found))
        }
    }

    /// Takes a read of the held bookings started by `refreshHeldBookings`: only the latest one
    /// (a later write's read supersedes it) of the open vault is shown.
    func publishHeldRead(_ read: HeldRead) {
        guard read.generation == heldReadGeneration, let found = read.found else { return }
        let merchant = selectedBooking?.merchant.key
        applyHeldBookings(ids: read.ids, found: found)
        // an edited text can move the booking to another merchant: its history follows
        if selectedBooking?.merchant.key != merchant { loadMerchantStats(keepShown: true) }
    }

    /// Takes a read of the held bookings `ids`; held bookings it did not ask for keep their read. One it
    /// did not find (deleted, merged on sync) is marked gone: a window keeps its last read and saves
    /// nothing, the inspector lets it go (no longer kept; the list decides).
    func applyHeldBookings(ids: [Booking.ID], found: [Booking]) {
        let heldIDs = Set(heldBookingIDs)
        let windows = windowBookingIDs
        var held = heldBookings.filter { heldIDs.contains($0.key) }
        var gone = goneBookingIDs.filter { heldIDs.contains($0) }
        for id in ids where heldIDs.contains(id) {
            if let b = found.first(where: { $0.id == id }) {
                held[id] = b
                gone.remove(id)
            } else {
                gone.insert(id)
                if !windows.contains(id) { held[id] = nil }
            }
        }
        heldBookings = held
        if gone != goneBookingIDs { goneBookingIDs = gone }
        if let id = stickyBookingID, held[id] == nil || gone.contains(id) { stickyBookingID = nil }
        // the refund picker closes when its booking is gone, as when its own read misses it
        if let id = refundPickerBookingID, gone.contains(id) { refundPickerBookingID = nil }
    }

    var allAccounts: [Account] { groups.flatMap(\.accounts) }
    var hasArchivedAccounts: Bool { allAccounts.contains(where: \.isArchived) }
    /// Everyday accounts counted in "Verfügbar" (skips groups excluded from the total): the kinds of
    /// liquidity grade 1 in the wealth view (#1632), card debts included.
    var liquidAccounts: [Account] { allAccounts.filter { $0.inTotal && LiquidityGrade.of($0.kind) == .immediate } }
    var selectedOrderAccountID: Int64? {
        guard case .account(let id) = sidebarSelection, account(for: id)?.kind == .order else { return nil }
        return id
    }

    /// Accounts of a pure order selection: a single Bestellkonto, or a user
    /// group / kind section / bank made up solely of order accounts. Such a
    /// view is an evidence context (#337): order tiles instead of money KPIs
    /// and no balance chart — although the overall money totals keep these
    /// accounts out. Mixed selections stay money contexts.
    var orderSelectionAccountIDs: [Int64]? { orderSelectionAccountIDs(of: sidebarSelection) }

    /// The same test for an explicit selection: the loading path passes the
    /// requested selection, the display flag the shown one (an interactive
    /// switch changes the request before the data publishes, #1471).
    func orderSelectionAccountIDs(of selection: SidebarItem?) -> [Int64]? {
        let accounts: [Account]?
        switch selection {
        case .account(let id):
            accounts = account(for: id).map { [$0] }
        case .group(let gid):
            accounts = groups.first(where: { $0.id == gid })?.accounts
        case .bank(let key):
            accounts = bankGroup(for: key)?.accounts
        case .userGroup(let uuid):
            accounts = userGroupSubtree(uuid).flatMap(\.accounts)
        case .accounts(let ids):
            accounts = ids.compactMap { account(for: $0) }
        default:
            return nil
        }
        guard let accs = accounts, !accs.isEmpty, accs.allSatisfy({ $0.kind == .order }) else { return nil }
        // the "Konten" filter narrows the picked accounts, empty = all of them
        let chosen = categoryAccountIDs
        let ids = accs.map(\.id)
        let narrowed = ids.filter(chosen.contains)
        return chosen.isEmpty || narrowed.isEmpty ? ids : narrowed
    }

    /// The shown selection displays order evidence instead of money KPIs —
    /// the displayed data, not the requested one, decides (review #1471).
    var isOrderSelection: Bool { orderSelectionAccountIDs(of: shownSelection) != nil }

    /// The analyses cards show the investment dashboard only for money
    /// selections: a pure order selection is an evidence context even in the
    /// investments scope (#337). A tag shows its own sum: the dashboard counts every plan.
    var showsInvestmentDashboard: Bool {
        if case .tag = shownSelection { return false }
        return scope == .investments && !isOrderSelection
    }

    /// Primary-currency evidence of the selection (EUR first, else the entry
    /// with the largest order value) — what the tiles and the header show.
    var orderAccountSummary: OrderAccountSummary? {
        guard let s = orderCurrencySummaries.first else { return nil }
        return OrderAccountSummary(
            orderCount: s.orderCount, creditCount: s.creditCount,
            orderValueCents: s.orderValueCents, creditValueCents: s.creditValueCents)
    }

    /// Currency of `orderAccountSummary`.
    var orderSelectionCurrency: String? { orderCurrencySummaries.first?.currency }

    /// Further currencies of the selection (after Gutschriften): shown as a
    /// note, never added into the primary figures.
    var orderSelectionExtraCurrencies: [(currency: String, cents: Int64)] {
        orderCurrencySummaries.dropFirst().map { ($0.currency, $0.orderValueCents - $0.creditValueCents) }
    }
    var liquidBalance: Int64 { liquidAccounts.reduce(0) { $0 + $1.balanceCents } }
    var newCount: Int { allAccounts.reduce(0) { $0 + Int($1.newCount) } }
    /// Bookings without a category (badge of „Ohne Kategorie“): the number the „Ohne Kategorie“ list shows for the
    /// selected period and the same status, type, amount and account filters as the category sums (#1439).
    /// Until the first count has loaded, the accounts' own counts (all time) stand in.
    var uncategorizedCount: Int {
        uncategorizedFilteredCount ?? allAccounts.filter { $0.kind != .loan && (showArchivedAccounts || !$0.isArchived) }
            .reduce(0) { $0 + Int($1.uncategorizedCount) }
    }

    /// The accounts the „Ohne Kategorie“ pill narrows to in the account views (#2681): the selected account, the
    /// accounts of the selected group, bank or user group, or those chosen in „Alle Konten“. nil = the badge's scope
    /// (no accounts chosen, other views, or „Ohne Kategorie“ pinned with filters of its own, which stay untouched).
    var uncategorizedPillAccounts: [Int64]? {
        guard governingKey(for: "u") == nil else { return nil }
        switch sidebarSelection {
        case .account?, .accounts?, .group?, .bank?, .userGroup?, .allAccounts?:
            let accounts = liveSumFilter.accounts
            return accounts.isEmpty ? nil : accounts
        default: return nil
        }
    }

    /// The pill's query: what „Ohne Kategorie“ lists when the pill opens it (its filters with these accounts).
    var uncategorizedPillFilter: BookingFilter? {
        guard let accounts = uncategorizedPillAccounts else { return nil }
        var sums = sumFilter(of: filterSet(forKey: "u"))
        sums.accounts = accounts
        return uncategorizedCountFilter(sums)
    }

    /// Number on the pill; nil while the count for the shown accounts is loading.
    var uncategorizedPillCount: Int? {
        guard let filter = uncategorizedPillFilter else { return uncategorizedCount }
        return uncategorizedPillCounted.flatMap { $0.filter == filter ? $0.count : nil }
    }

    /// Counts the pill after a selection change that keeps the sums (and so the badge) as they are.
    func refreshUncategorizedPill() {
        guard let vault, let query = uncategorizedPillFilter, uncategorizedPillCounted?.filter != query else { return }
        uncategorizedPillCounted = try? Self.countUncategorizedPill(vault, query)
    }

    /// Counts the pill's query; nil without one. Runs wherever the badge is counted (selection loads, edits, syncs).
    nonisolated static func countUncategorizedPill(_ vault: Vault, _ query: BookingFilter?) throws -> (filter: BookingFilter, count: Int)? {
        try query.map { ($0, Int(try vault.countTransactions(filter: $0))) }
    }

    /// The query behind the badge: what the „Ohne Kategorie“ list loads (`currentFilter`, which leaves out detected own
    /// transfers like the list, #302) for the sidebar's period and `categorySumFilter`. Leaving out the transfers needs
    /// each booking's class, so the first count after a write rebuilds them for the whole vault (#2128).
    /// No chosen accounts = all of them, as in the list.
    func uncategorizedCountFilter(_ sums: CategorySumFilter) -> BookingFilter {
        let (from, to) = sumsRange(sums)
        return uncategorizedCountFilter(CategorySumQuery(from: from, to: to, filter: sums))
    }

    /// Loads the badge alone, off the main thread, for a change that moves only its count (archived accounts hidden or
    /// shown outside the category views, #2431). A newer query by then publishes its own count.
    func reloadUncategorizedCount() {
        uncategorizedCountTask?.cancel()
        let query = uncategorizedCountFilter(categorySumsRequest)
        // a count published meanwhile (after a write, by a selection load) cancels this one (#2479)
        uncategorizedCountTask = Task { [weak self] in
            guard let self, let count = try? await self.vaultOffMain({ Int(try $0.countTransactions(filter: query)) }),
                  !Task.isCancelled, self.uncategorizedCountFilter(self.categorySumsRequest) == query else { return }
            self.uncategorizedFilteredCount = count
        }
    }

    /// The badge's query for the request: „Ohne Kategorie“ counts by its own filters where the categories do.
    func uncategorizedCountFilter(_ request: CategorySumsRequest) -> BookingFilter {
        uncategorizedCountFilter(request.uncategorized ?? request.base)
    }

    func uncategorizedCountFilter(_ query: CategorySumQuery) -> BookingFilter {
        let (from, to, sums) = (query.from, query.to, query.filter)
        let (accountIDs, excludeArchivedAccounts) = shownAccountScope(sums.accounts)
        return BookingFilter(
            accountIds: accountIDs, categoryId: nil, includeSubcategories: true, uncategorizedOnly: true,
            search: nil, dateFrom: from, dateTo: to, limit: 1, offset: 0, scope: .all,
            merchantKey: nil, direction: sums.direction, checked: sums.checked, wholeDays: true,
            tagIds: sums.tagIDs, untaggedOnly: sums.untaggedOnly,
            amountMinCents: sums.amount.minCents, amountMaxCents: sums.amount.maxCents,
            excludeArchivedAccounts: excludeArchivedAccounts)
    }

    /// The accounts „Alle Konten“ and „Ohne Kategorie“ list and count: the chosen ones; with none chosen, while
    /// the sidebar hides archived accounts (switched off, no longer fetched), only the active ones (#2317, #3378).
    /// The core treats an empty ID list as all accounts, so keep the exclusion even when none are active (#3485).
    private func shownAccountScope(_ chosen: [Int64]) -> ([Int64], Bool) {
        guard chosen.isEmpty, !showArchivedAccounts, hasArchivedAccounts else { return (chosen, false) }
        let active = allAccounts.filter { !$0.isArchived }.map(\.id)
        // The owner check also excludes archived bookings matched through an active loan.
        return (active, true)
    }

    /// Everyday spending this month (never includes ETF plans or other investments).
    /// The tiles have no figures for the shown selection: it is loading, or its load failed
    /// (`selectionFlow` may still hold the previous selection's).
    var selectionFiguresMissing: Bool { isLoadingSelection || page == nil }
    /// Selected account/group and period; falls back to the dashboard month.
    var consumptionThisMonth: Int64 { selectionFlow?.consumption ?? dashboard?.monthly.last?.consumptionCents ?? 0 }
    var investedThisMonth: Int64 { selectionFlow?.invested ?? dashboard?.monthly.last?.investmentCents ?? 0 }
    var incomeThisMonth: Int64 { selectionFlow?.income ?? dashboard?.monthly.last?.incomeCents ?? 0 }
    /// „Frei verfügbar“: what income leaves after consumption and investments (EUR only, #569).
    var freeThisMonth: Int64 { FreeCash.cents(income: incomeThisMonth, consumption: consumptionThisMonth, invested: investedThisMonth) }

    /// Number of bookings matching the list filter (the list itself loads them page by page).
    var bookingCountLabel: Int {
        Int(page?.totalCount ?? UInt32(bookings.count))
    }

    var title: String {
        switch shownSelection {
        case .allAccounts, .none: return String(localized: "Alle Konten")
        case .group(let id): return groups.first { $0.id == id }?.name ?? String(localized: "Gruppe")
        case .bank(let key): return bankGroup(for: key)?.name ?? String(localized: "Bank")
        case .userGroup(let uuid): return userGroups.first { $0.uuid == uuid }?.name ?? String(localized: "Gruppe")
        case .account(let id): return allAccounts.first { $0.id == id }?.name ?? String(localized: "Konto")
        case .accounts(let ids): return String(localized: "\(ids.count) Konten")
        case .category(let id): return categories.first { $0.id == id }?.path ?? String(localized: "Kategorie")
        case .categories(let ids):
            return ids.count > 2 ? String(localized: "\(ids.count) Kategorien") : categories.filter { ids.contains($0.id) }.map(\.name).joined(separator: ", ")
        case .uncategorized: return uncategorizedLabel
        case .tag(let id): return tags.first { $0.id == id }?.name ?? String(localized: "Tag")
        case .documents: return String(localized: "Belege & Postbox")
        case .newBookings: return String(localized: "Neue Umsätze")
        case .planned: return String(localized: "Geplant")
        case .directDebits: return String(localized: "Lastschriften")
        case .subscriptions: return String(localized: "Abos & Verträge")
        case .wealth: return String(localized: "Vermögen")
        }
    }

    /// Accounts behind the header total of the current selection (nil: single account, a user group
    /// – its sums come from the core, see `headerTotalSplit` – or not a total).
    /// Like the sum it shows: only effectively included accounts (#337).
    private var headerTotalAccounts: [Account]? {
        if let chosen = filteredHeaderAccounts { return chosen }
        switch shownSelection {
        case .allAccounts, .none: return liquidAccounts
        case .group(let id): return groups.first { $0.id == id }?.accounts.filter(\.inTotal)
        case .bank(let key): return bankGroup(for: key)?.accounts.filter(\.inTotal)
        case .accounts(let ids): return ids.compactMap { account(for: $0) }
        default: return nil
        }
    }

    /// The single accounts a group, a bank or „Alle Konten“ is filtered to (#357); nil without such a filter.
    private var filteredHeaderAccounts: [Account]? {
        guard !categoryAccountIDs.isEmpty else { return nil }
        switch shownSelection {
        case .group, .bank, .userGroup, .accounts, .allAccounts: return categoryAccountIDs.compactMap { account(for: $0) }
        default: return nil
        }
    }

    /// The sum of those accounts, for the band; nil without such a filter.
    func filteredHeaderTotal(showUsedCredit: Set<Int64>) -> (cents: Int64, currency: String)? {
        guard let accounts = filteredHeaderAccounts else { return nil }
        if let split = displayHeaderTotalSplit(showUsedCredit: showUsedCredit) { return (split.cents, split.currency) }
        let booked = accounts.reduce(Int64(0)) { $0 + $1.balanceCents }
        return (UsedCreditDisplay.adjust(booked, currency: "EUR", accounts: accounts, enabled: showUsedCredit), "EUR")
    }

    /// The header total split into base currency + further currencies (#569). A user group takes
    /// the core's sums per currency (`UserGroup.balances`): they follow the rules of its EUR sum
    /// (order accounts, an excluded group's own sum), so the split never shows another total.
    var headerTotalSplit: HeaderTotal.Split? {
        var items: [(currency: String, cents: Int64)]
        if case .userGroup(let uuid) = shownSelection, categoryAccountIDs.isEmpty {
            guard let group = userGroups.first(where: { $0.uuid == uuid }) else { return nil }
            items = group.balances.map { ($0.currency, $0.cents) }
        } else {
            guard let accounts = headerTotalAccounts else { return nil }
            items = accounts.map { ($0.currency, $0.balanceCents) }
            // several picked accounts sum in EUR like the list (`sumCurrency`), even without a EUR account
            if case .accounts = shownSelection, accounts.count > 1 { items.append(("EUR", 0)) }
        }
        let split = HeaderTotal.split(items)
        // accounts of one foreign currency only: the sums it replaces count euros (groups) or carry no currency
        return split.others.isEmpty && split.currency == "EUR" ? nil : split
    }

    /// Currency of `headerBalance`, from the same accounts as its amount.
    var headerCurrency: String {
        if let split = headerTotalSplit { return split.currency }
        switch shownSelection {
        case .account(let id): return sumCurrency(forAccounts: [id])
        case .category, .categories, .tag: return shownCurrency // their sums came with the list
        // no `default`: a new kind of selection has to say whose currency its sum has
        case .group, .bank, .userGroup, .accounts, .allAccounts, .none: return "EUR" // one other currency is a split above
        case .uncategorized, .documents, .newBookings, .planned, .directDebits, .subscriptions, .wealth: return "EUR" // no sum
        }
    }

    var headerBalance: (label: String, cents: Int64)? {
        // An order selection shows its evidence instead of a balance (#337): the
        // order value after credits of the primary currency, never signed.
        if isOrderSelection {
            guard let summary = orderAccountSummary else { return nil }
            return (String(localized: "Nach Gutschriften"), summary.orderValueCents - summary.creditValueCents)
        }
        if let split = headerTotalSplit, let hb = headerBalanceUnsplit { return (hb.label, split.cents) }
        return headerBalanceUnsplit
    }

    /// „Alle Konten“ (#2560): „Verfügbar“ counts only everyday accounts, the sidebar row every account in the total
    /// (Festgeld, Bausparen, Depots, loans too). The header shows that second figure below „Verfügbar“ whenever it
    /// differs, so both numbers can be told apart. One currency only, like the header total (#569).
    var headerOverallTotal: Int64? { displayHeaderOverallTotal(showUsedCredit: [])?.cents }

    /// Display-only totals: the underlying headerBalance and Core sums stay booked.
    private var displayHeaderAccounts: [Account] {
        if case .userGroup(let uuid) = shownSelection, categoryAccountIDs.isEmpty {
            return userGroupBalanceAccounts(uuid)
        }
        return headerTotalAccounts ?? []
    }

    /// Currencies whose header sum misses a balance no bank has reported yet. None for an order
    /// selection: its figures are the sums of its bookings.
    var headerUnknownCurrencies: Set<String> { isOrderSelection ? [] : Self.unknownCodes(displayHeaderAccounts) }

    func displayHeaderTotalSplit(showUsedCredit: Set<Int64>) -> HeaderTotal.Split? {
        guard var split = headerTotalSplit else { return nil }
        let accounts = displayHeaderAccounts
        split.cents = UsedCreditDisplay.adjust(split.cents, currency: split.currency, accounts: accounts, enabled: showUsedCredit)
        split.others = split.others.map { .init(currency: $0.currency,
            cents: UsedCreditDisplay.adjust($0.cents, currency: $0.currency, accounts: accounts, enabled: showUsedCredit)) }
        return split
    }

    func displayHeaderBalance(showUsedCredit: Set<Int64>) -> (label: String, cents: Int64)? {
        guard let hb = headerBalance else { return nil }
        guard !isOrderSelection else { return hb }
        if let split = displayHeaderTotalSplit(showUsedCredit: showUsedCredit) { return (hb.label, split.cents) }
        return (hb.label, UsedCreditDisplay.adjust(hb.cents, currency: headerCurrency,
                                                 accounts: displayHeaderAccounts, enabled: showUsedCredit))
    }

    func displayHeaderOverallTotal(showUsedCredit: Set<Int64>) -> (cents: Int64, currency: String)? {
        switch shownSelection {
        case .allAccounts, .none: break
        default: return nil
        }
        guard !isOrderSelection, let hb = displayHeaderBalance(showUsedCredit: showUsedCredit) else { return nil }
        let split = HeaderTotal.split(AllAccountsTotal.totals(of: allAccounts, showUsedCredit: showUsedCredit))
        guard split.currency != headerCurrency || split.cents != hb.cents,
              !AllAccountsTotal.unknownCurrencies(of: allAccounts).contains(split.currency) else { return nil }
        return (split.cents, split.currency)
    }

    /// Only today's point can reflect today's authorizations; never rewrite past history.
    func displayHistory(showUsedCredit: Set<Int64>) -> [DailyBalance] {
        guard !showUsedCredit.isEmpty, !selectionFiguresMissing, shownSelection == sidebarSelection,
              let snapshot = historyCreditSnapshot else { return history }
        return snapshot.display(history, current: historyCreditContext(for: historyAccountIDs(shownSelection)), enabled: showUsedCredit)
    }

    private var headerBalanceUnsplit: (label: String, cents: Int64)? {
        // A group's or all accounts' total covers every account: no figure while accounts are filtered (#357).
        switch shownSelection {
        case .group, .bank, .userGroup, .accounts, .allAccounts: if !categoryAccountIDs.isEmpty { return nil }
        default: break
        }
        switch shownSelection {
        case .account(let id):
            return allAccounts.first { $0.id == id }.flatMap { account in
                if account.balanceUnknown { return nil }
                if account.kind == .loan, isOffline(id), account.balanceCents <= 0 {
                    return (String(localized: "Restschuld"), -max(account.balanceCents, -Int64.max))
                }
                let label = isTangible(id) ? String(localized: "Wert heute")
                    : depotKind(of: id) == .securities ? String(localized: "Depotwert")
                    : String(localized: "Kontostand")
                return (label, account.balanceCents)
            }
        case .group(let id): return groups.first { $0.id == id }.map { (String(localized: "Summe"), $0.balanceCents) }
        case .bank(let key): return bankGroup(for: key).map { (String(localized: "Summe"), $0.balanceCents) }
        case .userGroup(let uuid): return userGroups.first { $0.uuid == uuid }.map { (String(localized: "Summe"), $0.balanceCents) }
        case .accounts:
            // EUR only; further currencies are listed by `headerTotalSplit` (#569)
            let eur = (headerTotalAccounts ?? []).filter { $0.currency.isEmpty || $0.currency.uppercased() == "EUR" }
            return (String(localized: "Summe"), eur.reduce(0) { $0 + $1.balanceCents })
        case .allAccounts, .none: return (String(localized: "Verfügbar (Giro, Tagesgeld, Karten)"), liquidBalance)
        // The category total covers all accounts: no figure while accounts are filtered (#406).
        case .category(let id): return categoryAccountIDs.isEmpty ? categories.first { $0.id == id }.map { (String(localized: "Summe im Zeitraum"), $0.totalCents) } : nil
        // of the bookings in the list: it follows every filter and the search
        // no figure below an opened group: the list then sums only the group, not what the title names
        case .categories, .tag: return showsOpenedGroup ? nil : page.map { (String(localized: "Summe im Zeitraum"), $0.netCents) }
        case .uncategorized, .documents, .newBookings, .planned, .directDebits, .subscriptions, .wealth: return nil
        }
    }

    var lastSyncText: String {
        let latest = (connections.compactMap(\.lastSyncUnix) + allAccounts.compactMap(\.lastFetchUnix)).max()
        guard let latest else { return String(localized: "Noch nie aktualisiert") }
        let relative = Self.relativeSyncText(latest)
        return String(localized: "Aktualisiert \(relative)")
    }

    /// Last fetch shown in the header of a group, bank or "Alle Konten": only the active online accounts of the
    /// selection count, each with its own time (connection sync or its own single fetch, #1716), so fetching one
    /// bank does not make every other group look fresh. `nil` when the selection has no fetched accounts
    /// (offline only) and for "Neue Umsätze". Categories count like "Alle Konten"; the account filter narrows all of
    /// them, like the figure next to it (`filteredAccountsBandFigure`).
    var headerSyncText: (text: String, help: String?)? {
        var accounts: [Account]
        switch shownSelection {
        // Order evidence (e.g. shop orders) is no bank account: its import must not mark "Alle Konten" stale.
        case .allAccounts, .category, .categories, .uncategorized, .none: accounts = allAccounts.filter { $0.kind != .order }
        case .group(let id): accounts = groups.first { $0.id == id }?.accounts ?? []
        case .bank(let key): accounts = bankGroup(for: key)?.accounts ?? []
        case .userGroup(let uuid): let ids = Set(userGroupAccountIDs(uuid)); accounts = allAccounts.filter { ids.contains($0.id) }
        case .accounts(let ids): accounts = ids.compactMap { account(for: $0) }
        default: return nil
        }
        let chosen = Set(categoryAccountIDs)
        if !chosen.isEmpty { accounts = accounts.filter { chosen.contains($0.id) } }
        let byID = Dictionary(connections.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        // Per connection: the oldest fetch among its accounts here, i.e. up to when all of them are current.
        var fetched: [Int64: Int64?] = [:]
        for a in accounts where !a.isArchived && !isOffline(a.id) {
            guard let cid = a.connectionId, let c = byID[cid] else { continue }
            let time = [c.lastSyncUnix, a.lastFetchUnix].compactMap { $0 }.max()
            // A never fetched account keeps its connection at "never" (`updateValue`: `= nil` would drop the key).
            if let prev = fetched[cid] {
                fetched.updateValue(prev.flatMap { p in time.map { min(p, $0) } }, forKey: cid)
            } else {
                fetched.updateValue(time, forKey: cid)
            }
        }
        return Self.syncSpanText(fetched.compactMap { id, t in byID[id].map { ($0.displayName, t) } })
    }

    /// Date and time like `lastFetchText(absolute:)`, or the span from the oldest to the newest fetch when the
    /// connections differ; the help lists each connection's exact time, newest first.
    static func syncSpanText(_ fetches: [(name: String, unix: Int64?)]) -> (text: String, help: String?)? {
        guard !fetches.isEmpty else { return nil }
        let times = fetches.compactMap(\.unix)
        guard let oldest = times.min(), let newest = times.max() else {
            return (String(localized: "Noch nie"), nil)
        }
        let help = fetches
            .sorted { ($0.unix ?? 0, $1.name) > ($1.unix ?? 0, $0.name) }
            .map { f in
                let when = f.unix.map { Date(timeIntervalSince1970: TimeInterval($0)).formatted(date: .abbreviated, time: .shortened) }
                    ?? String(localized: "Noch nie abgerufen")
                return "\(f.name): \(when)"
            }
            .joined(separator: "\n")
        if times.count < fetches.count { return (String(localized: "Teilweise noch nie"), help) }
        let from = Date(timeIntervalSince1970: TimeInterval(oldest)), to = Date(timeIntervalSince1970: TimeInterval(newest))
        let last = to.formatted(date: .numeric, time: .shortened)
        if from.formatted(date: .numeric, time: .shortened) == last { return (last, help) }
        return ((from..<to).formatted(date: .numeric, time: .shortened), help)
    }

    /// Last fetch of the account (#815, #1716): the later of the connection's last full sync and the account's
    /// own single fetch. The core stores the connection's time per connection, so accounts of one bank show the
    /// same value until one of them is fetched on its own; then that account shows its own time and the tooltip
    /// says so. `nil` for accounts that are never fetched: offline ones and depots without a connection.
    func lastFetchText(for account: Account, absolute: Bool = false) -> (text: String, help: String?)? {
        guard !isOffline(account.id), account.connectionId != nil || account.lastFetchUnix != nil else { return nil }
        let connection = connections.first(where: { $0.id == account.connectionId })?.lastSyncUnix
        guard let latest = [connection, account.lastFetchUnix].compactMap({ $0 }).max() else {
            return (absolute ? String(localized: "Noch nie") : String(localized: "Noch nie abgerufen"), nil)
        }
        let date = Date(timeIntervalSince1970: TimeInterval(latest))
        let time = absolute ? date.formatted(date: .numeric, time: .shortened) : Self.relativeSyncText(latest)
        var help = date.formatted(date: .long, time: .shortened)
        if let own = account.lastFetchUnix, own > (connection ?? .min) {
            if let connection {
                let whole = Self.relativeSyncText(connection)
                help += "\n" + String(localized: "Einzelabruf. Ganze Verbindung: \(whole)")
            } else {
                help += "\n" + String(localized: "Einzelabruf. Ganze Verbindung noch nie.")
            }
        }
        return (absolute ? time : String(localized: "Abgerufen \(time)"), help)
    }

    /// Under a minute "gerade eben", like Linux and Windows: the formatter says "in 0 Sekunden" there (#4295).
    /// A clock up to a minute ahead counts too; a synced time further ahead stays visible as such.
    private static func relativeSyncText(_ unix: Int64, now: Date = Date()) -> String {
        if abs(now.timeIntervalSince1970 - TimeInterval(unix)) < 60 { return String(localized: "gerade eben") }
        let f = RelativeDateTimeFormatter()
        f.locale = .autoupdatingCurrent
        f.unitsStyle = .full
        return f.localizedString(for: Date(timeIntervalSince1970: TimeInterval(unix)), relativeTo: now)
    }

    func account(for id: Int64) -> Account? { accountsByID[id] }

    // MARK: - Account markers (which account a booking belongs to)

    /// The account's colour (stored in the core: the user's choice, else a
    /// default from its sync identity – the same on every device). Looked up
    /// in `accountMarkers`, built once per account reload.
    func accountColor(_ accountId: Int64) -> Color {
        accountMarkers[accountId]?.color ?? Theme.tertiary
    }

    /// Short account label for the booking list, e.g. "Girokonto" – with
    /// "··3000" only when another account has the same name.
    func accountSymbol(_ accountId: Int64) -> String {
        accountMarkers[accountId]?.symbol ?? "building.columns"
    }

    func accountShortLabel(_ accountId: Int64) -> String {
        accountMarkers[accountId]?.label ?? ""
    }

    /// Markers only where the list mixes bookings of several accounts.
    func refreshAccountMarkerVisibility() {
        showsAccountMarkers = listShowsSeveralAccounts // equal values do not notify
    }

    private var listShowsSeveralAccounts: Bool {
        switch shownSelection {
        case .account: false
        case .group(let id): (groups.first { $0.id == id }?.accounts.count ?? 0) > 1
        case .bank(let key): (bankGroup(for: key)?.accounts.count ?? 0) > 1
        case .userGroup(let uuid): userGroupAccountIDs(uuid).count > 1
        case .accounts: true
        case .newBookings: false // the card header names the account
        default: accountMarkers.count > 1
        }
    }

    func setAccountColor(_ accountId: Int64, hex: String?) {
        guard let vault else { return }
        runCore { try vault.setAccountColor(accountId: accountId, colorHex: hex) }
        reloadAccounts()
    }

    /// Back to the symbol of the account kind; a bank sync keeps a chosen symbol.
    func resetAccountSymbol(_ accountId: Int64) {
        guard let vault else { return }
        runCore { try vault.resetAccountSymbol(accountId: accountId) }
        reloadAccounts()
    }

    func setAccountSymbol(_ accountId: Int64, symbol: String) {
        guard let vault else { return }
        runCore { try vault.setAccountSymbol(accountId: accountId, sfSymbol: symbol) }
        reloadAccounts()
    }

    func rebuildAccountIndex() {
        reloadLoans()
        reloadSavings()
        reloadAssets()
        reloadCryptoAccounts()
        reloadOfflineAccounts()
        let accounts = allAccounts
        accountsByID = Dictionary(accounts.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        if let vault {
            uncategorizedName = (((try? vault.getSetting(key: "ui.uncategorized_name")) ?? nil) ?? "")
                .trimmingCharacters(in: .whitespacesAndNewlines)
        }
        // " (MoneyMoney)": suffix that earlier versions appended to accounts created by a file import.
        func base(_ a: Account) -> String {
            a.name.replacingOccurrences(of: " (Import)", with: "").replacingOccurrences(of: " (MoneyMoney)", with: "")
        }
        let nameCount = Dictionary(accounts.map { (base($0).lowercased(), 1) }, uniquingKeysWith: +)
        accountMarkers = Dictionary(accounts.map { a in
            var label = base(a)
            if nameCount[label.lowercased(), default: 0] > 1 {
                let digits = String((a.iban.isEmpty ? a.accountNumber : a.iban).filter(\.isNumber).suffix(4))
                if !digits.isEmpty && !label.contains(digits) { label += " ··\(digits)" }
            }
            return (a.id, AccountMarker(label: label, color: Color.readable(hex: a.colorHex), symbol: a.sfSymbol))
        }, uniquingKeysWith: { a, _ in a })
    }
}
