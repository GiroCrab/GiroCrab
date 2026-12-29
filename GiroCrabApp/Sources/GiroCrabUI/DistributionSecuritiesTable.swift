import SwiftUI
import GiroCrabCore

/// „Zahlungen › Je Wertpapier“: a sortable table, narrow two-line rows with a sort menu. Tapping a row
/// where there is no pointer shows what the Mac shows at it. Design: `docs/AUSSCHUETTUNGEN_UI.md`.
struct DistributionSecuritiesTable: View {
    @Environment(\.textScale) private var textScale
    let groups: [(currency: String, rows: [DistributionSecurityRow])]
    /// The heading of a currency's group; nil with a single currency.
    let heading: (String) -> String?
    /// Off at a Stichtag: the core reads the rhythm from every payment, also later ones.
    let showsRhythm: Bool
    let showsYields: Bool
    /// More payments may still be booked in the period.
    let running: Bool
    let depotNames: [Int64: String]
    let classes: [String: AssetClassification]
    let wide: Bool
    @Binding var sort: DistributionSort
    @State private var opened: Set<String> = []
    @State private var pointer = DistributionPointer()

    private var columns: [DistributionSortKey] {
        DistributionSortKey.allCases.filter { key in
            switch key {
            case .rhythm: showsRhythm
            case .last: wide
            case .yield: showsYields
            case .onCost: showsYields && wide
            default: true
            }
        }
    }
    /// The chosen column may not exist for this period.
    private var shownSort: DistributionSort { columns.contains(sort.key) ? sort : DistributionSort() }

    var body: some View {
        Group {
            if wide { table } else { list }
        }
        .distributionHints(pointer) { id in
            groups.lazy.flatMap(\.rows).first { $0.id == id }.flatMap(lastHint)
        }
    }

    private static func title(_ key: DistributionSortKey) -> LocalizedStringKey {
        switch key {
        case .name: "Wertpapier"
        case .rhythm: "Rhythmus"
        case .count: "Zahlungen"
        case .last: "Zuletzt"
        case .yield: "Rendite"
        case .onCost: "auf Einstand"
        case .share: "Anteil"
        case .net: "Netto"
        }
    }

    // MARK: wide

    private var table: some View {
        Grid(alignment: .trailing, horizontalSpacing: 14, verticalSpacing: 0) {
            GridRow {
                ForEach(columns, id: \.self) { key in
                    SortHeaderButton(title: Self.title(key), active: shownSort.key == key, ascending: shownSort.ascending) {
                        sort = shownSort
                        sort.toggle(key)
                    }
                    .fixedSize()
                    .frame(maxWidth: key == .name ? .infinity : nil, minHeight: Self.rowHeight, alignment: .leading)
                    .gridColumnAlignment(key == .name || key == .rhythm ? .leading : .trailing)
                }
            }
            ForEach(groups, id: \.currency) { group in
                if let heading = heading(group.currency) {
                    Text(heading).appFont(.subheadline, weight: .semibold).foregroundStyle(Theme.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading).padding(.top, 8).padding(.bottom, 2)
                }
                ForEach(DistributionSecurityRow.sorted(group.rows, by: shownSort)) { row in
                    Divider()
                    GridRow { ForEach(columns, id: \.self) { cell($0, row) } }
                        .appFont(.callout)
                        .frame(minHeight: Self.rowHeight)
                        .contentShape(Rectangle())
                        #if os(iOS)
                        .onTapGesture { toggle(row.id) }
                        #endif
                    if opened.contains(row.id) {
                        details(row, onCost: false).frame(maxWidth: .infinity, alignment: .leading).padding(.leading, 32).padding(.bottom, 8)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func cell(_ key: DistributionSortKey, _ row: DistributionSecurityRow) -> some View {
        switch key {
        case .name:
            HStack(spacing: 8) {
                logo(row, size: 24)
                Text(row.name).sensitive(.securityNames).lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        case .rhythm: Text(row.security.rhythm.adverb ?? "–").foregroundStyle(Theme.secondary).fixedSize()
        case .count: Text(verbatim: "\(row.security.amounts.count)").monospacedDigit()
        case .last:
            Text(row.last.map { DateText.medium($0.bookingDate) } ?? "–").monospacedDigit().fixedSize()
                .contentShape(Rectangle())
                .onContinuousHover(coordinateSpace: .named(HoverCardSpace.name)) { phase in
                    switch phase {
                    case .active(let point): pointer.spot = HoverCardSpot(id: row.id, point: point)
                    case .ended: if pointer.spot?.id == row.id { pointer.spot = nil }
                    }
                }
        case .yield: figure(row.yield.current.map(DistributionsView.percent))
        case .onCost: figure(row.yield.onCost.map(DistributionsView.percent))
        case .share: figure(DistributionSecurityRow.shareText(row.share))
        case .net: figure(Money.format(row.security.amounts.netCents, currency: row.currency)).fontWeight(.semibold)
        }
    }

    private func figure(_ text: String?) -> some View {
        Text(text ?? "–").sensitive(.amounts).monospacedDigit().fixedSize()
    }

    private func logo(_ row: DistributionSecurityRow, size: CGFloat) -> some View {
        let s = row.security
        // the key is the ISIN, else the WKN, else the name
        return PaymentLogoIcon(isin: s.isin, wkn: s.isin.isEmpty && s.key != s.name ? s.key : "", name: s.name,
                               classification: classes[s.key], size: size)
    }

    private func lastHint(_ row: DistributionSecurityRow) -> DistributionHint? {
        row.last.map { t in
            var lines = [DistributionHint.payment(t, depot: depotNames[t.accountId])]
            if let shares = DistributionPayment.sharesLine(t) { lines.append(.init(label: shares, kind: .amounts)) }
            return DistributionHint(title: String(localized: "Letzte Zahlung im Zeitraum"), lines: lines)
        }
    }

    // MARK: narrow

    private var list: some View {
        VStack(alignment: .leading, spacing: 4) {
            sortMenu
            ForEach(groups, id: \.currency) { group in
                if let heading = heading(group.currency) {
                    Text(heading).appFont(.subheadline, weight: .semibold).foregroundStyle(Theme.secondary).padding(.top, 4)
                }
                ForEach(DistributionSecurityRow.sorted(group.rows, by: shownSort)) { row in
                    Divider()
                    Button { toggle(row.id) } label: { narrowRow(row).contentShape(Rectangle()) }
                        .buttonStyle(.plain)
                        .accessibilityHint("Zeigt die letzte Zahlung")
                }
            }
        }
    }

    private var sortMenu: some View {
        DistributionSortMenu(keys: columns, title: Self.title, key: shownSort.key, ascending: shownSort.ascending) { key, ascending in
            var new = shownSort
            if new.key != key { new.toggle(key) } else { new.ascending = ascending }
            sort = new
        }
    }

    private func narrowRow(_ row: DistributionSecurityRow) -> some View {
        HStack(alignment: .top, spacing: 10) {
            logo(row, size: 30)
            VStack(alignment: .leading, spacing: 2) {
                HStack(alignment: .firstTextBaseline) {
                    Text(row.name).sensitive(.securityNames).lineLimit(2)
                    Spacer()
                    figure(Money.format(row.security.amounts.netCents, currency: row.currency)).fontWeight(.semibold)
                }
                TagFlow(spacing: 8) {
                    Text(DistributionRhythm.paymentsLine(Int(row.security.amounts.count), rhythm: showsRhythm ? row.security.rhythm : nil, running: running))
                    if row.share != nil { Text("Anteil \(DistributionSecurityRow.shareText(row.share))").sensitive(.amounts) }
                    if let yield = row.yield.current { Text("Rendite \(DistributionsView.percent(yield))").sensitive(.amounts) }
                }
                .appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.secondary)
                if opened.contains(row.id) { details(row, onCost: true) }
            }
        }
        .padding(.vertical, 6)
        .frame(minHeight: 44)
    }

    // MARK: details

    private func toggle(_ id: String) {
        withAnimation(Motion.animation(.easeInOut(duration: 0.2))) { opened.formSymmetricDifference([id]) }
    }

    /// The last payment, and on narrow widths the yield on cost that has no column there.
    private func details(_ row: DistributionSecurityRow, onCost: Bool) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            if let hint = lastHint(row) { DistributionHintLines(hint: hint) }
            if onCost, let yield = row.yield.onCost {
                Text("Rendite auf den Einstand \(DistributionsView.percent(yield))").sensitive(.amounts).appFont(.caption, monospacedDigit: true)
            }
        }
        .foregroundStyle(Theme.secondary)
        .padding(.top, 2)
    }

    private static var rowHeight: CGFloat {
        #if os(iOS)
        44
        #else
        30
        #endif
    }
}
