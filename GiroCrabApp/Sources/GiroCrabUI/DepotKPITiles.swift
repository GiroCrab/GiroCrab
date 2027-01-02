import SwiftUI
import GiroCrabCore

/// One figure of a holdings view, a column of the `DepotFigureRow`. A missing figure says so; it is never shown as 0.
struct DepotMetricTile {
    let title: LocalizedStringResource
    let value: String?
    let detail: String?
    let tint: BandText
    let help: String
    /// What `DepotFigureRow` says below the figures: what the figure leaves out, or why it is missing.
    var note: String?
    /// A sum over the chosen period, not over today's holdings.
    var ofPeriod = false
    /// `DepotFigureRow` shows it behind its info button only: few figures in the row.
    var inInfo = false
    /// Opens the view behind the figure (the distributions tile opens the distributions).
    var action: (() -> Void)?
}

/// The figures of the holdings views, built from finished data so the depot, the Sachwerte
/// account and the wealth tabs show the same figures the same way.
enum DepotKPIs {
    private static func otherCurrencyNote(_ count: Int) -> String? {
        count > 0 ? String(localized: "\(count) in Fremdwährung nicht enthalten") : nil
    }

    private static func note(_ parts: String?...) -> String? {
        let known = parts.compactMap { $0 }
        return known.isEmpty ? nil : known.joined(separator: ", ")
    }

    /// Unrealized P&L and day change of the current holdings; distributions and costs of the period.
    /// „+1.234,56 € unrealisiert (+7,5 %)“ under a depot's value on the header band; nil without cost data.
    static func gainLine(_ assets: [ClassifiedAsset], currency: String) -> String? {
        guard let gain = DepotMetrics.unrealized(assets) else { return nil }
        let amount = Money.signed(gain.amountCents, currency: currency)
        let line = String(localized: "\(amount) unrealisiert")
        let withPercent = gain.percent.map { "\(line) (\(DepotFormat.percent($0, signed: true)))" } ?? line
        return DepotFormat.coverage(gain).map { "\(withPercent) · \($0)" } ?? withPercent
    }

    static func securities(assets: [ClassifiedAsset], transactions: [SecurityTransaction], currency: String,
                           periodTitle period: String, from: String?, to: String?,
                           showDistributions: (() -> Void)? = nil) -> [DepotMetricTile] {
        let totals = SecurityActivityTotals.make(transactions, currency: currency, from: from, to: to)
        let unrealized = DepotMetrics.unrealized(assets)
        let day = DepotMetrics.dayChange(assets.map(\.holding))
        let cost = { (title: LocalizedStringResource, cents: Int64) in
            DepotMetricTile(
                title: title,
                value: totals.isEmpty ? nil : Money.format(-cents, currency: currency),
                detail: nil,
                tint: cents > 0 ? .negative : .text,
                help: String(localized: "Gebühren und Steuern aus den erfassten Wertpapieraktivitäten, eigene Zeilen und eingebettete Beträge ohne Doppelzählung. Fehlende Einträge bedeuten nicht, dass keine Kosten anfielen."),
                note: [String(localized: "Zeitraum: \(period)"), otherCurrencyNote(totals.otherCurrencyCount),
                       totals.netDistributionsCents != totals.distributionsCents
                           ? String(localized: "Abzüge der Ausschüttungen sind bei Gebühren und Steuern mitgezählt") : nil].compactMap { $0 }.joined(separator: " · "),
                ofPeriod: true, inInfo: true)
        }
        return [
            DepotMetricTile(
                title: "Unrealisierte GuV",
                value: unrealized.map { Money.signed($0.amountCents, currency: currency) },
                detail: unrealized?.percent.map { DepotFormat.percent($0, signed: true) },
                tint: unrealized.map { BandText.amount($0.amountCents) } ?? .text,
                help: String(localized: "Bewertung des aktuellen Bestands gegenüber dem Einstand, nicht realisiert und unabhängig vom Zeitraum. Bankwert, sonst aus dem Einstandskurs berechnet."),
                note: unrealized == nil ? String(localized: "Keine Einstandsdaten geliefert")
                    : note(unrealized.flatMap(DepotFormat.coverage), (unrealized?.calculated ?? 0) > 0 ? String(localized: "teils berechnet") : nil)),
            DepotMetricTile(
                title: "Tagesveränderung",
                value: day.map { Money.signed($0.amountCents, currency: currency) },
                detail: day?.percent.map { DepotFormat.percent($0, signed: true) },
                tint: day.map { BandText.amount($0.amountCents) } ?? .text,
                help: String(localized: "Aus den Vortageswerten der Bank. Käufe und Verkäufe von heute sind nicht herausgerechnet."),
                note: day == nil ? String(localized: "Keine Vortagswerte geliefert") : day.flatMap(DepotFormat.coverage)),
            DepotMetricTile(
                title: "Ausschüttungen",
                value: totals.isEmpty ? nil : Money.format(totals.netDistributionsCents, currency: currency),
                detail: totals.isEmpty ? nil : "\(String(localized: "netto")) · \(DistributionsView.payments(totals.distributionCount))",
                tint: .inflow,
                help: String(localized: "Zeitraum: \(period)") + ". " + String(localized: "Summe der erfassten Ausschüttungen nach Abzug ihrer Steuern und Gebühren. Gilt für den gewählten Zeitraum, nicht für den Bestand. Fehlende Einträge bedeuten nicht, dass es keine Ausschüttungen gab."),
                note: note(totals.isEmpty ? String(localized: "Keine Aktivitäten im Zeitraum erfasst") : nil, otherCurrencyNote(totals.otherCurrencyDistributionCount)),
                ofPeriod: true,
                action: showDistributions),
            cost("Gebühren", totals.feesCents),
            cost("Steuern", totals.taxesCents),
        ]
    }

    /// The Sachwerte figures from the items themselves: gains by purchase data, the day change of the
    /// automatically priced items from yesterday's price of one piece (`previousUnits`, item id).
    static func tangibles(items: [AssetItem], previousUnits: [Int64: Int64], currency: String) -> [DepotMetricTile] {
        let held = items.filter { !$0.sold }
        let rows = held.map { item -> (value: Int64, gain: (cents: Int64, percent: Double)?, day: Int64?) in
            (item.holding.valueCents, WealthView.tangibleGain(item),
             WealthView.tangibleDayChange(item, previousUnitCents: previousUnits[item.id]))
        }
        return tangibles(
            valueCents: rows.reduce(0) { $0 + $1.value }, count: rows.count,
            gains: rows.map { r in r.gain.map { HoldingFigures.Gain(cents: $0.cents, costCents: r.value - $0.cents, reported: false) } },
            days: rows.compactMap { r in r.day.map { HoldingFigures.Day(cents: $0, previousValueCents: r.value - $0) } },
            automaticCount: held.filter { $0.setup.priceSource != "manual" }.count,
            largest: held.max { $0.holding.valueCents < $1.holding.valueCents }.map { ($0.holding.name, $0.holding.valueCents) }, currency: currency)
    }

    /// Value, unrealized P&L, day change and cost basis of Sachwerte. `gains` has one entry per item
    /// (nil without a purchase price); `days` one per automatically priced item that has a daily price.
    static func tangibles(valueCents: Int64, count: Int, gains: [HoldingFigures.Gain?], days: [HoldingFigures.Day], automaticCount: Int,
                          largest: (name: String, cents: Int64)? = nil, currency: String) -> [DepotMetricTile] {
        let largestShare = largest.flatMap { l in valueCents > 0 ? (name: l.name, percent: Double(l.cents) / Double(valueCents) * 100) : nil }
        let unrealized = DepotMetrics.unrealized(gains)
        let cost = gains.compactMap { $0 }.reduce(Int64(0)) { $0 + max($1.costCents, 0) }
        let covered = gains.compactMap { $0 }.count
        let dayCents = days.reduce(Int64(0)) { $0 + $1.cents }
        let dayBase = days.reduce(Int64(0)) { $0 + $1.previousValueCents }
        let coverage = { (covered: Int, total: Int) in covered < total ? String(localized: "für \(covered) von \(total) Positionen") : nil }
        return [
            DepotMetricTile(
                title: "Einstandswert",
                value: covered > 0 ? Money.format(cost, currency: currency) : nil,
                detail: nil,
                tint: .text,
                help: String(localized: "Summe der Einstandswerte der gehaltenen Objekte, soweit bekannt."),
                note: covered > 0 ? coverage(covered, count) : String(localized: "Keine Einstandsdaten vorhanden")),
            DepotMetricTile(
                title: "Unrealisierte GuV",
                value: unrealized.map { Money.signed($0.amountCents, currency: currency) },
                detail: unrealized?.percent.map { DepotFormat.percent($0, signed: true) },
                tint: unrealized.map { BandText.amount($0.amountCents) } ?? .text,
                help: String(localized: "Wert heute gegenüber dem Einstand, nicht realisiert. Nur Objekte mit bekanntem Einstandspreis."),
                note: unrealized == nil ? String(localized: "Keine Einstandsdaten vorhanden") : coverage(covered, count)),
            DepotMetricTile(
                title: "Tagesveränderung",
                value: days.isEmpty ? nil : Money.signed(dayCents, currency: currency),
                detail: days.isEmpty || dayBase <= 0 ? nil : DepotFormat.percent(Double(dayCents) / Double(dayBase) * 100, signed: true),
                tint: days.isEmpty ? .text : BandText.amount(dayCents),
                help: String(localized: "Aktueller Bestand zum Vortag") + ". " + String(localized: "Nur automatisch bepreiste Objekte (Edelmetalle) haben einen Tagespreis; manuelle Bewertungen ändern sich nicht täglich."),
                note: days.isEmpty ? String(localized: "Keine Tagespreise vorhanden") : coverage(days.count, automaticCount)),
            DepotMetricTile(
                title: "Größte Position",
                value: largestShare.map { DepotFormat.percent($0.percent, digits: 1) },
                detail: largestShare?.name,
                tint: .text,
                help: String(localized: "Das Objekt mit dem höchsten Wert und sein Anteil am gesamten Sachwert."),
                note: largestShare == nil ? String(localized: "Noch keine Sachwerte") : nil),
        ]
    }
}
