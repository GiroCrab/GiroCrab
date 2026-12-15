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
        return location
    }

    /// Called when the sidebar selection or a view tab changed.
    func noteNavigation() {
        guard !isNavigatingHistory, let location = viewLocation else { return }
        navigationHistory.visit(location)
    }

    /// Another vault (unlock, lock, demo): nothing visited before belongs to it.
    func resetNavigationHistory() {
        navigationHistory = NavigationHistory(current: viewLocation)
    }

    /// Whether the account, group or category of a visited view is still there.
    private func exists(_ location: ViewLocation) -> Bool {
        switch location.item {
        case .account(let id): account(for: id) != nil
        case .category(let id): categoryTree.node(id) != nil
        case .group(let id): !(groups.first { $0.id == id }?.accounts.isEmpty ?? true)
        case .bank(let key): bankGroup(for: key) != nil
        case .userGroup(let uuid): userGroups.contains { $0.uuid == uuid }
        case .allAccounts, .uncategorized, .documents, .newBookings, .planned, .directDebits, .subscriptions, .wealth: true
        }
    }

    var canGoBack: Bool { isUnlocked && navigationHistory.canMove(back: true, where: exists) }
    var canGoForward: Bool { isUnlocked && navigationHistory.canMove(back: false, where: exists) }

    func goBack() { showHistory(back: true) }
    func goForward() { showHistory(back: false) }

    private func showHistory(back: Bool) {
        guard isUnlocked, let target = navigationHistory.move(back: back, where: exists) else { return }
        isNavigatingHistory = true
        defer { isNavigatingHistory = false }
        if let tab = target.depotTab { depotTab = tab }
        if let scope = target.wealthScope {
            wealthScope = scope
            wealthShowsDistributions = target.wealthDistributions
        }
        guard sidebarSelection != target.item else { return }
        #if os(macOS)
        selectFromSidebar(target.item)
        #else
        interactiveSidebarSelection = target.item
        #endif
    }

    /// The column shows a header that „Kopfbereich minimieren“ folds to one line: the booking list's
    /// and a depot's or Sachwerte account's, except the depot's „Ausschüttungen“ tab.
    var hasMinimizableHeader: Bool {
        guard isUnlocked, mainColumn == .bookings else { return false }
        switch presentation {
        case .bookings: return demoActive || !allAccounts.isEmpty
        case .securities: return depotTab != .distributions
        case .tangible: return true
        }
    }
}
