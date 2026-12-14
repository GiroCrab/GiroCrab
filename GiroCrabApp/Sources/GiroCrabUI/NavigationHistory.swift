import Foundation

/// One visited view of the main window: the sidebar entry and, where the view has tabs, the tab.
/// Filters and scroll position are not part of it.
struct ViewLocation: Equatable {
    var item: SidebarItem
    /// Tab of a securities depot, nil for every other view.
    var depotTab: DepotTab?
    /// Tab of „Vermögen“, nil for every other view.
    var wealthScope: WealthScope?
    /// „Vermögen › Wertpapiere“ shows the distributions.
    var wealthDistributions = false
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
        if let current {
            backStack.append(current)
            if backStack.count > Self.limit { backStack.removeFirst() }
        }
        current = location
        forwardStack = []
    }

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
