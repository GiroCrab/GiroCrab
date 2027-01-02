import SwiftUI
import GiroCrabCore

/// How the selected account is presented. THE single place that decides it
/// (`AppModel.presentation`): routing, toolbar, shortcuts and the command palette follow this.
enum AccountPresentation: Equatable {
    /// Bookings of a cash account, a group, a category …: `BookingStreamView`.
    case bookings
    /// A securities depot: holdings and securities activities (`DepotDetailView`).
    case securities(Int64)
    /// A Sachwerte account: items with their own valuations (`TangibleAccountDetailView`).
    case tangible(Int64)
}

/// Page frame of the "holdings" views (securities depot, Sachwerte): banners, header, figures,
/// analysis and the actual content, in one scroll view. The frame knows no account kind and loads
/// nothing: each kind brings its own header, figures and content as slots and owns its data. The
/// search belongs to the frame's host view, never to the booking search.
struct AssetAccountFrame<Top: View, Header: View, Metrics: View, Analysis: View, Content: View>: View {
    @Environment(AppModel.self) private var model
    @Environment(\.textScale) private var textScale

    let searchText: Binding<String>
    let searchPrompt: LocalizedStringKey
    /// A click on the empty space around the cards (Sachwerte: ends the item selection).
    var backgroundTap: (() -> Void)?
    var minContentHeight: CGFloat?
    /// A row of the content to scroll to.
    var reveal: RowReveal?
    let top: () -> Top
    let header: () -> Header
    /// Receives whether the window is wide enough for the table layouts.
    let metrics: (Bool) -> Metrics
    let analysis: () -> Analysis
    let content: (Bool) -> Content

    /// Wide enough for the table layouts. Updated only when the layout switches, so a resize
    /// does not re-run the frame at every step.
    @State private var wide = false

    init(
        searchText: Binding<String>,
        searchPrompt: LocalizedStringKey,
        backgroundTap: (() -> Void)? = nil,
        minContentHeight: CGFloat? = nil,
        reveal: RowReveal? = nil,
        @ViewBuilder top: @escaping () -> Top,
        @ViewBuilder header: @escaping () -> Header,
        @ViewBuilder metrics: @escaping (Bool) -> Metrics,
        @ViewBuilder analysis: @escaping () -> Analysis,
        @ViewBuilder content: @escaping (Bool) -> Content
    ) {
        self.searchText = searchText
        self.searchPrompt = searchPrompt
        self.backgroundTap = backgroundTap
        self.minContentHeight = minContentHeight
        self.reveal = reveal
        self.top = top
        self.header = header
        self.metrics = metrics
        self.analysis = analysis
        self.content = content
    }

    var body: some View {
        VStack(spacing: 0) {
            BankingPolicyBanner()
            AnnouncementBanner()
            ScrollView {
                VStack(alignment: .leading, spacing: ViewLayout.assetBlockSpacing) {
                    #if os(macOS)
                    // The header starts with the band, edge to edge; its other parts keep the inset.
                    header().padding(.horizontal, -20).padding(.top, -18)
                    #endif
                    // Marketing screenshots (`--screenshot`) look like a real vault: no demo banner.
                    if model.demoActive && !LaunchOptions.current.hidesDemoBanner {
                        // same gap to the first card as above the booking list (#1538)
                        DemoBanner()
                            .padding(.bottom, ViewLayout.demoBannerBottomPadding(stackSpacing: ViewLayout.assetBlockSpacing))
                    }
                    top()
                    #if os(iOS)
                    header().padding(.horizontal, -20)
                    #endif
                    metrics(wide)
                    // what filters the table stands closer to it than the blocks above
                    VStack(alignment: .leading, spacing: ViewLayout.cardSpacing) {
                        analysis()
                        content(wide)
                    }
                }
                .frame(maxWidth: .infinity, minHeight: minContentHeight, alignment: .topLeading)
                .padding(.horizontal, 20)
                .padding(.top, 18)
                .padding(.bottom, 18)
                // a background layer, so it never sees clicks on the rows
                .background {
                    if let backgroundTap {
                        Color.clear.contentShape(Rectangle()).onTapGesture(perform: backgroundTap)
                    }
                }
                .onGeometryChange(for: Bool.self) { [textScale] in $0.size.width >= 700 * textScale } action: { wide = $0 }
            }
            .scrollBounceBehavior(.basedOnSize)
            .modifier(RowRevealScroll(reveal: reveal))
        }
        #if os(macOS)
        // the grey window ground of the booking list below its header band
        .background(Theme.systemBackground)
        #else
        .background(Theme.canvas)
        #endif
        #if os(iOS)
        .mobileToolbarSearch(text: searchText, prompt: searchPrompt)
        #else
        .searchable(text: searchText, placement: .toolbar, prompt: searchPrompt)
        #endif
        #if os(iOS)
        .modifier(MainToolbar())
        .modifier(WindowTitle())
        .refreshable { await model.refreshCurrentView() }
        #endif
        .bookingOutputSheets()
    }
}

/// A request to scroll to a list row and tint it for a moment; asking for the same row again is a new one.
struct RowReveal: Equatable {
    let id: Int64
    private let request = UUID()

    init(id: Int64) { self.id = id }
}

private struct RowRevealScroll: ViewModifier {
    let reveal: RowReveal?

    func body(content: Content) -> some View {
        ScrollViewReader { proxy in
            content.task(id: reveal) {
                guard let reveal else { return }
                // twice: the first pass lays out the lazy rows around the target, whose heights were only estimated
                for _ in 0..<2 {
                    try? await Task.sleep(for: .milliseconds(80))
                    guard !Task.isCancelled else { return }
                    proxy.scrollTo(reveal.id, anchor: .center)
                }
            }
        }
    }
}

/// A holdings view's band, chart and filters. The cash views use `StreamHeaderCard`.
struct AssetHeaderCard<Subtitle: View, ValueNote: View, Accessory: View, Actions: View>: View {
    @Environment(AppModel.self) private var model
    @Environment(\.reportRedaction) private var redaction
    @AppStorage(ViewLayout.compactHeaderKey) private var diagramHidden = false
    @AppStorage(ViewLayout.lastFetchKey) private var showLastFetch = true
    private var identity = AccountIdentity()
    @Environment(\.chartAreaFits) private var chartAreaFits
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif
    @State private var showDocuments = false

    let account: Account
    let title: String
    let valueCents: Int64
    /// No complete value yet (`DepotValue.isUnknown`): „—“, and nothing to copy.
    var valueUnknown = false
    let valueLabel: String
    /// The band's one more line (macOS): item count.
    var bandExtra: String?
    /// A depot: bank, number and holder in the band's line like an account's, the item count after them.
    var showsIdentity = false
    /// A securities depot has no pay cycle, so its period menu hides "since last salary".
    var periodForDepot = false
    var valueHelp: LocalizedStringKey?
    /// Name, subtitle and value only: no chart, no period menu, no fold button (a depot's "Ausschüttungen"
    /// tab, which has its own period and figures). A header the user folded stays folded.
    var plain = false
    let subtitle: () -> Subtitle
    let valueNote: () -> ValueNote
    /// The `DepotFigureRow`: directly above the chart, on the iPhone below it. Shown without the chart too.
    var figures: [DepotMetricTile] = []
    /// The chart below the value (an `AssetValueChart`): finished data, no query of its own.
    let accessory: () -> Accessory
    /// Receives whether the chart is shown: what its card offers is not repeated here.
    let actions: (Bool) -> Actions

    init(
        account: Account,
        title: String,
        valueCents: Int64,
        valueUnknown: Bool = false,
        valueLabel: String,
        bandExtra: String? = nil,
        showsIdentity: Bool = false,
        periodForDepot: Bool = false,
        valueHelp: LocalizedStringKey? = nil,
        plain: Bool = false,
        @ViewBuilder subtitle: @escaping () -> Subtitle,
        @ViewBuilder valueNote: @escaping () -> ValueNote,
        figures: [DepotMetricTile] = [],
        @ViewBuilder accessory: @escaping () -> Accessory,
        @ViewBuilder actions: @escaping (Bool) -> Actions
    ) {
        self.account = account
        self.title = title
        self.valueCents = valueCents
        self.valueUnknown = valueUnknown
        self.valueLabel = valueLabel
        self.bandExtra = bandExtra
        self.showsIdentity = showsIdentity
        self.periodForDepot = periodForDepot
        self.valueHelp = valueHelp
        self.plain = plain
        self.subtitle = subtitle
        self.valueNote = valueNote
        self.figures = figures
        self.accessory = accessory
        self.actions = actions
    }

    private var currency: String { account.currency.isEmpty ? "EUR" : account.currency }

    private var showsChart: Bool { !plain && !diagramHidden && chartAreaFits && model.hasDiagram }
    private var details: [(id: AccountIdentity.Detail, text: String)] {
        showsIdentity ? identity.depotDetails(account, positions: bandExtra ?? "") : []
    }
    private var fetch: BandFetch? {
        guard showLastFetch, !redaction.contains(.personal) else { return nil }
        return BandFetch(model.lastFetchText(for: account, absolute: true), title: title,
                         follows: showsIdentity ? !details.isEmpty : bandExtra != nil, wraps: showsIdentity && identity.wraps)
    }
    private var allowsCopy: Bool { model.exportAllowed && redaction.allowsWholeBookingCopy }
    private var figuresBelowChart: Bool {
        #if os(iOS)
        sizeClass == .compact
        #else
        false
        #endif
    }

    var body: some View {
        @Bindable var model = model
        VStack(alignment: .leading, spacing: 9) {
            ViewBand(fetch: fetch) {
                Text(title).sensitive().contextMenu {
                    if allowsCopy { AccountCopyMenu(account: account) }
                }
            } value: {
                Text(valueUnknown ? "—" : Money.format(valueCents, currency: currency)).sensitive(.amounts)
                    .contextMenu {
                        if allowsCopy, !valueUnknown {
                            Button("\(valueLabel) kopieren", systemImage: "doc.on.doc") {
                                model.copyHoldings(Money.clipboard(valueCents))
                            }
                        }
                    }
            } caption: {
                Text(valueLabel).help(valueHelp ?? "")
            } extra: {
                if showsIdentity {
                    AccountIdentityLine(account: account, details: details, wraps: identity.wraps, dots: !identity.wraps)
                } else if let bandExtra { Text(bandExtra).sensitive(.amounts) }
            }
            belowBand.padding(.horizontal, ViewLayout.assetBlockInset)
            Group {
                if !figuresBelowChart { figureRow }
                if showsChart { accessory() }
                if figuresBelowChart { figureRow }
            }
            .padding(.horizontal, ViewLayout.assetBlockInset)
        }
        .capturableSheet(isPresented: $showDocuments) { AccountDocumentsSheet(account: account) }
        .capturablePopover(isPresented: $model.showCustomPeriod, arrowEdge: .bottom) { CustomPeriodForm() }
    }

    /// A depot on the Mac: the controls stand at the end of the figures instead of in a row of their own.
    private var controlsBesideFigures: Bool {
        #if os(macOS)
        showsIdentity && !figures.isEmpty
        #else
        false
        #endif
    }

    @ViewBuilder
    private var figureRow: some View {
        if !figures.isEmpty {
            DepotFigureRow(figures: figures) {
                if controlsBesideFigures { HStack(spacing: 12) { controls }.fixedSize() }
            }
        }
    }

    /// What the band has no room for, and beside it (below it where the width does not allow it) the controls.
    @ViewBuilder
    private var belowBand: some View {
        let lines = VStack(alignment: .leading, spacing: 3) {
            subtitle()
            valueNote()
        }
        if plain || controlsBesideFigures {
            // no stack: without any line it must not leave a gap
            subtitle()
            valueNote()
        } else {
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    lines
                    Spacer(minLength: 8)
                    HStack(spacing: 12) { controls }
                }
                VStack(alignment: .leading, spacing: 6) {
                    lines
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 12) { controls }
                        VStack(alignment: .leading, spacing: 6) { controls }
                    }
                }
            }
        }
    }

    /// Documents (and, without the chart, the period) stay at hand, with the kind-specific actions.
    private var controls: some View {
        Group {
            // with the chart shown, the period chips of its card choose the period (`AssetValueChart`)
            if !showsChart { PeriodMenuButton(forDepot: periodForDepot) }
            actions(showsChart)
            #if os(iOS)
            if allowsCopy {
                Menu { AccountCopyMenu(account: account) } label: {
                    Image(systemName: "doc.on.doc").mobileTouchTarget()
                }
                .accessibilityLabel("In Zwischenablage kopieren")
            }
            #endif
            Button { showDocuments = true } label: {
                let label = Label("Dokumente", systemImage: "doc.text").lineLimit(1).fixedSize(horizontal: true, vertical: false)
                #if os(iOS)
                label.mobileTouchTarget()
                #else
                // a depot has this button alone in the row of its figures
                if showsIdentity { label.labelStyle(.iconOnly) } else { label }
                #endif
            }
            .buttonStyle(.borderless)
            .help("Dokumente")
        }
        .appFont(.caption)
        .foregroundStyle(BandText.secondary)
    }
}

/// The value chart of a holdings view as a card: title, € / % and period in one row, below it the change
/// over the period, the chart and what limits it. It is handed finished data and runs no vault query: the
/// host decides which series it shows (account, selected item, a future depot valuation history) and
/// in which state. Missing valuations are never filled in: a single value is a sentence, not a line.
/// The chart reads only with real values; the big total in the header is not touched by hovering.
/// Above the chart: the change since the start of the period (or the hovered day), the € / % switch
/// and the period chips. Layout and rules: `docs/DEPOT_UND_VERMOEGEN_UI.md`.
struct AssetValueChart: View {
    enum Content {
        case loading
        /// Not supported (yet): says so plainly instead of drawing anything.
        case unavailable(String)
        case failed(String, retry: (() -> Void)?)
        /// The value history of securities depots: a step line in the depots' currency, with the
        /// coverage of the sum (partial sums are dashed and say so).
        /// `from` / `to`: the shown period (ISO, nil = open); the axis spans it.
        case depot([DepotValuePoint], from: String?, to: String?)
    }

    /// Which period chips sit above the chart.
    enum PeriodControl {
        /// A depot or a sum of depots: no pay cycle.
        case depot
        /// Other assets (Sachwerte): the app's period as it is.
        case general
    }

    @Environment(\.chartAreaHeight) private var chartAreaHeight
    let content: Content
    var currency = "EUR"
    /// What a sum leaves out (depots in another currency), shown like a partial sum.
    var excludedNote: String?
    var periodControl: PeriodControl = .depot
    /// Opens the "Datenlage" from the card's menu; nil: the menu has nothing to offer and is left out.
    var showCoverage: (() -> Void)?
    /// Optional pinned reference date (ISO `YYYY-MM-DD`).
    var selectedDate: String? = nil
    /// Optional click/tap handler returning the selected ISO day.
    var onSelect: ((String) -> Void)? = nil

    /// Height the card gives back to the page because the figures above it take more there.
    var givesBack: CGFloat = 0

    @Environment(\.textScale) private var textScale
    @AppStorage(ValueChartUnit.defaultsKey) private var unit: ValueChartUnit = .amount
    /// The ISO day under the pointer (the line above the chart names it).
    @State private var hoveredDay: String?
    @State private var showsExplanation = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ValueChartLayout(chartHeight: chartAreaHeight, total: chartAreaHeight + ValueChartLayout.barSpace * textScale - givesBack) {
                bar
                if let drawnPoints, case .depot(_, let from, let to) = content { curve(drawnPoints, from: from, to: to) }
            }
            switch content {
            case .loading:
                ProgressView().controlSize(.small).frame(maxWidth: .infinity)
            case .unavailable(let text):
                note(text)
            case .failed(let message, let retry):
                VStack(alignment: .leading, spacing: 4) {
                    Label("Verlauf konnte nicht geladen werden", systemImage: "exclamationmark.triangle")
                        .appFont(.caption, weight: .semibold).foregroundStyle(BandText.warning)
                    Text(message).appFont(.caption2).foregroundStyle(BandText.tertiary).lineLimit(2)
                    if let retry { Button("Erneut versuchen", action: retry).buttonStyle(.borderless).appFont(.caption) }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            case .depot(let points, let from, _):
                if drawnPoints != nil { limits(points, from: from) }
            }
        }
        .card()
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Wertverlauf")
    }

    /// A line to draw: at least two valued days.
    private var drawnPoints: [DepotValuePoint]? {
        if case .depot(let points, _, _) = content, DepotValueHistory.valued(points).count > 1 { return points }
        return nil
    }

    /// In place of the change where there is no line to draw.
    private var tooFewValues: (text: String, namesAmount: Bool)? {
        guard case .depot(let points, _, _) = content else { return nil }
        let valued = DepotValueHistory.valued(points)
        guard let only = valued.first else { return (String(localized: "Keine Bewertungen im gewählten Zeitraum"), false) }
        return valued.count > 1 ? nil
            : (String(localized: "Nur eine Bewertung: \(DateText.medium(only.date)) · \(Money.format(only.valueCents, currency: currency))"), true)
    }

    // MARK: the bar above the chart

    /// The change on the left, the controls on the right, in one row; narrow (iPhone): the chips below it.
    private var bar: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 10) {
                change.fixedSize()
                Spacer(minLength: 8)
                unitPicker
                chips.fixedSize()
                menu
            }
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 10) {
                    change
                    Spacer(minLength: 8)
                    unitPicker
                    menu
                }
                chips
            }
        }
    }

    @ViewBuilder
    private var change: some View {
        if let drawnPoints {
            ZStack(alignment: .leading) {
                // as wide as the line gets under the pointer: hovering must not change the bar's layout
                ValueChangeLine(points: drawnPoints, currency: currency, hoveredDay: drawnPoints.max { $0.valueCents < $1.valueCents }?.date)
                    .hidden()
                ValueChangeLine(points: drawnPoints, currency: currency, hoveredDay: hoveredDay)
            }
            .help(DepotValueHistory.footnote)
        } else if let tooFewValues {
            Text(tooFewValues.text).sensitive(tooFewValues.namesAmount ? .amounts : []).appFont(.caption).foregroundStyle(BandText.secondary)
        }
    }

    /// Only where a percent line can be drawn.
    @ViewBuilder
    private var unitPicker: some View {
        if let drawnPoints, DepotValueHistory.percentChange(drawnPoints) != nil {
            ValueChartUnitPicker(unit: $unit, currency: currency)
        }
    }

    private var chips: some View { ChartPeriodChips(forDepot: periodControl == .depot) }

    @ViewBuilder
    private var menu: some View {
        if showCoverage != nil || drawnPoints != nil {
            Menu {
                if drawnPoints != nil {
                    Button("Was die Veränderung bedeutet", systemImage: "info.circle") { showsExplanation = true }
                }
                if let showCoverage {
                    Button("Datenlage …", systemImage: "calendar.badge.checkmark", action: showCoverage)
                }
            } label: {
                Label("Weitere Optionen", systemImage: "ellipsis.circle").labelStyle(.iconOnly)
                    #if os(iOS)
                    .mobileTouchTarget()
                    #endif
            }
            .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
            .help("Weitere Optionen")
            .capturablePopover(isPresented: $showsExplanation, arrowEdge: .bottom) {
                Text(DepotValueHistory.footnote).appFont(.body)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding().frame(width: 290 * textScale)
                    #if os(iOS)
                    .presentationCompactAdaptation(.popover)
                    #endif
            }
        }
    }

    // MARK: chart

    /// Its height comes from the `ValueChartLayout`.
    private func curve(_ points: [DepotValuePoint], from: String?, to: String?) -> some View {
        let period = from.flatMap { DateText.parseISODay($0) }.map { start in
            start...(to.flatMap { DateText.parseISODay($0) } ?? Date())
        }
        let shownUnit = DepotValueHistory.percentChange(points) == nil ? ValueChartUnit.amount : unit
        return DepotValueChart(points: points, currency: currency, period: period, unit: shownUnit,
                               hover: $hoveredDay, selectedDate: selectedDate, onSelect: onSelect,
                               // up to today the last value is the view's figure on the band
                               labelsEnd: Self.endsInPast(to))
            .sensitive(.amounts)
    }

    /// What limits the line drawn.
    @ViewBuilder
    private func limits(_ points: [DepotValuePoint], from: String?) -> some View {
        if let start = DepotValueHistory.startNote(points, from: from) {
            Text(start).appFont(.caption2).foregroundStyle(BandText.secondary)
        }
        if let coverage = DepotValueHistory.coverageNote(points) {
            Label(coverage, systemImage: "chart.line.uptrend.xyaxis")
                .appFont(.caption2, weight: .semibold).foregroundStyle(BandText.warning)
        }
        if let excludedNote {
            Label(excludedNote, systemImage: "dollarsign.circle")
                .appFont(.caption2, weight: .semibold).foregroundStyle(BandText.warning)
        }
    }

    /// Whether a period (ISO end, nil: open) is over, so its last value is not today's.
    static func endsInPast(_ to: String?, today: Date = Date()) -> Bool {
        to.map { $0 < DateText.iso(today) } ?? false
    }

    private func note(_ text: String) -> some View {
        Text(text).appFont(.caption).foregroundStyle(BandText.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The bar and, below it, the curve: what the bar leaves of `total` goes to the curve, never less than `chartHeight`.
/// So the card keeps its height whether the bar takes one row or two.
struct ValueChartLayout: Layout {
    /// What the card has above the curve at most before the curve stops growing.
    static let barSpace: CGFloat = 53

    let chartHeight: CGFloat
    let total: CGFloat
    private let spacing: CGFloat = 8

    private func heights(_ width: CGFloat?, _ subviews: Subviews) -> (bar: CGFloat, chart: CGFloat) {
        let bar = subviews.first?.sizeThatFits(.init(width: width, height: nil)).height ?? 0
        return (bar, subviews.count > 1 ? max(chartHeight, total - bar - spacing) : 0)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let h = heights(proposal.width, subviews)
        let width = proposal.width ?? subviews.map { $0.sizeThatFits(.unspecified).width }.max() ?? 0
        return CGSize(width: width, height: h.chart > 0 ? h.bar + spacing + h.chart : h.bar)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let h = heights(bounds.width, subviews)
        subviews.first?.place(at: bounds.origin, proposal: .init(width: bounds.width, height: h.bar))
        if subviews.count > 1 {
            subviews[1].place(at: CGPoint(x: bounds.minX, y: bounds.minY + h.bar + spacing),
                              proposal: .init(width: bounds.width, height: h.chart))
        }
    }
}

/// At rest "+1.140,00 € · +7,4 % seit 01.06.2026", while hovering the day, its value and its change.
/// The amount change only between days with the same coverage (a joining depot is no gain); the
/// percentage continues across a join (`DepotValueHistory.percentChange`).
private struct ValueChangeLine: View {
    /// At least two valued days.
    let points: [DepotValuePoint]
    let currency: String
    let hoveredDay: String?

    var body: some View {
        let valued = DepotValueHistory.valued(points)
        // a hovered day before the first value, past the last value or in a gap has no value
        let hovered = hoveredDay.flatMap { DepotValueHistory.hoveredPoint(on: $0, in: points) }
        let unknown = hoveredDay != nil && hovered == nil
        let point = hovered ?? valued[valued.count - 1]
        let index = points.lastIndex { $0.date == point.date } ?? points.count - 1
        let change = unknown ? nil : DepotValueHistory.periodChange(points, upTo: index)
        let percent = unknown ? nil : DepotValueHistory.percentChange(of: [point], in: points)?.first
        let tint = BandText.amount(change?.cents ?? Int64(((percent ?? 0) * 100).rounded()))
        let parts = [change.map { Money.signed($0.cents, currency: currency) },
                     percent.map { DepotFormat.percent($0, signed: true, digits: 1) }].compactMap { $0 }
        let day = hoveredDay.map { Text(DateText.medium($0)).appFont(.caption).foregroundStyle(BandText.secondary) }
        let since = unknown ? nil : Text(hoveredDay == nil ? "seit \(DateText.medium(valued[0].date))" : "seit Beginn")
            .appFont(.caption).foregroundStyle(BandText.secondary)
        let value = Group {
            if unknown {
                Text("kein Wert bekannt").appFont(.callout).foregroundStyle(BandText.secondary)
            } else if hoveredDay != nil {
                Text(Money.format(point.valueCents, currency: currency)).sensitive(.amounts)
                    .appFont(.title3, weight: .semibold, monospacedDigit: true).foregroundStyle(Theme.text)
            }
        }
        let amounts = parts.isEmpty ? nil : Text(parts.joined(separator: " · ")).sensitive(.amounts).foregroundStyle(tint)
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                day
                value
                amounts.appFont(.title3, weight: .semibold, monospacedDigit: true)
                since
            }
            .lineLimit(1)
            // too narrow (iPhone): two lines; an amount wraps and is never cut
            VStack(alignment: .leading, spacing: 1) {
                if hoveredDay != nil { HStack(alignment: .firstTextBaseline, spacing: 6) { day; value } }
                amounts.appFont(hoveredDay == nil ? .title3 : .caption, weight: .semibold, monospacedDigit: true)
                since
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }
}
