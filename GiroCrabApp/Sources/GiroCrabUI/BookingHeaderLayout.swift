import Observation
import SwiftUI

/// The order of the controls in the booking-list header. Hidden controls retain their position.
struct BookingHeaderLayout: Equatable, Codable {
    enum Item: String, CaseIterable {
        case categorySums, period
        #if os(macOS)
        /// „Eingänge / Ausgänge“: off until chosen; while it shows, the toolbar leaves its own out.
        case direction
        #endif
        case filters, tags, accounts, amount, uncategorized, unchecked
        #if os(iOS)
        case search, reset
        #endif
        #if os(macOS)
        case refreshAccount
        #endif
        case documents, analytics
    }

    enum Row: Hashable {
        case item(Item)
        case separator(String)

        private static let separatorPrefix = "separator:"

        init?(_ id: String) {
            if let item = Item(rawValue: id) { self = .item(item) }
            else if id.hasPrefix(Self.separatorPrefix) { self = .separator(String(id.dropFirst(Self.separatorPrefix.count))) }
            else { return nil }
        }

        var id: String {
            switch self {
            case .item(let item): item.rawValue
            case .separator(let id): Self.separatorPrefix + id
            }
        }
    }

    private var order = [Item.categorySums.rawValue, Row.separator("standard").id]
        + Item.allCases.dropFirst().map(\.rawValue)
    private var hidden: Set<String> = Set(offByDefault.map(\.rawValue))

    #if os(macOS)
    private static let offByDefault: [Item] = [.direction]
    #else
    private static let offByDefault: [Item] = []
    #endif

    // Older layouts drew the first separator as part of the category control.
    // Once migrated, an explicitly empty set of separators must stay empty.
    private var hasSeparateDividers = true

    init() {}

    #if os(macOS)
    /// „Einfach“: period, direction and filters.
    static let simple: BookingHeaderLayout = {
        var layout = BookingHeaderLayout()
        for item in Item.allCases { layout.setShown([.period, .direction, .filters].contains(item), for: item) }
        layout.removeSeparator(.separator("standard"))
        return layout
    }()
    #endif

    init(from decoder: Decoder) throws {
        let saved = try decoder.container(keyedBy: CodingKeys.self)
        order = try saved.decode([String].self, forKey: .order)
        hidden = try saved.decode(Set<String>.self, forKey: .hidden)
        let category = Item.categorySums
        if !saved.contains(.hasSeparateDividers), isShown(category), let index = order.firstIndex(of: category.rawValue) {
            order.insert(Row.separator("standard").id, at: index + 1)
        }
        #if os(macOS)
        // a layout saved before the control existed: off, at its standard place
        if !order.contains(Item.direction.rawValue) {
            order.insert(Item.direction.rawValue, at: order.firstIndex(of: Item.period.rawValue).map { $0 + 1 } ?? order.endIndex)
            hidden.insert(Item.direction.rawValue)
        }
        #endif
    }

    var rows: [Row] {
        var seen = Set<Row>()
        return (order.compactMap(Row.init) + Item.allCases.map(Row.item)).filter { seen.insert($0).inserted }
    }

    var visibleRows: [Row] { visibleRows(inEffect: []) }

    /// `inEffect`: hidden controls that show anyway, at their place (`AppModel.headerItemsInEffect`).
    func visibleRows(inEffect: Set<Item>) -> [Row] {
        rows.filter { row in
            if case .item(let item) = row, inEffect.contains(item) { return true }
            return !hidden.contains(row.id)
        }
    }

    func isShown(_ item: Item) -> Bool { !hidden.contains(item.rawValue) }

    mutating func setShown(_ shown: Bool, for item: Item) {
        if shown { hidden.remove(item.rawValue) }
        else { hidden.insert(item.rawValue) }
    }

    mutating func addSeparator() {
        order = [Row.separator(UUID().uuidString).id] + rows.map(\.id)
    }

    mutating func removeSeparator(_ row: Row) {
        guard case .separator = row else { return }
        order = rows.filter { $0 != row }.map(\.id)
    }

    func canMove(_ row: Row, by step: Int) -> Bool {
        guard let index = rows.firstIndex(of: row) else { return false }
        return rows.indices.contains(index + step)
    }

    mutating func move(_ row: Row, by step: Int) {
        var rows = self.rows
        guard let index = rows.firstIndex(of: row), rows.indices.contains(index + step) else { return }
        rows.swapAt(index, index + step)
        order = rows.map(\.id)
    }

    #if os(iOS)
    /// What „Ansicht anpassen“ › „Kopfleiste“ lists. The search chip and the reset button come and go by themselves.
    var customizableItems: [Item] {
        rows.compactMap { if case .item(let item) = $0, item != .search, item != .reset { item } else { nil } }
    }

    /// Offsets into `customizableItems`; everything else keeps its place.
    mutating func moveItems(fromOffsets source: IndexSet, toOffset destination: Int) {
        let before = customizableItems
        var items = before
        items.move(fromOffsets: source, toOffset: destination)
        var next = items.makeIterator()
        order = rows.map { row in
            guard case .item(let item) = row, before.contains(item), let moved = next.next() else { return row.id }
            return moved.rawValue
        }
    }
    #endif
}

#if os(macOS)
enum CardAvailabilityPlacement: String, CaseIterable {
    case trailing, belowBalance

    var title: String {
        switch self {
        case .belowBalance: String(localized: "Unter dem Kopfband")
        case .trailing: String(localized: "Im Kopfband")
        }
    }
}
#endif

@MainActor @Observable
final class BookingHeaderLayoutStore {
    static let shared = BookingHeaderLayoutStore(defaults: AppDefaults.store)
    static let defaultsKey = "booking.header.layout"

    @ObservationIgnored private let defaults: UserDefaults
    var layout: BookingHeaderLayout {
        didSet {
            if let data = try? JSONEncoder().encode(layout) { defaults.set(data, forKey: Self.defaultsKey) }
        }
    }

    init(defaults: UserDefaults) {
        self.defaults = defaults
        layout = Self.load(from: defaults)
    }

    /// The stored layout is another one now (another view, or a reset).
    func reload() {
        let stored = Self.load(from: defaults)
        if stored != layout { layout = stored }
    }

    private static func load(from defaults: UserDefaults) -> BookingHeaderLayout {
        defaults.data(forKey: defaultsKey)
            .flatMap { try? JSONDecoder().decode(BookingHeaderLayout.self, from: $0) } ?? BookingHeaderLayout()
    }
}
