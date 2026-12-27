import SwiftUI
import GiroCrabCore

/// What the distributions view shows, computed from the core's summaries (`Vault.distributionSummary`),
/// the depots' activities and their positions. Only booked payments: nothing is estimated.
/// Sums never mix currencies (#569): charts, grid and figures are in one currency (euro; the other one
/// when nothing was paid in euro), the others stand apart.
struct DistributionData: Equatable {
    /// Every payment of the shown depots.
    var all: [DistributionCurrency] = []
    /// The chosen year (or everything).
    var period: [DistributionCurrency] = []
    /// The last twelve months up to today.
    var lastYear: [DistributionCurrency] = []
    /// The chosen year and the year before over the same span (`DistributionGrowth.spans`); empty with every year.
    var spanNow: [DistributionCurrency] = []
    var spanBefore: [DistributionCurrency] = []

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
    var primaryPeriod: DistributionCurrency? { primary(period) }
    var primaryLastYear: DistributionCurrency? { primary(lastYear) }
    /// Net of the chosen year against the year before over the same span; nil without a payment before.
    var growth: (now: Int64, before: Int64, percent: Double)? {
        let net = { (c: [DistributionCurrency]) in primary(c)?.amounts.netCents ?? 0 }
        return DistributionGrowth.make(now: net(spanNow), before: net(spanBefore))
    }
    /// Net of the period per other currency, for the "Zusätzlich" line.
    var otherCurrencies: [(currency: String, netCents: Int64)] {
        period.filter { $0.currency != currency }.map { ($0.currency, $0.amounts.netCents) }
    }
    /// Net per year of every other currency, oldest year first.
    var otherCurrencyYears: [(currency: String, years: [(year: String, netCents: Int64)])] {
        all.filter { $0.currency != currency }.map { c in
            let byYear = Dictionary(grouping: c.months) { String($0.month.prefix(4)) }
            return (c.currency, byYear.keys.sorted().map { y in (y, byYear[y]!.reduce(0) { $0 + $1.amounts.netCents }) })
        }
    }

    /// Years with a payment in any currency, oldest first.
    var years: [Int] {
        Array(Set(all.flatMap(\.months).compactMap { Int($0.month.prefix(4)) })).sorted()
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

    /// The payments whose security matches the search by name, ISIN or WKN; all of them without a search.
    static func matching(_ transactions: [SecurityTransaction], query: String) -> [SecurityTransaction] {
        transactions.filter { DepotMetrics.matches(query: query, name: $0.name, isin: $0.isin, wkn: $0.wkn) }
    }

    /// Net per month (`YYYY-MM`) in `currency`.
    var netByMonth: [String: Int64] {
        Dictionary((primaryAll?.months ?? []).map { ($0.month, $0.amounts.netCents) }, uniquingKeysWith: +)
    }

    /// Net of a calendar year in `currency`, of its first `months` months.
    func net(year: Int, months: Int = 12) -> Int64 {
        let byMonth = netByMonth
        return (1...max(months, 1)).reduce(0) { $0 + (byMonth[Self.monthKey(year, $1)] ?? 0) }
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

/// One year of the main chart, its parts stacked by security.
struct DistributionBar: Identifiable, Equatable {
    struct Part: Identifiable, Equatable {
        /// Security key, or `DistributionBar.restKey`.
        let id: String
        let cents: Int64
    }
    /// `YYYY`
    let id: String
    let parts: [Part]
    var totalCents: Int64 { parts.reduce(0) { $0 + $1.cents } }

    static let restKey = "\u{1}rest"
    /// Named series in the chart; the rest is folded.
    static let namedSeries = 5

    /// One bar per calendar year of `DistributionYears.span`, net in the page's currency and stacked by security, with the keys that get their own colour (largest net over these years first).
    static func years(_ data: DistributionData, currentYear: Int, chosen: Int? = nil) -> (bars: [DistributionBar], named: [String]) {
        let ids = DistributionYears.span(data, currentYear: currentYear, chosen: chosen).map(String.init)
        let shown = Set(ids)
        let cells = (data.primaryAll?.cells ?? []).filter { shown.contains(String($0.month.prefix(4))) }
        var byKey: [String: Int64] = [:]
        for c in cells { byKey[c.securityKey, default: 0] += c.amounts.netCents }
        let named = byKey.sorted { $0.value != $1.value ? $0.value > $1.value : $0.key < $1.key }
            .prefix(namedSeries).map(\.key)
        let namedSet = Set(named)
        var sums: [String: [String: Int64]] = [:]
        for c in cells {
            let key = namedSet.contains(c.securityKey) ? c.securityKey : restKey
            sums[String(c.month.prefix(4)), default: [:]][key, default: 0] += c.amounts.netCents
        }
        let order = named + [restKey]
        let bars = ids.map { id in
            DistributionBar(id: id, parts: order.compactMap { k in sums[id]?[k].map { Part(id: k, cents: $0) } })
        }
        return (bars, named)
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
}

/// The years of the charts and the colour of each in the months chart.
enum DistributionYears {
    /// The most years the charts and the table show.
    static let maxShown = 5

    /// Five years at most, from the year of the first payment on: up to the running year, or up to the last
    /// payment when that is so long ago that only empty years would show. A chosen year with payments before
    /// them moves the window back to it. Empty without payments.
    static func span(_ data: DistributionData, currentYear: Int, chosen: Int? = nil) -> [Int] {
        guard let first = data.years.first, let last = data.years.last else { return [] }
        var end = currentYear - last < maxShown ? max(last, currentYear) : last
        var start = max(first, end - maxShown + 1)
        if let chosen, chosen < start, data.years.contains(chosen) {
            start = chosen
            end = min(end, chosen + maxShown - 1)
        }
        return Array(start...end)
    }

    /// Shown in the months chart until the user picks others: the newest three.
    static func defaultShown(_ span: [Int]) -> Set<Int> { Set(span.suffix(3)) }

    /// The years drawn in the months chart: the picked ones that `span` holds, else the default ones,
    /// and a chosen year always.
    static func shown(pick: Set<Int>?, span: [Int], chosen: Int?) -> Set<Int> {
        var shown = (pick ?? defaultShown(span)).intersection(span)
        if shown.isEmpty { shown = defaultShown(span) }
        if let chosen, span.contains(chosen) { shown.insert(chosen) }
        return shown
    }

    /// Cool hues of the app palette, newest year first; a year keeps its colour while others are switched on or off.
    static func color(_ year: Int, newest: Int) -> Color {
        hues[max(0, newest - year) % hues.count]
    }

    private static let hues: [Color] = [
        Color(light: "#2F6FDB", dark: "#6EA0F5"), Color(light: "#0E8FA8", dark: "#5CC6DB"),
        Color(light: "#1F7A5C", dark: "#5EC79F"), Color(light: "#7C9A2D", dark: "#A9C95C"),
        Color(light: "#5B6B7C", dark: "#9AA8B6"), Color(light: "#B0568F", dark: "#DB8FC0"),
    ]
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
    var netCents: Int64 { transaction.valueCents - transaction.taxesCents - transaction.feesCents }

    static func key(_ t: SecurityTransaction) -> String { DistributionData.securityKey(isin: t.isin, wkn: t.wkn, name: t.name) }
    /// The name shown for the payment: its security's name, else its key.
    var title: String { transaction.name.isEmpty ? Self.key(transaction) : transaction.name }

    static func perShare(_ t: SecurityTransaction) -> Int64? {
        // gross by quantity first: a stored price may stem from the net amount and would not compare
        if t.quantity > 0 { return Int64((Double(t.valueCents) / t.quantity).rounded()) }
        return t.priceCents > 0 ? t.priceCents : nil
    }

    /// The payments of `year` by month (1…12), every currency, largest net first; months without one are missing.
    static func byMonth(year: Int, in transactions: [SecurityTransaction]) -> [Int: [SecurityTransaction]] {
        let prefix = "\(year)-"
        let paid = transactions.filter { $0.direction == .dividend && $0.bookingDate.hasPrefix(prefix) }
        let net = { (t: SecurityTransaction) in t.valueCents - t.taxesCents - t.feesCents }
        return Dictionary(grouping: paid) { Int($0.bookingDate.dropFirst(5).prefix(2)) ?? 0 }
            .mapValues { $0.sorted { net($0) != net($1) ? net($0) > net($1) : $0.name < $1.name } }
    }

    /// Payments of `month` (`YYYY-MM`) among `transactions`, largest net first.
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
        return paid.filter { $0.bookingDate.hasPrefix(month + "-") }.map { t in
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
        .sorted { $0.netCents != $1.netCents ? $0.netCents > $1.netCents : $0.transaction.name < $1.transaction.name }
    }
}

extension DistributionRhythm {
    /// The rhythm in brackets behind a number of payments; nil: a single payment has none.
    private var adverb: String? {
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
