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
