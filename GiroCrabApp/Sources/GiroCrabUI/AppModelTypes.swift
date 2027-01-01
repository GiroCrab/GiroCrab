import Foundation
import SwiftUI
import UniformTypeIdentifiers
import GiroCrabCore

/// What the inspector shows of the bookings at one merchant, each sum with its currency.
struct MerchantFigures {
    /// Over all accounts, in euros; nil when there is only the account's own history in another currency.
    let all: MerchantStats?
    /// Of the booking's account; nil when it says the same as `all` or, in another currency, has no bookings.
    let account: MerchantStats?
    let accountCurrency: String

    /// The one figure for a single line: the account's own when it is in another currency.
    var short: (stats: MerchantStats, currency: String)? {
        if let account, accountCurrency != "EUR" { return (account, accountCurrency) }
        return all.map { ($0, "EUR") }
    }
}

enum SidebarItem: Hashable {
    case allAccounts
    case group(Int64)
    /// Accounts of one bank ("Nach Bank"); empty = "Ohne Bank".
    case bank(String)
    /// User-defined group ("Nach Gruppe"); empty uuid = "Ohne Gruppe".
    case userGroup(String)
    case account(Int64)
    /// Two or more accounts picked together with ⌘/⇧ click (macOS, #3884); ids sorted.
    case accounts([Int64])
    case category(Int64)
    /// Two or more categories picked together with ⌘/⇧ click (macOS); ids sorted.
    case categories([Int64])
    case uncategorized
    /// Bookings that carry the tag.
    case tag(Int64)
    /// "Belege & Postbox"
    case documents
    /// „Neue Umsätze“ (GitHub #352): unreviewed bookings of all accounts.
    case newBookings
    /// „Geplant“ (GitHub #240): future payments with an order at the bank.
    case planned
    /// „Lastschriften“ (GitHub #143): mandates and collections.
    case directDebits
    /// „Abos“ (GitHub #1787): marked recurring expenses with a monthly total.
    case subscriptions
    /// "Vermögen": cash and assets (depots) minus liabilities
    case wealth

    /// The sidebar rows this selection highlights.
    var rows: [SidebarItem] {
        switch self {
        case .accounts(let ids): ids.map(SidebarItem.account)
        case .categories(let ids): ids.map(SidebarItem.category)
        default: [self]
        }
    }

    /// The categories this selection names; empty for every other row.
    var categoryIDs: [Int64] {
        switch self {
        case .category(let id): [id]
        case .categories(let ids): ids
        default: []
        }
    }

    /// The selection after a click in a list that allows several rows: accounts combine with accounts and categories
    /// with categories, any other row replaces them. `nil` = nothing to change.
    /// `hidden`: selected rows folded away, which the list drops by itself; `extends`: ⌘ or ⇧ is down.
    static func combining(_ rows: Set<SidebarItem>, previous: SidebarItem?,
                          hidden: Set<SidebarItem> = [], extends: Bool = false) -> SidebarItem? {
        if !hidden.isEmpty {
            if rows == Set(previous?.rows ?? []).subtracting(hidden) { return nil }
            if extends { return combining(rows.union(hidden), previous: previous) }
        }
        if rows.count <= 1 { return rows.first }
        let added = rows.subtracting(previous?.rows ?? [])
        let accounts = rows.compactMap { if case .account(let id) = $0 { id } else { nil } }.sorted()
        let categories = rows.flatMap(\.categoryIDs).sorted()
        // the clicked row decides what combines, in a ⇧ range that crosses a header the row it started at
        switch added.count == 1 ? added.first : previous?.rows.first {
        case .category?: break
        case .account?: if let one = Self.accounts(picked: accounts) { return one }
        case let other? where added.count == 1: return other
        default: if let some = Self.accounts(picked: accounts) { return some }
        }
        return categories.count > 1 ? .categories(categories) : categories.first.map(SidebarItem.category) ?? Self.accounts(picked: accounts) ?? added.first
    }

    private static func accounts(picked ids: [Int64]) -> SidebarItem? {
        ids.count > 1 ? .accounts(ids) : ids.first.map(SidebarItem.account)
    }

    /// Whether this selection is an overall money context (#337): its KPI sums
    /// follow the effective total set (account switch, group, archiving). The
    /// booking list never narrows — a total context is not a proof context. A
    /// single account, a category and every proof view keep their sums.
    var usesTotalsContext: Bool {
        switch self {
        case .allAccounts, .group, .bank, .userGroup: true
        case .account, .accounts, .category, .categories, .uncategorized, .tag, .documents, .newBookings, .planned, .directDebits, .subscriptions, .wealth:
            false
        }
    }
}

/// Counts the requests to scroll the booking stream to its top (`AppModel.requestStreamTop`).
struct StreamTopRequest: Equatable {
    var all = 0
    /// Those for another sidebar selection. Without one, only the period is new: on iPhone and iPad, where the
    /// header scrolls along, the filter row stays on screen.
    var selections = 0
}

/// What the main window's booking column shows for a sidebar selection
/// (`AppModel.mainColumn`). Accounts, groups and categories all show bookings
/// (or a depot / Sachwerte view, decided by `AccountColumn`).
enum MainColumn: Equatable {
    case bookings, documents, planned, directDebits, subscriptions, wealth

    /// The right column: Belege & Postbox has its own preview, Vermögen no booking list.
    var hasInspector: Bool { self != .documents && self != .wealth }

    init(_ item: SidebarItem?) {
        switch item {
        case .documents?: self = .documents
        case .planned?: self = .planned
        case .directDebits?: self = .directDebits
        case .subscriptions?: self = .subscriptions
        case .wealth?: self = .wealth
        default: self = .bookings
        }
    }
}

/// Whether one sidebar row is the selected one (`AppModel.sidebarRowSelection(for:)`). A row
/// that compared `sidebarSelection` itself re-ran on every click, and every sidebar row has a
/// hosting view of its own; with one flag per row only the old and the new selection re-run.
@MainActor
@Observable
final class SidebarRowSelection {
    var isSelected: Bool

    init(isSelected: Bool) {
        self.isSelected = isSelected
    }
}

/// Document origin is independent of its booking link. Bank connectors and
/// statement imports store a source key; user uploads leave it empty.
enum DocumentsScope: String, CaseIterable, Identifiable {
    case all, receipts, postbox
    var id: Self { self }
    var title: String {
        switch self {
        case .all: return String(localized: "Alle Dokumente")
        case .receipts: return String(localized: "Belege")
        case .postbox: return String(localized: "Postbox")
        }
    }

    var heading: String {
        self == .all ? String(localized: "Belege & Postbox") : title
    }

    var description: String {
        switch self {
        case .all:
            return String(localized: "Eigene Belege und Bankdokumente – verschlüsselt im Tresor. Die Auswahl eines Kontos grenzt die Sammlung ein.")
        case .receipts:
            return String(localized: "Selbst hinzugefügte Rechnungen, Kassenbons und Fotos. PDF oder Foto hierher ziehen: GiroCrab sucht den passenden Umsatz.")
        case .postbox:
            return String(localized: "Von der Bank bereitgestellte Kontoauszüge, Wertpapierabrechnungen und Mitteilungen. Sie gehören zum Konto und können einem Umsatz zugeordnet sein.")
        }
    }

    func includes(_ document: DocumentInfo) -> Bool {
        switch self {
        case .all: return true
        case .receipts: return !document.isBankDocument
        case .postbox: return document.isBankDocument
        }
    }
}

extension DocumentInfo {
    var isBankDocument: Bool {
        // Old demo vaults used synthetic source keys for their uploaded receipts.
        !sourceUrl.isEmpty && !sourceUrl.hasPrefix("demo-doc-")
    }
    var originTitle: String {
        isBankDocument ? String(localized: "Postbox") : String(localized: "Beleg")
    }
}

/// Period of the booking list and its sums. The menu follows MoneyMoney
/// (GitHub #382): rolling windows, then the latest months, quarters and years
/// by name, counted back from today.
enum Period: Hashable, Identifiable {
    case all
    /// Today and the `n − 1` days before.
    case days(Int)
    /// Rolling year: from the same day a year ago (exclusive) to today.
    case months12
    /// Pay cycle: from the latest detected salary inflow (GitHub #37).
    case sinceSalary
    case month(Int, Int)
    case quarter(Int, Int)
    case year(Int)
    /// User-defined start and end date (GitHub #53); the dates live in `AppModel`.
    case custom
    var id: Self { self }

    private static var calendar: Calendar { Calendar(identifier: .gregorian) }

    /// All periods that end today and move along with it (menu and `ChartPeriodChips`).
    static let rolling: [Period] = [.days(30), .days(90), .months12, .days(3 * 365)]

    /// The menu sections; `.custom` is chosen through the date dialog.
    static func menu(now: Date = Date()) -> [[Period]] {
        let c = calendar.dateComponents([.year, .month], from: now)
        let (y, m) = (c.year ?? 2000, c.month ?? 1)
        let months = (0..<3).map { back -> Period in
            let i = y * 12 + (m - 1) - back
            return .month(i / 12, i % 12 + 1)
        }
        let quarters = (0..<3).map { back -> Period in
            let i = y * 4 + (m - 1) / 3 - back
            return .quarter(i / 4, i % 4 + 1)
        }
        return [
            [.all],
            [.days(30), .days(90), .months12, .sinceSalary],
            months,
            quarters,
            (0..<3).map { .year(y - $0) },
        ]
    }

    /// The month, quarter or year `n` later (negative: earlier). nil: the period has no neighbour, or it has not begun yet.
    func stepped(by n: Int, now: Date = Date()) -> Period? {
        let next: Period
        switch self {
        case .month(let y, let m):
            let i = y * 12 + m - 1 + n
            next = .month(i / 12, i % 12 + 1)
        case .quarter(let y, let q):
            let i = y * 4 + q - 1 + n
            next = .quarter(i / 4, i % 4 + 1)
        case .year(let y): next = .year(y + n)
        case .all, .days, .months12, .sinceSalary, .custom: return nil
        }
        guard let start = next.range(now: now).0, start <= DateText.iso(now) else { return nil }
        return next
    }

    /// The month before the current one (default of the date dialog, demo print).
    static func previousMonth(now: Date = Date()) -> Period { menu(now: now)[2][1] }
    /// The year before the current one.
    static func previousYear(now: Date = Date()) -> Period { menu(now: now)[4][1] }

    var title: String {
        switch self {
        case .all: return String(localized: "Gesamter Zeitraum")
        // the chart chips' "3J" (`ChartPeriodChips`): whole years by name
        case .days(let n) where n >= 730 && n % 365 == 0: return String(localized: "\(n / 365) Jahre")
        case .days(let n): return String(localized: "\(n) Tage")
        case .months12: return String(localized: "12 Monate")
        case .sinceSalary: return String(localized: "Seit letztem Gehalt")
        case .month(let y, let m):
            let date = Self.calendar.date(from: DateComponents(year: y, month: m, day: 1)) ?? Date()
            return date.formatted(.dateTime.month(.wide).year())
        case .quarter(let y, let q): return String(localized: "\(q). Quartal \(String(y))")
        case .year(let y): return String(localized: "Jahr \(String(y))")
        case .custom: return String(localized: "Benutzerdefiniert")
        }
    }

    var range: (String?, String?) { range(now: Date()) }

    /// ISO start/end (inclusive, `nil` = open) relative to `now`.
    func range(now: Date) -> (String?, String?) {
        let cal = Self.calendar
        let today = cal.startOfDay(for: now)
        // first day of a month and the day before the first of `months` later
        let span = { (y: Int, m: Int, months: Int) -> (String?, String?) in
            let start = cal.date(from: DateComponents(year: y, month: m, day: 1))!
            let end = cal.date(byAdding: DateComponents(month: months, day: -1), to: start)!
            return (DateText.iso(start), DateText.iso(end))
        }
        switch self {
        // `.custom` dates live in `PeriodSetting.range`.
        case .all, .custom: return (nil, nil)
        case .days(let n): return (DateText.iso(cal.date(byAdding: .day, value: -(n - 1), to: today)!), nil)
        case .months12:
            let start = cal.date(byAdding: DateComponents(year: -1, day: 1), to: today)!
            return (DateText.iso(start), nil)
        // The salary start date lives in `PeriodSetting.range`; calendar month as fallback.
        case .sinceSalary:
            return (DateText.iso(cal.date(from: cal.dateComponents([.year, .month], from: now))!), nil)
        case .month(let y, let m): return span(y, m, 1)
        case .quarter(let y, let q): return span(y, (q - 1) * 3 + 1, 3)
        case .year(let y): return span(y, 1, 12)
        }
    }
}

/// The held bookings a list load reads along with its page (#2710): their ids and the
/// `heldReadGeneration` when the load started; `found` nil = not read.
struct HeldRead: Sendable {
    let ids: [Int64]
    let generation: Int
    var found: [Booking]?
}

/// One query of the sidebar sums: a period range and the filters.
struct CategorySumQuery: Equatable {
    var from: String?
    var to: String?
    var filter: CategorySumFilter
}

/// What the sidebar category sums were loaded for (#1413, #1469): the query of every row not named in
/// `perCategory`, and the individual queries of categories that count by their own filters.
struct CategorySumsRequest: Equatable {
    var base: CategorySumQuery
    var perCategory: [Int64: CategorySumQuery] = [:]
    /// „Ohne Kategorie“ with its own filters; nil = `base`.
    var uncategorized: CategorySumQuery?
}

/// The loaded sums of a request: `rows` each by its own query, `base` every category by the shown view's query.
struct CategorySums {
    var rows: [GiroCrabCore.Category] = []
    var base: [GiroCrabCore.Category] = []
    /// The accounts `base` counts.
    var baseAccounts: [Int64] = []
}

/// The list filters of one context (#1469): the account views („Alle Konten“, groups, banks, accounts) and the
/// category views each have their own set; they never take over values from each other.
struct ListFilterSet: Equatable {
    var status: StatusFilter = .all
    var direction: BookingDirection = .all
    var amount = AmountFilter()
    var tags = BookingTagFilter()
    var accounts: Set<Int64> = []
    /// The period belongs to the set, too: the account views and the category views never share it.
    var period: Period = .all
    var customFrom: String?
    var customTo: String?
}

/// `ListFilterSet` as saved per category (#1469).
struct StoredFilterSet: Codable {
    var status: String
    var direction: String
    var minCents: Int64?
    var maxCents: Int64?
    var tagIDs: [Int64]
    var untagged: Bool
    var accounts: [Int64]
    var period: String
    var customFrom: String?
    var customTo: String?

    init(_ set: ListFilterSet) {
        status = set.status.rawValue
        direction = set.direction == .income ? "income" : set.direction == .expense ? "expense" : "all"
        minCents = set.amount.minCents
        maxCents = set.amount.maxCents
        tagIDs = set.tags.tagIDs.sorted()
        untagged = set.tags.untagged
        accounts = set.accounts.sorted()
        period = set.period.lastChoiceKey()
        customFrom = set.customFrom
        customTo = set.customTo
    }

    var set: ListFilterSet {
        var s = ListFilterSet()
        s.status = StatusFilter(rawValue: status) ?? .all
        s.direction = direction == "income" ? .income : direction == "expense" ? .expense : .all
        s.amount = AmountFilter(minCents: minCents, maxCents: maxCents)
        s.tags = BookingTagFilter(tagIDs: Set(tagIDs), untagged: untagged)
        s.accounts = Set(accounts)
        s.period = Period(lastChoiceKey: period) ?? .all
        s.customFrom = customFrom
        s.customTo = customTo
        return s
    }
}

/// The list filters the sidebar's category sums and the „Ohne Kategorie“ badge count besides the period
/// (#621, #1469): which of them apply is decided by `AppModel.categorySumFilter`.
struct CategorySumFilter: Equatable {
    /// Chosen accounts; empty = all of them.
    var accounts: [Int64] = []
    var checked: Bool?
    var direction: BookingDirection = .all
    var amount = AmountFilter()
    /// Tags the booking must carry (all of them), sorted; ignored with `untaggedOnly`.
    var tagIDs: [Int64] = []
    var untaggedOnly = false
    /// The period the sums count; nil = the period shown now (the pin holds the category's own, #1469).
    var period: PeriodSetting?

    /// No filter at all, not even a period: what the sums count when neither switch nor pin applies filters (#1469).
    static let unfiltered: CategorySumFilter = {
        var sums = CategorySumFilter()
        sums.period = PeriodSetting(.all)
        return sums
    }()

    /// The list filters of the header row as a sum filter (status, type, amount, tags, accounts).
    init(accounts: [Int64] = [], status: StatusFilter = .all, direction: BookingDirection = .all,
         amount: AmountFilter = AmountFilter(), tags: BookingTagFilter = BookingTagFilter(), period: PeriodSetting? = nil) {
        self.period = period
        self.accounts = accounts
        checked = status == .all ? nil : status == .checked
        self.direction = direction
        self.amount = amount
        tagIDs = tags.untagged ? [] : tags.tagIDs.sorted()
        untaggedOnly = tags.untagged
    }
}

/// A period with the dates of `.custom` (#1413): what `AppModel.shownPeriod` holds.
struct PeriodSetting: Equatable {
    let period: Period
    /// Start/end of `.custom` (ISO, inclusive); `nil` for every other period.
    let customFrom: String?
    let customTo: String?

    init(_ period: Period, customFrom: String? = nil, customTo: String? = nil) {
        self.period = period
        self.customFrom = period == .custom ? customFrom : nil
        self.customTo = period == .custom ? customTo : nil
    }

    /// ISO start/end (inclusive, `nil` = open); `.sinceSalary` starts at the cycle's salary.
    func range(salaryCycle: SalaryCycle?) -> (String?, String?) {
        if period == .sinceSalary, let c = salaryCycle { return (c.lastDate, nil) }
        if period == .custom { return (customFrom, customTo) }
        return period.range
    }

    /// The period of the same length `n` later (negative: earlier). „30 Tage“ and its like move by their days, and so do the
    /// ranges ‹ leads to from there, until › is back at today. Other ranges move by their days, too, but whole calendar months
    /// stay whole. Exception: a custom range of whole months counts as one of the former if it is as long as one and ends a
    /// multiple of its length before today (1–30 November seen on 30 December); where it came from is not stored.
    /// nil: no beginning and end, or a later one has not begun yet. The pay cycle has none, because only the latest salary
    /// is known.
    func stepped(by n: Int, now: Date = Date()) -> PeriodSetting? {
        if let next = period.stepped(by: n, now: now) { return PeriodSetting(next) }
        let calendar = Calendar(identifier: .gregorian), today = DateText.iso(now)
        let range: (String?, String?)
        switch period {
        case .days, .months12: range = period.range(now: now)
        case .custom: range = (customFrom, customTo)
        case .all, .sinceSalary, .month, .quarter, .year: return nil
        }
        guard let from = range.0.flatMap(DateText.date), let to = DateText.date(range.1 ?? today),
              let after = calendar.date(byAdding: .day, value: 1, to: to) else { return nil }
        let days = { (a: Date, b: Date) in calendar.dateComponents([.day], from: a, to: b).day ?? 0 }
        let rolling = Period.rolling.compactMap { preset in
            preset.range(now: now).0.flatMap(DateText.date).map { (preset, first: DateText.iso($0), length: days($0, calendar.startOfDay(for: now)) + 1) }
        }
        // whole lengths before today: ‹ came from there, even if the range happens to be a calendar month
        let back = days(to, calendar.startOfDay(for: now)), own = days(from, after)
        let isRolling = rolling.contains { $0.length == own && back >= 0 && back % own == 0 }
        let isWhole = !isRolling && calendar.component(.day, from: from) == 1 && calendar.component(.day, from: after) == 1
        let unit: Calendar.Component = isWhole ? .month : .day
        let length = isWhole ? calendar.dateComponents([.month], from: from, to: after).month ?? 0 : own
        guard length > 0, let start = calendar.date(byAdding: unit, value: n * length, to: from),
              let end = calendar.date(byAdding: unit, value: n * length, to: after).flatMap({ calendar.date(byAdding: .day, value: -1, to: $0) }),
              n < 0 || DateText.iso(start) <= today else { return nil }
        let (first, last) = (DateText.iso(start), DateText.iso(end))
        let preset = last == today ? rolling.first { $0.first == first } : nil
        return preset.map { PeriodSetting($0.0) } ?? PeriodSetting(.custom, customFrom: first, customTo: last)
    }

    /// The preset name or "15.03.2025 – 30.06.2025".
    var title: String {
        guard let customFrom, let customTo else { return period.title }
        return "\(DateText.medium(customFrom)) – \(DateText.medium(customTo))"
    }
}

extension Period {
    /// Relative, launch-independent form for per-category defaults (#425):
    /// "this year" stays "this year" next January. A period older than the menu's entries was reached
    /// with ‹ and keeps its date ("month:2024-3"). `nil` for `.custom`.
    func storageKey(now: Date = Date()) -> String? {
        let menu = Period.menu(now: now)
        switch self {
        case .all: return "all"
        case .days(let n): return "days:\(n)"
        case .months12: return "months12"
        case .sinceSalary: return "sinceSalary"
        case .custom: return nil
        case .month(let y, let m): return menu[2].firstIndex(of: self).map { "month:\($0)" } ?? "month:\(y)-\(m)"
        case .quarter(let y, let q): return menu[3].firstIndex(of: self).map { "quarter:\($0)" } ?? "quarter:\(y)-\(q)"
        case .year(let y): return menu[4].firstIndex(of: self).map { "year:\($0)" } ?? "year:\(y)"
        }
    }

    init?(storageKey: String, now: Date = Date()) {
        let menu = Period.menu(now: now)
        let parts = storageKey.split(separator: ":")
        let n = parts.count == 2 ? Int(parts[1]) : nil
        switch (parts.first.map(String.init), n) {
        case ("all", _): self = .all
        case ("months12", _): self = .months12
        case ("sinceSalary", _): self = .sinceSalary
        case ("days", let n?) where n > 0: self = .days(n)
        case ("month", let i?) where menu[2].indices.contains(i): self = menu[2][i]
        case ("quarter", let i?) where menu[3].indices.contains(i): self = menu[3][i]
        case ("year", let i?) where menu[4].indices.contains(i): self = menu[4][i]
        case let (unit?, _) where parts.count == 2:
            guard let dated = Period.dated(unit, String(parts[1]), now: now) else { return nil }
            self = dated
        default: return nil
        }
    }

    /// "2024-3" for a month or quarter, "2019" for a year. nil: damaged, or it has not begun yet.
    private static func dated(_ unit: String, _ date: String, now: Date) -> Period? {
        let numbers = date.split(separator: "-", omittingEmptySubsequences: false).map { Int($0) ?? 0 }
        guard let year = numbers.first, (1900...9999).contains(year) else { return nil }
        let period: Period
        switch (unit, numbers.count) {
        case ("month", 2) where (1...12).contains(numbers[1]): period = .month(year, numbers[1])
        case ("quarter", 2) where (1...4).contains(numbers[1]): period = .quarter(year, numbers[1])
        case ("year", 1): period = .year(year)
        default: return nil
        }
        guard let start = period.range(now: now).0, start <= DateText.iso(now) else { return nil }
        return period
    }

    /// `storageKey` plus `.custom`, whose dates are saved separately: the period restored at launch (#840).
    func lastChoiceKey(now: Date = Date()) -> String {
        self == .custom ? "custom" : storageKey(now: now) ?? "all"
    }

    init?(lastChoiceKey key: String, now: Date = Date()) {
        if key == "custom" { self = .custom } else { self.init(storageKey: key, now: now) }
    }
}

extension BookingDirection: @retroactive Identifiable {
    public var id: Self { self }

    static let ordered: [BookingDirection] = [.all, .income, .expense]

    var title: String {
        switch self {
        case .all: return String(localized: "Einnahmen und Ausgaben")
        case .income: return String(localized: "Nur Einnahmen")
        case .expense: return String(localized: "Nur Ausgaben")
        }
    }
    /// Label of the toolbar segments (#1866).
    var segmentTitle: String {
        switch self {
        case .all: return String(localized: "Alle Umsätze")
        case .income: return String(localized: "Eingänge")
        case .expense: return String(localized: "Ausgänge")
        }
    }
}

enum StatusFilter: String, CaseIterable, Identifiable {
    case all = "Alle"
    case new = "Neu"
    case checked = "Geprüft"
    var id: String { rawValue }

    var title: String {
        switch self {
        case .all: return String(localized: "Alle")
        case .new: return String(localized: "Neu")
        case .checked: return String(localized: "Geprüft")
        }
    }
}

extension BookingScope {
    var title: String {
        switch self {
        case .all: return String(localized: "Alle Buchungen")
        case .everyday: return String(localized: "Alltag & Konsum")
        case .investments: return String(localized: "Sparpläne & Investitionen")
        }
    }
    /// Short labels for narrow (compact) screens.
    var shortTitle: String {
        switch self {
        case .all: return String(localized: "Alle")
        case .everyday: return String(localized: "Alltag")
        case .investments: return String(localized: "Sparpläne")
        }
    }
    static let ordered: [BookingScope] = [.all, .everyday, .investments]
}

/// The merchant a merchant-centred booking list is narrowed to (#495).
struct MerchantFocus: Equatable {
    let key: String
    let name: String
}

/// What `leaveMerchantFocus()` restores.
struct MerchantFocusReturn {
    let selection: SidebarItem?
    let scope: BookingScope
    let status: StatusFilter
    let direction: BookingDirection
    let search: String
    var tags: BookingTagFilter
    /// Set when the list was switched to all periods for the merchant list (a subscription's bookings).
    var period: Period?
    var amount: AmountFilter?
}

/// Tag filter of the booking list (#228): bookings carrying every tag in `tagIDs`,
/// or (`untagged`) only bookings without any tag. Both at once never happens.
struct BookingTagFilter: Equatable {
    var tagIDs: Set<Int64> = []
    var untagged = false
    var isActive: Bool { untagged || !tagIDs.isEmpty }

    /// Leaves out tags that are gone; no list could show their bookings.
    func only(_ live: Set<Int64>) -> Self { Self(tagIDs: tagIDs.intersection(live), untagged: untagged) }
}

struct DayJump: Equatable {
    let day: String
    let token = UUID()
}

/// A running balance (#577) as the list shows it, passed into rows as a value so
/// a new page re-renders only the rows whose balance changed. Formatted once.
struct RunningBalance: Equatable {
    let cents: Int64
    let text: String

    init(cents: Int64, currency: String) {
        self.cents = cents
        text = Money.format(cents, currency: currency)
    }
}

/// Running balances of the loaded list pages (#577), by booking and by day.
struct ListBalances {
    /// One account's own currency, else EUR (the core sums only EUR accounts).
    var currency = "EUR"
    private(set) var bookings: [Booking.ID: RunningBalance] = [:]
    private(set) var days: [String: RunningBalance] = [:]

    mutating func merge(_ page: BookingPage) {
        for b in page.runningBalances { bookings[b.bookingId] = RunningBalance(cents: b.balanceCents, currency: currency) }
        for d in page.dayBalances { days[d.date] = RunningBalance(cents: d.balanceCents, currency: currency) }
    }
}

struct DayGroup: Identifiable {
    let date: String
    let bookings: [Booking]
    var id: String { date }
    /// A split booking under a category or a scope adds the parts that belong there (#1662).
    var sum: Int64 { bookings.reduce(0) { $0 + ($1.shownCents ?? $1.amountCents) } }
}

/// One lazily built element of the booking stream: a day header or a single
/// booking row. The list is flat, so its estimated height is based on rows of
/// nearly equal height instead of day cards of 1 to 30 bookings – the scroll
/// bar no longer jumps whenever a long or short day is built.
///
/// Its identity is its position, the nth header or the nth row, not the day or the booking:
/// a new list (another category, period or filter) then updates the elements on screen in
/// place instead of tearing them down and building new ones, which made up most of a
/// selection change's main-thread time. Scroll targets go through `StreamSlots`.
/// Consequence for every view inside a stream element: `@State` that belongs to one booking or
/// day must be reset when that changes (`onChange(of: booking.id)`), or it shows on the next one
/// (see `DayCardRow`, `BookingRow`, `MerchantSignet`, `StreamDayTracker`).
enum StreamItem: Identifiable {
    case header(DayGroup, ordinal: Int)
    case row(Booking, isLast: Bool, ordinal: Int)

    var id: StreamSlot {
        switch self {
        case .header(_, let n): .header(n)
        case .row(_, _, let n): .row(n)
        }
    }

    static func flatten(_ days: [DayGroup]) -> (items: [StreamItem], slots: StreamSlots) {
        var out: [StreamItem] = []
        var slots = StreamSlots()
        out.reserveCapacity(days.reduce(days.count) { $0 + $1.bookings.count })
        var row = 0
        for (h, day) in days.enumerated() {
            out.append(.header(day, ordinal: h))
            slots.day[day.date] = .header(h)
            for (i, b) in day.bookings.enumerated() {
                out.append(.row(b, isLast: i == day.bookings.count - 1, ordinal: row))
                slots.booking[b.id] = .row(row)
                row += 1
            }
        }
        return (out, slots)
    }
}

/// Identity of a booking stream element: the nth day header or the nth booking row.
enum StreamSlot: Hashable {
    case header(Int)
    case row(Int)
    // Separate identity for headers and rows even when account and booking IDs coincide.
    case newBookingsHeading(Int64)
    case newBooking(Booking.ID)
}

/// Where a day's header and each booking sit in the stream: `ScrollViewProxy` targets.
struct StreamSlots {
    var day: [String: StreamSlot] = [:]
    var booking: [Booking.ID: StreamSlot] = [:]
}

@MainActor
protocol SyncSessionDriving: AnyObject {
    func poll() async throws -> SyncStep
    func isFetching() -> Bool
    func submitCode(code: String) async throws -> SyncStep
    func skip() async throws -> SyncStep
    func cancel() async
    /// What the sync stored, also when the user cancelled while it was being stored (#4114).
    func stored() -> SyncSummary?
}

extension SyncSessionDriving {
    func stored() -> SyncSummary? { nil }
}

extension SyncSession: SyncSessionDriving {}

struct ActiveChallenge: Identifiable {
    let id = UUID()
    let connection: BankConnection
    var challenge: Challenge
    var waiting: Bool
    var busy: Bool = false
    var error: String?
    /// The TAN is for one order of the fetch (balance, bookings …), not the login:
    /// "TAN auslassen" leaves that order out and the rest is stored (#1730).
    var canSkipOrder = false
    /// A poll of this question is in flight (fetch only): core may move on to the next order,
    /// so "TAN auslassen" would hit that one and not the one on screen (#1826 review).
    var polling = false
    /// One clock for the same login approval, including all retries and StillWaiting replies.
    var pollDeadline: ContinuousClock.Instant?
    var retrying = false
    /// With no bank TTL, cap network retries from the first prompt, never healthy polling.
    var retryLimit = ContinuousClock.now + .seconds(600)
    var effectivePollDeadline: ContinuousClock.Instant? {
        pollDeadline ?? (retrying ? retryLimit : nil)
    }
    /// Device logins can request a longer interval via slow_down (Scalable).
    func nextPoll(at now: ContinuousClock.Instant) -> ContinuousClock.Instant {
        let wake = now + .seconds(Int(max(1, challenge.pollIntervalSeconds)))
        return min(wake, effectivePollDeadline ?? wake)
    }
    static var retryNotice: String { String(localized: "Verbindung gestört – neuer Versuch läuft …") }
    /// The TAN of a transfer order that was sent (not its login SCA, not a sync's challenge):
    /// only then does the sheet show the order comparison (#949).
    var orderApproval = false
    /// Asked by the running order, not by a fetch: an answer, a cancel or the end of the other one leaves it alone.
    var forOrder = false
    /// The fetch that asked, nil for an order: a code, a poll and a cancel go only there (#4388).
    var session: (any SyncSessionDriving)?
}

/// Missing FinTS product ID / API keys for a bank: shown as a setup form.
struct SetupRequest: Identifiable {
    let id = UUID()
    let connection: BankConnection
    let keys: [String]
}

/// How far a sync that reads a long history got (the rest comes with the next syncs).
struct HistoryProgress: Equatable {
    var remaining: Int
    var total: Int
    /// 0…1 of the timeline already read; 0 when the total is unknown.
    var fraction: Double { total > 0 ? min(1, max(0, Double(total - remaining) / Double(total))) : 0 }
    /// "noch ca. 600 von 2.900 Trades" – empty when the total is unknown.
    var text: String {
        total > 0 ? String(localized: "noch ca. \(remaining.formatted()) von \(total.formatted()) Trades") : ""
    }
}

/// CSV handed to `.fileExporter`.
struct CSVFileDocument: FileDocument {
    static var readableContentTypes: [UTType] { [.commaSeparatedText] }
    var data: Data
    init(data: Data) { self.data = data }
    init(configuration: ReadConfiguration) throws { data = configuration.file.regularFileContents ?? Data() }
    func fileWrapper(configuration: WriteConfiguration) -> FileWrapper { FileWrapper(regularFileWithContents: data) }
}

/// What the transfer sheets do: one transfer, an Umbuchung between own
/// accounts, or a batch.
enum TransferKind: Hashable { case single, own, batch }

struct TransferDraft {
    var accountID: Int64?
    /// Umbuchung: name and IBAN come from an own account.
    var ownTransfer = false
    /// The own account chosen as target of an Umbuchung; kept so a new attempt takes the same one (#1893).
    var ownTargetID: Int64?
    var name = ""
    var iban = ""
    var bic = ""
    var amountText = ""
    var purpose = ""
    var pin = ""
    /// SEPA Instant (Echtzeitüberweisung). Off by default. If the bank does
    /// not offer or rejects it, nothing is sent automatically: the sheet
    /// offers to send it as a regular transfer (new approval).
    var instant = false
    /// Terminüberweisung: when on, `executionDate` is sent (FinTS only).
    var scheduled = false
    var executionDate = Calendar.current.date(byAdding: .day, value: 1, to: Date()) ?? Date()
    /// Filled from a `girocrab://transfer` link (`PaymentLink`): the form warns that another
    /// app or a web page chose the recipient. A new draft starts without it.
    var fromLink = false

    /// The fields a payment fills (paste, invoice, clipboard check #663).
    static let paymentFields: [WritableKeyPath<TransferDraft, String>] = [\.name, \.iban, \.bic, \.amountText, \.purpose]

    func isBlank(_ field: KeyPath<TransferDraft, String>) -> Bool {
        self[keyPath: field].trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var executionMode: ExecutionMode {
        get { instant ? .instant : (scheduled ? .scheduled : .regular) }
        set {
            instant = newValue == .instant
            scheduled = newValue == .scheduled
        }
    }

    /// `YYYY-MM-DD` for the core, or nil when not scheduled.
    var executionDateISO: String? {
        guard scheduled && !instant else { return nil }
        let f = DateFormatter()
        f.calendar = Calendar(identifier: .gregorian)
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "yyyy-MM-dd"
        return f.string(from: executionDate)
    }
}

/// How a transfer is executed; exactly one applies.
enum ExecutionMode: Hashable {
    case regular, scheduled, instant
}

/// A transfer whose result is unclear: it may have been executed.
struct TransferUnknownNotice: Identifiable {
    let id = UUID()
    let reason: String
    let endToEndId: String
}

/// A transfer cancellation the bank has not confirmed: the order (bunq draft)
/// may still be approvable. The session stays alive so the status can be re-checked.
struct UnconfirmedTransferCancel: Identifiable {
    let id = UUID()
    /// To ask again, only for an order at bunq. Nil after a lock: it keeps the vault file open, and unlocking would fail.
    var session: TransferSession?
    /// Whose notice it is, for a reference that comes late; also where `session` is nil.
    /// Never that of a newer order: none starts while the notice is there (`startOrder` takes it first).
    var order: ObjectIdentifier?
    var outcome: CancelOutcome
    var busy = false
    /// EndToEnd ID of an unclear single or batch transfer, which the core stored as a booking „Status unklar“.
    var reference: String?
    /// The core stored that booking: also without a reference the user finds it in the list.
    var booked = false
    /// A direct debit collection: its texts do not speak of a transfer.
    var debit = false
    /// The collection had more files, which were not sent.
    var unsentFiles = false

    /// Locked, or another vault (demo): what belongs to the vault goes, the text stays.
    mutating func leaveVault() { session = nil; order = nil; reference = nil; booked = false }

    var message: String { text(reference: reference) }

    static var debitUnclear: String {
        String(localized: "Ob die Bank den Einzug angenommen hat, ist unklar. Bitte erst im Online-Banking prüfen und die Einzüge nicht erneut einreichen, bevor das geklärt ist.")
    }

    /// For the form of the next order, which any of the four kinds shows: no reference, no button to check again.
    var formMessage: String {
        var notice = self
        notice.session = nil
        return String(format: String(localized: "Dieser Auftrag wurde noch nicht gesendet. Lesen Sie zuerst, was mit dem vorigen, abgebrochenen Auftrag ist:\n\n%@\n\nUm diesen Auftrag zu senden, geben Sie ihn erneut frei."),
                      notice.text(reference: nil))
    }

    func text(reference shown: String?) -> String {
        let unsent = unsentFiles ? String(localized: "Die übrigen Dateien dieses Einzugs wurden nicht gesendet. Haben Sie davon schon welche selbst bei der Bank eingereicht, erzeugen Sie nur diese neu und markieren Sie sie als eingezogen. Für die restlichen dieser Dateien bereiten Sie den Einzug neu vor.") : nil
        if debit, case .cancellationUnknown(let reason) = outcome {
            return [Self.debitUnclear, reason, unsent].compactMap { $0 }.joined(separator: "\n\n")
        }
        if debit, case .cancellationFailed(let reason) = outcome {
            let certain = String(localized: "Der Einzug konnte nicht abgebrochen werden. Bitte nicht erneut einreichen.")
            return [certain, reason, unsent].compactMap { $0 }.joined(separator: "\n\n")
        }
        let head: String
        let reason: String
        switch outcome {
        case .cancelled:
            return ""
        case .cancellationPending(let r):
            head = String(localized: "Die Stornierung wurde von der Bank angenommen, aber noch nicht bestätigt.")
            reason = r
        case .cancellationUnknown(let r):
            head = String(localized: "Es ist unklar, ob die Überweisung storniert wurde (keine eindeutige Antwort der Bank).")
            reason = r
        case .cancellationFailed(let r):
            head = String(localized: "Die Überweisung konnte nicht storniert werden.")
            reason = r
        }
        let advice = session != nil
            ? String(localized: "Sie kann möglicherweise noch in der bunq-App freigegeben werden. Prüfen Sie den Status erneut oder lehnen Sie sie dort ab.")
            : String(localized: "Prüfen Sie in der App oder im Online-Banking Ihrer Bank, was aus ihr geworden ist, bevor Sie sie erneut senden.")
        let booking = reference != nil || booked
            ? String(localized: "In GiroCrab ist sie als „Status unklar“ vorgemerkt.") : nil
        return [head, reason, advice, unsent, booking, shown.map { String(localized: "Referenz (EndToEnd-ID): \($0)") }]
            .compactMap { $0 }.joined(separator: "\n\n")
    }
}

/// Name check (Verification of Payee) result awaiting the user's decision.
struct PendingPayeeCheck: Identifiable {
    let id = UUID()
    let connection: BankConnection
    let check: PayeeCheck
    var busy = false
}

struct PendingLogin: Identifiable {
    let id = UUID()
    let connection: BankConnection
}

/// Where a dragged category lands relative to the row it is dropped on (#977).
enum CategoryDropPlace {
    /// Right above the row, as its sibling.
    case before
    /// Right below the row, as its sibling.
    case after
    /// Into the row's category, as its last sub-category.
    case into
}

struct CategoryNode: Identifiable, Hashable {
    let category: GiroCrabCore.Category
    var children: [CategoryNode]?
    var id: Int64 { category.id }

    /// This node and every descendant that has sub-categories (ids that can expand).
    var branchIDs: [Int64] {
        guard let children, !children.isEmpty else { return [] }
        return [id] + children.flatMap(\.branchIDs)
    }
}

extension Array where Element == CategoryNode {
    /// Every node in the tree that has sub-categories (ids that can expand).
    var allBranchIDs: [Int64] {
        flatMap(\.branchIDs)
    }

    /// Depth-first lookup of a node anywhere in the tree.
    func node(_ id: Int64) -> CategoryNode? {
        for n in self {
            if n.id == id { return n }
            if let hit = n.children?.node(id) { return hit }
        }
        return nil
    }

    /// Tree depth (0 = top-level) of `id`, or `nil` if absent.
    func depth(of id: Int64, current: Int = 0) -> Int? {
        for n in self {
            if n.id == id { return current }
            if let hit = n.children?.depth(of: id, current: current + 1) { return hit }
        }
        return nil
    }

    /// Only the nodes in `ids` and the parents leading to them (the categories of a booking filter).
    func limited(to ids: Set<Int64>) -> [CategoryNode] {
        compactMap { n in
            let kids = n.children?.limited(to: ids)
            guard ids.contains(n.id) || !(kids ?? []).isEmpty else { return nil }
            return CategoryNode(category: n.category, children: (kids ?? []).isEmpty ? nil : kids)
        }
    }
}

/// Human-readable (localised) text for core errors (instead of
/// "GiroCrabCore.CoreError.MissingSetting(key: …)").
func describe(_ error: Error) -> String {
    guard let e = error as? CoreError else { return error.localizedDescription }
    switch e {
    case .Database(let m): return String(localized: "Datenbankfehler: \(m)")
    case .WrongKey: return String(localized: "Der Tresor konnte nicht entsperrt werden (falscher Schlüssel oder beschädigte Datei).")
    case .NotFound(let what): return String(localized: "Nicht gefunden: \(what)")
    case .InvalidInput(let m): return String(localized: "Ungültige Eingabe: \(m)")
    case .MissingSetting(let key):
        let label = settingLabels[key] ?? key
        return String(localized: "Für diese Bank fehlt noch eine Einstellung: \(label). Bitte in den Einstellungen unter „Banken“ beim Bearbeiten dieser Bank eintragen.")
    case .Network(let m): return String(localized: "Netzwerkfehler: \(m)")
    case .Bank(let code, let m): return String(localized: "Die Bank hat abgelehnt (\(code)): \(m)")
    case .Authentication(let m): return String(localized: "Anmeldung fehlgeschlagen: \(m)")
    case .Protocol(let m): return String(localized: "Protokollfehler: \(m)")
    case .SessionClosed: return String(localized: "Dieser Abruf ist nicht mehr aktiv.")
    case .BrowserLoginRequired(let m): return m
    case .BankingBlocked(let m): return m
    case .SchemaTooNew: return String(localized: "Dieser Tresor wurde mit einer neueren GiroCrab-Version gespeichert. Bitte die App aktualisieren.")
    }
}

let settingLabels: [String: String] = [
    "fints.product_id": String(localized: "FinTS-Produktregistrierung"),
    "fints.url.52090000": String(localized: "FinTS-Server Volksbank Kassel Göttingen"),
    "fints.url.50050201": String(localized: "FinTS-Server 1822direkt"),
    "comdirect.client_id": String(localized: "comdirect Client-ID"),
    "comdirect.client_secret": String(localized: "comdirect Client-Secret"),
    "paypal.client_id": String(localized: "PayPal Client-ID"),
    "paypal.client_secret": String(localized: "PayPal Secret"),
    "kontist.client_id": String(localized: "Kontist Client-ID"),
    "bitcoin_core.datadir": String(localized: "Bitcoin-Core-Datenverzeichnis"),
    "bitcoin_core.rpc_url": String(localized: "Bitcoin-Core-RPC-Adresse"),
    "kontist.client_secret": String(localized: "Kontist Client-Secret"),
    "enablebanking.application_id": String(localized: "Enable Banking Application-ID"),
    "enablebanking.private_key_pem": String(localized: "Enable Banking Private Key"),
    "enablebanking.redirect_url": String(localized: "Enable Banking Redirect-URL"),
]

func formatIBAN(_ iban: String) -> String {
    var out = ""
    for (i, ch) in iban.enumerated() {
        if i > 0 && i % 4 == 0 { out.append(" ") }
        out.append(ch)
    }
    return out
}

/// How a booking row marks its account: short name and colour.
struct AccountMarker {
    let label: String
    let color: Color
    /// The account's SF Symbol, tinted with `color` (#170).
    let symbol: String
}


/// Startup timing (unified log, Debug builds only): milliseconds since process start.
enum StartupClock {
    @inline(__always)
    static func mark(_ label: String) {
        #if DEBUG
        var info = kinfo_proc()
        var size = MemoryLayout<kinfo_proc>.stride
        var mib: [Int32] = [CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()]
        sysctl(&mib, 4, &info, &size, nil, 0)
        let start = Double(info.kp_proc.p_un.__p_starttime.tv_sec) + Double(info.kp_proc.p_un.__p_starttime.tv_usec) / 1e6
        let ms = Int((Date().timeIntervalSince1970 - start) * 1000)
        NSLog("[startup] %6d ms  %@", ms, label)
        #endif
    }
}

extension BookingFilter {
    /// The list query sums exactly the selection's bookings (all of them, not a
    /// narrowed subset) with the same calculation context, so its `flow` can
    /// stand in for `selectionFlow` / `selectionFlowForTotals` (#337: reuse
    /// only when the page was loaded with this very filter — `respectInTotal`
    /// included — and nothing narrows it).
    var listHasFlow: Bool {
        scope == .all && direction == .all && checked == nil && search == nil && categoryId == nil && !uncategorizedOnly
            && categoryIds.isEmpty && tagIds.isEmpty && !untaggedOnly
            && amountMinCents == nil && amountMaxCents == nil
    }
}

/// Amount range of the booking list (#357): absolute amounts in cents (the sign is the
/// direction filter's business). `nil` = open on that side.
struct AmountFilter: Equatable {
    var minCents: Int64?
    var maxCents: Int64?

    var isActive: Bool { minCents != nil || maxCents != nil }

    /// A range given the wrong way round is swapped.
    var normalized: AmountFilter {
        guard let lo = minCents, let hi = maxCents, lo > hi else { return self }
        return AmountFilter(minCents: hi, maxCents: lo)
    }

    /// Label of the header pill: „Betrag“, or the range („Betrag: 50,00 € – 200,00 €“, „Betrag: ≥ 100,00 €“).
    /// Contains amounts: show it with `.sensitive(.amounts)` while a range is active.
    var title: String {
        switch (minCents, maxCents) {
        case (nil, nil): String(localized: "Betrag")
        case (let lo?, let hi?) where lo == hi: String(localized: "Betrag: \(Money.format(lo))")
        case (let lo?, let hi?): String(localized: "Betrag: \(Money.format(lo)) – \(Money.format(hi))")
        case (let lo?, nil): String(localized: "Betrag: ≥ \(Money.format(lo))")
        case (nil, let hi?): String(localized: "Betrag: ≤ \(Money.format(hi))")
        }
    }
}

extension Result where Failure == Error {
    /// Async counterpart of `Result(catching:)`.
    init(catchingAsync body: () async throws -> Success) async {
        do { self = .success(try await body()) } catch { self = .failure(error) }
    }
}

/// Account kinds the user can pick (import, Konto-Einstellungen), on Mac and iPhone.
extension AccountKind {
    static let importChoices: [AccountKind] = [.checking, .savings, .timeDeposit, .buildingSavings, .creditCard, .paymentService, .brokerage, .cash, .loan, .order]

    var label: String {
        switch self {
        case .checking: return String(localized: "Girokonto")
        case .savings: return String(localized: "Tagesgeld / Sparen")
        case .timeDeposit: return String(localized: "Festgeld")
        case .buildingSavings: return String(localized: "Bausparen")
        case .creditCard: return String(localized: "Kreditkarte")
        case .paymentService: return String(localized: "Zahlungsdienst")
        case .order: return String(localized: "Bestellkonto")
        case .brokerage: return String(localized: "Depot")
        case .cash: return String(localized: "Bargeld")
        case .loan: return String(localized: "Darlehen")
        }
    }
}

/// Result of the connection test in Einstellungen › Analyse (`girocrab-mcp --check --json`).
enum LocalApiCheck: Equatable {
    /// The helper reached GiroCrab and the key was accepted.
    case works
    /// Reachable; no key was at hand to test (only the newly created one is).
    case reachableWithoutKey
    case notReachable
    case keyRejected
    case turnedOff
    case locked
    case busy
    /// The helper did not finish in time and was stopped.
    case noAnswer
    case failed(String)
}

/// A block of the account filter menu (#357): one group of the sidebar's
/// current view ("Nach Gruppe", "Nach Bank" or "Nach Kontoart") with the
/// accounts of the filter it holds, subgroups included.
struct AccountFilterGroup: Identifiable, Equatable {
    let id: String
    let name: String
    let symbol: String
    let accounts: [Account]
    var accountIDs: [Int64] { accounts.map(\.id) }

    static func == (a: Self, b: Self) -> Bool { a.id == b.id && a.accountIDs == b.accountIDs }
}

/// The running socket and the vault it serves (`reconcileLocalApiServer`).
struct RunningLocalApi {
    let server: LocalApiServer
    weak var servedVault: Vault?
}

/// Told by the socket server (on its thread) that a client changed categories or
/// tags; the model reloads on the main actor if it still shows that vault.
final class LocalApiChangeListener: LocalApiListener, @unchecked Sendable {
    private weak var model: AppModel?
    private weak var servedVault: Vault?

    init(model: AppModel, servedVault: Vault) {
        self.model = model
        self.servedVault = servedVault
    }

    func bookingsChanged() {
        Task { @MainActor [weak model, weak servedVault] in
            guard let model, let servedVault else { return }
            model.localApiChangedBookings(in: servedVault)
        }
    }
}

/// What Return in a tag field does with the typed text (#228).
enum TagEntryIntent: Equatable {
    case none
    /// A new tag with this (cleaned) name.
    case create(String)
    /// The existing tag, not yet on (every one of) the bookings.
    case add(Int64, String)
    /// The existing tag is already on every booking: Return does nothing.
    case already(String)
    /// A new name that looks like an existing tag („test 1“ / „test-1“, #228):
    /// Return still creates it; the hint names the look-alike.
    case similar(new: String, existingID: Int64, existing: String)
    /// Longer than the core accepts: Return does nothing.
    case tooLong
}

/// Progress of pasting the vault key of another device (iCloud restore, #646).
enum KeyAdoptionState: Equatable {
    case idle, working, done
    case failed(String)
    /// No vault where this device looked (#1503): the sheet names the place and
    /// offers „Ordner wählen …“, since a Mac without the app's iCloud container
    /// syncs via the folder „GiroCrab“ in iCloud Drive.
    /// `searched`: the place looked in, shown redacted under the message.
    case notFound(String, searched: String?)

    /// „Ordner wählen …“ stays offered after a failure too: the picked folder
    /// may hold a vault the pasted key cannot open (#1503).
    var offersFolderPick: Bool {
        switch self {
        case .notFound, .failed: return true
        case .idle, .working, .done: return false
        }
    }

    /// Why nothing was found where the device looked; the sheet shows the place
    /// itself (`CloudSyncManager.folderName`, redacted like in Settings).
    static func notFoundMessage(location: CloudSyncManager.Location) -> String {
        if location == .container {
            return String(localized: "Im iCloud-Container der App liegt noch kein Tresor. Synchronisiert Ihr anderes Gerät (etwa die Mac-App) über einen eigenen Ordner, wählen Sie diesen Ordner hier aus; nutzt es den Ordner „GiroCrab“ in iCloud Drive, wählen Sie diesen. Sonst aktivieren Sie auf dem anderen Gerät den Abgleich, warten auf den ersten Upload und versuchen es erneut.")
        }
        return String(localized: "Im gewählten Ordner liegt noch kein Tresor. Wählen Sie den Ordner, den Ihr anderes Gerät nutzt, oder aktivieren Sie dort den Abgleich, warten auf den ersten Upload und versuchen es erneut.")
    }

    /// The picked folder holds no vault (#1503); nothing is created there.
    static func pickedFolderMessage(_ picked: ICloudFolderMigration.PickedFolder) -> String? {
        switch picked {
        case .found: return nil
        case .subfolder(let name):
            return String(localized: "Der gewählte Ordner enthält einen Unterordner „\(name)“ mit Ihrem Tresor. Wählen Sie bitte genau diesen Unterordner aus.")
        case .empty:
            return String(localized: "Der gewählte Ordner enthält keinen GiroCrab-Tresor. Wählen Sie den Ordner, den Ihr anderes Gerät nutzt (meist „GiroCrab“ in iCloud Drive).")
        case .officialApp:
            return String(localized: "Diese Testfassung synchronisiert nicht über den Ordner der offiziellen App. Wählen Sie den Ordner „GiroCrab Test“ in iCloud Drive.")
        }
    }
}

/// What the tag sheet changed but has not stored yet (#228): names, colours,
/// order. Stored when the sheet is dismissed (`AppModel.applyTagDraft`), so the
/// sidebar and the booking rows behind it stay as they were until then.
struct TagDraft: Equatable {
    var renames: [Int64: String] = [:]
    var colors: [Int64: String] = [:]
    /// The arrangement (drag, „Sortieren“); nil: unchanged.
    var order: [Int64]?
    var isEmpty: Bool { renames.isEmpty && colors.isEmpty && order == nil }
}

/// What „Umbenennen“ in the tag window does with the typed text (#228).
enum TagRenameIntent: Equatable {
    case empty
    /// The same name as now: nothing to save.
    case unchanged
    case rename(String)
    /// Another tag has this name (case aside): not allowed, merge instead.
    case taken(String)
    /// Allowed, but looks like another tag („test 1“ / „test-1“).
    case similar(new: String, existing: String)
    case tooLong
}

/// Sum of the selected bookings in one currency (#878).
struct SelectionTotal: Equatable {
    let currency: String
    let cents: Int64
    struct Flow: Equatable {
        var income: Int64 = 0
        var expense: Int64 = 0
    }
    /// Missing or incomplete core data must not look like a zero or a partial total.
    let flow: Flow?

    static func grouped(_ rows: [Booking], shares: [Int64: BookingKpiShare]) -> [Self] {
        let groups = Dictionary(grouping: rows) { $0.currency.isEmpty ? "EUR" : $0.currency.uppercased() }
        return groups.map { currency, bookings in
            var sum: Int64 = 0
            var flow: Flow? = Flow()
            for booking in bookings {
                // Transfers affect the balance too. Only the core classifies income and expenses.
                sum += booking.amountCents
                guard let share = shares[booking.id], share.currency == currency else {
                    flow = nil
                    continue
                }
                flow?.income += share.incomeCents
                flow?.expense += share.expenseCents
            }
            return Self(currency: currency, cents: sum, flow: flow)
        }.sorted { $0.currency < $1.currency }
    }
}

/// Period of a full fetch (#1043) as the setting `sync.days_back` stores it: `max` or days.
extension HistoryRange {
    init(setting: String) {
        self = setting == "max" ? .maximum : .days(days: UInt32(setting) ?? 90)
    }

    var setting: String {
        switch self {
        case .maximum: return "max"
        case .days(let days): return String(days)
        }
    }

    /// The periods the pickers offer, shortest first.
    static var pickerOptions: [(setting: String, title: LocalizedStringKey)] {
        [("90", "90 Tage"), ("365", "1 Jahr"), ("730", "2 Jahre"), ("max", "Maximum")]
    }
}

/// A category for bookings of which some are split (#1662): a split booking gets no category of
/// its own, so the app asks before the split is replaced (`AppModel.confirmSplitCategory`).
struct SplitCategoryRequest {
    let bookings: [Booking]
    let categoryID: Int64?
    /// Split bookings of 0 € left out (they exist only through their parts); said after the answer,
    /// never as a second alert next to the question.
    var skippedZero = 0
    /// What goes with the splits, and how they looked when this was asked: the core replaces
    /// nothing else (#4049).
    let replacement: CategoryReplacement
    var splitCount: Int { Int(replacement.splitCount) }

    /// What the parts carry besides their categories, for the question.
    var alsoLost: [String] { (replacement.notes ? [String(localized: "Notizen")] : []) + replacement.lostLinks }
}

extension CategoryReplacement {
    /// The links of the parts that go with a split.
    var lostLinks: [String] {
        (refunds ? [String(localized: "Erstattungszuordnungen")] : [])
            + (loans ? [String(localized: "Darlehenszuordnungen")] : [])
    }
}

/// What the sums of the sidebar's tags were read for.
struct TagSumsRequest: Equatable {
    let filter: BookingFilter
    let tagsRevision, revision, vaultRevision, totalsVersion: Int
}

extension Vault {
    /// The sidebar's category sums for the period and the filters of `filter` (#621, #1469).
    func categorySums(from: String?, to: String?, filter: CategorySumFilter) throws -> [GiroCrabCore.Category] {
        try listCategoriesFilteredAmount(
            dateFrom: from, dateTo: to, accountIds: filter.accounts, checked: filter.checked, direction: filter.direction,
            amountMinCents: filter.amount.minCents, amountMaxCents: filter.amount.maxCents,
            tagIds: filter.tagIDs, untaggedOnly: filter.untaggedOnly)
    }

    /// The sums of a request: every row counts by `base` unless `perCategory` names its own query; one core call per
    /// distinct query.
    func categorySums(_ request: CategorySumsRequest) throws -> CategorySums {
        let base = try categorySums(from: request.base.from, to: request.base.to, filter: request.base.filter)
        var rows = base
        var cache: [(CategorySumQuery, [GiroCrabCore.Category])] = []
        for index in rows.indices {
            guard let query = request.perCategory[rows[index].id], query != request.base else { continue }
            if cache.first(where: { $0.0 == query }) == nil {
                cache.append((query, try categorySums(from: query.from, to: query.to, filter: query.filter)))
            }
            if let row = cache.first(where: { $0.0 == query })?.1.first(where: { $0.id == rows[index].id }) { rows[index] = row }
        }
        return CategorySums(rows: rows, base: base, baseAccounts: request.base.filter.accounts)
    }

    /// What the sums of a request leave out: every category by its own query like `categorySums(_:)` (#1049, #1469).
    func categoryOtherSums(_ request: CategorySumsRequest) throws -> [CategoryCurrencyAmount] {
        var own: [(query: CategorySumQuery, ids: Set<Int64>)] = []
        for (id, query) in request.perCategory where query != request.base {
            if let index = own.firstIndex(where: { $0.query == query }) {
                own[index].ids.insert(id)
            } else {
                own.append((query, [id]))
            }
        }
        let withOwn = own.reduce(into: Set<Int64>()) { $0.formUnion($1.ids) }
        var rows = try categoryOtherSums(from: request.base.from, to: request.base.to, filter: request.base.filter)
            .filter { !withOwn.contains($0.categoryId) }
        for entry in own {
            rows += try categoryOtherSums(from: entry.query.from, to: entry.query.to, filter: entry.query.filter)
                .filter { entry.ids.contains($0.categoryId) }
        }
        return rows
    }

    /// What those sums leave out: the other currencies per category (#1049).
    func categoryOtherSums(from: String?, to: String?, filter: CategorySumFilter) throws -> [CategoryCurrencyAmount] {
        try categoryOtherCurrencyTotals(
            dateFrom: from, dateTo: to, accountIds: filter.accounts, checked: filter.checked, direction: filter.direction,
            amountMinCents: filter.amount.minCents, amountMaxCents: filter.amount.maxCents,
            tagIds: filter.tagIDs, untaggedOnly: filter.untaggedOnly)
    }
}

/// The one figure of the booking list's header band (`docs/KOPFBAND_UI.md`).
struct BandFigure: Equatable {
    var value: String
    var caption: String
    var extra: String?
}

/// Who asked for a fetch; every call says so.
enum FetchOrigin {
    /// The user, instead of a stopped one: that is not repeated any more.
    case user
    /// The app, going on by itself: after an order, a new login, an answered prompt, a retry. A stopped one stays.
    case app
}

/// A fetch as it was asked for.
struct RequestedFetch {
    /// nil: a run that has not begun.
    let login: Int64?
    let targets: SyncTargets
    /// The `AppModel.vaultRevision` it was asked for in: ids repeat across vaults.
    let vaultRevision: Int
    /// Only what does not go through `AppModel.syncQueue`: a run that has not begun, Advanzia's own flow.
    var start: (@MainActor () -> Void)?
    /// What a run that has not begun fetches, each login whole.
    var logins: (@MainActor () -> [BankConnection])?

    /// Not one of another account of the login.
    func asksForSame(as other: RequestedFetch) -> Bool { login == other.login && targets == other.targets }
}

/// What „Abruf unterbrechen“ ended (`pauseFetch`), to be asked for again once.
struct StoppedFetch {
    /// The vault that is open; another one drops this whole record (`AppModel.vault`).
    let vaultRevision: Int
    /// What is still missing outside `run`, in order, each once.
    private(set) var starts: [RequestedFetch] = []
    /// A stopped run as it was at the press, its window with it: what is open in it is still missing.
    private(set) var run: SyncRun?
    /// The login of a scheduled fetch: only the schedule starts it again.
    var quiet: Int64?

    /// Nothing is missing, and no window of a run has to come back.
    var isEmpty: Bool { starts.isEmpty && run == nil && quiet == nil }

    /// One of them brings all accounts of `login`.
    func bringsWhole(_ login: Int64) -> Bool {
        run?.isOpen(login) == true || starts.contains { $0.login == login && $0.targets == SyncTargets() }
    }

    /// Not one asked for in another vault.
    @MainActor mutating func add(_ fetch: RequestedFetch) {
        guard fetch.vaultRevision == vaultRevision, !starts.contains(where: fetch.asksForSame) else { return }
        if let login = fetch.login, fetch.targets == SyncTargets(), run?.isOpen(login) == true { return }
        if let logins = fetch.logins?() {  // each login once: it comes back after all that was asked for before it
            starts.removeAll { s in s.targets == SyncTargets() && logins.contains { $0.id == s.login } }
        }
        starts.append(fetch)
    }

    /// A run of another vault does not come back here.
    mutating func add(_ stopped: SyncRun) {
        guard stopped.vaultRevision == vaultRevision else { return }
        starts.removeAll { s in s.targets == SyncTargets() && s.login.map(stopped.isOpen) == true }
        run = stopped
        run?.pause()
    }

    /// `fetch` is complete after all; what else was asked for of its login is still missing. One of another vault
    /// completes nothing here.
    mutating func finish(_ fetch: RequestedFetch, imported: Int, detail: String?) {
        guard fetch.vaultRevision == vaultRevision else { return }
        starts.removeAll(where: fetch.asksForSame)
        if let login = fetch.login, fetch.targets == SyncTargets() { run?.finish(login, imported: imported, detail: detail) }
    }

    /// The run comes first and alone: it fetches every login whole, and would make that of a request for statements or
    /// one account.
    mutating func takeRun() -> SyncRun? {
        defer { run = nil }
        return run
    }

    /// What is asked for next once the run is over. One with a start of its own comes alone: a run that has not begun,
    /// and Advanzia's flow, which would end the one before.
    mutating func takeNext() -> [RequestedFetch] {
        let queued = starts.prefix { $0.login != nil && $0.start == nil }
        let next = Array(queued.isEmpty ? starts.prefix(1) : queued)
        starts.removeFirst(next.count)
        return next
    }
}

/// What a sync was asked for besides (or instead of) the login's bookings. Every request carries
/// its own: the one in the model belongs to the sync that runs, or to its prompt or retry.
struct SyncTargets: Equatable {
    var statementsAccountID: Int64?
    var statementsCountBefore = 0
    var postboxConnectionID: Int64?
    var syncAccountID: Int64?
    var strictConnectionID: Int64?
    /// The card for Advanzia's own flow, which takes it as an argument: nothing in the model keeps it.
    var advanziaAccountID: Int64?
}
