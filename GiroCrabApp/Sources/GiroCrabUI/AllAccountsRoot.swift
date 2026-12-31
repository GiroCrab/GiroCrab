import SwiftUI
import GiroCrabCore

extension AppModel {
    static let allAccountsCollapsedKey = "sidebar.allAccountsCollapsed"

    /// Groups and accounts under „Alle Konten“ are listed: the root is open,
    /// or the sidebar search runs (collapse is ignored so matches stay reachable).
    var showsAccountTree: Bool { !allAccountsCollapsed || isSidebarAccountSearching }
}

/// The total balance of „Alle Konten“, one amount per currency.
enum AllAccountsTotal {
    /// Accounts counted in the total (`inTotal`: not archived, not in a group
    /// left out of the total), summed per currency: other currencies first
    /// (alphabetical), euro last, like MoneyMoney.
    static func totals(of accounts: [Account], showUsedCredit: Set<Int64> = []) -> [(currency: String, cents: Int64)] {
        var sums: [String: Int64] = [:]
        for a in accounts where a.inTotal {
            let code = a.currency.isEmpty ? "EUR" : a.currency.uppercased()
            sums[code, default: 0] += a.balanceCents
        }
        return sums
            .map { (currency: $0.key, cents: UsedCreditDisplay.adjust($0.value, currency: $0.key, accounts: accounts.filter(\.inTotal), enabled: showUsedCredit)) }
            .sorted { ($0.currency == "EUR" ? 1 : 0, $0.currency) < ($1.currency == "EUR" ? 1 : 0, $1.currency) }
    }

    /// Currency totals that contain at least one unknown balance and are therefore incomplete.
    static func unknownCurrencies(of accounts: [Account]) -> Set<String> {
        Set(accounts.filter { $0.inTotal && $0.balanceUnknown }
            .map { $0.currency.isEmpty ? "EUR" : $0.currency.uppercased() })
    }
}

/// Header total of the stream: one primary amount in the base currency, the
/// other currencies listed separately (#569) – never mixed into one number.
enum HeaderTotal {
    struct Split: Equatable {
        var currency: String
        var cents: Int64
        var others: [Other]
        struct Other: Equatable { var currency: String; var cents: Int64 }
    }

    /// Primary = EUR, or the single shared currency when no EUR account is
    /// there; others = every further currency (alphabetical).
    static func split(_ items: [(currency: String, cents: Int64)]) -> Split {
        var sums: [String: Int64] = [:]
        for i in items { sums[i.currency.isEmpty ? "EUR" : i.currency.uppercased(), default: 0] += i.cents }
        let primary = sums["EUR"] != nil || sums.count != 1 ? "EUR" : sums.keys.first!
        return Split(
            currency: primary,
            cents: sums[primary] ?? 0,
            others: sums.filter { $0.key != primary }.sorted { $0.key < $1.key }.map { .init(currency: $0.key, cents: $0.value) }
        )
    }
}

/// Root row of the account tree: opens the overview of all accounts, folds
/// every group away and shows the total per currency.
struct AllAccountsRow: View {
    @Environment(AppModel.self) private var model
    @Environment(\.selectedSidebarPalette) private var selection
    @Environment(\.sidebarUsesLargeText) private var usesLargeText
    @AppStorage(SidebarDensity.defaultsKey) private var density: SidebarDensity = .defaultValue
    @AppStorage(ViewLayout.usedCreditAccountsKey) private var usedCreditAccounts = ""
    private var usedCreditIDs: Set<Int64> { UsedCreditDisplay.ids(usedCreditAccounts) }

    var body: some View {
        let hasAccounts = !model.allAccounts.isEmpty
        let open = model.showsAccountTree
        let toggle = {
            let recursive = SidebarInput.isOptionPressed
            withAnimation(Motion.animation(.easeInOut(duration: 0.15))) {
                model.toggleAllAccountsCollapsed(recursive: recursive)
            }
        }
        HStack(alignment: .sidebarTreeTitle, spacing: DisclosureChevron.gap) {
            if hasAccounts {
                Button(action: toggle) {
                    DisclosureChevron(open: open)
                }
                .buttonStyle(.plain)
                .foregroundStyle(SidebarInk.secondary)
                .accessibilityLabel(open ? "Alle Konten einklappen" : "Alle Konten ausklappen")
                .accessibilityValue(open ? "Ausgeklappt" : "Eingeklappt")
            } else {
                Color.clear.frame(width: DisclosureChevron.width, height: 18) // keeps the icon axis
            }
            SidebarNavigationIcon(systemName: "square.grid.2x2")
            #if os(macOS)
            let totals = AllAccountsTotal.totals(of: model.allAccounts, showUsedCredit: usedCreditIDs)
            let unknown = AllAccountsTotal.unknownCurrencies(of: model.allAccounts)
            SidebarValueRow(hasAmount: !totals.isEmpty) {
                Text("Alle Konten").fontWeight(.semibold).appDefaultFont()
                    .lineLimit(density.nameLineLimit).fixedSize(horizontal: false, vertical: true)
            } amount: {
                VStack(alignment: .trailing, spacing: 1) {
                    ForEach(totals, id: \.currency) { total in
                        totalAmount(total, unknown: unknown.contains(total.currency))
                    }
                }
            }
            #else
            let layout = usesLargeText
                ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2))
                : AnyLayout(HStackLayout(spacing: DisclosureChevron.gap))
            layout {
                Text("Alle Konten")
                    .fontWeight(.semibold)
                    .lineLimit(usesLargeText ? nil : 1)
                    .fixedSize(horizontal: false, vertical: usesLargeText)
                    .appDefaultFont()
                if !usesLargeText {
                    Spacer(minLength: 2)
                }
                ForEach(AllAccountsTotal.totals(of: model.allAccounts, showUsedCredit: usedCreditIDs), id: \.currency) { total in
                    totalAmount(total, unknown: AllAccountsTotal.unknownCurrencies(of: model.allAccounts).contains(total.currency))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            #endif
        }
    }

    /// Every currency on the selection uses the full title contrast, including a negative total.
    static func totalColor(cents: Int64, selection: ListSelectionPalette?) -> Color {
        selection?.primary ?? (cents < 0 ? Theme.negative : Theme.secondary)
    }

    private func totalAmount(_ total: (currency: String, cents: Int64), unknown: Bool = false) -> some View {
        let shown = unknown ? "—" : Money.format(total.cents, currency: total.currency)
        return Text(shown)
            .sensitive(.amounts)
            .appFont(.footnote, weight: .semibold, monospacedDigit: true)
            .foregroundStyle(Self.totalColor(cents: total.cents, selection: selection))
            .lineLimit(1)
            .fixedSize()
            .accessibilityLabel(Text(verbatim: unknown ? String(localized: "Saldo unbekannt") : shown))
    }
}
