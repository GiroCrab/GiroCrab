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
    let top: () -> Top
    let header: () -> Header
    /// Receives whether the window is wide enough for the table layouts.
    let metrics: (Bool) -> Metrics
    let analysis: () -> Analysis
    let content: (Bool) -> Content

    #if os(macOS)
    /// Room between the last card on the header band and the band's lower edge, and again below it.
    private static var bandBottom: CGFloat { 18 }
    #endif

    /// Wide enough for the table layouts. Updated only when the layout switches, so a resize
    /// does not re-run the frame at every step.
    @State private var wide = false

    init(
        searchText: Binding<String>,
        searchPrompt: LocalizedStringKey,
        backgroundTap: (() -> Void)? = nil,
        minContentHeight: CGFloat? = nil,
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
                    VStack(alignment: .leading, spacing: ViewLayout.assetBlockSpacing) {
                        // Marketing screenshots (`--screenshot`) look like a real vault: no demo banner.
                        if model.demoActive && LaunchOptions.current.screenshotPath == nil {
                            // same gap to the first card as above the booking list (#1538)
                            DemoBanner()
                                .modifier(OffBandCard())
                                .padding(.bottom, ViewLayout.demoBannerBottomPadding(stackSpacing: ViewLayout.assetBlockSpacing))
                        }
                        top()
                        header()
                        metrics(wide)
                        analysis()
                    }
                    #if os(macOS)
                    // Header band of the colour style, as above the booking list (`HeaderBand`): header,
                    // figures and analysis sit on it, the table below on the page.
                    .padding(.bottom, Self.bandBottom)
                    .headerBand(horizontalBleed: 20, topBleed: 18)
                    .overlay(alignment: .bottom) { Divider().padding(.horizontal, -20) }
                    .padding(.bottom, Self.bandBottom - ViewLayout.assetBlockSpacing)
                    #endif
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
        }
        #if os(macOS)
        // the grey window ground of the booking list below its header band
        .background(Theme.systemBackground)
        #else
        .background(Theme.canvas)
        #endif
        #if os(iOS)
        // in the navigation bar, never as a capsule floating over the scrolling cards
        .searchable(text: searchText, placement: .navigationBarDrawer(displayMode: .automatic), prompt: searchPrompt)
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

/// Header card of a holdings view: title, current value, a value chart and the footer row with the
/// period menu, documents and kind-specific actions. Wide: the name, details and actions on the left,
/// the value with its chart below on the right (about 40 % of the card). Narrow and on iPhone: name
/// and value first, the chart across the full width below. Minimised: no chart. The cash views'
/// header (`StreamHeaderCard`) stays separate: it carries booking figures and filters.
struct AssetHeaderCard<Subtitle: View, ValueNote: View, Accessory: View, Actions: View>: View {
    @Environment(AppModel.self) private var model
    @Environment(\.textScale) private var textScale
    @Environment(\.reportRedaction) private var redaction
    @AppStorage(ViewLayout.compactHeaderKey) private var compactHeader = false
    /// On the header band (macOS): the header lies flat on it like the booking list's, with the palette button.
    @Environment(\.headerBandTone) private var bandTone
    @State private var showDocuments = false
    /// Too narrow for name and value side by side (iPhone, large text): one below the other.
    @State private var stacked = false

    let account: Account
    let title: String
    let valueCents: Int64
    let valueLabel: String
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
        self.periodForDepot = periodForDepot
        self.valueHelp = valueHelp
        self.plain = plain
        self.subtitle = subtitle
        self.valueNote = valueNote
        self.accessory = accessory
        self.actions = actions
    }

    private var currency: String { account.currency.isEmpty ? "EUR" : account.currency }

    private var compactTitle: LocalizedStringKey {
        compactHeader ? "Kopfbereich einblenden" : "Kopfbereich minimieren"
    }

    var body: some View {
        @Bindable var model = model
        VStack(alignment: .leading, spacing: 9) {
            if stacked {
                // iPhone width: the name gets the full line, the value sits below it, nothing is cut off
                titleBlock
                HStack(alignment: .firstTextBaseline) {
                    valueBlock.frame(maxWidth: .infinity, alignment: .leading)
                }
                if !compactHeader && !plain {
                    accessory()
                }
                if !plain { footer }
            } else {
                HStack(alignment: .top, spacing: 12) {
                    titleBlock
                    Spacer(minLength: 8)
                    valueBlock
                }
                if !compactHeader && !plain {
                    accessory()
                }
                if !plain { footer }
            }
        }
        .flatSection(vertical: compactHeader ? 5 : ViewLayout.sectionPadding)
        .onGeometryChange(for: Bool.self) { [textScale] in $0.size.width > 0 && $0.size.width < 460 * textScale } action: { stacked = $0 }
        .capturableSheet(isPresented: $showDocuments) { AccountDocumentsSheet(account: account) }
        .capturablePopover(isPresented: $model.showCustomPeriod, arrowEdge: .bottom) { CustomPeriodForm() }
    }

    /// Folded: "bank · IBAN · own note" next to the name (GitHub #1621).
    private var compactLine: String {
        let iban = account.iban.isEmpty ? "" : formatIBAN(account.iban)
        let subtitle = [account.bankName, iban].filter { !$0.isEmpty }.joined(separator: " · ")
        return CompactAccountLine.text(subtitle: subtitle, note: model.accountNote(for: account.id))
    }

    private var titleBlock: some View {
        HStack(alignment: compactHeader ? .center : .top, spacing: 8) {
            // Minimise the header: more room for the content (GitHub #358); the chart goes away with it.
            // Left of the title, like in the cash views' header, so the button stays in one place (#1536).
            if !plain { CardChevron(collapsed: $compactHeader, customTitle: compactTitle) }
            VStack(alignment: .leading, spacing: 3) {
                if compactHeader, !stacked, !compactLine.isEmpty {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text(title).sensitive()
                            .appFont(.headline, weight: .semibold)
                            .foregroundStyle(Theme.text).lineLimit(1).minimumScaleFactor(0.7)
                            .layoutPriority(1)
                        Text(compactLine).sensitive()
                            .appFont(.caption)
                            .foregroundStyle(BandText.secondary)
                            .lineLimit(1)
                            .help(redaction.masking(compactLine))
                    }
                } else {
                    Text(title).sensitive()
                        .appFont(compactHeader ? .headline : .title2, weight: .semibold)
                        .foregroundStyle(Theme.text).lineLimit(stacked ? 2 : 1).minimumScaleFactor(stacked ? 1 : 0.7)
                }
                if compactHeader, stacked, !compactLine.isEmpty {
                    // narrow (iPhone): the line goes below the name instead of beside it
                    Text(compactLine).sensitive()
                        .appFont(.caption)
                        .foregroundStyle(BandText.secondary)
                        .lineLimit(1)
                        .help(redaction.masking(compactLine))
                }
                if !compactHeader {
                    subtitle()
                }
            }
            .contextMenu { AccountCopyMenu(account: account) }
            #if os(iOS)
            // long-press is invisible on iPhone/iPad: show an explicit entry too
            Menu { AccountCopyMenu(account: account) } label: {
                Image(systemName: "doc.on.doc").appFont(.caption).foregroundStyle(BandText.secondary)
            }
            .accessibilityLabel("In Zwischenablage kopieren")
            #endif
        }
    }

    /// The current value. It stays the current value: hovering the chart shows the value of that
    /// day in the chart's own readout and never replaces this number.
    private var valueBlock: some View {
        VStack(alignment: stacked ? .leading : .trailing, spacing: 2) {
            Text(Money.format(valueCents, currency: currency)).sensitive(.amounts)
                .appFont(compactHeader ? .title3 : .largeTitle, weight: .semibold, monospacedDigit: true)
                .foregroundStyle(Theme.text).lineLimit(1).minimumScaleFactor(0.6)
            if !compactHeader {
                Text(valueLabel).appFont(.caption).foregroundStyle(BandText.secondary)
                valueNote()
            }
        }
        .frame(maxWidth: stacked ? .infinity : nil, alignment: stacked ? .leading : .trailing)
        .help(valueHelp ?? "")
        .contextMenu {
            Button("\(valueLabel) kopieren", systemImage: "doc.on.doc") { copyToPasteboard(Money.clipboard(valueCents)) }
        }
    }

    /// The band colour picker, as at the end of the booking list's chart row (macOS, on the band only).
    @ViewBuilder private var bandColorButton: some View {
        #if os(macOS)
        if bandTone != nil { HeaderBandColorButton() }
        #endif
    }

    /// Documents (and, with the header minimised, the period) stay at hand; the kind-specific actions
    /// follow, on a second line if the card is too narrow for one.
    private var footer: some View {
        let controls = HStack(spacing: 12) {
            // with the chart shown, the period chips above it choose the period (`AssetValueChart`)
            if compactHeader { PeriodMenuButton(forDepot: periodForDepot) }
            Button { showDocuments = true } label: {
                Label("Dokumente", systemImage: "doc.text").lineLimit(1).fixedSize(horizontal: true, vertical: false)
            }
            .buttonStyle(.borderless)
        }
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) { controls; Spacer(minLength: 8); actions(); bandColorButton }
            VStack(alignment: .leading, spacing: 6) {
                controls
                HStack(spacing: 12) { actions(); Spacer(minLength: 0); bandColorButton }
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

    /// iPhone: the chart grows with Dynamic Type, so the axis labels never touch.
    @ScaledMetric(relativeTo: .caption2) private var scaledHeight: CGFloat = 44
    @Environment(\.textScale) private var textScale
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
                        .appFont(.caption, weight: .semibold).foregroundStyle(Theme.warning)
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
        let tint = DepotFormat.tint(change?.cents ?? Int64(((percent ?? 0) * 100).rounded()))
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
                #if os(iOS)
                .frame(height: scaledHeight * 4)
                #else
                .frame(height: 150 * textScale)
                #endif
                .sensitive(.amounts)
            if let start = DepotValueHistory.startNote(points, from: from) {
                Text(start).appFont(.caption2).foregroundStyle(BandText.secondary)
            }
            if let coverage = DepotValueHistory.coverageNote(points) {
                Label(coverage, systemImage: "chart.line.uptrend.xyaxis")
                    .appFont(.caption2, weight: .semibold).foregroundStyle(Theme.warning)
            }
            if let excludedNote {
                Label(excludedNote, systemImage: "dollarsign.circle")
                    .appFont(.caption2, weight: .semibold).foregroundStyle(Theme.warning)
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
