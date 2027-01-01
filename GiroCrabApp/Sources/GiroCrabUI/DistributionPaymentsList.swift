import SwiftUI
import GiroCrabCore

/// „Zahlungen › Einzeln“: every payment of the period with its day, security, depot (where several are shown) and net
/// amount, the newest first. A row itself does nothing; its arrow (`jump`) and context menu lead to the activity.
/// Design: `docs/AUSSCHUETTUNGEN_UI.md`.
struct DistributionPaymentsList<Jump: View, Actions: View>: View {
    @Environment(\.textScale) private var textScale
    let payments: [SecurityTransaction]
    /// The page's currency: its amounts come first when sorted by amount.
    let currency: String
    /// Names by depot where the page shows several.
    let depotNames: [Int64: String]
    let classes: [String: AssetClassification]
    let wide: Bool
    @Binding var sort: DistributionPaymentSort
    @ViewBuilder let jump: (SecurityTransaction) -> Jump
    @ViewBuilder let menu: (SecurityTransaction) -> Actions

    private var columns: [DistributionPaymentKey] { DistributionPaymentKey.allCases.filter { $0 != .depot || !depotNames.isEmpty } }
    private var shownSort: DistributionPaymentSort { columns.contains(sort.key) ? sort : DistributionPaymentSort() }

    var body: some View {
        // every year of several depots can be thousands of payments
        LazyVStack(alignment: .leading, spacing: 0) {
            if wide { header } else { sortMenu }
            ForEach(shownSort.sorted(payments, currency: currency, depots: depotNames), id: \.id) { t in
                Divider()
                Group { if wide { row(t) } else { narrowRow(t) } }
                    .frame(minHeight: Self.rowHeight)
                    .contentShape(Rectangle())
                    .contextMenu { menu(t) }
            }
        }
    }

    private static func title(_ key: DistributionPaymentKey) -> LocalizedStringKey {
        switch key {
        case .date: "Zahltag"
        case .name: "Wertpapier"
        case .depot: "Depot"
        case .net: "Netto"
        }
    }

    private static var rowHeight: CGFloat {
        #if os(iOS)
        44
        #else
        30
        #endif
    }

    // MARK: wide

    private func column(_ key: DistributionPaymentKey, _ content: some View) -> some View {
        let width: CGFloat? = switch key {
        case .date: 96 * textScale
        case .name: nil
        case .depot: 170 * textScale
        case .net: 120 * textScale
        }
        return content.frame(minWidth: width, maxWidth: width ?? .infinity, alignment: key == .net ? .trailing : .leading)
    }

    private var header: some View {
        HStack(spacing: 14) {
            ForEach(columns, id: \.self) { key in
                column(key, SortHeaderButton(title: Self.title(key), active: shownSort.key == key, ascending: shownSort.ascending) {
                    sort = shownSort
                    sort.toggle(key)
                }.fixedSize())
            }
            Color.clear.frame(width: Self.jumpWidth, height: 1)
        }
        .frame(minHeight: Self.rowHeight)
    }

    private static var jumpWidth: CGFloat {
        #if os(iOS)
        44
        #else
        22
        #endif
    }

    private func row(_ t: SecurityTransaction) -> some View {
        HStack(spacing: 14) {
            column(.date, Text(DateText.medium(t.bookingDate)).monospacedDigit())
            column(.name, HStack(spacing: 8) {
                logo(t, size: 24)
                Text(DistributionPayment.title(t)).sensitive(.securityNames).lineLimit(1)
            })
            if let depot = depotNames[t.accountId] {
                column(.depot, Text(depot).sensitive().lineLimit(1).foregroundStyle(Theme.secondary))
            }
            column(.net, amount(t))
            jump(t).frame(width: Self.jumpWidth)
        }
        .appFont(.callout)
    }

    private func amount(_ t: SecurityTransaction) -> some View {
        Text(Money.format(t.netCents, currency: t.currency)).sensitive(.amounts).monospacedDigit().fontWeight(.semibold).fixedSize()
    }

    private func logo(_ t: SecurityTransaction, size: CGFloat) -> some View {
        PaymentLogoIcon(isin: t.isin, wkn: t.wkn, name: t.name, classification: classes[DistributionPayment.key(t)], size: size)
    }

    // MARK: narrow

    private var sortMenu: some View {
        DistributionSortMenu(keys: columns, title: Self.title, key: shownSort.key, ascending: shownSort.ascending) { key, ascending in
            var new = shownSort
            if new.key != key { new.toggle(key) } else { new.ascending = ascending }
            sort = new
        }
    }

    private func narrowRow(_ t: SecurityTransaction) -> some View {
        HStack(spacing: 8) {
            logo(t, size: 30)
            VStack(alignment: .leading, spacing: 2) {
                HStack(alignment: .firstTextBaseline) {
                    Text(DistributionPayment.title(t)).sensitive(.securityNames).lineLimit(2)
                    Spacer()
                    amount(t)
                }
                TagFlow(spacing: 8) {
                    Text(DateText.medium(t.bookingDate)).monospacedDigit()
                    if let depot = depotNames[t.accountId] { Text(depot).sensitive() }
                }
                .appFont(.caption).foregroundStyle(Theme.secondary)
            }
            jump(t)
        }
        .padding(.vertical, 6)
    }
}

/// The order of a list without column headers.
struct DistributionSortMenu<Key: Hashable>: View {
    let keys: [Key]
    let title: (Key) -> LocalizedStringKey
    let key: Key
    let ascending: Bool
    let pick: (Key, Bool) -> Void

    var body: some View {
        HStack {
            Text("Sortierung").appFont(.caption).foregroundStyle(Theme.secondary)
            Menu {
                Picker("Sortieren nach", selection: Binding(get: { key }, set: { pick($0, ascending) })) {
                    ForEach(keys, id: \.self) { Text(title($0)).tag($0) }
                }
                Divider()
                Toggle("Aufsteigend", isOn: Binding(get: { ascending }, set: { pick(key, $0) }))
            } label: {
                Label(title(key), systemImage: ascending ? "arrow.up" : "arrow.down")
                    .appFont(.caption, weight: .medium)
                    #if os(iOS)
                    .frame(minHeight: 44)
                    #endif
            }
            .menuStyle(.borderlessButton).fixedSize()
            Spacer()
        }
    }
}
