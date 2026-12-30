import SwiftUI
import GiroCrabCore

extension BalanceChartStyle {
    /// The types of a value history: nothing there to split into shares, so no pie (#4039).
    static let historyStyles: [BalanceChartStyle] = [.line, .bars]

    /// The type drawn where only `styles` are offered: a stored type that is not among them shows
    /// as the line, without changing the app-wide setting.
    func shown(in styles: [BalanceChartStyle]) -> BalanceChartStyle { styles.contains(self) ? self : .line }
}

/// Chart controls in the row below the header chart (#634): line, bars or pie in one group, then the
/// bar width. The toolbar's „Diagramm“ hides the chart together with this row.
struct HeaderChartControls<Unit: View>: View {
    /// The types offered here: a folder of only depots and the value histories in Vermögen have no
    /// pie. A stored type that is not offered shows as the line; the setting itself stays for the other views.
    var styles: [BalanceChartStyle] = BalanceChartStyle.allCases
    /// In a row that starts with something else (`BookingChartRow`) the types stand at its end.
    var typesLast = false
    @ViewBuilder var unitMenu: Unit
    @AppStorage(BalanceChartStyle.defaultsKey) private var style: BalanceChartStyle = .line
    #if os(iOS)
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    #endif

    private var wraps: Bool {
        #if os(iOS)
        dynamicTypeSize.isAccessibilitySize
        #else
        false
        #endif
    }

    private var shownStyle: BalanceChartStyle { style.shown(in: styles) }

    private var shownSelection: Binding<BalanceChartStyle> {
        Binding(get: { shownStyle }, set: { style = $0 })
    }

    var body: some View {
        Group {
            if typesLast {
                HStack(spacing: 12) {
                    // too narrow for everything: the menus scroll, the types stay
                    ScrollView(.horizontal, showsIndicators: false) { HStack(spacing: 8) { menus } }
                        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
                    types
                }
            } else {
                ChartControlsRow(wraps: wraps) { types } menus: { menus }
            }
        }
        .appFont(.caption)
        .foregroundStyle(BandText.secondary)
    }

    @ViewBuilder private var menus: some View {
        if shownStyle == .pie { PieValueModeMenu() }
        unitMenu
    }

    @ViewBuilder private var types: some View {
        #if os(iOS)
        ForEach(styles) { choice in
            Button {
                withAnimation(Motion.animation(.easeInOut(duration: 0.25))) { style = choice }
            } label: {
                Image(systemName: choice.systemImage)
                    .mobileTouchTarget()
                    .background(shownStyle == choice ? Theme.accent.opacity(0.16) : Color.clear,
                                in: RoundedRectangle(cornerRadius: 8))
            }
            .buttonStyle(.plain)
            .accessibilityLabel(choice.title)
            .accessibilityAddTraits(shownStyle == choice ? .isSelected : [])
        }
        #else
        Picker("Diagramm", selection: shownSelection.animation(Motion.animation(.easeInOut(duration: 0.25)))) {
            ForEach(styles) { s in
                Image(systemName: s.systemImage)
                    .accessibilityLabel(s.title)
                    .help(s.title)
                    .tag(s)
            }
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .controlSize(.small)
        .fixedSize()
        .help("Diagrammart")
        #endif
    }
}

/// The type buttons and the menus behind them: one line, or with `wraps` the menus below the
/// buttons when they do not fit side by side. Very large text would otherwise widen the whole
/// header beyond the screen (#4090).
struct ChartControlsRow<Types: View, Menus: View>: View {
    var wraps: Bool
    @ViewBuilder var types: Types
    @ViewBuilder var menus: Menus

    var body: some View {
        if wraps {
            ViewThatFits(in: .horizontal) {
                line
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 8) { types }
                    HStack(spacing: 8) { menus }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        } else {
            line
        }
    }

    private var line: some View {
        HStack(spacing: 8) {
            types
            menus
            Spacer(minLength: 0)
        }
    }
}

/// Bar width of the header chart (#634).
struct BarUnitMenu: View {
    @Binding var selection: BalanceBarUnit
    let units: [BalanceBarUnit]
    /// What `.automatic` stands for right now (shown in the label).
    var resolved: BalanceBarUnit? = nil

    private var label: String {
        resolved.map { String(localized: "Auto: \($0.title)") } ?? selection.title
    }

    var body: some View {
        Menu {
            Picker("Balken je", selection: $selection) {
                ForEach(units) { Text($0.title).tag($0) }
            }
            .pickerStyle(.inline)
        } label: {
            Text(label).appFont(.caption2).foregroundStyle(BandText.secondary)
                #if os(iOS)
                .mobileTouchTarget()
                #endif
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.visible)
        .fixedSize()
        .help("Balken je")
        .accessibilityLabel("Balken je")
        .accessibilityValue(label)
    }
}

/// The chart types as an inline picker (right click on a chart).
struct ChartStyleInlinePicker: View {
    @AppStorage(BalanceChartStyle.defaultsKey) private var style: BalanceChartStyle = .line
    /// The types offered (a folder of only depots has no pie, `HeaderChartControls.styles`).
    var styles: [BalanceChartStyle] = BalanceChartStyle.allCases

    var body: some View {
        Picker("Darstellung", selection: Binding(get: { style.shown(in: styles) }, set: { style = $0 })) {
            ForEach(styles) { Text($0.title).tag($0) }
        }
        .pickerStyle(.inline)
    }
}

/// Slices of the header pie (#634).
enum HeaderPieSlices {
    struct Part: Equatable {
        /// Category id as text; "own" = bookings directly in the selected category.
        let id: String
        let label: String
        /// Positive share (expenses as magnitude).
        let cents: Int64
        /// Account names in the cash pie are personal; category names and „Sonstige“ are labels.
        var personal = false
    }

    /// Shares of a category's direct subcategories (incl. their own children) plus the bookings
    /// directly in the category. Only parts on the side of the category's total count, so a
    /// refund in an expense category does not show as a share.
    static func subcategories(of id: Int64, in categories: [GiroCrabCore.Category]) -> [Part] {
        guard let parent = categories.first(where: { $0.id == id }) else { return [] }
        let sign: Int64 = parent.totalCents < 0 ? -1 : 1
        var parts = categories.filter { $0.parentId == id }
            .map { Part(id: "\($0.id)", label: $0.name, cents: $0.totalCents * sign) }
        parts.append(Part(id: "own", label: String(localized: "Direkt: \(parent.name)"), cents: parent.ownTotalCents * sign))
        return parts.filter { $0.cents > 0 }
    }

    /// Expenses by top-level category (totals include the subcategories).
    static func expenses(_ categories: [GiroCrabCore.Category]) -> [Part] {
        categories.filter { $0.depth == 0 && $0.totalCents < 0 }
            .map { Part(id: "\($0.id)", label: $0.name, cents: -$0.totalCents) }
    }

    /// Largest first; beyond `limit` slices the rest is folded into „Sonstige“.
    static func fold(_ parts: [Part], limit: Int) -> [WealthSlice] {
        let sorted = parts.sorted { $0.cents != $1.cents ? $0.cents > $1.cents : $0.label < $1.label }
        let head = sorted.count > limit ? Array(sorted.prefix(max(limit - 1, 0))) : sorted
        var out = head.enumerated().map { i, p in
            WealthSlice(id: p.id, label: p.label, cents: p.cents, color: WealthPalette.color(i), personal: p.personal)
        }
        let rest = sorted.dropFirst(head.count).reduce(Int64(0)) { $0 + $1.cents }
        if rest > 0 { out.append(WealthSlice(id: "rest", label: String(localized: "Sonstige"), cents: rest, color: WealthPalette.rest)) }
        return out
    }

    #if os(iOS)
    static let limit = 4
    #else
    static let limit = 9
    #endif
}

/// Donut with a legend next to it, sized for the header's chart row.
struct HeaderPieChart: View {
    let slices: [WealthSlice]
    let emptyText: LocalizedStringKey
    var currency: String = "EUR"
    /// Click on a slice or a legend entry (category slices only).
    var onSelect: ((String) -> Void)? = nil
    @Environment(\.textScale) private var textScale
    /// Legend shows the share or the amount; the hover card shows both (#889).
    @AppStorage(PieValueMode.headerPieKey) private var mode: PieValueMode = .share
    @State private var hovered: String?
    @State private var spot: HoverCardSpot?

    #if os(iOS)
    private let rows = 2
    #else
    private let rows = 3
    #endif

    var body: some View {
        let total = slices.reduce(Int64(0)) { $0 + $1.cents }
        if total <= 0 {
            Text(emptyText)
                .appFont(.caption)
                .foregroundStyle(BandText.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        } else {
            HStack(alignment: .center, spacing: 14) {
                PieRing(slices: slices.map { .init(id: $0.id, cents: $0.cents, color: $0.color) }, hovered: $hovered, spot: $spot, tap: open)
                    .aspectRatio(1, contentMode: .fit)
                    .sensitive(.amounts) // the size of a slice is its share
                    .accessibilityHidden(true)
                legend(total: total)
                Spacer(minLength: 0)
            }
            .hoverCardHost(spot) { id in
                if let s = slices.first(where: { $0.id == id }) {
                    PieDetailCard(label: s.label, cents: s.cents, total: total, currency: currency, personal: s.personal)
                }
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Anteile")
        }
    }

    /// Not every slice is a category: "Sonstige" and the bookings of the category itself open nothing.
    private func opens(_ id: String) -> Bool { onSelect != nil && Int64(id) != nil }

    func open(_ id: String) -> Bool {
        guard opens(id) else { return false }
        onSelect?(id)
        return true
    }

    private func legend(total: Int64) -> some View {
        let columns = stride(from: 0, to: slices.count, by: rows).map { Array(slices[$0..<min($0 + rows, slices.count)]) }
        return HStack(alignment: .top, spacing: 16) {
            ForEach(columns.indices, id: \.self) { c in
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(columns[c]) { entry($0, total: total) }
                }
                .frame(maxWidth: 200 * textScale, alignment: .leading)
            }
        }
    }

    @ViewBuilder
    private func entry(_ s: WealthSlice, total: Int64) -> some View {
        let row = HStack(spacing: 5) {
            Circle().fill(s.color).frame(width: 7, height: 7)
            Text(s.label)
                .sensitive(s.personal ? .personal : .labels)
                .lineLimit(1)
                .foregroundStyle(Theme.text)
            Group {
                switch mode {
                case .share: Text(Double(s.cents) / Double(total), format: .percent.precision(.fractionLength(0)))
                case .amount: Text(Money.format(s.cents, currency: currency))
                }
            }
            // both, as in the card, which VoiceOver cannot open
            .accessibilityLabel(Text(verbatim: "\(Money.format(s.cents, currency: currency)), \(PieValueMode.shareText(s.cents, of: total))"))
            .sensitive(.amounts)
            .monospacedDigit()
            .foregroundStyle(BandText.secondary)
            .fixedSize()
        }
        .appFont(.caption2)
        .opacity(hovered == nil || hovered == s.id ? 1 : 0.5)
        .sliceHover(id: s.id, hovered: $hovered, spot: $spot)
        if opens(s.id) {
            Button { _ = open(s.id) } label: { row.contentShape(Rectangle()) }
                .buttonStyle(.plain)
        } else {
            row
        }
    }
}

/// Financial overview using the same scoped figures as the header KPIs.
struct AccountExpensePie: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if model.selectionFiguresMissing {
            Color.clear
        } else {
            HeaderPieChart(slices: Self.slices(
                income: model.incomeThisMonth,
                consumption: model.consumptionThisMonth,
                invested: model.investedThisMonth
            ), emptyText: "Keine Buchungen im Zeitraum", currency: model.balanceCurrency)
        }
    }

    /// A pie cannot draw negative shares. Negative net investments remain in the
    /// header KPI, but are deliberately excluded from the pie (as are zero values).
    static func slices(income: Int64, consumption: Int64, invested: Int64) -> [WealthSlice] {
        [
            WealthSlice(id: "income", label: String(localized: "Einnahmen"), cents: income, color: Color(red: 0.16, green: 0.59, blue: 0.42)),
            WealthSlice(id: "consumption", label: String(localized: "Konsumausgaben"), cents: consumption, color: Color(red: 0.87, green: 0.47, blue: 0.32)),
            WealthSlice(id: "invested", label: String(localized: "Investiert"), cents: invested, color: Color(red: 0.33, green: 0.52, blue: 0.85))
        ].filter { $0.cents > 0 }
    }
}
