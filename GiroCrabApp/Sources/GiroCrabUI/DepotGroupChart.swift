import SwiftUI
import GiroCrabCore

/// Header chart of a group (folder, bank, own group) that holds only securities depots
/// (design: `docs/DEPOT_UND_VERMOEGEN_UI.md`). The balance walked back from bookings is flat for a depot
/// without bookings (one bar, one point), so this shows the depots' value history instead, cut to the
/// period of the header's menu like the depot view.
struct DepotGroupChart: View {
    @Environment(AppModel.self) private var model
    let ids: [Int64]
    @State private var load: Load?
    /// A retry after a failed load: part of the load key, so the same depots load again.
    @State private var attempt = 0
    @AppStorage(BalanceChartStyle.defaultsKey) private var chartStyle: BalanceChartStyle = .line
    @Environment(\.reportRedaction) private var redaction
    /// The day values of the bars, built once per load and period, not on every redraw.
    @State private var daily = DailyCache()

    /// Filled while the body is evaluated (a reference type, so no state change), keyed on the
    /// load and the period it was built from, like `BalanceChart.Prepared`.
    private final class DailyCache {
        var key = ""
        var values: [DailyBalance] = []
    }

    /// What a load produced, tagged with the key it was loaded for: after a switch to another folder the
    /// old values are never shown under the new one while its own load runs.
    private enum Load {
        case loaded(key: String, points: [DepotValuePoint])
        case failed(key: String, message: String)
    }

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

    /// The chart types of the header for the shown selection: a folder of only depots has no pie.
    @MainActor static func chartStyles(_ model: AppModel) -> [BalanceChartStyle] {
        depotIDs(model) == nil ? BalanceChartStyle.allCases : [.line, .bars]
    }

    private var currencies: [String] { ids.compactMap { model.account(for: $0)?.currency } }

    private var currency: String { DepotValueHistory.chartCurrency(currencies) }

    /// The core sums several depots only in euros (`Vault.depotValueHistory`); one depot keeps its own currency.
    private var summedIDs: [Int64] {
        ids.count == 1 ? ids : ids.filter { model.account(for: $0)?.currency == "EUR" }
    }

    /// A new value, a sync, a classification, a merge or a retry reloads; the period only cuts what is shown.
    private var loadKey: String {
        let values = ids.map { id in
            model.account(for: id).map { "\(id):\($0.balanceCents):\($0.balanceDate)" } ?? "\(id)"
        }.joined(separator: ",")
        return "\(values)|\(model.assetClassificationVersion)|\(model.vaultRevision)|\(attempt)"
    }

    var body: some View {
        let key = loadKey
        Group {
            switch load {
            case .loaded(key, let history)?:
                if summedIDs.isEmpty {
                    note(String(localized: "Kein gemeinsamer Verlauf: nur Depots in Euro werden zusammengerechnet"))
                } else if history.isEmpty {
                    note(String(localized: "Noch kein Verlauf: der Wert wird ab dem ersten Abruf festgehalten"))
                } else {
                    VStack(alignment: .leading, spacing: 2) {
                        chart(history)
                        if let excluded = DepotValueHistory.excludedNote(currencies) {
                            Label(excluded, systemImage: "dollarsign.circle")
                                .appFont(.caption2, weight: .semibold).foregroundStyle(Theme.warning)
                        }
                    }
                }
            case .failed(key, let message)?:
                HStack(spacing: 8) {
                    Label("Verlauf konnte nicht geladen werden", systemImage: "exclamationmark.triangle")
                        .appFont(.caption, weight: .semibold).foregroundStyle(Theme.warning)
                        .help(redaction.masking(message))
                    Button("Erneut versuchen") { attempt += 1 }
                        .buttonStyle(.borderless).appFont(.caption)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            default:
                Color.clear // this selection's own load is still running
            }
        }
        .task(id: key) {
            let ids = summedIDs
            guard !ids.isEmpty else { load = .loaded(key: key, points: []); return }
            let days = DepotValueHistory.lookbackDays
            do {
                // nil: the vault was locked or swapped meanwhile; its next state loads again
                guard let result = try await model.vaultOffMain({ try $0.depotValueHistory(accountIds: ids, days: days) }) else { return }
                guard !Task.isCancelled else { return }
                load = .loaded(key: key, points: result)
                // new points under the same key (e.g. a new day after midnight): rebuild the bars
                daily.key = ""
            } catch {
                guard !Task.isCancelled else { return }
                load = .failed(key: key, message: error.localizedDescription)
            }
        }
    }

    /// The day values for the bars of `points` (the shown period of the current load).
    private func dailyValues(_ points: [DepotValuePoint], period: (String?, String?)) -> [DailyBalance] {
        let key = "\(loadKey)|\(period.0 ?? "")|\(period.1 ?? "")"
        if daily.key != key {
            daily.values = Self.dailyValues(points)
            daily.key = key
        }
        return daily.values
    }

    @ViewBuilder
    private func chart(_ history: [DepotValuePoint]) -> some View {
        let (from, to) = model.depotPeriodRange
        let points = DepotValueHistory.points(history, from: from, to: to)
        if points.isEmpty {
            note(String(localized: "Keine Bewertungen im gewählten Zeitraum"))
        } else if points.count == 1, let only = points.first {
            Text("Nur eine Bewertung: \(DateText.medium(only.date)) · \(Money.format(only.valueCents, currency: currency))")
                .sensitive(.amounts)
                .appFont(.caption).foregroundStyle(Theme.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        } else if chartStyle == .bars {
            // the value of each day (carried until the next valuation), so a bar is the average value;
            // the bar chart brings its own right-click menu (line / bars)
            let days = dailyValues(points, period: (from, to))
            BalanceChart(points: days, currency: currency)
                .sensitive(.amounts)
                // the bar width menu next to the chart resolves „Auto“ from the same days
                .preference(key: DepotChartDayCount.self, value: days.count)
        } else {
            let period = from.flatMap { DateText.parseISODay($0) }.map { start in
                start...(to.flatMap { DateText.parseISODay($0) } ?? Date())
            }
            DepotValueChart(points: points, currency: currency, period: period)
                .sensitive(.amounts)
                .contextMenu { ChartStyleInlinePicker(styles: [.line, .bars]) }
        }
    }

    /// The valuations as one value per day from the first to the last valuation: a value holds until
    /// the next one (like the step line), so the bars average real days, not valuation dates. A day
    /// without any known value (`coveredDepots == 0`, sent as 0) is left out, not counted as 0.
    static func dailyValues(_ points: [DepotValuePoint]) -> [DailyBalance] {
        guard let first = points.first, let last = points.last,
              var day = DateText.parseISODay(first.date), let end = DateText.parseISODay(last.date) else { return [] }
        let cal = Calendar.current
        var out: [DailyBalance] = []
        var next = 0
        var value: Int64?
        while day <= end {
            let iso = DateText.iso(day)
            while next < points.count, points[next].date <= iso {
                value = points[next].coveredDepots > 0 ? points[next].valueCents : nil
                next += 1
            }
            if let value { out.append(DailyBalance(date: iso, balanceCents: value)) }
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

/// Day count behind the bars of `DepotGroupChart`: the header's bar width menu resolves „Auto“ from it,
/// not from the booking balance history, so the menu names the width that is drawn.
struct DepotChartDayCount: PreferenceKey {
    static let defaultValue: Int? = nil
    static func reduce(value: inout Int?, nextValue: () -> Int?) {
        value = nextValue() ?? value
    }
}
