import Foundation
import Observation

/// An ordered macOS toolbar. Hidden controls retain their positions, and each spacer has its own identity.
struct ToolbarLayout: Codable, Equatable {
    enum Item: String, Codable, CaseIterable {
        case navigation, header
        /// The scopes of the booking list, and the switches of depots, „Vermögen“ and „Belege“.
        case scope, viewTabs
        case direction, transfer, newBooking, sync, inspector, privacy
        case palette, export, print, rules, lock, settings, search
    }

    enum Space: String, Codable {
        case fixed, flexible
    }

    struct Entry: Codable, Equatable, Identifiable {
        var item: Item? { Item(rawValue: kind) }
        var space: Space? { Space(rawValue: kind) }

        let kind: String
        let id: String
        var shown = true

        init(_ item: Item, shown: Bool = true) {
            kind = item.rawValue
            id = kind
            self.shown = shown
        }

        init(_ space: Space, id: String = UUID().uuidString) {
            kind = space.rawValue
            self.id = id
        }
    }

    var entries: [Entry]
    var toolbarShown = true

    static let standard = ToolbarLayout(
        showsScope: true, showsDirection: true, leading: [.transfer, .newBooking, .sync, .inspector, .privacy], trailing: [])

    #if os(macOS)
    /// „Einfach“ keeps what is used every day; the rest stays in the menus and ⌘K.
    static let simple: ToolbarLayout = {
        let shown: Set<Item> = [.navigation, .viewTabs, .transfer, .sync, .inspector, .search]
        var layout = standard
        for i in layout.entries.indices { layout.entries[i].shown = layout.entries[i].item.map(shown.contains) ?? true }
        return layout
    }()
    #endif

    static let defaultsKey = "toolbar.main.layout"
    static let legacyDefaultsKey = "NSToolbar Configuration girocrab.main"

    private enum CodingKeys: String, CodingKey {
        case entries, toolbarShown, showsScope, showsDirection, leading, trailing
    }

    private init(entries: [Entry]) {
        self.entries = entries
    }

    private init(showsScope: Bool, showsDirection: Bool, leading: [Item], trailing: [Item]) {
        entries = [
            Entry(.navigation), Entry(.header), Entry(.flexible, id: "beforeFilters"),
            Entry(.scope, shown: showsScope), Entry(.viewTabs, shown: showsScope), Entry(.direction, shown: showsDirection),
            Entry(.flexible, id: "afterFilters"),
        ] + (leading + trailing).map { Entry($0) } + [Entry(.search)]
        appendMissingItems()
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        if let stored = try c.decodeIfPresent([Entry].self, forKey: .entries) {
            var ids = Set<String>()
            var items = Set<Item>()
            self.init(entries: stored.filter { entry in
                guard ids.insert(entry.id).inserted else { return false }
                if let item = entry.item { return items.insert(item).inserted }
                return entry.space != nil
            })
            // one entry until it was split: the new half takes its place and its tick
            if !items.contains(.viewTabs), let scope = entries.firstIndex(where: { $0.item == .scope }) {
                entries.insert(Entry(.viewTabs, shown: entries[scope].shown), at: scope + 1)
            }
            appendMissingItems()
        } else {
            var seen = Set<Item>()
            func items(_ key: CodingKeys) throws -> [Item] {
                try c.decode([String].self, forKey: key).compactMap(Item.init)
                    .filter { Self.isLegacyAction($0) && seen.insert($0).inserted }
            }
            let leading = try items(.leading)
            let trailing = try items(.trailing)
            self.init(showsScope: try c.decode(Bool.self, forKey: .showsScope),
                      showsDirection: try c.decodeIfPresent(Bool.self, forKey: .showsDirection) ?? true,
                      leading: leading, trailing: trailing)
            // The old groups sat to the left and right of a single space after the filters.
            restoreGroupBreak(before: trailing.map(\.rawValue))
        }
        toolbarShown = try c.decodeIfPresent(Bool.self, forKey: .toolbarShown) ?? true
    }

    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(entries, forKey: .entries)
        try c.encode(toolbarShown, forKey: .toolbarShown)
    }

    private static func isLegacyAction(_ item: Item) -> Bool {
        ![.navigation, .header, .scope, .viewTabs, .direction, .search].contains(item)
    }

    private mutating func appendMissingItems() {
        let existing = Set(entries.compactMap(\.item))
        entries += Item.allCases.filter { !existing.contains($0) }.map { Entry($0, shown: false) }
    }

    /// Retain the old group break in customized layouts. The old default adopts the new centered default.
    private mutating func restoreGroupBreak(before trailing: [String]) {
        guard entries != Self.standard.entries || !trailing.isEmpty else { return }
        guard let space = entries.firstIndex(where: { $0.id == "afterFilters" }) else { return }
        let groupSpace = entries.remove(at: space)
        entries.removeAll { $0.id == "beforeFilters" }
        let trailingIDs = Set(trailing)
        let index = entries.firstIndex { $0.item == .search || trailingIDs.contains($0.id) } ?? entries.endIndex
        entries.insert(groupSpace, at: index)
    }

    static func converting(legacyItems: [String]) -> ToolbarLayout {
        var seen = Set<Item>()
        let groups = legacyItems.split(separator: "NSToolbarFlexibleSpaceItem", maxSplits: 1, omittingEmptySubsequences: false)
        func actions(_ group: ArraySlice<String>) -> [Item] {
            group.compactMap(Item.init).filter { isLegacyAction($0) && seen.insert($0).inserted }
        }
        let leading = groups.first.map(actions) ?? []
        let trailing = groups.dropFirst().first.map(actions) ?? []
        var layout = ToolbarLayout(showsScope: legacyItems.contains("scope"), showsDirection: true,
                                   leading: leading, trailing: trailing)
        layout.restoreGroupBreak(before: trailing.map(\.rawValue))
        return layout
    }

    func isShown(_ item: Item) -> Bool { entries.contains { $0.item == item && $0.shown } }

    /// One-time takeover: when GiroCrab has no layout of its own yet, converts AppKit's saved layout of the former
    /// customizable toolbar (`TB Item Identifiers`, and `TB Is Shown` = 0 for a hidden toolbar) and deletes it
    /// (that saved layout is what crashes SwiftUI at launch, #2010).
    static func migrateLegacy(in defaults: UserDefaults) {
        guard defaults.object(forKey: defaultsKey) == nil, let legacy = defaults.dictionary(forKey: legacyDefaultsKey) else { return }
        let items = legacy["TB Item Identifiers"] as? [String]
        let shown = (legacy["TB Is Shown"] as? NSNumber)?.boolValue ?? true
        if items != nil || !shown {
            var layout = items.map(converting(legacyItems:)) ?? .standard
            layout.toolbarShown = shown
            layout.save(to: defaults)
        }
        defaults.removeObject(forKey: legacyDefaultsKey)
    }

    static func load(from defaults: UserDefaults) -> ToolbarLayout {
        defaults.data(forKey: defaultsKey).flatMap { try? JSONDecoder().decode(ToolbarLayout.self, from: $0) } ?? .standard
    }

    func save(to defaults: UserDefaults) {
        if let data = try? JSONEncoder().encode(self) { defaults.set(data, forKey: Self.defaultsKey) }
    }
}

/// Extra width for the flexible spaces. With one space on each side of the filter block, keep
/// the midpoint centered as long as both sides fit. Near the minimum width, clamp to the available space.
enum ToolbarSpacing {
    static func widths(extra: CGFloat, flexible: [Int], widths: [CGFloat], centeredFilters: Bool) -> [CGFloat] {
        guard !flexible.isEmpty else { return [] }
        if centeredFilters, flexible.count == 2, let first = flexible.first, let last = flexible.last {
            let leading = widths.prefix(first).reduce(0, +)
            let trailing = widths.suffix(from: last + 1).reduce(0, +)
            let left = min(extra, max(0, (extra + trailing - leading) / 2))
            return [left, extra - left]
        }
        return Array(repeating: extra / CGFloat(flexible.count), count: flexible.count)
    }
}

/// The app's toolbar layout. `MainToolbar` reads `layout` from here rather than through `@AppStorage`: an observable
/// property re-renders the toolbar only when the layout itself changes, never on a selection (see `MainToolbar`).
/// Created on the first toolbar build, so the takeover of the old layout runs before the toolbar exists.
@MainActor @Observable
final class ToolbarLayoutStore {
    static let shared = ToolbarLayoutStore(defaults: AppDefaults.store)

    @ObservationIgnored private let defaults: UserDefaults
    var layout: ToolbarLayout {
        didSet { layout.save(to: defaults) }
    }

    init(defaults: UserDefaults) {
        self.defaults = defaults
        ToolbarLayout.migrateLegacy(in: defaults)
        layout = ToolbarLayout.load(from: defaults)
    }

    /// The stored layout is another one now (another view, or a reset).
    func reload() {
        let stored = ToolbarLayout.load(from: defaults)
        if stored != layout { layout = stored }
    }
}
