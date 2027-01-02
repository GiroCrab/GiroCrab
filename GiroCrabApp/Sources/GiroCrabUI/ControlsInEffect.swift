import Foundation

/// Nothing works unseen: a filter or switch hidden with „Ansicht anpassen“ shows for as long as it has an effect
/// and leaves again afterwards. With every control switched on this changes nothing.
/// Rules: docs/SYMBOLLEISTE_UI.md.
extension AppModel {
    /// „Einfach“: „Neue Umsätze“ lists everything new, only accounts and amount narrow it. The other filters stay away there.
    /// iPhone and iPad have one view only.
    var offersOnlyEffectiveFilters: Bool {
        #if os(macOS)
        viewMode.template == .simple && shownSelection == .newBookings
        #else
        false
        #endif
    }

    func offersHeaderItem(_ item: BookingHeaderLayout.Item) -> Bool {
        if item == .categorySums { return showsCategorySumsPin || showsCategorySumsSwitch }
        guard offersOnlyEffectiveFilters else { return true }
        switch item {
        #if os(macOS)
        case .direction: return false
        #endif
        case .period, .tags, .uncategorized, .unchecked: return false
        default: return true
        }
    }

    /// The controls of the filter row that this page offers, with no line before the first one.
    func offeredHeaderRows(_ rows: [BookingHeaderLayout.Row]) -> [BookingHeaderLayout.Row] {
        let offered = rows.filter { if case .item(let item) = $0 { offersHeaderItem(item) } else { true } }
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
    func headerItemsInEffect(header: BookingHeaderLayout, analytics: Bool) -> Set<BookingHeaderLayout.Item> {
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
        return items
    }

    #if os(macOS)
    func headerItemsInEffect(header: BookingHeaderLayout, toolbar: ToolbarLayout, analytics: Bool) -> Set<BookingHeaderLayout.Item> {
        var items = headerItemsInEffect(header: header, analytics: analytics)
        guard shownSelection != .newBookings else { return items }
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
    #endif
}
