import Foundation
import GiroCrabCore

#if os(macOS)

/// The shared time axis of the "Datenlage" sheet: every timeline of every depot uses the same
/// start (the earliest first day of any depot or position) and end (today), so the rows can be compared.
struct CoverageAxis: Equatable {
    let start: Date
    let end: Date

    init?(_ depots: [DepotCoverage]) {
        // a position can start before the first depot total (its rows come without a total)
        let firsts = depots.flatMap { [$0.firstDate] + $0.positions.map(\.firstDate) }.compactMap { DateText.date($0) }
        guard let start = firsts.min(), let today = depots.lazy.compactMap({ DateText.date($0.today) }).first
        else { return nil }
        // a depot whose last day is after "today" (clock skew) still fits
        let lasts = depots.compactMap { DateText.date($0.lastDate) }
        self.start = start
        self.end = max(today, lasts.max() ?? today)
    }

    var startText: String { DateText.iso(start) }
    var endText: String { DateText.iso(end) }

    /// Position of `day` (`yyyy-MM-dd`) on the axis, 0 … 1; days outside are clamped.
    func fraction(_ day: String) -> Double {
        guard let d = DateText.date(day) else { return 0 }
        let total = end.timeIntervalSince(start)
        guard total > 0 else { return 0 }
        return min(1, max(0, d.timeIntervalSince(start) / total))
    }
}

/// Texts of the coverage sheet; the gap rule itself lives in the core only.
enum DepotCoverageText {
    static func gapCount(_ n: Int) -> String {
        n == 1 ? String(localized: "1 Lücke") : String(localized: "\(n) Lücken")
    }

    static func range(_ from: String, _ to: String) -> String {
        from == to ? DateText.medium(from) : "\(DateText.medium(from)) – \(DateText.medium(to))"
    }

    static func gap(_ g: DepotGapInfo) -> String {
        let days = g.missingDays == 1 ? String(localized: "1 Tag fehlt")
            : g.crypto ? String(localized: "\(Int(g.missingDays)) Tage fehlen") : String(localized: "\(Int(g.missingDays)) Werktage fehlen")
        return "\(range(g.from, g.to)) · \(days)"
    }

    /// One line under the depot's name.
    static func summary(_ d: DepotCoverage) -> String {
        if d.balanceOnly { return String(localized: "Nur der gemeldete Saldo, kein Verlauf") }
        if d.sources.isEmpty { return String(localized: "Noch keine Depotwerte, nur Positionen") }
        let span = range(d.firstDate, d.lastDate)
        let gaps = d.gaps.isEmpty ? String(localized: "keine Lücken") : gapCount(d.gaps.count)
        return "\(span) · \(gaps)"
    }

    static func sourceTitle(_ source: String) -> String {
        switch source {
        case "fetch": String(localized: "Abruf")
        case "import": String(localized: "Import")
        case "prices": String(localized: "Berechnet")
        default: source
        }
    }

    /// "120 Tage · 3 mit Abrufdatum angenommen · 11 auch im Import"
    static func sourceDetail(_ s: SourceCoverage) -> String {
        if s.source == "prices" {
            return String(localized: "\(Int(s.days)) Tage · Tageskurs × heutige Menge")
        }
        var parts = [String(localized: "\(Int(s.days)) Tage")]
        if s.assumedDays > 0 { parts.append(String(localized: "\(Int(s.assumedDays)) mit dem Abruftag als Datum angenommen")) }
        if s.overlapDays > 0 {
            parts.append(s.source == "fetch"
                ? String(localized: "\(Int(s.overlapDays)) auch im Import")
                : String(localized: "\(Int(s.overlapDays)) auch im Abruf"))
        }
        return parts.joined(separator: " · ")
    }

    static func position(_ p: PositionCoverage) -> String {
        var parts = [String(localized: "\(Int(p.days)) Tage")]
        if !p.gaps.isEmpty { parts.append(gapCount(p.gaps.count)) }
        if p.stale { parts.append(String(localized: "Letzter Wert veraltet")) }
        return parts.joined(separator: " · ")
    }

    static func ended(_ p: PositionCoverage) -> String {
        p.sold
            ? String(localized: "verkauft am \(DateText.medium(p.lastDate))")
            : String(localized: "zuletzt gemeldet am \(DateText.medium(p.lastDate))")
    }
}

/// A gap with the depot's rule attached (a crypto depot counts calendar days).
struct DepotGapInfo {
    let from: String
    let to: String
    let missingDays: UInt32
    let crypto: Bool

    init(_ g: CoverageGap, crypto: Bool) {
        from = g.from
        to = g.to
        missingDays = g.missingDays
        self.crypto = crypto
    }
}

/// Loads the coverage of the depots the sheet shows.
@MainActor @Observable
final class DepotHistoryCoverageModel {
    enum Load {
        case loading
        case failed(String)
        case loaded([DepotCoverage])
    }

    private(set) var load = Load.loading
    /// The newest request: an older one (a retry, a reload that was overtaken) publishes nothing.
    private var generation = 0

    /// `showsProgress: false` keeps the shown depots while the new data loads (after a backfill).
    func reload(model: AppModel, accountIds: [Int64], showsProgress: Bool = true) async {
        generation += 1
        let mine = generation
        if showsProgress { load = .loading }
        do {
            let result = try await model.vaultOffMain { try $0.depotHistoryCoverage(accountIds: accountIds) }
            // nil: locked or swapped meanwhile
            guard !Task.isCancelled, mine == generation, let result else { return }
            load = .loaded(result)
        } catch {
            guard !Task.isCancelled, mine == generation else { return }
            load = .failed(describe(error))
        }
    }
}
#endif
