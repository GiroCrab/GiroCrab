#if os(macOS)
import Foundation

/// Nothing works unseen: a filter or switch hidden with „Ansicht anpassen“ shows for as long as it has an effect
/// and leaves again afterwards. With every control switched on this changes nothing.
/// Rules: docs/SYMBOLLEISTE_UI.md.
extension AppModel {
    /// „Einfach“: „Neue Umsätze“ lists everything new, only accounts and amount narrow it. The other filters stay away there.
    var offersOnlyEffectiveFilters: Bool { viewMode.template == .simple && shownSelection == .newBookings }

    func offersHeaderItem(_ item: BookingHeaderLayout.Item) -> Bool {
        guard offersOnlyEffectiveFilters else { return true }
        switch item {
        case .period, .direction, .tags, .uncategorized, .unchecked: return false
        default: return true
        }
    }

    /// What stands in the filter row. A tag's list has no pin or switch for the sums on the left, so the separator after
    /// it would open the row.
    func offeredHeaderRows(_ rows: [BookingHeaderLayout.Row]) -> [BookingHeaderLayout.Row] {
        let hasSumsControl = showsCategorySumsPin || showsCategorySumsSwitch
        let offered = rows.filter {
            guard case .item(let item) = $0 else { return true }
            return offersHeaderItem(item) && (item != .categorySums || hasSumsControl)
        }
        guard !hasSumsControl else { return offered }
        return Array(offered.drop { if case .separator = $0 { true } else { false } })
    }

    /// What the filter menu shows on its button: only filters that work on the open page, the direction only when
    /// no control of its own names it.
    func filterMenuLabel(directionShown: Bool) -> (title: String, symbol: String, active: Bool) {
        let status = offersOnlyEffectiveFilters ? .all : statusFilter
        let direction = offersOnlyEffectiveFilters || directionShown ? .all : directionFilter
        let named = status != .all || direction != .all
        let active = named || (showsSubcategoryFilter && !includeSubcategories)
        return (named ? filterTitle(direction: direction) : String(localized: "Filter"),
                active ? "line.3.horizontal.decrease.circle.fill" : "line.3.horizontal.decrease", active)
    }

    /// `analytics`: the account's cashflow and budgets are open.
    func headerItemsInEffect(header: BookingHeaderLayout, toolbar: ToolbarLayout, analytics: Bool) -> Set<BookingHeaderLayout.Item> {
        var items = Set<BookingHeaderLayout.Item>()
        if amountFilter.isActive { items.insert(.amount) }
        if showsAccountFilter, !categoryAccountIDs.isEmpty { items.insert(.accounts) }
        if showsCategorySumsPin ? shownCategoryPinned : showsCategorySumsSwitch && categorySumsFollowAccountFilter {
            items.insert(.categorySums)
        }
        // „Neue Umsätze“ ignores all other filters
        guard shownSelection != .newBookings else { return items }
        if period != .all { items.insert(.period) }
        if tagFilter.isActive { items.insert(.tags) }
        if shownSelection == .uncategorized { items.insert(.uncategorized) }
        if analytics { items.insert(.analytics) }
        let uncheckedShowsStatus = statusFilter == .new && header.isShown(.unchecked)
        if (statusFilter != .all && !uncheckedShowsStatus) || (showsSubcategoryFilter && !includeSubcategories) {
            items.insert(.filters)
        }
        // the filter menu and the toolbar's segments name the direction too
        let directionNamed = header.isShown(.filters) || items.contains(.filters)
            || (toolbar.toolbarShown && toolbar.isShown(.direction))
        if directionFilter != .all, !directionNamed { items.insert(.direction) }
        return items
    }

    func toolbarItemsInEffect(privacy: Bool) -> Set<ToolbarLayout.Item> {
        var items = Set<ToolbarLayout.Item>()
        if privacy { items.insert(.privacy) }
        if !searchText.isEmpty { items.insert(.search) }
        if scope != .all, shownSelection != .newBookings { items.insert(.scope) }
        let onFirstTab = switch mainColumn {
        case .wealth: wealthScope == WealthScope.allCases.first
        case .documents: documentsScope == DocumentsScope.allCases.first
        default: depotTab == DepotTab.allCases.first
        }
        if !onFirstTab { items.insert(.viewTabs) }
        return items
    }
}
#endif
