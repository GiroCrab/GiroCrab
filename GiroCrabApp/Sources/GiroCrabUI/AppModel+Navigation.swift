import Foundation

extension AppModel {
    /// The view the main window shows now; nil without a sidebar selection (iPhone: the sidebar itself).
    var viewLocation: ViewLocation? {
        guard let item = sidebarSelection else { return nil }
        var location = ViewLocation(item: item)
        if case .account(let id) = item, depotKind(of: id) == .securities { location.depotTab = depotTab }
        if item == .wealth {
            location.wealthScope = wealthScope
            location.wealthDistributions = wealthScope == .securities && wealthShowsDistributions
        }
        location.grouping = grouping.place
        return location
    }

    /// Called when the sidebar selection or a view tab changed.
    func noteNavigation() {
        guard !isNavigatingHistory else { return }
        if arrival?.view != viewLocation { arrival = nil }
        guard let location = viewLocation else { return }
        navigationHistory.visit(location)
    }

    /// Another vault (unlock, lock, demo): nothing visited or opened before belongs to it.
    func resetNavigationHistory() {
        grouping = rememberedGrouping()
        groupedPage = nil
        navigationHistory = NavigationHistory(current: viewLocation)
        arrival = nil
    }

    /// Whether a visited view is still there: its account, group or category, and every group opened in it.
    func exists(_ location: ViewLocation) -> Bool {
        exists(location.item) && location.grouping.path.allSatisfy(exists)
    }

    func exists(_ step: BookingGrouping.Step) -> Bool {
        switch step.key {
        case .category(let id, _): categoryTree.node(id) != nil
        case .account(let id): account(for: id) != nil
        case .counterparty, .uncategorized: true
        }
    }

    private func exists(_ item: SidebarItem) -> Bool {
        switch item {
        case .account(let id): account(for: id) != nil
        case .accounts(let ids): ids.allSatisfy { account(for: $0) != nil }
        case .category(let id): categoryTree.node(id) != nil
        case .categories(let ids): ids.allSatisfy { categoryTree.node($0) != nil }
        case .tag(let id): tags.contains { $0.id == id }
        case .group(let id): !(groups.first { $0.id == id }?.accounts.isEmpty ?? true)
        case .bank(let key): bankGroup(for: key) != nil
        case .userGroup(let uuid): userGroups.contains { $0.uuid == uuid }
        case .allAccounts, .uncategorized, .documents, .newBookings, .planned, .directDebits, .subscriptions, .wealth: true
        }
    }

    /// The tab bar (iPhone, narrow iPad window: no ‹ ›) led straight back from where a jump went: the year and
    /// month it left are picked again.
    func pickDistributionsAgain() {
        guard let left = navigationHistory.backStack.dropLast().last, left == viewLocation else { return }
        arrival = left.distributionPick.map { ViewArrival(view: left, pick: $0) }
    }

    var canGoBack: Bool { isUnlocked && navigationHistory.canMove(back: true, where: exists) }
    var canGoForward: Bool { isUnlocked && navigationHistory.canMove(back: false, where: exists) }

    func goBack() { showHistory(back: true) }
    func goForward() { showHistory(back: false) }

    private func showHistory(back: Bool) {
        guard isUnlocked, let target = navigationHistory.move(back: back, where: exists) else { return }
        isNavigatingHistory = true
        defer { isNavigatingHistory = false }
        arrival = target.distributionPick.map { ViewArrival(view: target, pick: $0) }
        if let tab = target.depotTab { depotTab = tab }
        if let scope = target.wealthScope {
            wealthScope = scope
            wealthShowsDistributions = target.wealthDistributions
        }
        let before = grouping.place
        grouping.restore(target.grouping)
        if !includeSubcategories, !target.item.categoryIDs.isEmpty {
            // „Unterkategorien“ was switched off since
            grouping.leaveCategories(in: groupingScope(of: target.item))
            navigationHistory.note(grouping.place)
        }
        let regroups = grouping.path != before.path || !grouping.path.isEmpty && grouping.place.side != before.side
        guard sidebarSelection != target.item else {
            if regroups { reloadGroupedList() }
            return
        }
        #if os(macOS)
        selectFromSidebar(target.item)
        #else
        interactiveSidebarSelection = target.item
        #endif
    }

    /// The view shows a chart or diagram that „Diagramm ausblenden“ can hide (`docs/KOPFBAND_UI.md`).
    /// Without one the switch is greyed out: new bookings, order accounts, on iPhone and iPad also uncategorized
    /// bookings and search results (the Mac can group them), a depot's activities, the distributions and the lists (documents, planned, debits, subscriptions).
    var hasDiagram: Bool {
        guard isUnlocked else { return false }
        switch mainColumn {
        // the distributions pages' bars are their content, with their own year and unit pickers
        case .wealth: return !(wealthScope == .securities && wealthShowsDistributions)
        case .documents, .planned, .directDebits, .subscriptions: return false
        case .bookings:
            switch presentation {
            case .securities: return depotTab != .activities && depotTab != .distributions
            case .tangible: return true
            case .bookings: return hasBalanceChart || canGroupBookings
            }
        }
    }

    /// The history above the booking list belongs to what the list shows.
    var hasBalanceChart: Bool {
        switch shownSelection {
        case .newBookings, .uncategorized, .categories, .tag: false // the balance chart would not be theirs
        default: (demoActive || !allAccounts.isEmpty) && !isOrderSelection && searchText.isEmpty
        }
    }
}
