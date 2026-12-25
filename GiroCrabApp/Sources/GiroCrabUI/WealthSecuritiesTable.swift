import SwiftUI
import GiroCrabCore

/// Vermögen › Wertpapiere: the positions of all shown depots in one table, with what a single depot
/// offers: search, CSV export, price histories, sold positions and the way into the depot.
/// Design: docs/DEPOT_UND_VERMOEGEN_UI.md.
struct WealthSecuritiesTable: View {
    @Environment(AppModel.self) private var model
    @Environment(\.reportRedaction) private var redaction
    /// One row per security (`securitiesPositions`).
    let positions: [DepotPosition]
    let depots: [Account]
    let assets: [Int64: [ClassifiedAsset]]
    @Binding var sort: DepotSort
    /// A Stichtag is shown: rows are what was held then, today's sold list does not belong to it.
    let historical: Bool
    /// Slice picked in the composition card (nil: all).
    let compositionFilter: Set<String>?
    let wide: Bool
    let onClassify: (ClassificationEditRequest) -> Void

    @State private var query = ""
    @State private var histories: [Int64: [ValuePosition]] = [:]
    @State private var historyRequest: PriceHistoryRequest?
    @State private var csv = CSVFileDocument(data: Data())
    @State private var exporting = false

    private var shown: [DepotPosition] {
        DepotPosition.sorted(DepotPosition.filtered(DepotPosition.filtered(positions, keys: compositionFilter), query: query), by: sort)
    }

    /// The depots holding the security of a row.
    static func holding(_ p: DepotPosition, depots: [Account], assets: [Int64: [ClassifiedAsset]]) -> [Account] {
        let key = DepotComposition.key(p.holding)
        return depots.filter { d in (assets[d.id] ?? []).contains { DepotComposition.key($0.holding) == key } }
    }

    /// The holdings behind the row of `p`, each under the key of its own name.
    static func members(_ p: DepotPosition, depots: [Account], assets: [Int64: [ClassifiedAsset]]) -> [PriceHistoryRequest.Member] {
        let key = DepotComposition.key(p.holding)
        return depots.flatMap { d in
            (assets[d.id] ?? []).filter { DepotComposition.key($0.holding) == key }.compactMap { asset in
                holdingPositionKey(isin: asset.holding.isin, name: asset.holding.name).map { .init(account: d.id, position: $0) }
            }
        }
    }

    private var sold: [SoldPosition] {
        depots.flatMap { d in
            (histories[d.id] ?? []).filter(\.isSoldSecurity).map { SoldPosition(accountId: d.id, depot: d.name, value: $0) }
        }
        .filter { $0.matches(query) }
        .sorted { $0.value.lastDate > $1.value.lastDate }
    }

    var body: some View {
        let shown = shown
        let sold = compositionFilter == nil && !historical ? sold : []
        VStack(alignment: .leading, spacing: 8) {
            if !positions.isEmpty || !histories.values.allSatisfy(\.isEmpty) {
                header(shown)
                if shown.isEmpty, !query.isEmpty {
                    Text("Keine Position passt zu „\(redaction.masking(query))“.")
                        .appFont(.callout).foregroundStyle(Theme.secondary)
                } else if !shown.isEmpty {
                    table(shown)
                }
                if !sold.isEmpty {
                    SoldPositionsSection(positions: sold) { historyRequest = PriceHistoryRequest(position: $0.value, account: $0.accountId) }
                }
            }
        }
        .task(id: "\(model.vaultRevision)-\(model.totalsVersion)-" + depots.map { "\($0.id):\($0.balanceCents):\($0.balanceDate)" }.joined(separator: ",")) { await reload() }
        .capturableSheet(item: $historyRequest) { PriceHistorySheet(request: $0).environment(model) }
        // privacy mode turned on while the save panel is open: close it, nothing gets written
        .onChange(of: model.exportAllowed) { if !model.exportAllowed { exporting = false; csv = CSVFileDocument(data: Data()) } }
        .fileExporter(isPresented: $exporting, document: csv, contentType: .commaSeparatedText,
                      defaultFilename: DepotCSV.filename(account: String(localized: "Alle Depots"), kind: "Positionen")) { result in
            if case .failure(let e) = result { model.showError(String(localized: "Export fehlgeschlagen"), e.localizedDescription) }
        }
    }

    private func header(_ shown: [DepotPosition]) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Positionen aller Depots").appFont(.headline)
            HStack(spacing: 12) {
                HStack(spacing: 4) {
                    Image(systemName: "magnifyingglass").foregroundStyle(Theme.secondary)
                    TextField("Wertpapier, ISIN oder WKN", text: $query)
                        .textFieldStyle(.roundedBorder).autocorrectionDisabled()
                }
                .appFont(.callout).frame(maxWidth: 320)
                Spacer(minLength: 0)
                Button {
                    csv = CSVFileDocument(data: Data(DepotCSV.positions(shown, currency: "EUR").utf8))
                    exporting = true
                } label: {
                    Label("Als CSV exportieren …", systemImage: "square.and.arrow.up").lineLimit(1)
                }
                .buttonStyle(.borderless)
                .disabled(shown.isEmpty || !model.exportAllowed)
                .help("Exportiert, was die Tabelle gerade zeigt (Suche und Filter)")
            }
        }
    }

    private func table(_ shown: [DepotPosition]) -> some View {
        DepotPositionsTable(
            positions: shown, totalCount: positions.count, sort: $sort, wide: wide, currency: "EUR", onClassify: onClassify,
            copyAll: { model.copyHoldings(positions.map(\.clipboardLine).joined(separator: "\n")) },
            rowMenu: { p in
                ForEach(Self.holding(p, depots: depots, assets: assets), id: \.id) { d in
                    Button("Depot „\(redaction.masking(d.name))“ öffnen", systemImage: "arrow.right.circle") {
                        model.interactiveSidebarSelection = .account(d.id)
                    }
                }
            })
        .depotLabel { p in
            let names = Self.holding(p, depots: depots, assets: assets).map(\.name)
            return names.isEmpty ? nil : names.joined(separator: ", ")
        }
        .priceHistory(available: { PriceHistoryRequest(position: $0, accounts: []) != nil }, open: { p in
            // on a past day the position may be sold by now: any depot may have held it
            let holding = Self.holding(p, depots: depots, assets: assets)
            historyRequest = PriceHistoryRequest(position: p, accounts: (holding.isEmpty ? depots : holding).map(\.id))
            historyRequest?.members = Self.members(p, depots: holding, assets: assets)
        })
    }

    private func reload() async {
        let ids = depots.map(\.id)
        let loaded = try? await model.vaultOffMain { vault in
            try Dictionary(uniqueKeysWithValues: ids.map { ($0, try vault.depotValuePositions(accountId: $0)) })
        }
        // nil: locked or swapped meanwhile
        if !Task.isCancelled, let loaded = loaded ?? nil { histories = loaded }
    }
}
