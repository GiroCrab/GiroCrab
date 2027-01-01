import Foundation
import GiroCrabCore

/// Groups above the booking list (docs/GRUPPIEREN_UI.md).
extension AppModel {
    /// The bookings of the opened groups: `filter` narrowed step by step, by the core's rule.
    nonisolated static func open(_ path: [BookingGrouping.Step], in filter: BookingFilter, side: FlowSide) -> BookingFilter {
        path.reduce(filter) { openBookingGroup(filter: $0, side: side, key: $1.key) }
    }

    /// Whether the shown list can be grouped: not the new bookings, orders, one merchant's list or a folder of depots.
    var canGroupBookings: Bool {
        #if os(macOS)
        mainColumn == .bookings && presentation == .bookings && !showsNewBookings && !isOrderSelection && merchantFocus == nil
            && scope != .investments && (demoActive || !allAccounts.isEmpty) && DepotFolderOverview.depots(self) == nil
        #else
        false // iPhone and iPad follow later
        #endif
    }

    /// Groups are the chosen chart.
    var showsGroups: Bool { grouping.isShown && canGroupBookings }

    var groupingScope: GroupingScope { groupingScope(of: sidebarSelection) }

    func groupingScope(of item: SidebarItem?) -> GroupingScope {
        var category: Int64?, isSingleAccount = false
        switch item {
        case .category(let id): category = id
        case .account: isSingleAccount = true
        default: break
        }
        let tree = categoryTree, below = (item?.categoryIDs ?? []).isEmpty || includeSubcategories
        return GroupingScope(categoryID: category, hasNoCategories: item == .uncategorized, isSingleAccount: isSingleAccount) { id in
            guard let id else { return !tree.isEmpty }
            return below && !(tree.node(id)?.children ?? []).isEmpty
        }
    }

    // MARK: remembered choice

    static let groupsShownKey = "bookings.groupsShown"
    static let groupByKey = "bookings.groupBy"

    /// Developer launches (pictures, tests) always start alike and leave the user's choice alone.
    private var remembersGrouping: Bool { !options.demoSeed && !options.freshVault }

    /// What a vault starts with: the chart and „Gruppieren nach“ as last chosen, no group opened.
    func rememberedGrouping() -> BookingGrouping {
        guard remembersGrouping else { return BookingGrouping() }
        let store = AppDefaults.store
        var remembered = BookingGrouping(storedChoices: store.dictionary(forKey: Self.groupByKey) ?? [:])
        if store.bool(forKey: Self.groupsShownKey) { remembered.setShown(true, in: groupingScope) }
        return remembered
    }

    /// The categories arrive after the vault: only now is it known whether they divide the bookings.
    func settleGrouping() {
        guard grouping.isShown else { return }
        grouping.setShown(true, in: groupingScope)
        navigationHistory.note(grouping.place)
    }

    // MARK: user actions

    /// The groups as they were left, or another chart above the list of the whole selection.
    func showGroups(_ shown: Bool) {
        // also when ‹ › already show this chart: they do not change what is remembered
        if remembersGrouping { AppDefaults.store.set(shown, forKey: Self.groupsShownKey) }
        guard shown != grouping.isShown else { return }
        let path = grouping.path
        grouping.setShown(shown, in: groupingScope)
        if grouping.path == path { navigationHistory.note(grouping.place) } else { reloadOpenedGroup() }
    }

    func groupBookings(by dimension: GroupingDimension) {
        grouping.group(by: dimension, in: groupingScope)
        if remembersGrouping { AppDefaults.store.set(grouping.storedChoices, forKey: Self.groupByKey) }
        navigationHistory.note(grouping.place)
    }

    func showGroupingSide(_ side: FlowSide) {
        grouping.show(side)
        // the wish was this one already, so nothing loads again
        if let page = groupedPage, page.request == groupingRequest { showSide(of: page) }
        navigationHistory.note(grouping.place)
        if !grouping.path.isEmpty { reloadGroupedList() }
    }

    /// A click on a group in the chart of `page`. The one that is picked out already is let go again.
    func openGroup(_ group: BookingGroup, in page: GroupedPage, uncategorized: String) {
        let shown = grouping.chartPlace, depth = shown.path.count
        // the chart of another selection, level or direction is still on screen
        guard let dimension = shown.by, page.request.isSameLevel(as: groupingRequest), page.side == shown.side else { return }
        if depth < grouping.path.count {
            if grouping.path[depth].key == group.key { return goUpInGroups(to: depth) }
            grouping.goUp(to: depth)
        }
        grouping.open(group.key, of: dimension, name: group.title(uncategorized: uncategorized), in: groupingScope)
        reloadOpenedGroup()
    }

    func goUpInGroups(to depth: Int) {
        grouping.goUp(to: depth)
        reloadOpenedGroup()
    }

    /// Before a jump to bookings of `item` that may lie outside the groups opened there; the caller loads the list.
    func leaveOpenedGroups(of item: SidebarItem) {
        guard sidebarSelection == item, !grouping.path.isEmpty else { return }
        grouping.enter(groupingScope)
        noteNavigation()
    }

    /// After categories or accounts were read: an opened group that is gone would leave an empty list under its old name.
    func dropVanishedGroups() {
        let before = grouping.place
        grouping.dropVanished(in: groupingScope) { exists($0) }
        guard grouping.place != before else { return }
        navigationHistory.note(grouping.place)
        if grouping.path != before.path { reloadGroupedList() }
    }

    private func reloadOpenedGroup() {
        noteNavigation()
        reloadGroupedList()
    }

    /// The list and the figures above it follow the opened groups; what is shown stays until the new ones are in.
    func reloadGroupedList() {
        dropMultiSelection()
        listLimit = Self.defaultListLimit
        requestStreamTop()
        startSelectionLoad(keepingShown: true)
    }

    // MARK: figures

    /// nil: nothing to load.
    var groupingRequest: GroupingRequest? {
        guard showsGroups, isUnlocked else { return nil }
        var selection = selectionFilter
        selection.limit = 0
        let place = grouping.requestedPlace
        return GroupingRequest(selection: selection, place: place, mayChangeSide: grouping.path.isEmpty,
                               currency: balanceCurrency, accountNames: place.by == .account ? allAccounts.map(\.name) : [],
                               revision: refundRevision, vaultRevision: vaultRevision)
    }

    /// The name of an opened group. Its category or account may be called something else by now, also in the
    /// groups ‹ › bring back.
    func title(of step: BookingGrouping.Step) -> String {
        let current: String? = switch step.key {
        case .category(let id, _): categoryTree.node(id)?.category.name
        case .account(let id): account(for: id)?.name
        case .counterparty, .uncategorized: nil
        }
        guard let current else { return step.name }
        return BookingGroup(key: step.key, name: current, bookingCount: 0, sumCents: 0).title(uncategorized: step.name)
    }

    /// Reads the figures of the shown level; what is on screen stays until they are there.
    func loadGroupedPage() async {
        guard let request = groupingRequest else {
            if groupedPage != nil { groupedPage = nil }
            return
        }
        guard groupedPage?.request != request else { return }
        do {
            guard let page = try await vaultOffMain({ try GroupedPage.load(request, from: $0) }),
                  !Task.isCancelled, request == groupingRequest else { return }
            showSide(of: page)
            groupedPage = page
        } catch is CancellationError {
        } catch {
            if !Task.isCancelled { errorMessage = describe(error) }
        }
    }

    /// A selection that only has the other direction shows that one.
    private func showSide(of page: GroupedPage) {
        if page.request.mayChangeSide, page.side != grouping.place.side { grouping.fallBack(to: page.side) }
    }

    /// `--demo-groups`: for pictures and UI reviews.
    func showDemoGroups(opening indexes: [Int]) {
        showGroups(true)
        for index in indexes {
            guard let vault, let request = groupingRequest, let page = try? GroupedPage.load(request, from: vault),
                  page.groups.groups.indices.contains(index) else { return }
            grouping.fallBack(to: page.side)
            openGroup(page.groups.groups[index], in: page, uncategorized: uncategorizedLabel)
        }
    }
}
