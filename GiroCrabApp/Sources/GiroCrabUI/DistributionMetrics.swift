import SwiftUI
import GiroCrabCore

/// What the distributions view shows, computed from the core's summaries (`Vault.distributionSummary`),
/// the depots' activities and their positions. Only booked payments: nothing is estimated.
/// Sums never mix currencies (#569): charts, grid and figures are in one currency (euro; the other one
/// when nothing was paid in euro), the others stand apart.
struct DistributionData: Equatable {
    /// Every payment of the shown depots.
    var all: [DistributionCurrency] = []
    /// The payments of every year that has some; all at once, so choosing a year needs no other load.
    var byYear: [Int: [DistributionCurrency]] = [:]
    /// The last twelve months up to today.
    var lastYear: [DistributionCurrency] = []
    /// The running year up to today and the year before up to the same day (`DistributionGrowth.spans`).
    var spanNow: [DistributionCurrency] = []
    var spanBefore: [DistributionCurrency] = []
    /// The year of the page's day (today or the Stichtag); nil until loaded.
    var running: Int?

    var isEmpty: Bool { all.isEmpty }
    /// A payment booked in `from...to` whose gross amount and taxes are unknown; `currency` nil: in any.
    static func hasNetOnly(_ transactions: [SecurityTransaction], from: String, to: String, currency: String? = nil) -> Bool {
        transactions.contains {
            $0.direction == .dividend && $0.netOnly && $0.bookingDate >= from && $0.bookingDate <= to
                && (currency == nil || $0.currency == currency)
        }
    }

    /// The currency of charts, grid and figures: euro if anything was ever paid in euro (the core lists it first).
    var currency: String { all.first?.currency ?? "EUR" }
    private func primary(_ c: [DistributionCurrency]) -> DistributionCurrency? { c.first { $0.currency == currency } }
    var primaryAll: DistributionCurrency? { primary(all) }
    /// The payments of a year, or (nil) of every year.
    func period(_ year: Int?) -> [DistributionCurrency] { year.map { byYear[$0] ?? [] } ?? all }
    func primaryPeriod(_ year: Int?) -> DistributionCurrency? { primary(period(year)) }
    var primaryLastYear: DistributionCurrency? { primary(lastYear) }
    /// Net of `year` against the year before, the running year up to the same day; nil without a payment before.
    func growth(_ year: Int, today: Date) -> (now: Int64, before: Int64, percent: Double)? {
        guard year == Self.year(of: today) else { return DistributionGrowth.make(now: net(year: year), before: net(year: year - 1)) }
        let net = { (c: [DistributionCurrency]) in primary(c)?.amounts.netCents ?? 0 }
        return DistributionGrowth.make(now: net(spanNow), before: net(spanBefore))
    }
    /// The year the page shows for a pick: every year (nil), that year if it is on the page, else the newest one. The
    /// page starts with the running year; that of another depot or a later Stichtag may be missing here.
    func shownYear(_ pick: Int?) -> Int? {
        if years.count == 1 { return years[0] }
        return pick.flatMap { years.contains($0) ? $0 : years.last }
    }
    /// The page can put the year before next to `year`: it has payments too. With every year: there are several.
    func canCompare(_ year: Int?) -> Bool {
        year.map { years.contains($0 - 1) } ?? (years.count > 1)
    }
    /// Net of the period per other currency, for the "Zusätzlich" line.
    func otherCurrencies(_ year: Int?) -> [(currency: String, netCents: Int64)] {
        period(year).filter { $0.currency != currency }.map { ($0.currency, $0.amounts.netCents) }
    }
    /// Net per year of every other currency, oldest year first.
    var otherCurrencyYears: [(currency: String, years: [(year: String, netCents: Int64)])] {
        all.filter { $0.currency != currency }.map { c in
            let byYear = Dictionary(grouping: c.months) { String($0.month.prefix(4)) }
            return (c.currency, byYear.keys.sorted().map { y in (y, byYear[y]!.reduce(0) { $0 + $1.amounts.netCents }) })
        }
    }

    /// The years on the page, oldest first: those with a payment in any currency, and the running one also before its
    /// first payment while the year before had some.
    var years: [Int] {
        var paid = Set(all.flatMap(\.months).compactMap { Int($0.month.prefix(4)) })
        if let running, paid.contains(running - 1) { paid.insert(running) }
        return paid.sorted()
    }

    /// Booking dates are Gregorian whatever calendar the system shows.
    static let calendar: Calendar = {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = .autoupdatingCurrent
        return cal
    }()
    static func year(of date: Date) -> Int { calendar.component(.year, from: date) }

    /// Changes with anything a sync or a correction can change in the activities.
    static func revision(of transactions: [SecurityTransaction]) -> Int {
        var h = Hasher()
        for t in transactions {
            h.combine(t.id); h.combine(t.bookingDate); h.combine(t.currency); h.combine(t.quantity)
            h.combine(t.valueCents); h.combine(t.taxesCents); h.combine(t.feesCents); h.combine(t.name)
            h.combine(t.priceCents)
        }
        return h.finalize()
    }

    /// Name of a security key, from its newest payment.
    func name(_ key: String) -> String {
        for c in all { if let s = c.securities.first(where: { $0.key == key }) { return s.name.isEmpty ? key : s.name } }
        return key
    }

    /// Everything booked for the securities the search finds by name, ISIN or WKN; all of it without a search. One
    /// booking that matches finds its security: the bank may have named it differently before.
    static func matching(_ transactions: [SecurityTransaction], query: String) -> [SecurityTransaction] {
        let hits = transactions.filter { DepotMetrics.matches(query: query, name: $0.name, isin: $0.isin, wkn: $0.wkn) }
        guard hits.count < transactions.count else { return transactions }
        let keys = Set(hits.map(DistributionPayment.key))
        return transactions.filter { keys.contains(DistributionPayment.key($0)) }
    }

    /// Net per month (`YYYY-MM`) in `currency`.
    var netByMonth: [String: Int64] {
        Dictionary((primaryAll?.months ?? []).map { ($0.month, $0.amounts.netCents) }, uniquingKeysWith: +)
    }

    /// Net of a calendar year in `currency`.
    func net(year: Int) -> Int64 {
        let byMonth = netByMonth
        return (1...12).reduce(0) { $0 + (byMonth[Self.monthKey(year, $1)] ?? 0) }
    }

    /// `YYYY-MM`
    static func monthKey(_ year: Int, _ month: Int) -> String { String(format: "%04d-%02d", year, month) }

    /// Months of `year` that have begun: up to the current one in the running year, else all twelve.
    static func monthsBegun(year: Int, today: Date = Date()) -> Int {
        return year == Self.year(of: today) ? calendar.component(.month, from: today) : 12
    }

    /// Months begun in the period by `today`: of `year`, or with every year (nil) from January of `firstYear` on;
    /// zero for a year still to come or without payments at all.
    static func monthsCovered(year: Int?, firstYear: Int?, today: Date = Date()) -> Int {
        let now = Self.year(of: today)
        guard let from = year ?? firstYear, from <= now else { return 0 }
        return (from...(year ?? now)).reduce(0) { $0 + monthsBegun(year: $1, today: today) }
    }

    /// The core's key of a security: ISIN, else WKN, else name.
    static func securityKey(isin: String, wkn: String, name: String) -> String {
        [isin, wkn, name].first { !$0.isEmpty } ?? ""
    }
}

enum DistributionRange {
    /// ISO bounds of a calendar year; nil = everything ("" for the core's open start). Nothing after
    /// `today` (the day the page shows: today or the Stichtag) counts.
    static func bounds(year: Int?, today: Date = Date()) -> (from: String, to: String) {
        let last = DateText.iso(today)
        guard let year else { return ("", last) }
        return ("\(year)-01-01", min("\(year)-12-31", last))
    }

    /// The twelve calendar months ending today: from the day after the same day a year earlier.
    static func lastTwelveMonths(today: Date = Date()) -> (from: String, to: String) {
        let cal = DistributionData.calendar
        let yearAgo = cal.date(byAdding: .year, value: -1, to: today) ?? today
        let from = cal.date(byAdding: .day, value: 1, to: yearAgo) ?? today
        return (DateText.iso(from), DateText.iso(today))
    }
}

/// One year of the chart over every year.
struct DistributionYearBar: Identifiable, Equatable {
    let year: Int
    let cents: Int64
    /// Net of the year before over the same span and the change against it; nil without a payment then.
    var before: Int64?
    var change: Double?
    var id: String { String(year) }

    static func make(_ data: DistributionData, today: Date) -> [DistributionYearBar] {
        DistributionYears.span(data, currentYear: DistributionData.year(of: today)).map { y in
            let growth = data.growth(y, today: today)
            return DistributionYearBar(year: y, cents: data.net(year: y), before: growth?.before, change: growth?.percent)
        }
    }
}

/// One bar of the months chart: a month of one year, net.
struct DistributionMonthBar: Identifiable, Equatable {
    let year: Int
    let month: Int
    let cents: Int64
    var id: String { DistributionData.monthKey(year, month) }

    /// Twelve bars per year in `years`, a month without payments as 0.
    static func make(_ data: DistributionData, years: [Int]) -> [DistributionMonthBar] {
        let byMonth = data.netByMonth
        return years.sorted().flatMap { y in
            (1...12).map { m in DistributionMonthBar(year: y, month: m, cents: byMonth[DistributionData.monthKey(y, m)] ?? 0) }
        }
    }

    /// The month (`YYYY-MM`) a click on `month` (1…12) means: that of `preferred` if it paid then, else of the
    /// newest shown year that did; nil when none did.
    static func payingMonth(_ month: Int, years: [Int], preferred: Int?, in data: DistributionData) -> String? {
        let paid = Set((data.primaryAll?.months ?? []).map(\.month))
        return ([preferred].compactMap { $0 } + years.sorted(by: >)).map { DistributionData.monthKey($0, month) }.first(where: paid.contains)
    }
}

/// One month of the chosen year's chart, as one bar or stacked by security, with the sum of the same month a year before.
struct DistributionYearMonth: Identifiable, Equatable {
    struct Part: Identifiable, Equatable {
        /// Security key, or `DistributionYearMonth.restKey` / `wholeKey`.
        let id: String
        let cents: Int64
    }
    /// 1…12
    let month: Int
    let parts: [Part]
    let before: Int64
    var cents: Int64 { parts.reduce(0) { $0 + $1.cents } }
    var id: Int { month }

    static let restKey = "\u{1}rest"
    /// The only part of a month that is not split.
    static let wholeKey = "\u{1}whole"
    /// Securities with a colour of their own; the others are folded.
    static let namedCount = 5

    /// The securities with a colour of their own: the largest over every payment, whatever year is shown, so each
    /// keeps its colour from year to year.
    static func named(_ data: DistributionData) -> [String] {
        var sums: [String: Int64] = [:]
        for cell in data.primaryAll?.cells ?? [] { sums[cell.securityKey, default: 0] += cell.amounts.netCents }
        return sums.sorted { $0.value != $1.value ? $0.value > $1.value : $0.key < $1.key }.prefix(namedCount).map(\.key)
    }

    /// `split`: by security, else one part per month with payments.
    static func make(_ data: DistributionData, year: Int, split: Bool) -> [DistributionYearMonth] {
        guard split else {
            let net = data.netByMonth
            return (1...12).map { m in
                DistributionYearMonth(month: m, parts: net[DistributionData.monthKey(year, m)].map { [Part(id: wholeKey, cents: $0)] } ?? [],
                                       before: net[DistributionData.monthKey(year - 1, m)] ?? 0)
            }
        }
        let order = named(data), known = Set(order), byMonth = data.netByMonth
        var sums: [String: [String: Int64]] = [:]
        for cell in data.primaryAll?.cells ?? [] where cell.month.hasPrefix("\(year)-") {
            sums[cell.month, default: [:]][known.contains(cell.securityKey) ? cell.securityKey : restKey, default: 0] += cell.amounts.netCents
        }
        return (1...12).map { m in
            let own = sums[DistributionData.monthKey(year, m)] ?? [:]
            return DistributionYearMonth(month: m, parts: (order + [restKey]).compactMap { k in own[k].map { Part(id: k, cents: $0) } },
                                          before: byMonth[DistributionData.monthKey(year - 1, m)] ?? 0)
        }
    }
}

/// The payments of one security in one month and one currency: one line of a month card.
struct DistributionMonthLine: Identifiable, Equatable {
    let currency: String
    let key: String
    /// Oldest first.
    let payments: [SecurityTransaction]
    /// Every payment with its sign: nothing is paired or left out.
    var cents: Int64 { payments.reduce(0) { $0 + $1.netCents } }
    var name: String { payments.last.map { $0.name.isEmpty ? key : $0.name } ?? key }
    var id: String { currency + "|" + key }

    /// Euro first, within a currency the largest first. Also over several depots: a security is one line.
    static func make(_ payments: [SecurityTransaction]) -> [DistributionMonthLine] {
        Dictionary(grouping: payments) { $0.currency + "|" + DistributionPayment.key($0) }.values.map { list in
            DistributionMonthLine(currency: list[0].currency, key: DistributionPayment.key(list[0]),
                                  payments: list.sorted { ($0.bookingDate, $0.id) < ($1.bookingDate, $1.id) })
        }
        .sorted { a, b in
            if a.currency != b.currency { return a.currency == "EUR" || (b.currency != "EUR" && a.currency < b.currency) }
            return a.cents != b.cents ? a.cents > b.cents : a.key < b.key
        }
    }

    /// The lines a card has room for, and how many are left for "… weitere": that takes the place of one line, so a
    /// full card is as high as one with `most` lines.
    static func capped(_ lines: [DistributionMonthLine], most: Int) -> (shown: [DistributionMonthLine], more: Int) {
        lines.count <= most ? (lines, 0) : (Array(lines.prefix(most - 1)), lines.count - most + 1)
    }
}

extension SecurityTransaction {
    /// What a distribution paid out.
    var netCents: Int64 { valueCents - taxesCents - feesCents }
}

/// The years of the charts and the colour of each where months of several years stand side by side.
enum DistributionYears {
    /// The most years offered side by side, in the period and above the chart that compares months.
    static let maxOffered = 5
    /// More bars per month could no longer be told apart by colour.
    static let maxCompared = 4

    /// Every year from the first payment on, years without one included: up to the running year, or up to the
    /// last payment when that is so long ago that only empty years would follow. Empty without payments.
    static func span(_ data: DistributionData, currentYear: Int) -> [Int] {
        guard let first = data.years.first, let last = data.years.last else { return [] }
        return Array(first...(currentYear - last < maxOffered ? max(last, currentYear) : last))
    }

    /// The compared years by colour (nil: a free one), the newest three first.
    static func startSlots(_ years: [Int]) -> [Int?] {
        let newest = years.suffix(3).reversed().map(Int?.some)
        return newest + Array(repeating: nil, count: maxCompared - newest.count)
    }

    /// The user's `slots` without the years that have no payments (any more); without any left the first ones.
    static func slots(_ slots: [Int?]?, years: [Int]) -> [Int?] {
        let kept = (slots ?? []).map { y in y.flatMap { years.contains($0) ? $0 : nil } }
        return kept.contains { $0 != nil } ? kept : startSlots(years)
    }

    /// Switches a year on or off; the others keep their colour. The last one stays, and a fifth finds no place.
    static func toggling(_ year: Int, in slots: [Int?]) -> [Int?] {
        var out = slots
        if let i = slots.firstIndex(of: year) {
            if slots.compactMap({ $0 }).count > 1 { out[i] = nil }
        } else if let free = slots.firstIndex(of: nil) {
            out[free] = year
        }
        return out
    }

    /// The years with a switch of their own, the newest and those switched on, and the rest (newest first) for a menu.
    static func offered(_ years: [Int], slots: [Int?]) -> (near: [Int], more: [Int]) {
        let newest = Set(years.suffix(maxOffered)).union(slots.compactMap { $0 })
        return (years.filter(newest.contains), years.filter { !newest.contains($0) }.reversed())
    }

    static func color(slot: Int) -> Color { hues[slot % hues.count] }

    private static let hues: [Color] = [
        Color(light: "#2F6FDB", dark: "#5B8FF0"), Color(light: "#7C9A2D", dark: "#A9C95C"),
        Color(light: "#B0568F", dark: "#E58AC4"), Color(light: "#7A5C2E", dark: "#B07A3C"),
    ]
}

/// One line of the table year × month: a year, or (`year` nil) the sum of all of them.
struct DistributionMonthRow: Identifiable, Equatable {
    let year: Int?
    let cents: Int64
    /// Net divided by the months begun; nil when none has.
    let average: Int64?
    /// January to December; nil: nothing booked.
    let months: [Int64?]
    /// Net per other currency: a column of its own, never part of the sums.
    let others: [String: Int64]
    /// Net per other currency of each month: one paid only in those can be picked too.
    var monthOthers: [[String: Int64]] = Array(repeating: [:], count: 12)
    var id: Int { year ?? 0 }

    /// A line per year, the oldest first unless `ascending` is off; `total` adds their sum below. Two compared years are not added up: the sum would say nothing.
    static func make(_ data: DistributionData, years: [Int], total: Bool, ascending: Bool = true, today: Date) -> [DistributionMonthRow] {
        let byMonth = data.netByMonth
        var foreign: [String: [String: Int64]] = [:]
        for c in data.all where c.currency != data.currency {
            for m in c.months { foreign[m.month, default: [:]][c.currency, default: 0] += m.amounts.netCents }
        }
        let average = { (cents: Int64, year: Int?) -> Int64? in
            let begun = DistributionData.monthsCovered(year: year, firstYear: data.years.first, today: today)
            return begun > 0 ? cents / Int64(begun) : nil
        }
        var rows = years.sorted(by: ascending ? { $0 < $1 } : { $0 > $1 }).map { y in
            let net = data.net(year: y)
            let others = Dictionary(data.otherCurrencies(y).map { ($0.currency, $0.netCents) }, uniquingKeysWith: +)
            return DistributionMonthRow(year: y, cents: net, average: average(net, y),
                                        months: (1...12).map { byMonth[DistributionData.monthKey(y, $0)] }, others: others,
                                        monthOthers: (1...12).map { foreign[DistributionData.monthKey(y, $0)] ?? [:] })
        }
        if total, rows.count > 1 {
            let net = rows.reduce(0) { $0 + $1.cents }
            let months = (0..<12).map { m in
                rows.compactMap { $0.months[m] }.reduce(nil as Int64?) { ($0 ?? 0) + $1 }
            }
            let others = rows.reduce(into: [String: Int64]()) { sum, row in sum.merge(row.others, uniquingKeysWith: +) }
            rows.append(DistributionMonthRow(year: nil, cents: net, average: average(net, nil), months: months, others: others))
        }
        return rows
    }
}

/// Change against the year before.
enum DistributionGrowth {
    /// The two spans compared: in the running year 1 January up to today against 1 January up to the
    /// same day a year earlier (29 February: the 28th), else the whole year against the whole year before.
    static func spans(year: Int, today: Date = Date()) -> (now: (from: String, to: String), before: (from: String, to: String), toDate: Bool) {
        let cal = DistributionData.calendar
        guard year == DistributionData.year(of: today) else {
            return (DistributionRange.bounds(year: year, today: today), DistributionRange.bounds(year: year - 1, today: today), false)
        }
        let yearAgo = cal.date(byAdding: .year, value: -1, to: today) ?? today
        return (("\(year)-01-01", DateText.iso(today)), ("\(year - 1)-01-01", DateText.iso(yearAgo)), true)
    }

    /// Net of the compared spans and the change in percent; nil without a payment before.
    static func make(now: Int64, before: Int64) -> (now: Int64, before: Int64, percent: Double)? {
        guard before > 0 else { return nil }
        return (now, before, (Double(now) / Double(before) - 1) * 100)
    }
}

/// Gross distributions of the last twelve months against today's value and cost of the positions (same currency).
struct DistributionYield: Equatable {
    var current: Double?
    var onCost: Double?

    static func make(grossCents: Int64, valueCents: Int64, costCents: Int64) -> Self {
        DistributionYield(current: valueCents > 0 && grossCents > 0 ? Double(grossCents) / Double(valueCents) * 100 : nil,
                          onCost: costCents > 0 && grossCents > 0 ? Double(grossCents) / Double(costCents) * 100 : nil)
    }

    /// Whether the positions stand for every depot whose payments are counted: a yield on the value of only
    /// some of them would be too high. A depot without positions passes only when it holds nothing; at a
    /// Stichtag it also must not have paid in the twelve months before, its value then being unknown.
    static func positionsCover(_ depots: [(id: Int64, balanceCents: Int64)], positions: [Int64: [ClassifiedAsset]],
                               transactions: [SecurityTransaction], stichtag: String?,
                               incomplete: Set<Int64> = []) -> Bool {
        // the Stichtag knows which depots' positions do not add up to their total
        guard !depots.contains(where: { incomplete.contains($0.id) }) else { return false }
        let window = stichtag.flatMap(DateText.date).map { DistributionRange.lastTwelveMonths(today: $0) }
        return depots.allSatisfy { d in
            if !(positions[d.id] ?? []).isEmpty { return true }
            guard d.balanceCents == 0 else { return false }
            guard let window else { return true }
            return !transactions.contains {
                $0.accountId == d.id && $0.direction == .dividend && $0.bookingDate >= window.from && $0.bookingDate <= window.to
            }
        }
    }

    /// Value and cost per security key (ISIN, else WKN, else name: the core's key). The cost is nil as
    /// soon as one of its positions has none: a yield on part of the cost would be too high.
    static func positions(_ assets: [ClassifiedAsset]) -> [String: (value: Int64, cost: Int64?)] {
        var out: [String: (value: Int64, cost: Int64?)] = [:]
        for a in assets {
            let h = a.holding
            let key = DistributionData.securityKey(isin: h.isin, wkn: h.wkn, name: h.name)
            let cost = HoldingFigures.gain(a)?.costCents
            let old = out[key] ?? (0, 0)
            out[key] = (old.value + h.valueCents, old.cost.flatMap { sum in cost.map { sum + $0 } })
        }
        return out
    }
}

/// One booked payment of a month, with the change of its amount per share against the year before.
struct DistributionPayment: Identifiable, Equatable {
    let id: Int64
    let transaction: SecurityTransaction
    /// Per share in the payment's currency, when the bank said or quantity allows it.
    let perShareCents: Int64?
    /// Change of the amount per share against the payment of the same security a year earlier.
    let changePercent: Double?
    var netCents: Int64 { transaction.netCents }

    static func key(_ t: SecurityTransaction) -> String { DistributionData.securityKey(isin: t.isin, wkn: t.wkn, name: t.name) }
    /// The name shown for the payment: its security's name, else its key.
    var title: String { Self.title(transaction) }
    static func title(_ t: SecurityTransaction) -> String { t.name.isEmpty ? key(t) : t.name }

    static func perShare(_ t: SecurityTransaction) -> Int64? {
        // gross by quantity first: a stored price may stem from the net amount and would not compare
        if t.quantity > 0 { return Int64((Double(t.valueCents) / t.quantity).rounded()) }
        return t.priceCents > 0 ? t.priceCents : nil
    }

    /// The payments of the period (`year`, nil: every year), in the order given.
    static func paid(_ transactions: [SecurityTransaction], year: Int?, today: Date) -> [SecurityTransaction] {
        let (from, to) = DistributionRange.bounds(year: year, today: today)
        return transactions.filter { $0.direction == .dividend && $0.bookingDate >= from && $0.bookingDate <= to }
    }

    /// The payments of `year` by month (1…12), every currency; months without one are missing.
    static func byMonth(year: Int, in transactions: [SecurityTransaction]) -> [Int: [SecurityTransaction]] {
        Dictionary(grouping: transactions.filter { $0.direction == .dividend && $0.bookingDate.hasPrefix("\(year)-") }) {
            Int($0.bookingDate.dropFirst(5).prefix(2)) ?? 0
        }
    }

    /// Payments of `month` (`YYYY-MM`) among `transactions`, those of a security together (`DistributionMonthLine`), by day.
    static func month(_ month: String, in transactions: [SecurityTransaction]) -> [DistributionPayment] {
        let paid = transactions.filter { $0.direction == .dividend && !$0.bookingDate.isEmpty }
        // one event per security, currency and day: the bookings of one depot add up (regular and special
        // payment), several depots paid the same per share; an amount known only net compares with net ones
        let events = Dictionary(grouping: paid) { "\(key($0))|\($0.currency)|\($0.netOnly)" }.mapValues { list in
            Dictionary(grouping: list, by: \.bookingDate).compactMapValues { day -> Int64? in
                Dictionary(grouping: day, by: \.accountId).values
                    .compactMap { depot in
                        let shares = depot.compactMap(perShare)
                        return shares.count == depot.count ? shares.reduce(0, +) : nil
                    }
                    .max()
            }
        }
        return DistributionMonthLine.make(paid.filter { $0.bookingDate.hasPrefix(month + "-") }).flatMap(\.payments).map { t in
            let days = events["\(key(t))|\(t.currency)|\(t.netOnly)"] ?? [:]
            let change: Double? = {
                guard let now = days[t.bookingDate], let date = DateText.date(t.bookingDate),
                      let target = DistributionData.calendar.date(byAdding: .year, value: -1, to: date) else { return nil }
                // the day closest to a year before, a month around it
                let earlier = days.keys.compactMap { d -> (day: String, distance: Int)? in
                    guard let e = DateText.date(d),
                          let n = DistributionData.calendar.dateComponents([.day], from: target, to: e).day,
                          abs(n) <= 30 else { return nil }
                    return (d, abs(n))
                }
                .min { $0.distance != $1.distance ? $0.distance < $1.distance : $0.day < $1.day }
                guard let earlier, let before = days[earlier.day], before > 0 else { return nil }
                return (Double(now) / Double(before) - 1) * 100
            }()
            return DistributionPayment(id: t.id, transaction: t, perShareCents: perShare(t), changePercent: change)
        }
    }
}

enum DistributionSortKey: String, CaseIterable {
    case name, rhythm, count, last, yield, onCost, share, net
}

struct DistributionSort: Equatable {
    var key = DistributionSortKey.net
    var ascending = false

    /// Header click: the same column flips, a new one starts with its natural direction.
    mutating func toggle(_ new: DistributionSortKey) {
        if key == new { ascending.toggle() } else { self = Self(key: new, ascending: new == .name || new == .rhythm) }
    }
}

/// One security of the period in one currency: a line of „Zahlungen › Je Wertpapier“.
struct DistributionSecurityRow: Identifiable, Equatable {
    let security: DistributionSecurity
    let currency: String
    /// The newest payment within the period.
    let last: SecurityTransaction?
    /// Only for the running year and every year: it is that of the last twelve months.
    let yield: DistributionYield
    /// Of the period's net sum in the page's currency, in percent; nil in another currency.
    let share: Double?
    var id: String { currency + "|" + security.key }
    var name: String { security.name.isEmpty ? security.key : security.name }

    /// The rows per currency, the page's first; `keys` (of a search) narrows them, the shares stay those of the whole.
    static func groups(_ data: DistributionData, year: Int?, today: Date, transactions: [SecurityTransaction],
                       positions: [String: (value: Int64, cost: Int64?)], showsYields: Bool,
                       keys: Set<String>? = nil) -> [(currency: String, rows: [DistributionSecurityRow])] {
        var newest: [String: SecurityTransaction] = [:]
        for t in DistributionPayment.paid(transactions, year: year, today: today) {
            let id = t.currency + "|" + DistributionPayment.key(t)
            if newest[id].map({ ($0.bookingDate, $0.id) < (t.bookingDate, t.id) }) ?? true { newest[id] = t }
        }
        let gross = Dictionary((data.primaryLastYear?.securities ?? []).map { ($0.key, $0.amounts.grossCents) }, uniquingKeysWith: +)
        return data.period(year).map { c in
            let own = c.currency == data.currency
            let rows = c.securities.map { s in
                let position = positions[s.key]
                return DistributionSecurityRow(
                    security: s, currency: c.currency, last: newest[c.currency + "|" + s.key],
                    yield: own && showsYields ? .make(grossCents: gross[s.key] ?? 0, valueCents: position?.value ?? 0, costCents: position?.cost ?? 0)
                        : DistributionYield(),
                    share: own && c.amounts.netCents > 0 ? Double(s.amounts.netCents) / Double(c.amounts.netCents) * 100 : nil)
            }
            return (c.currency, rows.filter { keys?.contains($0.id) ?? true })
        }.filter { !$0.rows.isEmpty }
    }

    /// Rows without a figure come last, whatever the direction; equal ones by name.
    static func sorted(_ rows: [DistributionSecurityRow], by sort: DistributionSort) -> [DistributionSecurityRow] {
        func byName(_ a: Self, _ b: Self) -> Bool { a.name.localizedStandardCompare(b.name) == .orderedAscending }
        func ordered<T: Comparable>(_ value: (Self) -> T?) -> [Self] {
            rows.sorted { a, b in
                switch (value(a), value(b)) {
                case let (x?, y?): x == y ? byName(a, b) : (sort.ascending ? x < y : x > y)
                case (_?, nil): true
                case (nil, _?): false
                case (nil, nil): byName(a, b)
                }
            }
        }
        return switch sort.key {
        case .name: rows.sorted { sort.ascending ? byName($0, $1) : byName($1, $0) }
        case .rhythm: ordered { $0.security.rhythm.order }
        case .count: ordered { $0.security.amounts.count }
        case .last: ordered { $0.last?.bookingDate }
        case .yield: ordered { $0.yield.current }
        case .onCost: ordered { $0.yield.onCost }
        case .share: ordered { $0.share }
        case .net: ordered { $0.security.amounts.netCents }
        }
    }

    /// "12 %", below half a percent "<1 %": never a zero for something that paid.
    static func shareText(_ share: Double?) -> String {
        guard let share else { return "–" }
        let text = { (v: Double) in (v / 100).formatted(.percent.precision(.fractionLength(0))) }
        return share > 0 && share < 0.5 ? "<\u{00A0}" + text(1) : text(share)
    }
}

extension DistributionRhythm {
    /// Most often first; nil: a single payment has none.
    var order: Int? {
        switch self {
        case .monthly: 0
        case .quarterly: 1
        case .semiAnnual: 2
        case .annual: 3
        case .irregular: 4
        case .unknown: nil
        }
    }

    /// The rhythm as a word; nil: a single payment has none.
    var adverb: String? {
        switch self {
        case .monthly: String(localized: "monatlich")
        case .quarterly: String(localized: "quartalsweise")
        case .semiAnnual: String(localized: "halbjährlich")
        case .annual: String(localized: "jährlich")
        case .irregular: String(localized: "unregelmäßig")
        case .unknown: nil
        }
    }

    /// "Bisher 3 Zahlungen (quartalsweise)": `running` while more may still be booked in the shown
    /// period, so the count of an unfinished year does not read as all of its rhythm. `rhythm` nil:
    /// the count alone (at a Stichtag).
    static func paymentsLine(_ count: Int, rhythm: DistributionRhythm?, running: Bool) -> String {
        var line = count == 1 ? String(localized: "1 Zahlung") : String(localized: "\(count) Zahlungen")
        if running { line = String(localized: "Bisher \(line)") }
        guard let adverb = rhythm?.adverb else { return line }
        return "\(line) (\(adverb))"
    }
}

/// What „Zahlungen › Einzeln“ sorts by.
enum DistributionPaymentKey: String, CaseIterable { case date, name, depot, net }

struct DistributionPaymentSort: Equatable {
    var key = DistributionPaymentKey.date
    var ascending = false

    mutating func toggle(_ new: DistributionPaymentKey) {
        if key == new { ascending.toggle() } else { self = Self(key: new, ascending: new == .name || new == .depot) }
    }

    /// Equal ones by day, the newest first. Amounts compare only within a currency, that of the page first.
    func sorted(_ payments: [SecurityTransaction], currency: String, depots: [Int64: String]) -> [SecurityTransaction] {
        let newer = { (a: SecurityTransaction, b: SecurityTransaction) in (a.bookingDate, a.id) > (b.bookingDate, b.id) }
        let texts = { (a: String, b: String) -> Bool? in
            let order = a.localizedStandardCompare(b)
            return order == .orderedSame ? nil : (order == .orderedAscending) == ascending
        }
        return payments.sorted { a, b in
            switch key {
            case .date: return ascending ? newer(b, a) : newer(a, b)
            case .name: return texts(DistributionPayment.title(a), DistributionPayment.title(b)) ?? newer(a, b)
            case .depot: return texts(depots[a.accountId] ?? "", depots[b.accountId] ?? "") ?? newer(a, b)
            case .net:
                if a.currency != b.currency { return a.currency == currency || (b.currency != currency && a.currency < b.currency) }
                return a.netCents == b.netCents ? newer(a, b) : (a.netCents < b.netCents) == ascending
            }
        }
    }
}
