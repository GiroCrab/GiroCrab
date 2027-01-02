import SwiftUI

/// The figures of a depot, the Sachwerte account and Vermögen › Wertpapiere as columns (title above value) beside the
/// value chart (docs/DEPOT_UND_VERMOEGEN_UI.md). A second line only says what a figure leaves out, where one does.
struct DepotFigureRow<Trailing: View>: View {
    /// The data of the figure tiles; a divider separates today's holdings from the period.
    let figures: [DepotMetricTile]
    /// Controls of the page that need no row of their own.
    @ViewBuilder var trailing: () -> Trailing
    @State private var showsInfo = false

    private var shown: [DepotMetricTile] { figures.filter { !$0.inInfo } }
    private var groups: [[DepotMetricTile]] {
        [shown.filter { !$0.ofPeriod }, shown.filter(\.ofPeriod)].filter { !$0.isEmpty }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ViewThatFits(in: .horizontal) {
                line(.top) { row(.titleAbove) }
                line(.top) { row(.stacked) }
                // too narrow for both: the controls below the figures
                VStack(alignment: .leading, spacing: 6) {
                    ViewThatFits(in: .horizontal) {
                        line(.top, showsTrailing: false) { row(.titleAbove) }
                        line(.top, showsTrailing: false) { row(.stacked) }
                        line(.top, showsTrailing: false) { grid(columns: 2) }
                        line(.top, showsTrailing: false) { grid(columns: 1) }
                    }
                    trailing()
                }
            }
            if let note = DepotFigures.note(figures) {
                Text(note).appFont(.caption).foregroundStyle(BandText.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func line(_ alignment: VerticalAlignment, showsTrailing: Bool = true, @ViewBuilder _ figures: () -> some View) -> some View {
        HStack(alignment: alignment, spacing: 12) {
            figures()
            Spacer(minLength: 0)
            if showsTrailing { trailing() }
        }
    }

    private var infoButton: some View {
        Button { showsInfo.toggle() } label: {
            Image(systemName: "info.circle").appFont(.caption).foregroundStyle(.secondary)
                #if os(iOS)
                // a finger's size that takes no more room than the title it stands beside
                .frame(width: 44, height: 44).contentShape(Rectangle()).padding(-14)
                #endif
        }
        .buttonStyle(.borderless)
        .help(infoTitle)
        .accessibilityLabel(Text(infoTitle))
        .capturablePopover(isPresented: $showsInfo, arrowEdge: .bottom) { DepotFigureInfo(figures: figures) }
    }

    private var infoTitle: LocalizedStringKey {
        figures.contains(where: \.inInfo) ? "Gebühren, Steuern und Erklärung der Kennzahlen" : "Erklärung der Kennzahlen"
    }

    /// The info button belongs to the title of the last figure (securities: the distributions).
    private func cell(_ group: Int, _ index: Int, _ style: DepotFigureCell.Style) -> some View {
        let last = group == groups.count - 1 && index == groups[group].count - 1
        return DepotFigureCell(tile: groups[group][index], style: style, info: last ? AnyView(infoButton) : nil)
    }

    private func row(_ style: DepotFigureCell.Style) -> some View {
        HStack(alignment: .top, spacing: 20) {
            ForEach(groups.indices, id: \.self) { g in
                if g > 0 { Divider() }
                ForEach(groups[g].indices, id: \.self) { cell(g, $0, style) }
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    /// Each group starts a new line.
    private func grid(columns: Int) -> some View {
        Grid(alignment: .topLeading, horizontalSpacing: 24, verticalSpacing: 10) {
            ForEach(groups.indices, id: \.self) { g in
                if g > 0 { Divider().gridCellUnsizedAxes(.horizontal) }
                ForEach(Array(stride(from: 0, to: groups[g].count, by: columns)), id: \.self) { start in
                    GridRow {
                        ForEach(start..<min(start + columns, groups[g].count), id: \.self) {
                            cell(g, $0, .stacked)
                        }
                    }
                }
            }
        }
    }
}

extension DepotFigureRow where Trailing == EmptyView {
    init(figures: [DepotMetricTile]) { self.init(figures: figures) { EmptyView() } }
}

enum DepotFigures {
    /// What limits the figures of the row, in one line; nil when nothing does.
    static func note(_ figures: [DepotMetricTile]) -> String? {
        let notes = figures.filter { !$0.inInfo }.compactMap { tile in
            tile.note.map { "\(String(localized: tile.title)): \($0)" }
        }
        return notes.isEmpty ? nil : notes.joined(separator: " · ")
    }

    /// Figures with the same explanation (fees, taxes) share one paragraph.
    static func help(_ figures: [DepotMetricTile]) -> String {
        var paragraphs: [(titles: [String], help: String)] = []
        for figure in figures {
            let title = String(localized: figure.title)
            if paragraphs.last?.help == figure.help {
                paragraphs[paragraphs.count - 1].titles.append(title)
            } else {
                paragraphs.append(([title], figure.help))
            }
        }
        return paragraphs.map { "\($0.titles.joined(separator: ", ")): \($0.help)" }.joined(separator: "\n\n")
    }
}

/// Behind the info button: the figures the row leaves out, then what each figure means.
struct DepotFigureInfo: View {
    @Environment(\.textScale) private var textScale
    let figures: [DepotMetricTile]

    var body: some View {
        ViewThatFits(in: .vertical) {
            content
            ScrollView { content }
        }
        .padding()
        .frame(width: 380 * textScale)
        .frame(maxHeight: 520 * textScale)
        #if os(iOS)
        .presentationCompactAdaptation(.popover)
        #endif
    }

    private var content: some View {
        let extra = figures.filter(\.inInfo)
        return VStack(alignment: .leading, spacing: 10) {
            ForEach(extra.indices, id: \.self) { i in
                HStack(alignment: .firstTextBaseline) {
                    Text(extra[i].title)
                    Spacer(minLength: 12)
                    if let value = extra[i].value {
                        Text(value).sensitive(.amounts).monospacedDigit().foregroundStyle(extra[i].tint).fixedSize()
                    } else {
                        Text("Nicht verfügbar").foregroundStyle(BandText.secondary)
                    }
                }
                .appFont(.body, weight: .semibold)
                .accessibilityElement(children: .combine)
            }
            if !extra.isEmpty {
                ForEach(extra.first?.note.map { [$0] } ?? [], id: \.self) {
                    Text($0).appFont(.caption).foregroundStyle(BandText.secondary)
                }
                Divider()
            }
            Text(verbatim: DepotFigures.help(figures)).appFont(.callout)
        }
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct DepotFigureCell: View {
    enum Style {
        case titleAbove, stacked
    }

    let tile: DepotMetricTile
    let style: Style
    /// A button of its own beside the title, over the cell that may be a button itself.
    var info: AnyView?
    @State private var hovered = false
    @Environment(\.textScale) private var textScale

    var body: some View {
        cell.overlay(alignment: .topLeading) {
            if let info { HStack(spacing: 4) { titleText.hidden(); info } }
        }
    }

    @ViewBuilder
    private var cell: some View {
        if let action = tile.action {
            Button(action: action) { content.contentShape(Rectangle()) }.buttonStyle(.plain)
                .onHover { hovered = $0 }
                .help("\(tile.help)\n\n\(String(localized: "Ein Klick öffnet die Ausschüttungen."))")
        } else {
            content
        }
    }

    private var content: some View {
        Group {
            switch style {
            case .titleAbove:
                VStack(alignment: .leading, spacing: 2) {
                    title
                    HStack(alignment: .firstTextBaseline, spacing: 6) { value; detail }
                }
            case .stacked:
                VStack(alignment: .leading, spacing: 2) { title; value; detail }
            }
        }
        .help(tile.help)
        .accessibilityElement(children: .combine)
    }

    private var title: some View {
        HStack(spacing: 4) {
            titleText
            // room for the button laid over it
            if info != nil { Image(systemName: "info.circle").appFont(.caption).hidden() }
        }
    }

    private var titleText: some View {
        HStack(spacing: 4) {
            Text(tile.title).underline(hovered)
            #if os(iOS)
            // no pointer that shows the way into the view behind the figure
            if tile.action != nil { Image(systemName: "chevron.right").imageScale(.small).accessibilityHidden(true) }
            #endif
        }
        .appFont(.caption, weight: .medium).foregroundStyle(BandText.secondary).lineLimit(1).fixedSize()
    }

    @ViewBuilder
    private var value: some View {
        if let value = tile.value {
            Text(value).sensitive(.amounts)
                .appFont(.title3, weight: .semibold, monospacedDigit: true).foregroundStyle(tile.tint)
                .lineLimit(1).fixedSize()
        } else {
            Text(verbatim: "–").appFont(.title3, weight: .semibold).foregroundStyle(BandText.tertiary)
                .accessibilityLabel(Text("Nicht verfügbar"))
        }
    }

    @ViewBuilder
    private var detail: some View {
        if tile.value != nil, let detail = tile.detail {
            Text(detail).sensitive(.amounts)
                .appFont(.caption, monospacedDigit: true)
                .foregroundStyle(tile.tint.spec == Theme.textSpec ? BandText.secondary : tile.tint)
                .lineLimit(1)
                // as wide as the text, but a long item name (Sachwerte) is cut
                .frame(maxWidth: 220 * textScale, alignment: .leading).fixedSize(horizontal: true, vertical: false)
        }
    }
}
