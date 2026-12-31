import Foundation

/// One visited view of the main window: the sidebar entry and, where the view has tabs, the tab.
/// Filters and scroll position are not part of it.
struct ViewLocation {
    var item: SidebarItem
    /// Tab of a securities depot, nil for every other view.
    var depotTab: DepotTab?
    /// Tab of „Vermögen“, nil for every other view.
    var wealthScope: WealthScope?
    /// „Vermögen › Wertpapiere“ shows the distributions.
    var wealthDistributions = false
    /// Year and month a jump out of the distributions left behind, picked again on the way back. Not part of
    /// what makes a view the same one.
    var distributionPick: DistributionPick?
    /// The groups above the booking list. Only the opened ones make another view.
    var grouping = BookingGrouping.Place()
}

extension ViewLocation: Equatable {
    static func == (a: ViewLocation, b: ViewLocation) -> Bool {
        a.item == b.item && a.depotTab == b.depotTab && a.wealthScope == b.wealthScope && a.wealthDistributions == b.wealthDistributions
            && a.grouping.path.map(\.key) == b.grouping.path.map(\.key)
    }
}

/// What the view at `view` picks or scrolls to once it is loaded.
struct ViewArrival: Equatable {
    let view: ViewLocation
    var pick: DistributionPick?
    var activity: RowReveal?
}

/// Back/forward history of the main window (‹ ›), kept in memory only. Design page: `docs/SYMBOLLEISTE_UI.md`.
struct NavigationHistory: Equatable {
    static let limit = 100

    private(set) var current: ViewLocation?
    private(set) var backStack: [ViewLocation] = []
    private(set) var forwardStack: [ViewLocation] = []

    init(current: ViewLocation? = nil) {
        self.current = current
    }

    /// A view the user opened: the one before it goes onto the back stack, the forward stack ends.
    mutating func visit(_ location: ViewLocation) {
        guard location != current else { return }
        // a pick outlasts ‹ ›, not leaving the view in any other way than by a jump
        current?.distributionPick = leavingPick
        if let current {
            backStack.append(current)
            if backStack.count > Self.limit { backStack.removeFirst() }
        }
        current = location
        forwardStack = []
    }

    /// What the next visit leaves picked in the distributions shown now: set for the time of a jump.
    var leavingPick: DistributionPick?

    /// The user picked something else in a view ‹ › led to: that is what ‹ › bring back from now on.
    mutating func repick(_ pick: DistributionPick) {
        if current?.distributionPick != nil { current?.distributionPick = pick }
    }

    /// The shown level is grouped differently now: the same view, but this is what ‹ › bring back.
    mutating func note(_ grouping: BookingGrouping.Place) { current?.grouping = grouping }

    func canMove(back: Bool, where exists: (ViewLocation) -> Bool) -> Bool {
        (back ? backStack : forwardStack).contains { $0 != current && exists($0) }
    }

    /// The view to show one step back (or forward). Views that no longer exist, and those equal to the
    /// current one (left next to each other by a removed view), are skipped and forgotten.
    mutating func move(back: Bool, where exists: (ViewLocation) -> Bool) -> ViewLocation? {
        guard canMove(back: back, where: exists), let from = current else { return nil }
        var source = back ? backStack : forwardStack
        while let next = source.popLast() {
            guard next != from, exists(next) else { continue }
            if back {
                backStack = source
                forwardStack.append(from)
            } else {
                forwardStack = source
                backStack.append(from)
            }
            current = next
            return next
        }
        return nil
    }
}
