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
        /// When it was opened; `AppModel.title(of:)` has the current one.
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

        static let all: [Spot] = [nil, .category, .counterparty, .account].flatMap { (inside: GroupingDimension?) in
            [Spot(inside: inside, hasSubcategories: true), Spot(inside: inside, hasSubcategories: false)]
        }
        var storageKey: String { (inside?.rawValue ?? "top") + (hasSubcategories ? ".subcategories" : "") }
    }

    private(set) var place = Place()
    private var chosen: [Spot: GroupingDimension] = [:]

    init() {}

    /// Unknown places and dimensions are left out.
    init(storedChoices: [String: Any]) {
        for spot in Spot.all {
            chosen[spot] = (storedChoices[spot.storageKey] as? String).flatMap(GroupingDimension.init)
        }
    }

    /// The choices for the settings: kinds of places and dimensions only, no names or ids.
    var storedChoices: [String: String] {
        Dictionary(uniqueKeysWithValues: chosen.map { ($0.key.storageKey, $0.value.rawValue) })
    }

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

    /// The list goes without subcategories: an opened one is no longer in it, and they divide nothing.
    /// Below several categories the first step only picks one of them.
    mutating func leaveCategories(in scope: GroupingScope) {
        let steps = place.opened.indices.filter { place.opened[$0].dimension == .category }
        if let first = steps.dropFirst(scope.categoryID == nil ? 1 : 0).first {
            place.opened.removeSubrange(first...)
        } else if place.by != .category {
            return
        }
        arrive(in: scope)
    }

    /// A category or account is gone: the groups end above the first opened one that is, also while another chart shows.
    mutating func dropVanished(in scope: GroupingScope, where exists: (Step) -> Bool) {
        guard let first = place.opened.firstIndex(where: { !exists($0) }) else { return }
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
    /// Of a level divided by account: a new name shows at once. Every other change raises `revision`.
    let accountNames: [String]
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

    /// Why the chart draws nothing: there is nothing, or refunds used it up (its groups are not above zero).
    var emptyChartText: String {
        switch (side, groups.groups.isEmpty) {
        case (.expenses, true): String(localized: "Keine Ausgaben im Zeitraum")
        case (.income, true): String(localized: "Keine Einnahmen im Zeitraum")
        case (.expenses, false): String(localized: "Unterm Strich keine Ausgaben im Zeitraum")
        case (.income, false): String(localized: "Unterm Strich keine Einnahmen im Zeitraum")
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
