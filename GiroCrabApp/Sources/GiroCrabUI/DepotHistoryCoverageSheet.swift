import SwiftUI
import GiroCrabCore

#if os(macOS)

/// "Datenlage" (design page: `docs/DEPOT_UND_VERMOEGEN_UI.md`): which days of a depot's value
/// history are covered by a fetch or an import, where it has gaps, and which positions have no
/// history. Read-only; the numbers come from `Vault.depotHistoryCoverage`, the gap rule is the core's.
struct DepotHistoryCoverageSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    /// The depots to show (empty: all).
    let accountIds: [Int64]
    @State private var coverage = DepotHistoryCoverageModel()
    @State private var demoBackfilled = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Datenlage").appFont(.title3, weight: .semibold)
                Text("Für welche Tage der Wertverlauf eines Depots Werte hat, woher sie stammen und wo Lücken sind.")
                    .appFont(.caption).foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            content
            HStack {
                Spacer()
                Button("Fertig") { dismiss() }.keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        #if os(macOS)
        .frame(width: 640, height: 600)
        #endif
        .task(id: "\(accountIds)-\(model.vaultRevision)") {
            await coverage.reload(model: model, accountIds: accountIds)
            // (developer) `--demo-sheet datenlage-nachgeladen`: reloads the gaps of the crypto depot once
            if model.options.demoSheetName == "datenlage-nachgeladen", !demoBackfilled,
               case .loaded(let depots) = coverage.load, let crypto = depots.first(where: \.crypto) {
                demoBackfilled = true
                await backfill(crypto.accountId)
            }
        }
    }

    @ViewBuilder
    private var content: some View {
        switch coverage.load {
        case .loading:
            ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
        case .failed(let message):
            VStack(alignment: .leading, spacing: 6) {
                Label("Datenlage konnte nicht geladen werden", systemImage: "exclamationmark.triangle")
                    .appFont(.caption, weight: .semibold).foregroundStyle(Theme.warning)
                Text(message).appFont(.caption2).foregroundStyle(Theme.tertiary).lineLimit(3)
                Button("Erneut versuchen") { Task { await coverage.reload(model: model, accountIds: accountIds) } }
                    .buttonStyle(.borderless).appFont(.caption)
                Spacer(minLength: 0)
            }
        case .loaded(let depots):
            if depots.isEmpty {
                Text("Keine Wertpapierdepots").appFont(.callout).foregroundStyle(Theme.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                loaded(depots)
            }
        }
    }

    private func loaded(_ depots: [DepotCoverage]) -> some View {
        let axis = CoverageAxis(depots)
        return ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                if let axis { axisLabels(axis) }
                ForEach(depots, id: \.accountId) { depot in
                    DepotCoverageSection(depot: depot, axis: axis, startsExpanded: depots.count == 1, onBackfill: backfill)
                }
                legend
            }
            .padding(.trailing, 6)
        }
    }

    /// Estimates the gaps of a crypto depot from daily prices, then shows the new data in place.
    private func backfill(_ accountId: Int64) async {
        _ = await model.backfillCryptoHistory(accountId: accountId)
        await coverage.reload(model: model, accountIds: accountIds, showsProgress: false)
    }

    private func axisLabels(_ axis: CoverageAxis) -> some View {
        HStack {
            Text(DateText.medium(axis.startText))
            Spacer()
            Text("Heute")
        }
        .appFont(.caption2, monospacedDigit: true).foregroundStyle(Theme.tertiary)
        .accessibilityHidden(true)
    }

    private var legend: some View {
        HStack(spacing: 14) {
            legendItem(CoverageTimeline.fetchTint, "Abruf")
            legendItem(CoverageTimeline.importTint, "Import")
            legendItem(CoverageTimeline.estimatedTint, "Berechnet")
            legendItem(CoverageTimeline.foreignTint, "Andere Währung")
            legendItem(Theme.warning, "Lücke")
        }
        .appFont(.caption2).foregroundStyle(Theme.secondary)
        .padding(.top, 4)
    }

    private func legendItem(_ color: Color, _ title: LocalizedStringKey) -> some View {
        HStack(spacing: 5) {
            RoundedRectangle(cornerRadius: 2).fill(color).frame(width: 12, height: 6)
            Text(title)
        }
    }
}

/// One depot: summary line and, expanded, its sources, gaps and positions.
struct DepotCoverageSection: View {
    let depot: DepotCoverage
    let axis: CoverageAxis?
    let onBackfill: (Int64) async -> Void
    @State private var expanded: Bool
    @State private var backfilling = false

    init(depot: DepotCoverage, axis: CoverageAxis?, startsExpanded: Bool, onBackfill: @escaping (Int64) async -> Void) {
        self.depot = depot
        self.axis = axis
        self.onBackfill = onBackfill
        _expanded = State(initialValue: startsExpanded)
    }

    private var held: [PositionCoverage] { depot.positions.filter(\.held) }
    private var ended: [PositionCoverage] { depot.positions.filter { !$0.held } }

    var body: some View {
        DisclosureGroup(isExpanded: $expanded) {
            VStack(alignment: .leading, spacing: 12) {
                totals
                if !depot.foreignCurrencies.isEmpty {
                    Text("Werte in \(depot.foreignCurrencies.joined(separator: ", ")) werden getrennt geführt und nicht in die Summe gerechnet.")
                        .appFont(.caption).foregroundStyle(Theme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if !held.isEmpty { positions(String(localized: "Positionen im Bestand"), held) }
                if !depot.heldWithoutHistory.isEmpty { withoutHistory }
                if !ended.isEmpty { endedPositions }
                if depot.crypto && !depot.gaps.isEmpty { backfillAction }
            }
            .padding(.top, 8)
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(depot.name).sensitive().appFont(.callout, weight: .semibold).lineLimit(1)
                Text(DepotCoverageText.summary(depot)).appFont(.caption).foregroundStyle(Theme.secondary)
                if depot.stale {
                    Label("Letzter Wert vom \(DateText.medium(depot.lastDate)), älter als drei Werktage", systemImage: "clock.badge.exclamationmark")
                        .appFont(.caption).foregroundStyle(Theme.warning)
                }
            }
        }
        .padding(12)
        .background(RoundedRectangle(cornerRadius: 10).fill(Theme.secondary.opacity(0.07)))
    }

    @ViewBuilder
    private var totals: some View {
        if depot.balanceOnly {
            Text("Dieses Depot meldet nur seinen Saldo. Ein Verlauf entsteht mit den nächsten Abrufen.")
                .appFont(.caption).foregroundStyle(Theme.secondary)
        } else if !depot.sources.isEmpty {
            VStack(alignment: .leading, spacing: 10) {
                Text("Depotwert").appFont(.caption, weight: .semibold).foregroundStyle(Theme.secondary)
                ForEach(depot.sources, id: \.source) { s in
                    timelineRow(title: DepotCoverageText.sourceTitle(s.source), detail: DepotCoverageText.sourceDetail(s),
                                spans: s.spans, gaps: s.source == "prices" ? [] : s.gaps, tint: CoverageTimeline.tint(source: s.source))
                }
                if depot.sources.count > 1 {
                    timelineRow(title: String(localized: "Zusammen"), detail: DepotCoverageText.summary(depot),
                                spans: depot.spans, gaps: depot.gaps, tint: CoverageTimeline.fetchTint)
                }
                if !depot.gaps.isEmpty { gapList }
            }
        }
    }

    private var backfillAction: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button {
                Task {
                    backfilling = true
                    await onBackfill(depot.accountId)
                    backfilling = false
                }
            } label: {
                Label("Fehlende Kurse nachladen", systemImage: "arrow.down.circle")
            }
            .disabled(backfilling)
            Text("Lädt die Tageskurse der fehlenden Tage nach. Der Depotwert dieser Tage ergibt sich aus Kurs und heutiger Menge; hat sich der Bestand geändert, ist er nur ein Näherungswert. Abgerufene und importierte Werte bleiben unverändert.")
                .appFont(.caption).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private var gapList: some View {
        VStack(alignment: .leading, spacing: 3) {
            ForEach(Array(depot.gaps.prefix(8).enumerated()), id: \.offset) { _, g in
                Label(DepotCoverageText.gap(DepotGapInfo(g, crypto: depot.crypto)), systemImage: "exclamationmark.circle")
                    .appFont(.caption, monospacedDigit: true).foregroundStyle(Theme.warning)
            }
            if depot.gaps.count > 8 {
                Text("und \(depot.gaps.count - 8) weitere").appFont(.caption).foregroundStyle(Theme.secondary)
            }
        }
    }

    private func timelineRow(title: String, detail: String, spans: [CoverageSpan], gaps: [CoverageGap],
                             tint: Color, name: String? = nil) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 8) {
                if let name {
                    Text(name).sensitive().lineLimit(1)
                } else {
                    Text(title)
                }
                Spacer(minLength: 8)
                Text(detail).foregroundStyle(Theme.secondary).lineLimit(1).truncationMode(.head)
            }
            .appFont(.caption)
            CoverageTimeline(axis: axis, spans: spans, gaps: gaps, tint: tint)
        }
        .accessibilityElement(children: .combine)
    }

    private func positions(_ title: String, _ list: [PositionCoverage]) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).appFont(.caption, weight: .semibold).foregroundStyle(Theme.secondary)
            ForEach(list, id: \.position) { p in
                timelineRow(title: "", detail: DepotCoverageText.position(p), spans: p.spans, gaps: p.gaps,
                            tint: p.foreignCurrency ? CoverageTimeline.foreignTint : CoverageTimeline.fetchTint,
                            name: p.name.isEmpty ? p.position : p.name)
            }
        }
    }

    private var withoutHistory: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Im Bestand ohne Wertverlauf (\(depot.heldWithoutHistory.count))")
                .appFont(.caption, weight: .semibold).foregroundStyle(Theme.secondary)
            ForEach(Array(depot.heldWithoutHistory.enumerated()), id: \.offset) { _, h in
                Text(h.name.isEmpty ? h.isin : h.name).sensitive().appFont(.caption).lineLimit(1)
            }
        }
    }

    private var endedPositions: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Wertverlauf ohne Bestand (\(ended.count))")
                .appFont(.caption, weight: .semibold).foregroundStyle(Theme.secondary)
            ForEach(ended, id: \.position) { p in
                timelineRow(title: "", detail: "\(DepotCoverageText.ended(p)) · \(DepotCoverageText.position(p))",
                            spans: p.spans, gaps: p.gaps,
                            tint: p.foreignCurrency ? CoverageTimeline.foreignTint : CoverageTimeline.fetchTint,
                            name: p.name.isEmpty ? p.position : p.name)
            }
        }
    }
}

/// A mini timeline on the sheet's shared axis: one segment per span, a mark per gap.
struct CoverageTimeline: View {
    static let fetchTint = Color.accentColor
    static let importTint = Color.teal
    static let foreignTint = Color.purple
    static let estimatedTint = Color.indigo

    static func tint(source: String) -> Color {
        switch source {
        case "import": importTint
        case "prices": estimatedTint
        default: fetchTint
        }
    }

    let axis: CoverageAxis?
    let spans: [CoverageSpan]
    let gaps: [CoverageGap]
    let tint: Color

    /// Offset and width of a span from `a` to `b` (0 … 1) on a line `width` wide. A span is at least
    /// `minWidth` wide and stays inside the line: one on the last axis day would otherwise start at
    /// the right edge and be clipped away.
    static func mark(_ a: Double, _ b: Double, width: Double, minWidth: Double) -> (x: Double, width: Double) {
        let w = min(width, max(minWidth, width * (b - a)))
        return (min(width * a, width - w), w)
    }

    var body: some View {
        GeometryReader { geo in
            let w = geo.size.width
            ZStack(alignment: .leading) {
                Capsule().fill(Theme.secondary.opacity(0.14))
                if let axis {
                    ForEach(Array(spans.enumerated()), id: \.offset) { _, s in
                        let m = Self.mark(axis.fraction(s.from), axis.fraction(s.to), width: w, minWidth: 3)
                        RoundedRectangle(cornerRadius: 2).fill(tint)
                            .frame(width: m.width)
                            .offset(x: m.x)
                    }
                    ForEach(Array(gaps.enumerated()), id: \.offset) { _, g in
                        let m = Self.mark(axis.fraction(g.from), axis.fraction(g.to), width: w, minWidth: 2)
                        Rectangle().fill(Theme.warning)
                            .frame(width: m.width)
                            .offset(x: m.x)
                    }
                }
            }
        }
        .frame(height: 8)
        .clipShape(Capsule())
        .accessibilityLabel(Text("\(spans.count) Abschnitte, \(gaps.count) Lücken"))
    }
}
#endif
