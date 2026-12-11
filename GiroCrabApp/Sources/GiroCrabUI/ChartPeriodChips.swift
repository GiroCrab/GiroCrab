import SwiftUI

/// The quick periods above a value chart (depot, Sachwerte, Vermögen › Wertpapiere): they set the
/// app's period like the period menu (so the figures and activities follow), and the calendar next to
/// them holds the rest of that menu (months, quarters, years, a custom range). While the period is one
/// of the menu's own, the calendar names it. Design: `docs/DEPOT_UND_VERMOEGEN_UI.md`.
struct ChartPeriodChips: View {
    @Environment(AppModel.self) private var model
    /// A depot has no pay cycle: "since last salary" counts as the whole period there.
    var forDepot = false

    struct Chip: Identifiable, Equatable {
        let id: String
        let label: String
        let help: String
        let period: Period
    }

    static func chips(now: Date = Date()) -> [Chip] {
        let year = Calendar(identifier: .gregorian).component(.year, from: now)
        return [
            Chip(id: "1m", label: String(localized: "1M"), help: String(localized: "Letzte 30 Tage"), period: .days(30)),
            Chip(id: "3m", label: String(localized: "3M"), help: String(localized: "Letzte 90 Tage"), period: .days(90)),
            Chip(id: "ytd", label: String(localized: "YTD"), help: String(localized: "Seit Jahresbeginn"), period: .year(year)),
            Chip(id: "1y", label: String(localized: "1J"), help: String(localized: "Letzte 12 Monate"), period: .months12),
            Chip(id: "3y", label: String(localized: "3J"), help: String(localized: "Letzte 3 Jahre"), period: .days(3 * 365)),
            Chip(id: "max", label: String(localized: "Max"), help: String(localized: "Gesamter Zeitraum"), period: .all),
        ]
    }

    /// The chip that names `period`, if one does (a depot shows "since last salary" as the whole period).
    static func selected(_ period: Period, forDepot: Bool, now: Date = Date()) -> Chip? {
        let shown = forDepot && period == .sinceSalary ? Period.all : period
        return chips(now: now).first { $0.period == shown }
    }

    var body: some View {
        let chips = Self.chips()
        let selected = Self.selected(model.period, forDepot: forDepot)
        HStack(spacing: 8) {
            Picker("Zeitraum", selection: Binding(
                get: { selected?.id ?? "" },
                set: { id in if let chip = chips.first(where: { $0.id == id }) { model.interactivePeriod = chip.period } }
            )) {
                ForEach(chips) { chip in
                    Text(chip.label).tag(chip.id).help(chip.help).accessibilityLabel(chip.help)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            #if os(macOS)
            .fixedSize()
            #endif
            PeriodMenuButton(forDepot: forDepot, iconOnly: selected != nil)
                .help("Weitere Zeiträume: Monat, Quartal, Jahr oder eigener Zeitraum")
        }
    }
}

/// The € / % switch of the value chart: amounts, or the change since the start of the shown period
/// in percent. Remembered for every value chart.
struct ValueChartUnitPicker: View {
    @Binding var unit: ValueChartUnit
    let currency: String

    var body: some View {
        Picker("Darstellung", selection: $unit) {
            Text(Money.symbol(currency.isEmpty ? "EUR" : currency)).tag(ValueChartUnit.amount)
                .accessibilityLabel(Text("Betrag"))
            Text(verbatim: "%").tag(ValueChartUnit.percent)
                .accessibilityLabel(Text("Veränderung seit Beginn des Zeitraums in Prozent"))
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .fixedSize()
        .help("Betrag oder Veränderung seit Beginn des Zeitraums in Prozent (keine Rendite: Käufe, Verkäufe und Übertragungen verändern den Wert)")
    }
}
