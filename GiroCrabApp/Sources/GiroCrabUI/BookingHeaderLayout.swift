import Foundation
import Observation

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
}

#if os(macOS)
enum CardAvailabilityPlacement: String, CaseIterable {
    case trailing, belowBalance

    var title: String {
        switch self {
        case .belowBalance: String(localized: "Unter dem Kontostand")
        case .trailing: String(localized: "Rechts beim Kontostand")
        }
    }
}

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

    func restoreDefaults() {
        layout = BookingHeaderLayout()
        defaults.set(false, forKey: ViewLayout.lastFetchKey)
        defaults.set(true, forKey: ViewLayout.headerBankNameKey)
        defaults.set(true, forKey: ViewLayout.headerAccountIdentifierKey)
        defaults.set(true, forKey: ViewLayout.headerAccountHolderKey)
        defaults.set(true, forKey: ViewLayout.headerAccountNoteKey)
        defaults.set(true, forKey: ViewLayout.headerCardAvailabilityKey)
        defaults.set(CardAvailabilityPlacement.trailing.rawValue, forKey: ViewLayout.headerCardAvailabilityPlacementKey)
    }

    init(defaults: UserDefaults) {
        self.defaults = defaults
        layout = defaults.data(forKey: Self.defaultsKey)
            .flatMap { try? JSONDecoder().decode(BookingHeaderLayout.self, from: $0) } ?? BookingHeaderLayout()
    }
}
#endif
