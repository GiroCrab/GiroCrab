import SwiftUI
import GiroCrabCore

/// A group (folder, bank, own group) of only securities depots has next to no bookings, so instead of
/// an empty booking list it shows one card per depot and the positions of all of them in one table
/// (design: `docs/DEPOT_UND_VERMOEGEN_UI.md`, "Depot-Ordner").
struct DepotFolderOverview: View {
    @Environment(AppModel.self) private var model
    let depots: [Account]
    @State private var assets: [Int64: [ClassifiedAsset]] = [:]
    @State private var histories: [Int64: [DepotValuePoint]] = [:]
    @State private var sort = DepotSort()
    @State private var editingClassification: ClassificationEditRequest?
    @State private var width: CGFloat = 800

    /// The live securities depots of the shown selection when it is a group of only those; nil otherwise.
    @MainActor static func depots(_ model: AppModel) -> [Account]? { depots(model, of: model.shownSelection) }

    @MainActor static func depots(_ model: AppModel, of selection: SidebarItem?) -> [Account]? {
        switch selection {
        case .group, .bank, .userGroup: break
        default: return nil
        }
        let accounts = model.chartAccountIDs(selection).compactMap { model.account(for: $0) }
        guard !accounts.isEmpty, accounts.allSatisfy({ model.depotKind(of: $0.id) == .securities }) else { return nil }
        return accounts
    }

    /// A new value, a sync, a classification or a merge reloads; the period only cuts what is shown.
    private var loadKey: String {
        let values = depots.map { "\($0.id):\($0.balanceCents):\($0.balanceDate)" }.joined(separator: ",")
        return "\(values)|\(model.assetClassificationVersion)|\(model.vaultRevision)"
    }

    /// The depots' sum where they share one currency (nil otherwise: no sum across currencies).
    private var total: (cents: Int64, currency: String)? {
        let currencies = Set(depots.map(\.currency))
        guard depots.count > 1, currencies.count == 1, let currency = currencies.first else { return nil }
        return (depots.reduce(0) { $0 + $1.balanceCents }, currency)
    }

    private var wide: Bool { width >= 640 }

    var body: some View {
        VStack(alignment: .leading, spacing: ViewLayout.cardGap) {
            // two sections with the same kind of heading: the depots, then (after a rule) their positions
            HStack(alignment: .firstTextBaseline) {
                Text("Depots").appFont(.headline)
                Text("\(depots.count)").appFont(.subheadline, monospacedDigit: true).foregroundStyle(Theme.secondary)
                Spacer(minLength: 8)
                if let total {
                    Text("Summe \(Money.format(total.cents, currency: total.currency))")
                        .appFont(.subheadline, weight: .semibold, monospacedDigit: true)
                        .fixedSize()
                        .sensitive(.amounts)
                }
            }
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 240), spacing: 12, alignment: .top)], alignment: .leading, spacing: 12) {
                ForEach(depots, id: \.id) { depot in
                    DepotFolderCard(depot: depot, change: change(of: depot)) {
                        model.sidebarSelection = .account(depot.id)
                    }
                }
            }
            Divider().padding(.vertical, 10)
            WealthSecuritiesTable(
                positions: WealthSnapshotViewData.securitiesPositions(depots: depots, assets: assets, snapshot: nil),
                depots: depots, assets: assets, sort: $sort,
                historical: false, compositionFilter: nil, wide: wide, onClassify: { editingClassification = $0 })
        }
        // clear of the filter bar above, like the first day of a booking list
        .padding(.top, 16)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .task(id: loadKey) { await load() }
        .capturableSheet(item: $editingClassification) { request in AssetClassificationSheet(request: request).environment(model) }
    }

    /// The change of a depot's value in the shown period: from its first to its last valuation there.
    private func change(of depot: Account) -> DepotValueHistory.Change? {
        let (from, to) = model.depotPeriodRange
        let points = DepotValueHistory.points(histories[depot.id] ?? [], from: from, to: to)
        guard let first = points.first, let last = points.last, first.date != last.date else { return nil }
        return DepotValueHistory.change(of: last, since: first)
    }

    private func load() async {
        let ids = depots.map(\.id)
        let days = DepotValueHistory.lookbackDays
        let loaded = try? await model.vaultOffMain { vault in
            (try Dictionary(uniqueKeysWithValues: ids.map { ($0, try vault.classifiedAssets(accountId: $0)) }),
             try Dictionary(uniqueKeysWithValues: ids.map { ($0, try vault.depotValueHistory(accountIds: [$0], days: days)) }))
        }
        guard !Task.isCancelled, let (assets, histories) = loaded else { return }
        self.assets = assets
        self.histories = histories
    }
}

/// One depot of the folder: name, bank, value with its date and the change in the shown period.
/// A click opens the depot.
private struct DepotFolderCard: View {
    @Environment(\.textScale) private var textScale
    let depot: Account
    let change: DepotValueHistory.Change?
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            VStack(alignment: .leading, spacing: 8) {
                HStack(alignment: .top, spacing: 10) {
                    // the bank's / fund company's logo where one is known, else the depot symbol
                    Group {
                        if let domain = depot.logoDomain {
                            InstitutionLogoIcon(domain: domain, size: 32) { symbol }
                        } else {
                            symbol
                        }
                    }
                    VStack(alignment: .leading, spacing: 2) {
                        Text(depot.name).appFont(.headline).lineLimit(1).sensitive()
                        if !depot.bankName.isEmpty {
                            Text(depot.bankName).appFont(.caption).foregroundStyle(Theme.secondary).lineLimit(1)
                        }
                    }
                    Spacer(minLength: 4)
                    Image(systemName: "chevron.right").appFont(.caption).foregroundStyle(Theme.tertiary)
                }
                Text(Money.format(depot.balanceCents, currency: depot.currency))
                    .appFont(.title3, weight: .semibold, monospacedDigit: true)
                    .fixedSize()
                    .sensitive(.amounts)
                HStack(spacing: 8) {
                    if let change {
                        Text(changeText(change))
                            .appFont(.caption, weight: .medium, monospacedDigit: true)
                            .foregroundStyle(change.cents < 0 ? Theme.outflow : Theme.inflow)
                            .sensitive(.amounts)
                    }
                    if !depot.balanceDate.isEmpty {
                        Text("Stand \(DateText.medium(depot.balanceDate))")
                            .appFont(.caption).foregroundStyle(Theme.secondary)
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(14)
            .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(Theme.secondary.opacity(0.08)))
            .contentShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
        .buttonStyle(.plain)
        .help("Depot öffnen")
        .accessibilityHint("Öffnet das Depot")
    }

    private var symbol: some View {
        Image(systemName: depot.sfSymbol.isEmpty ? "chart.line.uptrend.xyaxis" : depot.sfSymbol)
            .font(.system(size: 16))
            .foregroundStyle(Theme.accent)
            .frame(width: 32 * textScale, height: 32 * textScale)
            .background(RoundedRectangle(cornerRadius: 9, style: .continuous).fill(Theme.accent.opacity(0.12)))
    }

    private func changeText(_ change: DepotValueHistory.Change) -> String {
        let amount = Money.format(change.cents, currency: depot.currency)
        let signed = change.cents > 0 ? "+" + amount : amount
        guard let percent = change.percent else { return signed }
        return signed + " (" + percent.formatted(.number.precision(.fractionLength(1)).sign(strategy: .always())) + " %)"
    }
}
