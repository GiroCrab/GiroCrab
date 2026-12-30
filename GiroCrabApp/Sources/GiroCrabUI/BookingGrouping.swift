import Foundation
import GiroCrabCore

/// What the bookings of a list can be grouped by (docs/GRUPPIEREN_UI.md).
enum GroupingDimension: String, CaseIterable, Identifiable {
    case category, counterparty, account

    var id: String { rawValue }

    /// Income comes from someone, expenses go to someone.
    func title(_ side: FlowSide) -> String {
        switch self {
        case .category: String(localized: "Kategorie")
        case .counterparty: side == .income ? String(localized: "Auftraggeber") : String(localized: "Empfänger")
        case .account: String(localized: "Konto")
        }
    }

    var core: BookingGroupBy {
        switch self {
        case .category: .category
        case .counterparty: .counterparty
        case .account: .account
        }
    }
}

/// What the rules below need to know about the selection in the sidebar.
struct GroupingScope {
    var categoryID: Int64?
    /// „Ohne Kategorie“: nothing to group by category.
    var hasNoCategories = false
    var isSingleAccount = false
    /// Whether the category has subcategories; nil asks for the top ones.
    let hasSubcategories: (Int64?) -> Bool
}

/// The groups above the booking list: what they are divided by and which ones were opened on the way there.
struct BookingGrouping: Equatable {
    /// One opened group.
    struct Step: Equatable {
        let dimension: GroupingDimension
        let key: BookingGroupKey
        let name: String
    }

    /// What ‹ › bring back.
    struct Place: Equatable {
        /// Groups are the chosen chart. Another chart keeps the rest for when they show again.
        var isShown = false
        /// nil: the opened group is not divided further, the chart stays with the level above and picks it out.
        var by: GroupingDimension?
        var side = FlowSide.expenses
        /// The direction the user wants; a list that only has the other one shows that.
        fileprivate var wantedSide = FlowSide.expenses
        fileprivate var opened: [Step] = []
        /// The opened groups; none while another chart shows, the list is whole then.
        var path: [Step] { isShown ? opened : [] }
    }

    /// Where a choice counts again: below any group of the same kind, also when it is opened in the sidebar.
    private struct Spot: Hashable {
        let inside: GroupingDimension?
        let hasSubcategories: Bool
    }

    private(set) var place = Place()
    private var chosen: [Spot: GroupingDimension] = [:]

    var path: [Step] { place.path }
    var isShown: Bool { place.isShown }

    /// What the chart loads: with nothing opened the wanted direction, also after a list that only had the other one.
    var requestedPlace: Place {
        var wanted = chartPlace
        if path.isEmpty { wanted.side = wanted.wantedSide }
        return wanted
    }

    /// The level the chart draws.
    var chartPlace: Place {
        guard place.by == nil, !path.isEmpty else { return place }
        var above = self
        above.goUp(to: path.count - 1)
        return above.place
    }

    /// What the shown groups are divided by, as the menu names it.
    var dimension: GroupingDimension? { chartPlace.by }

    // MARK: what can be chosen

    private func hasSubcategories(in scope: GroupingScope) -> Bool {
        var category = scope.categoryID
        for step in place.opened {
            switch step.key {
            case .category(let id, let direct):
                if direct { return false }
                category = id
            case .uncategorized: return false
            default: break
            }
        }
        return !scope.hasNoCategories && scope.hasSubcategories(category)
    }

    private func divides(_ dimension: GroupingDimension, in scope: GroupingScope) -> Bool {
        switch dimension {
        case .category: hasSubcategories(in: scope)
        case .account where scope.isSingleAccount: false
        default: !place.opened.contains { $0.dimension == dimension }
        }
    }

    /// The last opened group's dimension leads back to the level it was opened on.
    func options(in scope: GroupingScope) -> [GroupingDimension] {
        GroupingDimension.allCases.filter { divides($0, in: scope) || $0 == path.last?.dimension }
    }

    // MARK: choosing

    /// Shows the groups as they were left, or puts them away.
    mutating func setShown(_ shown: Bool, in scope: GroupingScope) {
        place.isShown = shown
        if place.opened.isEmpty { arrive(in: scope) }
    }

    mutating func group(by dimension: GroupingDimension, in scope: GroupingScope) {
        chosen[spot(in: scope)] = dimension
        place.by = divides(dimension, in: scope) ? dimension : nil
    }

    mutating func show(_ side: FlowSide) {
        place.wantedSide = side
        place.side = side
    }

    /// The direction the figures were found in; the wish stays for the next list.
    mutating func fallBack(to side: FlowSide) { place.side = side }

    // MARK: moving

    /// Another entry in the sidebar.
    mutating func enter(_ scope: GroupingScope) {
        place.opened = []
        place.side = place.wantedSide
        arrive(in: scope)
    }

    /// The list goes without subcategories: an opened one is no longer in it.
    mutating func leaveCategories(in scope: GroupingScope) {
        guard let first = place.opened.firstIndex(where: { $0.dimension == .category }) else { return }
        place.opened.removeSubrange(first...)
        arrive(in: scope)
    }

    mutating func open(_ key: BookingGroupKey, of dimension: GroupingDimension, name: String, in scope: GroupingScope) {
        place.opened.append(Step(dimension: dimension, key: key, name: name))
        arrive(in: scope)
    }

    /// Up along the path; 0 = the selection itself.
    mutating func goUp(to depth: Int) {
        guard path.indices.contains(depth) else { return }
        place.by = path[depth].dimension
        place.opened.removeSubrange(depth...)
    }

    mutating func restore(_ place: Place) { self.place = place }

    private func spot(in scope: GroupingScope) -> Spot {
        Spot(inside: place.opened.last?.dimension ?? (scope.categoryID == nil ? nil : .category), hasSubcategories: hasSubcategories(in: scope))
    }

    /// The choice made at such a place before; else down the categories, then the recipients, and there it ends.
    private mutating func arrive(in scope: GroupingScope) {
        let last = place.opened.last?.dimension
        if let choice = chosen[spot(in: scope)], choice == last || divides(choice, in: scope) {
            place.by = divides(choice, in: scope) ? choice : nil
        } else {
            place.by = last == .counterparty ? nil : [.category, .counterparty].first { divides($0, in: scope) }
        }
    }
}
