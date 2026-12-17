import SwiftUI
import GiroCrabCore

/// Header chart of a group (folder, bank, own group) that holds only securities depots
/// (design: `docs/DEPOT_UND_VERMOEGEN_UI.md`). The balance walked back from bookings is flat for a depot
/// without bookings (one bar, one point), so this shows the depots' value history instead, cut to the
/// period of the header's menu like the depot view.
struct DepotGroupChart: View {
    @Environment(AppModel.self) private var model
    let ids: [Int64]
    @State private var history: [DepotValuePoint] = []
    @State private var loaded = false
    @AppStorage(BalanceChartStyle.defaultsKey) private var chartStyle: BalanceChartStyle = .line

    /// The securities depots behind the header chart when the selection is a group of only those; nil otherwise.
    @MainActor static func depotIDs(_ model: AppModel) -> [Int64]? {
        switch model.shownSelection {
        case .group, .bank, .userGroup: break
        default: return nil
        }
        let ids = model.headerChartAccountIDs.filter { $0 >= 0 }
        guard !ids.isEmpty, ids.allSatisfy({ model.depotKind(of: $0) == .securities }) else { return nil }
        return ids
    }

    private var currency: String {
        DepotValueHistory.chartCurrency(ids.compactMap { model.account(for: $0)?.currency })
    }

    /// A new value, a sync, a classification or a merge reloads; the period only cuts what is shown.
    private var loadKey: String {
        let values = ids.map { id in
            model.account(for: id).map { "\(id):\($0.balanceCents):\($0.balanceDate)" } ?? "\(id)"
        }.joined(separator: ",")
        return "\(values)|\(model.assetClassificationVersion)|\(model.vaultRevision)"
    }

    var body: some View {
        let (from, to) = model.depotPeriodRange
        let points = DepotValueHistory.points(history, from: from, to: to)
        Group {
            if !loaded {
                Color.clear
            } else if history.isEmpty {
                note(String(localized: "Noch kein Verlauf: der Wert wird ab dem ersten Abruf festgehalten"))
            } else if points.isEmpty {
                note(String(localized: "Keine Bewertungen im gewählten Zeitraum"))
            } else if points.count == 1, let only = points.first {
                Text("Nur eine Bewertung: \(DateText.medium(only.date)) · \(Money.format(only.valueCents, currency: currency))")
                    .sensitive(.amounts)
                    .appFont(.caption).foregroundStyle(Theme.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            } else {
                let period = from.flatMap { DateText.parseISODay($0) }.map { start in
                    start...(to.flatMap { DateText.parseISODay($0) } ?? Date())
                }
                if chartStyle == .bars {
                    // the value of each day (carried until the next valuation), so a bar is the average value
                    BalanceChart(points: Self.dailyValues(points), currency: currency)
                        .sensitive(.amounts)
                } else {
                    DepotValueChart(points: points, currency: currency, period: period).sensitive(.amounts)
                }
            }
        }
        .task(id: loadKey) {
            let days = DepotValueHistory.lookbackDays
            let ids = ids
            let result = try? await model.vaultOffMain { try $0.depotValueHistory(accountIds: ids, days: days) }
            guard !Task.isCancelled else { return }
            history = result ?? []
            loaded = true
        }
    }

    /// The valuations as one value per day from the first to the last valuation: a value holds until
    /// the next one (like the step line), so the bars average real days, not valuation dates.
    static func dailyValues(_ points: [DepotValuePoint]) -> [DailyBalance] {
        guard let first = points.first, let last = points.last,
              var day = DateText.parseISODay(first.date), let end = DateText.parseISODay(last.date) else { return [] }
        let cal = Calendar.current
        var out: [DailyBalance] = []
        var next = 0
        var value = first.valueCents
        while day <= end {
            let iso = DateText.iso(day)
            while next < points.count, points[next].date <= iso { value = points[next].valueCents; next += 1 }
            out.append(DailyBalance(date: iso, balanceCents: value))
            guard let following = cal.date(byAdding: .day, value: 1, to: day) else { break }
            day = following
        }
        return out
    }

    private func note(_ text: String) -> some View {
        Text(text).appFont(.caption).foregroundStyle(Theme.secondary)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
    }
}
