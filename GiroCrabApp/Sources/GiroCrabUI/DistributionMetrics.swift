import SwiftUI
import GiroCrabCore

/// What the distributions view shows, computed from the core's summaries (`Vault.distributionSummary`),
/// the depots' activities and their positions. Only booked payments: nothing is estimated.
/// Sums never mix currencies (#569): charts, grid and figures are in euro, other currencies stand apart.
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
    var euroAll: DistributionCurrency? { all.first { $0.currency == "EUR" } }
    var euroPeriod: DistributionCurrency? { period.first { $0.currency == "EUR" } }
    var euroLastYear: DistributionCurrency? { lastYear.first { $0.currency == "EUR" } }
    /// Net in euro of the chosen year against the year before over the same span; nil without a payment before.
    var growth: (now: Int64, before: Int64, percent: Double)? {
        let net = { (c: [DistributionCurrency]) in c.first { $0.currency == "EUR" }?.amounts.netCents ?? 0 }
        return DistributionGrowth.make(now: net(spanNow), before: net(spanBefore))
    }
    /// Net of the period per other currency, for the "Zusätzlich" line.
    var otherCurrencies: [(currency: String, netCents: Int64)] {
        period.filter { $0.currency != "EUR" }.map { ($0.currency, $0.amounts.netCents) }
    }

    /// Years with a payment in euro, oldest first.
    var years: [Int] {
        Array(Set((euroAll?.months ?? []).compactMap { Int($0.month.prefix(4)) })).sorted()
    }

    /// Name of a security key, from its newest payment.
    func name(_ key: String) -> String {
        for c in all { if let s = c.securities.first(where: { $0.key == key }) { return s.name.isEmpty ? key : s.name } }
        return key
    }

    /// Net per month (`YYYY-MM`) in euro.
    var netByMonth: [String: Int64] {
        Dictionary((euroAll?.months ?? []).map { ($0.month, $0.amounts.netCents) }, uniquingKeysWith: +)
    }

    /// Net of a calendar year in euro, of its first `months` months.
    func net(year: Int, months: Int = 12) -> Int64 {
        let byMonth = netByMonth
        return (1...max(months, 1)).reduce(0) { $0 + (byMonth[Self.monthKey(year, $1)] ?? 0) }
    }

    /// `YYYY-MM`
    static func monthKey(_ year: Int, _ month: Int) -> String { String(format: "%04d-%02d", year, month) }

    /// Months of `year` that have begun: up to the current one in the running year, else all twelve.
    static func monthsBegun(year: Int, today: Date = Date()) -> Int {
        let cal = Calendar.current
        return year == cal.component(.year, from: today) ? cal.component(.month, from: today) : 12
    }

    /// Months begun in the period by `today`: of `year`, or with every year (nil) from January of `firstYear` on;
    /// zero for a year still to come or without payments at all.
    static func monthsCovered(year: Int?, firstYear: Int?, today: Date = Date()) -> Int {
        let now = Calendar.current.component(.year, from: today)
        guard let from = year ?? firstYear, from <= now else { return 0 }
        return (from...(year ?? now)).reduce(0) { $0 + monthsBegun(year: $1, today: today) }
    }

    /// The core's key of a security: ISIN, else WKN, else name.
    static func securityKey(isin: String, wkn: String, name: String) -> String {
        [isin, wkn, name].first { !$0.isEmpty } ?? ""
    }
}

enum DistributionRange {
    /// ISO bounds of a calendar year; nil = everything ("" for the core's open ends).
    static func bounds(year: Int?) -> (from: String, to: String) {
        guard let year else { return ("", "") }
        return ("\(year)-01-01", "\(year)-12-31")
    }

    static func lastTwelveMonths(today: Date = Date()) -> (from: String, to: String) {
        let from = Calendar.current.date(byAdding: .day, value: -364, to: today) ?? today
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

    static let restKey = "rest"
    /// Named series in the chart; the rest is folded.
    static let namedSeries = 5

    /// One bar per calendar year of `DistributionYears.span` (the newest five up to the running year), net in
    /// euro and stacked by security, with the keys that get their own colour (largest net over these years first).
    static func years(_ data: DistributionData, currentYear: Int) -> (bars: [DistributionBar], named: [String]) {
        let ids = DistributionYears.span(data, currentYear: currentYear).map(String.init)
        let shown = Set(ids)
        let cells = (data.euroAll?.cells ?? []).filter { shown.contains(String($0.month.prefix(4))) }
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

/// One bar of the months chart: a month of one year, net in euro.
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

    /// The newest five years up to the running year, from the year of the first payment at most; empty without payments.
    static func span(_ data: DistributionData, currentYear: Int) -> [Int] {
        guard let first = data.years.first, let last = data.years.last else { return [] }
        let end = max(last, currentYear)
        return Array(max(first, end - maxShown + 1)...end)
    }

    /// Shown in the months chart until the user picks others: the newest three.
    static func defaultShown(_ span: [Int]) -> Set<Int> { Set(span.suffix(3)) }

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
        let cal = Calendar.current
        guard year == cal.component(.year, from: today) else {
            return (DistributionRange.bounds(year: year), DistributionRange.bounds(year: year - 1), false)
        }
        let yearAgo = cal.date(byAdding: .year, value: -1, to: today) ?? today
        return (("\(year)-01-01", DateText.iso(today)), ("\(year - 1)-01-01", DateText.iso(yearAgo)), true)
    }

    /// Net in euro of the compared spans and the change in percent; nil without a payment before.
    static func make(now: Int64, before: Int64) -> (now: Int64, before: Int64, percent: Double)? {
        guard before > 0 else { return nil }
        return (now, before, (Double(now) / Double(before) - 1) * 100)
    }
}

/// Gross distributions of the last twelve months against today's value and cost of the positions (euro).
struct DistributionYield: Equatable {
    var current: Double?
    var onCost: Double?

    static func make(grossCents: Int64, valueCents: Int64, costCents: Int64) -> Self {
        DistributionYield(current: valueCents > 0 && grossCents > 0 ? Double(grossCents) / Double(valueCents) * 100 : nil,
                          onCost: costCents > 0 && grossCents > 0 ? Double(grossCents) / Double(costCents) * 100 : nil)
    }

    /// Value and cost per security key (ISIN, else WKN, else name: the core's key).
    static func positions(_ assets: [ClassifiedAsset]) -> [String: (value: Int64, cost: Int64)] {
        var out: [String: (value: Int64, cost: Int64)] = [:]
        for a in assets {
            let h = a.holding
            let key = DistributionData.securityKey(isin: h.isin, wkn: h.wkn, name: h.name)
            let cost = HoldingFigures.gain(a)?.costCents ?? 0
            let old = out[key] ?? (0, 0)
            out[key] = (old.value + h.valueCents, old.cost + cost)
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
        if t.priceCents > 0 { return t.priceCents }
        guard t.quantity > 0 else { return nil }
        return Int64((Double(t.valueCents) / t.quantity).rounded())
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
        return paid.filter { $0.bookingDate.hasPrefix(month + "-") }.map { t in
            let share = perShare(t)
            let earlier = paid.first { e in
                guard key(e) == key(t), e.currency == t.currency,
                      let a = DateText.date(e.bookingDate), let b = DateText.date(t.bookingDate) else { return false }
                let days = Calendar.current.dateComponents([.day], from: a, to: b).day ?? 0
                return (335...395).contains(days)
            }
            let change: Double? = {
                guard let share, let earlier, let before = perShare(earlier), before > 0 else { return nil }
                return (Double(share) / Double(before) - 1) * 100
            }()
            return DistributionPayment(id: t.id, transaction: t, perShareCents: share, changePercent: change)
        }
        .sorted { $0.netCents != $1.netCents ? $0.netCents > $1.netCents : $0.transaction.name < $1.transaction.name }
    }
}

extension DistributionRhythm {
    var title: String {
        switch self {
        case .monthly: String(localized: "Monatlich")
        case .quarterly: String(localized: "Vierteljährlich")
        case .semiAnnual: String(localized: "Halbjährlich")
        case .annual: String(localized: "Jährlich")
        case .irregular: String(localized: "Unregelmäßig")
        case .unknown: String(localized: "Erst eine Zahlung")
        }
    }
}
