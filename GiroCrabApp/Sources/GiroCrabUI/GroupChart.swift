#if os(macOS)
import SwiftUI
import GiroCrabCore

/// The groups as the slices of a composition: drawn like the one of a depot, with a click on a slice opening it.
struct GroupSlices {
    /// Groups below zero (more refunds than expenses) have no slice.
    let slices: [DepotSlice]
    let total: Int64
    private let groups: [String: BookingGroup]

    init(_ page: GroupedPage, uncategorized: String) {
        let drawn = page.groups.groups.filter { $0.sumCents > 0 }
        // the largest ones get a colour of their own. It starts from the group, not from its rank; where two would
        // share one, one steps aside, so another set of largest groups can change a colour. The others are grey.
        let colors = DepotColors.colors(for: drawn.filter { $0.key != .uncategorized }.prefix(DepotColors.palette.count).map { Self.id($0.key) })
        slices = drawn.map {
            let id = Self.id($0.key), isRest = $0.key == .uncategorized
            return DepotSlice(id: id, label: $0.title(uncategorized: uncategorized), cents: $0.sumCents, count: 1,
                              color: colors[id] ?? WealthPalette.rest, unclassified: isRest, personal: page.request.place.by != .category)
        }
        total = drawn.reduce(0) { $0 + $1.sumCents }
        groups = Dictionary(uniqueKeysWithValues: drawn.map { (Self.id($0.key), $0) })
    }

    /// nil: the folded rest.
    func group(_ slice: DepotSlice) -> BookingGroup? { groups[slice.id] }

    static func id(_ key: BookingGroupKey) -> String {
        switch key {
        case .counterparty(let key): "m\(key)"
        case .category(let id, let direct): direct ? "d\(id)" : "c\(id)"
        case .uncategorized: "u"
        case .account(let id): "a\(id)"
        }
    }
}

/// The chart of the groups: their sum, the way to the opened one, and the groups themselves (docs/GRUPPIEREN_UI.md).
struct GroupChart: View {
    static let displayKey = "bookings.groupDisplay"
    @Environment(AppModel.self) private var model
    @Environment(\.chartAreaHeight) private var height
    @AppStorage(displayKey) private var display = CompositionDisplay.tiles

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let page = model.groupedPage {
                HStack(spacing: 14) {
                    GroupingSum(page: page)
                    if !model.grouping.path.isEmpty { GroupingPath() }
                    Spacer(minLength: 0)
                    GroupingNotes(page: page)
                }
                drawing(page)
            }
        }
        .frame(height: height, alignment: .top)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private func drawing(_ page: GroupedPage) -> some View {
        let groups = GroupSlices(page, uncategorized: model.uncategorizedLabel), picked = model.grouping.pickedKey
        if groups.slices.isEmpty {
            Text(page.side == .expenses ? "Keine Ausgaben im Zeitraum" : "Keine Einnahmen im Zeitraum")
                .appFont(.caption).foregroundStyle(Theme.secondary)
        } else {
            GeometryReader { geo in
                ScrollView {
                    CompositionDrawing(display: display, all: groups.slices, total: groups.total, currency: page.request.currency,
                                       // the bars are the list of all groups
                                       showAll: display == .bars,
                                       selected: picked.map(GroupSlices.id), select: { slice in
                        if let group = groups.group(slice) { model.openGroup(group, in: page, uncategorized: model.uncategorizedLabel) }
                    }, tileHeight: geo.size.height)
                }
                .scrollBounceBehavior(.basedOnSize)
                .environment(\.chartAreaHeight, geo.size.height)
            }
        }
    }
}

extension BookingGrouping {
    /// The opened group the chart picks out.
    var pickedKey: BookingGroupKey? { path.count > chartPlace.path.count ? path.last?.key : nil }
}

/// „Ausgaben 1.234,00 €“: the sum of the shown groups, or of the one picked out. The name changes the direction.
private struct GroupingSum: View {
    @Environment(AppModel.self) private var model
    let page: GroupedPage

    var body: some View {
        let grouping = model.grouping, side = grouping.place.side
        // the sum of another level or direction stays out while the new one loads
        let cents = page.side == side && page.request.isSameLevel(as: model.groupingRequest) ? page.sum(of: grouping.pickedKey) : nil
        HStack(spacing: 6) {
            Menu {
                Picker("Richtung", selection: Binding(get: { side }, set: { model.showGroupingSide($0) })) {
                    Text("Ausgaben").tag(FlowSide.expenses)
                    Text("Einnahmen").tag(FlowSide.income)
                }
                .pickerStyle(.inline).labelsHidden()
            } label: {
                HStack(spacing: 3) {
                    Text(side == .expenses ? "Ausgaben" : "Einnahmen").foregroundStyle(Theme.text)
                    Image(systemName: "chevron.up.chevron.down").font(.system(size: 9, weight: .semibold)).foregroundStyle(Theme.secondary)
                }
            }
            .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
            .help("Zwischen Ausgaben und Einnahmen wechseln")
            Text(cents.map { Money.format($0, currency: page.request.currency) } ?? "–")
                .fontWeight(.semibold).foregroundStyle(Theme.text).sensitive(.amounts)
        }
        .appFont(.callout, monospacedDigit: true)
        .fixedSize()
    }
}

/// The opened groups: each name leads back up.
struct GroupingPath: View {
    @Environment(AppModel.self) private var model
    @Environment(\.reportRedaction) private var redaction

    var body: some View {
        let steps = model.grouping.path
        HStack(spacing: 5) {
            crumb(model.bookingBandTitle, isAccount ? .personal : .labels, depth: 0)
            ForEach(steps.indices, id: \.self) { i in
                Image(systemName: "chevron.compact.right").font(.system(size: 11)).foregroundStyle(Theme.tertiary).accessibilityHidden(true)
                if i == steps.count - 1 {
                    Text(model.title(of: steps[i])).fontWeight(.semibold).sensitive(privacy(steps[i]))
                } else {
                    crumb(model.title(of: steps[i]), privacy(steps[i]), depth: i + 1)
                }
            }
        }
        .appFont(.callout)
        .lineLimit(1)
        .truncationMode(.middle)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Pfad")
    }

    private var isAccount: Bool {
        if case .account = model.shownSelection { true } else { false }
    }

    private func privacy(_ step: BookingGrouping.Step) -> ReportRedaction { step.dimension == .category ? .labels : .personal }

    private func crumb(_ name: String, _ privacy: ReportRedaction, depth: Int) -> some View {
        Button { model.goUpInGroups(to: depth) } label: { Text(name).sensitive(privacy) }
            .buttonStyle(.link)
            .help("Zurück zu \(redaction.masking(name, privacy))")
    }
}

/// What the sum leaves out, behind a button at the end of its line; nothing left out: no button.
private struct GroupingNotes: View {
    @Environment(\.textScale) private var textScale
    @State private var isShown = false
    let page: GroupedPage

    var body: some View {
        let neutral = page.groups.neutralCount, currencies = page.groups.otherCurrencyCount
        let below = page.groups.groups.filter { $0.sumCents < 0 }
        if neutral > 0 || currencies > 0 || !below.isEmpty {
            Button { isShown = true } label: { Image(systemName: "info.circle") }
                .buttonStyle(.plain).foregroundStyle(Theme.secondary)
                .help("Was hier nicht mitzählt")
                .accessibilityLabel("Was hier nicht mitzählt")
                .capturablePopover(isPresented: $isShown, arrowEdge: .bottom) {
                    VStack(alignment: .leading, spacing: 10) {
                        if neutral > 0 {
                            note(Text("Neutrale Buchungen: \(Int(neutral))"), "Umbuchungen und andere, die weder als Ausgabe noch als Einnahme zählen.")
                        }
                        if !below.isEmpty {
                            let cents = below.reduce(0) { $0 + $1.sumCents }
                            note(Text("Gruppen unter null: \(Money.format(cents, currency: page.request.currency))").sensitive(.amounts),
                                 "Hier kam mehr zurück, als ausgegeben oder eingenommen wurde. Die Summe zählt sie mit, das Diagramm zeigt sie nicht.")
                        }
                        if currencies > 0 {
                            note(Text("Buchungen in anderen Währungen: \(Int(currencies))"),
                                 "Weitere Währungen werden nicht umgerechnet und nicht in die Summe einbezogen.")
                        }
                    }
                    .padding(14)
                    .frame(width: 320 * textScale, alignment: .leading)
                }
        }
    }

    private func note(_ title: some View, _ text: LocalizedStringKey) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            title.appFont(.callout, weight: .semibold)
            Text(text).appFont(.caption).foregroundStyle(Theme.secondary)
        }
        .fixedSize(horizontal: false, vertical: true)
    }
}

/// The row that chooses the chart above the booking list. „Aus“ only hides it: an opened group still narrows the list.
struct BookingChartRow<Unit: View>: View {
    private enum Choice { case history, groups, off }

    /// The bar width of „Kontostand“.
    @ViewBuilder var unitMenu: Unit
    @Environment(AppModel.self) private var model
    @Environment(\.chartAreaFits) private var chartAreaFits
    @AppStorage(ViewLayout.compactHeaderKey) private var diagramHidden = false
    @AppStorage(GroupChart.displayKey) private var display = CompositionDisplay.tiles

    var body: some View {
        let isOpen = !diagramHidden && chartAreaFits
        let shown: Choice = !isOpen ? .off : model.showsGroups ? .groups : model.hasBalanceChart ? .history : .off
        HStack(spacing: 12) {
            Picker("Diagramm", selection: Binding(get: { shown }, set: show)) {
                if model.hasBalanceChart {
                    Text(model.showsCategoryView ? "Verlauf" : "Kontostand").tag(Choice.history)
                }
                if model.canGroupBookings { Text("Gruppen").tag(Choice.groups) }
                Text("Aus").tag(Choice.off)
            }
            .pickerStyle(.segmented).labelsHidden().fixedSize()
            .accessibilityIdentifier("bookings.chart")
            switch shown {
            case .history:
                HeaderChartControls(styles: DepotGroupChart.chartStyles(model), typesLast: true) { unitMenu }
            case .groups:
                dimensionMenu
                Spacer(minLength: 0)
                displayPicker
            case .off:
                Spacer(minLength: 0)
            }
        }
        .controlSize(.small)
        .padding(.horizontal, ViewLayout.sectionInset)
        .padding(.vertical, 6)
    }

    private func show(_ choice: Choice) {
        if choice != .off { model.showGroups(choice == .groups) }
        withAnimation(Motion.animation(.easeInOut(duration: 0.25))) { diagramHidden = choice == .off }
    }

    /// A pop-up button made by `Picker` keeps the width of its first, still empty layout (macOS 26: one letter).
    private var dimensionMenu: some View {
        let side = model.grouping.place.side, shown = model.grouping.dimension ?? .category
        return Menu {
            Picker("Gruppieren nach", selection: Binding(get: { shown }, set: { model.groupBookings(by: $0) })) {
                ForEach(model.grouping.options(in: model.groupingScope)) { Text(verbatim: $0.title(side)).tag($0) }
            }
            .pickerStyle(.inline).labelsHidden()
        } label: {
            Text(verbatim: shown.title(side))
        }
        .menuStyle(.button).buttonStyle(.bordered).fixedSize()
        .help("Gruppieren nach")
        .accessibilityLabel("Gruppieren nach")
        .accessibilityValue(Text(verbatim: shown.title(side)))
    }

    private var displayPicker: some View {
        Picker("Darstellung", selection: $display) {
            // tiles first; the pie last, where „Kontostand“ has it too
            ForEach(CompositionDisplay.allCases.reversed()) { d in
                Image(systemName: d.symbol).accessibilityLabel(d.title).help(d.title).tag(d)
            }
        }
        .pickerStyle(.segmented).labelsHidden().fixedSize()
        .help("Darstellung")
    }
}
#endif
