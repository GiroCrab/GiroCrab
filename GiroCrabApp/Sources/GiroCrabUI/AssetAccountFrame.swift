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
                    analysis()
                    content(wide)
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
    @State private var showDocuments = false

    let account: Account
    let title: String
    let valueCents: Int64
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
    /// The chart below the value (an `AssetValueChart`): finished data, no query of its own.
    let accessory: () -> Accessory
    let actions: () -> Actions

    init(
        account: Account,
        title: String,
        valueCents: Int64,
        valueLabel: String,
        bandExtra: String? = nil,
        showsIdentity: Bool = false,
        periodForDepot: Bool = false,
        valueHelp: LocalizedStringKey? = nil,
        plain: Bool = false,
        @ViewBuilder subtitle: @escaping () -> Subtitle,
        @ViewBuilder valueNote: @escaping () -> ValueNote,
        @ViewBuilder accessory: @escaping () -> Accessory,
        @ViewBuilder actions: @escaping () -> Actions
    ) {
        self.account = account
        self.title = title
        self.valueCents = valueCents
        self.valueLabel = valueLabel
        self.bandExtra = bandExtra
        self.showsIdentity = showsIdentity
        self.periodForDepot = periodForDepot
        self.valueHelp = valueHelp
        self.plain = plain
        self.subtitle = subtitle
        self.valueNote = valueNote
        self.accessory = accessory
        self.actions = actions
    }

    private var currency: String { account.currency.isEmpty ? "EUR" : account.currency }

    /// Neither the bank nor the positions gave a value yet.
    private var valueUnknown: Bool { account.balanceUnknown && valueCents == 0 }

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
                    AccountIdentityLine(account: account, details: details, wraps: identity.wraps)
                } else if let bandExtra { Text(bandExtra).sensitive(.amounts) }
            }
            VStack(alignment: .leading, spacing: 9) {
                VStack(alignment: .leading, spacing: 3) {
                    subtitle()
                    valueNote()
                }
                if showsChart { accessory() }
                if !plain { footer }
            }
            .padding(.horizontal, ViewLayout.sectionInset)
        }
        .capturableSheet(isPresented: $showDocuments) { AccountDocumentsSheet(account: account) }
        .capturablePopover(isPresented: $model.showCustomPeriod, arrowEdge: .bottom) { CustomPeriodForm() }
    }
    /// Documents (and, with the header minimised, the period) stay at hand; the kind-specific actions
    /// follow, on a second line if the card is too narrow for one.
    private var footer: some View {
        let controls = HStack(spacing: 12) {
            // with the chart shown, the period chips above it choose the period (`AssetValueChart`)
            if !showsChart { PeriodMenuButton(forDepot: periodForDepot) }
            #if os(iOS)
            if allowsCopy {
                Menu { AccountCopyMenu(account: account) } label: {
                    Image(systemName: "doc.on.doc").mobileTouchTarget()
                }
                .accessibilityLabel("In Zwischenablage kopieren")
            }
            #endif
            Button { showDocuments = true } label: {
                Label("Dokumente", systemImage: "doc.text").lineLimit(1).fixedSize(horizontal: true, vertical: false)
                    #if os(iOS)
                    .mobileTouchTarget()
                    #endif
            }
            .buttonStyle(.borderless)
        }
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) { controls; Spacer(minLength: 8); actions() }
            VStack(alignment: .leading, spacing: 6) {
                controls
                actions()
            }
        }
        .appFont(.caption)
        .foregroundStyle(BandText.secondary)
    }
}

/// The value chart of a holdings view. It is handed finished data and runs no vault query: the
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
        /// The host has its own period control.
        case none
        /// A depot or a sum of depots: no pay cycle.
        case depot
        /// Other assets (Sachwerte): the app's period as it is.
        case general
    }

    @Environment(\.chartAreaHeight) private var chartAreaHeight
    let content: Content
    var currency = "EUR"
    /// Why a change in value is no return: behind the info button next to the change.
    var footnote: LocalizedStringKey?
    /// What a sum leaves out (depots in another currency), shown like a partial sum.
    var excludedNote: String?
    var periodControl: PeriodControl = .none
    /// Optional pinned reference date (ISO `YYYY-MM-DD`).
    var selectedDate: String? = nil
    /// Optional click/tap handler returning the selected ISO day.
    var onSelect: ((String) -> Void)? = nil

    @AppStorage(ValueChartUnit.defaultsKey) private var unit: ValueChartUnit = .amount
    /// The ISO day under the pointer (the line above the chart names it).
    @State private var hoveredDay: String?
    @State private var showsFootnote = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            controls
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
            case .depot(let points, let from, let to):
                depotChart(points, from: from, to: to)
            }
        }
    }

    /// A line to draw: at least two valued days.
    private var drawnPoints: [DepotValuePoint]? {
        if case .depot(let points, _, _) = content, DepotValueHistory.valued(points).count > 1 { return points }
        return nil
    }

    // MARK: the row above the chart

    /// Wide: the change on the left, switch and chips on the right. Narrow (iPhone): the chips over the
    /// full width first, the change and the switch below.
    @ViewBuilder
    private var controls: some View {
        let points = drawnPoints
        let percentOK = points.flatMap { DepotValueHistory.percentChange($0) } != nil
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .center, spacing: 12) {
                if let points { changeLine(points) }
                Spacer(minLength: 8)
                if points != nil, percentOK { ValueChartUnitPicker(unit: $unit, currency: currency) }
                chips
            }
            VStack(alignment: .leading, spacing: 8) {
                chips
                if let points {
                    HStack(alignment: .center, spacing: 8) {
                        // the last layout: the line may wrap instead of running past the edge (large text)
                        changeLine(points, fixed: false)
                        Spacer(minLength: 8)
                        if percentOK { ValueChartUnitPicker(unit: $unit, currency: currency) }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var chips: some View {
        switch periodControl {
        case .none: EmptyView()
        case .depot: ChartPeriodChips(forDepot: true)
        case .general: ChartPeriodChips()
        }
    }

    /// At rest "+1.140,00 € · +7,4 % seit 01.06.2026", while hovering the day, its value and its change.
    /// The amount change only between days with the same coverage (a joining depot is no gain); the
    /// percentage continues across a join (`DepotValueHistory.percentChange`).
    private func changeLine(_ points: [DepotValuePoint], fixed: Bool = true) -> some View {
        let valued = DepotValueHistory.valued(points)
        let first = valued[0]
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
        return HStack(alignment: .firstTextBaseline, spacing: 6) {
            if let hoveredDay {
                Text(DateText.medium(hoveredDay)).appFont(.caption).foregroundStyle(BandText.secondary)
                if unknown {
                    Text("kein Wert bekannt").appFont(.callout).foregroundStyle(BandText.secondary)
                } else {
                    Text(Money.format(point.valueCents, currency: currency)).sensitive(.amounts)
                        .appFont(.callout, weight: .semibold, monospacedDigit: true).foregroundStyle(Theme.text)
                }
            }
            if !parts.isEmpty {
                Text(parts.joined(separator: " · ")).sensitive(.amounts)
                    .appFont(.callout, weight: .semibold, monospacedDigit: true).foregroundStyle(tint)
            }
            if !unknown {
                Text(hoveredDay == nil ? "seit \(DateText.medium(first.date))" : "seit Beginn")
                    .appFont(.caption).foregroundStyle(BandText.secondary)
            }
            if hoveredDay == nil, let footnote {
                Button { showsFootnote.toggle() } label: {
                    Image(systemName: showsFootnote ? "info.circle.fill" : "info.circle")
                }
                .buttonStyle(.borderless)
                .foregroundStyle(BandText.secondary)
                .appFont(.caption)
                .help(footnote)
                .accessibilityLabel(Text("Was die Veränderung bedeutet"))
            }
        }
        .lineLimit(fixed ? 1 : 2)
        .fixedSize(horizontal: fixed, vertical: true)
    }

    // MARK: chart

    @ViewBuilder
    private func depotChart(_ points: [DepotValuePoint], from: String?, to: String?) -> some View {
        let valued = DepotValueHistory.valued(points)
        if valued.isEmpty {
            note(String(localized: "Keine Bewertungen im gewählten Zeitraum"))
        } else if valued.count == 1, let only = valued.first {
            Text("Nur eine Bewertung: \(DateText.medium(only.date)) · \(Money.format(only.valueCents, currency: currency))")
                .sensitive(.amounts)
                .appFont(.caption).foregroundStyle(BandText.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
        } else {
            let period = from.flatMap { DateText.parseISODay($0) }.map { start in
                start...(to.flatMap { DateText.parseISODay($0) } ?? Date())
            }
            let shownUnit = DepotValueHistory.percentChange(points) == nil ? ValueChartUnit.amount : unit
            DepotValueChart(points: points, currency: currency, period: period, unit: shownUnit,
                            hover: $hoveredDay, selectedDate: selectedDate, onSelect: onSelect)
                .frame(height: chartAreaHeight)
                .sensitive(.amounts)
                .chartArea()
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
            if showsFootnote, let footnote {
                Text(footnote).appFont(.caption2).foregroundStyle(BandText.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func note(_ text: String) -> some View {
        Text(text).appFont(.caption).foregroundStyle(BandText.secondary)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}
