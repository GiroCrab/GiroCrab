import Foundation
import GiroCrabCore

/// Everything the figures of the groups depend on.
struct GroupingRequest: Equatable {
    /// The selection with all its filters, without the opened groups.
    let selection: BookingFilter
    /// The level the chart draws.
    let place: BookingGrouping.Place
    /// Nothing is opened: a selection that only has the other direction shows that one.
    let mayChangeSide: Bool
    /// Currency of the sums: a single account has its own.
    let currency: String
    let revision: Int
    let vaultRevision: Int

    /// The same groups, read again: every new list raises `revision`, also one of an opened group.
    func isSameLevel(as other: Self?) -> Bool {
        guard let other else { return false }
        return selection == other.selection && place.path == other.place.path && place.by == other.place.by
            && currency == other.currency && vaultRevision == other.vaultRevision
    }
}

/// What the chart of the groups shows.
struct GroupedPage: Equatable {
    var request: GroupingRequest
    /// Not the requested side when the selection only has the other one.
    let side: FlowSide
    let groups: BookingGroups

    static func load(_ request: GroupingRequest, from vault: Vault) throws -> GroupedPage {
        let page = { (side: FlowSide) in
            let filter = AppModel.open(request.place.path, in: request.selection, side: side)
            return GroupedPage(request: request, side: side,
                               groups: try vault.groupBookings(filter: filter, by: (request.place.by ?? .counterparty).core, side: side))
        }
        let wanted = try page(request.place.side)
        // an opened group is one of its direction
        guard wanted.groups.groups.isEmpty, request.mayChangeSide else { return wanted }
        let other = try page(request.place.side == .expenses ? .income : .expenses)
        return other.groups.groups.isEmpty ? wanted : other
    }

    /// The sum of the picked group, nothing when this selection does not have it; without one that of all groups.
    func sum(of picked: BookingGroupKey?) -> Int64 {
        guard let picked else { return groups.totalCents }
        return groups.groups.first { $0.key == picked }?.sumCents ?? 0
    }
}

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
        let tree = categoryTree, below = category == nil || includeSubcategories
        return GroupingScope(categoryID: category, hasNoCategories: item == .uncategorized, isSingleAccount: isSingleAccount) { id in
            guard let id else { return !tree.isEmpty }
            return below && !(tree.node(id)?.children ?? []).isEmpty
        }
    }

    // MARK: user actions

    /// The groups as they were left, or another chart above the list of the whole selection.
    func showGroups(_ shown: Bool) {
        guard shown != grouping.isShown else { return }
        let path = grouping.path
        grouping.setShown(shown, in: groupingScope)
        if grouping.path == path { navigationHistory.note(grouping.place) } else { reloadOpenedGroup() }
    }

    func groupBookings(by dimension: GroupingDimension) {
        grouping.group(by: dimension, in: groupingScope)
        navigationHistory.note(grouping.place)
    }

    func showGroupingSide(_ side: FlowSide) {
        grouping.show(side)
        navigationHistory.note(grouping.place)
        if !grouping.path.isEmpty { reloadGroupedList() }
    }

    /// A click on a group in the chart of `page`. The one that is picked out already is let go again.
    func openGroup(_ group: BookingGroup, in page: GroupedPage, uncategorized: String) {
        let shown = grouping.chartPlace, depth = shown.path.count, place = page.request.place
        // the chart of another level or direction is still on screen
        guard let dimension = shown.by, place.path == shown.path, place.by == dimension, page.side == shown.side else { return }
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
        return GroupingRequest(selection: selection, place: grouping.requestedPlace, mayChangeSide: grouping.path.isEmpty,
                               currency: balanceCurrency, revision: refundRevision, vaultRevision: vaultRevision)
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
            if request.mayChangeSide, page.side != grouping.place.side { grouping.fallBack(to: page.side) }
            groupedPage = page
        } catch is CancellationError {
        } catch {
            if !Task.isCancelled { errorMessage = describe(error) }
        }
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

extension BookingGroup {
    func title(uncategorized: String) -> String {
        switch key {
        case .uncategorized: uncategorized
        case .category(_, direct: true): String(localized: "Direkt: \(name)")
        default: name.isEmpty ? String(localized: "Ohne Namen") : name
        }
    }
}
