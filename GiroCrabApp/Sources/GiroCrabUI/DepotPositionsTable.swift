import SwiftUI
import GiroCrabCore

/// The depot's positions: a compact sortable table in wide windows, two-line rows in narrow ones
/// and on iOS. Shares are relative to the whole inventory (`DepotPosition.share`), so a search
/// changes the rows but never the percentages.
///
/// One table for every holdings view (depot, Sachwerte account, wealth tabs). A view that lets rows be
/// selected or opened passes `onSelect` / `onOpen` and its own menu items; the pencil in each row
/// edits the classification wherever the position has one.
struct DepotPositionsTable<RowMenu: View>: View {
    @Environment(AppModel.self) private var model
    @Environment(\.textScale) private var textScale
    @Environment(\.reportRedaction) private var redaction
    let positions: [DepotPosition]
    /// Positions of the whole inventory (the rows shown may be a search result).
    let totalCount: Int
    @Binding var sort: DepotSort
    let wide: Bool
    let currency: String
    let onClassify: (ClassificationEditRequest) -> Void
    let copyAll: () -> Void
    /// Securities without a bank figure get one from the cost price: the table says so. Sachwerte
    /// work from their purchase data and turn the note off.
    var notesCalculatedGain = true
    let countInBand: Int?
    let totalValueInBand: Int64?
    var selectedID: String?
    var onSelect: ((DepotPosition) -> Void)?
    var onOpen: ((DepotPosition) -> Void)?
    let rowMenu: (DepotPosition) -> RowMenu
    @State private var expanded: Set<String> = []
    @State private var tableFits = true
    /// Which depot(s) hold a position, where the table spans several (Vermögen).
    private var depotLabelOf: ((DepotPosition) -> String?)?

    /// Positions with a price history get a chart button and a menu item that call `open`.
    private var history: (available: (DepotPosition) -> Bool, open: (DepotPosition) -> Void)?

    func priceHistory(available: @escaping (DepotPosition) -> Bool, open: @escaping (DepotPosition) -> Void) -> Self {
        var copy = self
        copy.history = (available, open)
        return copy
    }

    /// Securities of one depot whose purchase price the user may set (#1987): a pencil menu item
    /// and a context menu item call `edit`.
    private var purchasePriceEdit: ((DepotPosition) -> Void)?

    func purchasePrice(edit: @escaping (DepotPosition) -> Void) -> Self {
        var copy = self
        copy.purchasePriceEdit = edit
        return copy
    }

    /// Only securities with an ISIN or WKN, never a Sachwert (it has its own purchase data), and only
    /// where a gain can be computed from the price (per unit or percent of nominal).
    private func editsPurchasePrice(_ p: DepotPosition) -> Bool {
        purchasePriceEdit != nil && !p.isOwnItem && !p.identifier.isEmpty && p.basis != .unknown
    }

    /// Positions the user keeps by hand (crypto holdings, #1836): the pencil menu and the context
    /// menu edit and delete them.
    private var ownPositionEdit: (edit: (DepotPosition) -> Void, delete: (DepotPosition) -> Void)?

    func ownPositions(edit: @escaping (DepotPosition) -> Void, delete: @escaping (DepotPosition) -> Void) -> Self {
        var copy = self
        copy.ownPositionEdit = (edit, delete)
        return copy
    }

    /// Where the table's screen has an activity list: jump there, filtered to the position.
    private var activities: ((DepotPosition) -> Void)?

    func activities(show: @escaping (DepotPosition) -> Void) -> Self {
        var copy = self
        copy.activities = show
        return copy
    }

    /// Exports what the table shows: a button at the end of the header row and an item in the context menu.
    private var export: (() -> Void)?

    func csvExport(_ export: @escaping () -> Void) -> Self {
        var copy = self
        copy.export = export
        return copy
    }

    func depotLabel(_ label: @escaping (DepotPosition) -> String?) -> Self {
        var copy = self
        copy.depotLabelOf = label
        return copy
    }

    init(positions: [DepotPosition], totalCount: Int, sort: Binding<DepotSort>, wide: Bool, currency: String,
         onClassify: @escaping (ClassificationEditRequest) -> Void, copyAll: @escaping () -> Void,
         notesCalculatedGain: Bool = true, countInBand: Int? = nil, totalValueInBand: Int64? = nil,
         selectedID: String? = nil, onSelect: ((DepotPosition) -> Void)? = nil, onOpen: ((DepotPosition) -> Void)? = nil,
         @ViewBuilder rowMenu: @escaping (DepotPosition) -> RowMenu) {
        self.positions = positions
        self.totalCount = totalCount
        self._sort = sort
        self.wide = wide
        self.currency = currency
        self.onClassify = onClassify
        self.copyAll = copyAll
        self.notesCalculatedGain = notesCalculatedGain
        self.countInBand = countInBand
        self.totalValueInBand = totalValueInBand
        self.selectedID = selectedID
        self.onSelect = onSelect
        self.onOpen = onOpen
        self.rowMenu = rowMenu
    }

    private var anyCalculatedGain: Bool { positions.contains { $0.gain.map { !$0.reported } ?? false } }

    /// Below this the figure columns leave the name no room (iPad in portrait): list rows instead.
    static func showsColumns(width: CGFloat, textScale: CGFloat) -> Bool { width >= 860 * textScale }

    var body: some View {
        let wide = wide && tableFits
        return VStack(spacing: 0) {
            // column and total rows in the day band's colour, like the booking list's day headers
            Group { if wide { columnHeader } else { narrowHeader } }
                .background(Theme.dayBand)
            Rectangle().fill(Theme.border).frame(height: 1)
            LazyVStack(spacing: 0) {
                ForEach(Array(positions.enumerated()), id: \.element.id) { i, p in
                    Group { wide ? AnyView(wideRow(p)) : AnyView(narrowRow(p)) }
                        .modifier(PositionSelection(selected: selectedID == p.id))
                        .modifier(TableRowGround(index: i))
                        .modifier(RowTaps(position: p, onSelect: onSelect, onOpen: onOpen))
                        .contextMenu { menu(p) }
                }
            }
            Rectangle().fill(Theme.border).frame(height: 1)
            footer.background(Theme.dayBand)
        }
        .frame(maxWidth: .infinity)
        .onGeometryChange(for: Bool.self) { [textScale, bar = ScrollPage.barWidth] in Self.showsColumns(width: $0.steadyPageWidth(barWidth: bar), textScale: textScale) } action: { tableFits = $0 }
        .onAppear { if LaunchOptions.current.expandRows, expanded.isEmpty { expanded = Set(positions.prefix(2).map(\.id)) } }
        .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Theme.card))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Theme.border, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    // MARK: columns

    private var qtyW: CGFloat { 88 * textScale }
    private var priceW: CGFloat { 88 * textScale }
    private var valueW: CGFloat { 104 * textScale }
    private var shareW: CGFloat { 64 * textScale }
    private var gainW: CGFloat { 124 * textScale }
    private var editW: CGFloat { (22 + (history == nil ? 0 : 22) + (positions.contains { IsinSearch.url(isin: $0.holding.isin) != nil } ? 22 : 0)) * textScale }

    private var columnHeader: some View {
        HStack(spacing: 10) {
            sortButton("Position", .name, alignment: .leading).frame(maxWidth: .infinity, alignment: .leading)
            label("Menge / Einheit").frame(width: qtyW, alignment: .trailing)
            label("Kurs").frame(width: priceW, alignment: .trailing)
            VStack(alignment: .trailing, spacing: 1) {
                sortButton("Marktwert", .value, alignment: .trailing)
                if anyDay { sortButton("Vortag", .day, alignment: .trailing) }
            }
            .frame(width: valueW, alignment: .trailing)
            label("Anteil").frame(width: shareW, alignment: .trailing)
            sortButton("GuV € / %", .gain, alignment: .trailing).frame(width: gainW, alignment: .trailing)
            ZStack(alignment: .trailing) { Color.clear.frame(height: 1); exportButton }.frame(width: editW)
        }
        .padding(.horizontal, 14).padding(.vertical, 8)
    }

    /// Above the row buttons, sized like them: it costs the table no height of its own.
    @ViewBuilder
    private var exportButton: some View {
        if let export {
            Button(action: export) {
                Image(systemName: "square.and.arrow.up").appFont(.callout).foregroundStyle(Theme.secondary)
                    #if os(iOS)
                    // a finger's size that takes the header row no height
                    .mobileTouchTarget().padding(-12)
                    #else
                    .padding(.horizontal, 4).contentShape(Rectangle())
                    #endif
            }
            .buttonStyle(.plain)
            .disabled(!model.exportAllowed)
            .help("Als CSV exportieren …")
            .accessibilityLabel("Als CSV exportieren …")
        }
    }

    private func label(_ title: LocalizedStringKey) -> some View {
        Text(title).appFont(.caption, weight: .semibold).foregroundStyle(Theme.secondary).lineLimit(1)
    }

    private func sortButton(_ title: LocalizedStringKey, _ key: DepotSortKey, alignment: HorizontalAlignment) -> some View {
        SortHeaderButton(title: title, active: sort.key == key, ascending: sort.ascending) { sort.toggle(key) }
    }

    private var narrowHeader: some View {
        HStack {
            Text("Sortierung").appFont(.caption).foregroundStyle(Theme.secondary)
            Menu {
                Picker("Sortieren nach", selection: Binding(get: { sort.key }, set: { sort = DepotSort(key: $0, ascending: $0 == .name) })) {
                    Text("Marktwert").tag(DepotSortKey.value)
                    Text("GuV").tag(DepotSortKey.gain)
                    if anyDay { Text("Vortag").tag(DepotSortKey.day) }
                    Text("Name").tag(DepotSortKey.name)
                }
                Divider()
                Toggle("Aufsteigend", isOn: $sort.ascending)
            } label: {
                Label(sortTitle, systemImage: sort.ascending ? "arrow.up" : "arrow.down").appFont(.caption, weight: .medium)
            }
            .menuStyle(.borderlessButton).fixedSize()
            Spacer()
            exportButton
        }
        .padding(.horizontal, 14).padding(.vertical, 8)
    }

    private var sortTitle: String {
        switch sort.key {
        case .value: String(localized: "Marktwert")
        case .gain: String(localized: "GuV")
        case .day: String(localized: "Vortag")
        case .name: String(localized: "Name")
        }
    }

    // MARK: rows

    private var anyDay: Bool { positions.contains { $0.day != nil } }

    /// "EK 82,26 €", nil without a cost price; a percentage for bonds, like the price.
    private func costText(_ p: DepotPosition) -> String? {
        let cents = p.holding.purchasePriceCents
        guard cents > 0, !p.hidesPrice else { return nil }
        return p.basis == .percentOfNominal ? DepotFormat.percent(Double(cents) / 100) : Money.format(cents, currency: currency)
    }

    private func dayText(_ d: HoldingFigures.Day) -> String {
        "\(Money.signed(d.cents, currency: currency)) · \(DepotFormat.percent(d.percent, signed: true))"
    }

    private func nameBlock(_ p: DepotPosition) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(p.displayName).sensitive(p.isOwnItem ? .personal : .labels)
                .appFont(.body, weight: .semibold).foregroundStyle(PositionInk.text).lineLimit(1)
            HStack(spacing: 3) {
                if !p.identifier.isEmpty { Text(p.identifier).sensitive() }
                if !p.holding.isin.isEmpty { IsinCopyButton(isin: p.holding.isin) }
                if let ticker = model.ticker(for: p.holding.isin) { Text("·"); Text(ticker).sensitive() }
                if !p.identifier.isEmpty { Text("·") }
                Text(p.asset.classification.compactTitle).sensitive(.labels)
                    .help(p.asset.classification.sourceDescription)
                if let depot = depotLabelOf?(p) { Text("·"); Text(depot).sensitive() }
            }
            .appFont(.callout).foregroundStyle(PositionInk.secondary).lineLimit(1)
        }
    }

    private func quantityText(_ p: DepotPosition) -> String { NumberText.format(p.holding.quantity) }

    private func unitText(_ p: DepotPosition) -> String {
        p.basis == .percentOfNominal ? String(localized: "Nominal") : String(localized: "Stück")
    }

    /// Bonds quote a percentage of the nominal amount, not an amount per piece.
    private func priceText(_ p: DepotPosition) -> String {
        if p.hidesPrice { return "–" }
        return p.basis == .percentOfNominal
            ? DepotFormat.percent(Double(p.holding.currentPriceCents) / 100)
            : nativePrice(p)
    }

    /// Price in the position's own currency (#625); the account currency otherwise.
    private func nativePrice(_ p: DepotPosition) -> String {
        if let native = p.holding.nativeCurrency(accountCurrency: currency), let cents = p.holding.nativePriceCents {
            return Money.format(cents, currency: native)
        }
        return Money.format(p.holding.currentPriceCents, currency: currency)
    }

    /// "–" where the shown day has no valuation: unknown, not 0.
    private func valueText(_ p: DepotPosition) -> String {
        p.hidesValue ? "–" : Money.format(p.holding.valueCents, currency: currency)
    }

    private func shareText(_ p: DepotPosition) -> String { p.share.map { DepotFormat.percent($0 * 100, digits: 1) } ?? "–" }

    @ViewBuilder
    private func gainBlock(_ p: DepotPosition, alignment: HorizontalAlignment) -> some View {
        if let g = p.gain {
            VStack(alignment: alignment, spacing: 1) {
                Text(Money.signed(g.cents, currency: currency)).sensitive(.amounts)
                if let pct = g.percent { Text(DepotFormat.percent(pct, signed: true)).sensitive(.amounts) }
            }
            .appFont(.callout, monospacedDigit: true)
            .foregroundStyle(PositionInk.gain(g.cents))
            // hand-kept positions have no bank: the core computed their gain
            .help(g.reported && ownPositionEdit == nil ? String(localized: "Unrealisierte GuV laut Bank") : String(localized: "Aus dem Einstandskurs berechnet"))
        } else {
            Text("–").appFont(.callout).foregroundStyle(PositionInk.tertiary)
                .help("Kein Einstandskurs geliefert")
        }
    }

    private func wideRow(_ p: DepotPosition) -> some View {
        HStack(spacing: 10) {
            PositionLogoIcon(position: p)
            nameBlock(p).frame(maxWidth: .infinity, alignment: .leading)
            VStack(alignment: .trailing, spacing: 1) {
                if p.hidesQuantity {
                    Text("–").foregroundStyle(PositionInk.tertiary)
                } else {
                    Text(quantityText(p)).sensitive(.amounts).foregroundStyle(PositionInk.figure)
                    Text(unitText(p)).appFont(.caption2).foregroundStyle(PositionInk.tertiary)
                }
            }
            .frame(width: qtyW, alignment: .trailing)
            VStack(alignment: .trailing, spacing: 1) {
                Text(priceText(p)).sensitive(.amounts).foregroundStyle(PositionInk.figure)
                if let cost = costText(p) {
                    Text("EK \(cost)").sensitive(.amounts).appFont(.caption2, monospacedDigit: true).foregroundStyle(PositionInk.tertiary)
                        .help("Einstandskurs")
                }
            }
            .frame(width: priceW, alignment: .trailing)
            VStack(alignment: .trailing, spacing: 1) {
                Text(valueText(p)).sensitive(.amounts)
                    .appFont(.body, weight: .medium).foregroundStyle(p.hidesValue ? PositionInk.tertiary : .text)
                    .help(p.hidesValue ? String(localized: "Keine historischen Daten") : "")
                if let day = p.day {
                    Text(DepotFormat.percent(day.percent, signed: true)).sensitive(.amounts)
                        .appFont(.caption2, monospacedDigit: true).foregroundStyle(PositionInk.gain(day.cents))
                        .help(redaction.masking(dayText(day), .amounts))
                }
            }
            .frame(width: valueW, alignment: .trailing)
            Text(shareText(p)).sensitive(.amounts).foregroundStyle(PositionInk.secondary).frame(width: shareW, alignment: .trailing)
            gainBlock(p, alignment: .trailing).frame(width: gainW, alignment: .trailing)
            rowButtons(p).frame(width: editW)
        }
        .appFont(.callout, monospacedDigit: true)
        .lineLimit(1)
        .frame(minHeight: 44)
        .padding(.horizontal, 14).padding(.vertical, 5)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }

    private func editRequest(_ p: DepotPosition) -> ClassificationEditRequest {
        ClassificationEditRequest(name: p.holding.name, classification: p.asset.classification,
                                  currency: p.holding.nativeCurrency(accountCurrency: currency) ?? currency)
    }

    private func unitShort(_ p: DepotPosition) -> String {
        p.basis == .percentOfNominal ? String(localized: "Nominal") : String(localized: "Stk.")
    }

    /// "160 Stk. · 104,25 € · Aktien · ETF": quantity, price (where there is one) and classification.
    private func narrowSubline(_ p: DepotPosition) -> String {
        [ p.hidesQuantity ? nil : "\(quantityText(p)) \(unitShort(p))", p.hidesPrice ? nil : priceText(p),
          p.asset.classification.compactTitle.isEmpty ? nil : p.asset.classification.compactTitle ]
            .compactMap { $0 }.joined(separator: " · ")
    }

    /// A list row for iPhone and narrow windows: name with its subline on the left, the market value
    /// with gain and share on the right, and a chevron that unfolds the full details. No squeezed
    /// table: what does not fit a line is one tap away.
    private func narrowRow(_ p: DepotPosition) -> some View {
        let gain = p.gain.map { g in
            [Money.signed(g.cents, currency: currency), g.percent.map { DepotFormat.percent($0, signed: true) }]
                .compactMap { $0 }.joined(separator: " · ")
        }
        let share = shareText(p)
        let open = expanded.contains(p.id)
        return VStack(spacing: 0) {
            HStack(spacing: 10) {
                PositionLogoIcon(position: p)
                VStack(alignment: .leading, spacing: 2) {
                    Text(p.displayName).sensitive(p.isOwnItem ? .personal : .labels)
                        .appFont(.body, weight: .semibold).foregroundStyle(PositionInk.text).lineLimit(open ? 3 : 1)
                    // quantity and price are figures: protected like amounts, not just like names
                    Text(narrowSubline(p)).sensitive(.amounts)
                        .appFont(.callout, monospacedDigit: true).foregroundStyle(PositionInk.secondary).lineLimit(open ? 3 : 1)
                    if let depot = depotLabelOf?(p) {
                        Text(depot).sensitive()
                            .appFont(.caption).foregroundStyle(PositionInk.tertiary).lineLimit(open ? 3 : 1)
                    }
                }
                Spacer(minLength: 8)
                VStack(alignment: .trailing, spacing: 2) {
                    Text(valueText(p)).sensitive(.amounts)
                        .appFont(.body, weight: .medium, monospacedDigit: true).foregroundStyle(p.hidesValue ? PositionInk.tertiary : .text)
                    if p.hidesValue {
                        Text("Keine historischen Daten").appFont(.caption).foregroundStyle(PositionInk.warning)
                    } else {
                        ViewThatFits(in: .horizontal) {
                            Text([gain, share].compactMap { $0 }.joined(separator: " · ")).sensitive(.amounts)
                                .foregroundStyle(p.gain.map { PositionInk.gain($0.cents) } ?? .secondary)
                            VStack(alignment: .trailing, spacing: 1) {
                                if let gain { Text(gain).foregroundStyle(PositionInk.gain(p.gain?.cents ?? 0)) }
                                Text(share).foregroundStyle(PositionInk.secondary)
                            }
                            .sensitive(.amounts)
                        }
                        .appFont(.caption, monospacedDigit: true)
                    }
                }
                .lineLimit(1)
                #if os(macOS)
                // a narrow window keeps the pencil at hand; on iPhone it is in the details
                rowButtons(p).frame(width: editW, alignment: .trailing)
                #endif
                disclosureButton(open: open) { toggle(p.id) }
            }
            .frame(minHeight: rowHeight)
            if open { details(p) }
        }
        .padding(.horizontal, 14).padding(.vertical, 5)
        .contentShape(Rectangle())
        .accessibilityElement(children: .contain)
    }

    private var rowHeight: CGFloat {
        #if os(iOS)
        52   // comfortable for a finger
        #else
        44
        #endif
    }

    private func toggle(_ id: String) {
        withAnimation(Motion.animation(.easeInOut(duration: 0.2))) {
            if expanded.contains(id) { expanded.remove(id) } else { expanded.insert(id) }
        }
    }

    private func disclosureButton(open: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: "chevron.right").appFont(.caption, weight: .semibold)
                .rotationEffect(.degrees(open ? 90 : 0))
                .foregroundStyle(PositionInk.secondary)
                #if os(iOS)
                .frame(width: 44, height: 44)
                #else
                .padding(4)
                #endif
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(open ? Text("Details ausblenden") : Text("Details anzeigen"))
    }

    /// Everything the wide table shows in columns, as labelled lines.
    private func details(_ p: DepotPosition) -> some View {
        func line(_ title: LocalizedStringKey, _ value: String, tint: PositionInk = .text) -> some View {
            HStack(alignment: .firstTextBaseline) {
                Text(title).foregroundStyle(PositionInk.secondary)
                Spacer(minLength: 12)
                Text(value).sensitive(.amounts).foregroundStyle(tint).multilineTextAlignment(.trailing)
            }
        }
        return VStack(alignment: .leading, spacing: 6) {
            if !p.hidesQuantity { line("Menge / Einheit", "\(quantityText(p)) \(unitText(p))") }
            if !p.hidesPrice { line("Kurs", priceText(p)) }
            line("Marktwert", p.hidesValue ? String(localized: "Keine historischen Daten") : valueText(p))
            if let native = p.holding.nativeCurrency(accountCurrency: currency), let cents = p.holding.nativeValueCents {
                line("Marktwert (Handelswährung)", Money.format(cents, currency: native))
            }
            if let cost = costText(p) { line("Einstandskurs", cost) }
            if let day = p.day { line("Veränderung zum Vortag", dayText(day), tint: .gain(day.cents)) }
            line("Anteil", shareText(p))
            if let g = p.gain {
                line("GuV", [Money.signed(g.cents, currency: currency), g.percent.map { DepotFormat.percent($0, signed: true) }]
                        .compactMap { $0 }.joined(separator: " · "), tint: .gain(g.cents))
            }
            IdentifierDetailLine(isin: p.holding.isin, wkn: p.holding.wkn)
            if let ticker = model.ticker(for: p.holding.isin) {
                HStack {
                    Text("Tickersymbol").foregroundStyle(Theme.secondary)
                    Spacer(minLength: 12)
                    Text(ticker).sensitive().foregroundStyle(Theme.text)
                }
            }
            #if os(iOS)
            IsinSearchButton(isin: p.holding.isin) { Label("ISIN bei DuckDuckGo suchen", systemImage: "magnifyingglass") }
                .buttonStyle(.borderless)
                .padding(.top, 2)
            #endif
            #if os(iOS)
            if p.asset.classification.securityKey != nil {
                Button {
                    onClassify(editRequest(p))
                } label: {
                    Label("Stammdaten bearbeiten", systemImage: "pencil")
                }
                .buttonStyle(.borderless)
                .padding(.top, 2)
            }
            if editsPurchasePrice(p), let purchasePriceEdit {
                Button {
                    purchasePriceEdit(p)
                } label: {
                    Label("Einstandskurs bearbeiten", systemImage: "eurosign")
                }
                .buttonStyle(.borderless)
                .padding(.top, 2)
            }
            if let ownPositionEdit {
                HStack(spacing: 16) {
                    Button { ownPositionEdit.edit(p) } label: { Label("Position bearbeiten", systemImage: "pencil") }
                    Button(role: .destructive) { ownPositionEdit.delete(p) } label: { Label("Position löschen", systemImage: "trash") }
                }
                .buttonStyle(.borderless)
                .padding(.top, 2)
            }
            #endif
        }
        .appFont(.callout, monospacedDigit: true)
        .padding(.top, 6).padding(.bottom, 8)
        .padding(.leading, 2)
    }

    /// The chart button (only with a price history) beside the pencil.
    private func rowButtons(_ p: DepotPosition) -> some View {
        HStack(spacing: 0) {
            IsinSearchButton(isin: p.holding.isin) {
                Image(systemName: "magnifyingglass").appFont(.caption).foregroundStyle(Theme.secondary).padding(4).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("ISIN bei DuckDuckGo suchen")
            .accessibilityLabel("ISIN bei DuckDuckGo suchen")
            if let history, history.available(p) {
                Button {
                    history.open(p)
                } label: {
                    Image(systemName: "chart.xyaxis.line").appFont(.caption).foregroundStyle(Theme.secondary).padding(4).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Kursverlauf anzeigen")
                .accessibilityLabel("Kursverlauf anzeigen")
            }
            editButton(p)
        }
    }

    /// Edits asset class and instrument; only where the position has a stable classification key.
    @ViewBuilder
    private func editButton(_ p: DepotPosition) -> some View {
        if editsPurchasePrice(p) || ownPositionEdit != nil {
            Menu {
                if let ownPositionEdit {
                    Button("Position bearbeiten …", systemImage: "pencil") { ownPositionEdit.edit(p) }
                    Button("Position löschen …", systemImage: "trash", role: .destructive) { ownPositionEdit.delete(p) }
                    Divider()
                }
                if p.asset.classification.securityKey != nil {
                    Button("Stammdaten bearbeiten", systemImage: "pencil") {
                        onClassify(editRequest(p))
                    }
                }
                if editsPurchasePrice(p), let purchasePriceEdit {
                    Button("Einstandskurs bearbeiten …", systemImage: "eurosign") { purchasePriceEdit(p) }
                }
            } label: {
                Image(systemName: "pencil").appFont(.caption).foregroundStyle(Theme.secondary).padding(4).contentShape(Rectangle())
            }
            #if os(macOS)
            .menuStyle(.borderlessButton)
            #endif
            .menuIndicator(.hidden)
            .fixedSize()
            .help("Position bearbeiten")
            .accessibilityLabel("Position bearbeiten")
        } else if p.asset.classification.securityKey != nil {
            Button {
                onClassify(editRequest(p))
            } label: {
                Image(systemName: "pencil").appFont(.caption).foregroundStyle(PositionInk.secondary).padding(4).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help("Stammdaten bearbeiten")
            .accessibilityLabel("Stammdaten bearbeiten")
        } else {
            Color.clear.frame(width: 1, height: 1)
        }
    }

    @ViewBuilder
    private func menu(_ p: DepotPosition) -> some View {
        if let ownPositionEdit {
            Button("Position bearbeiten …", systemImage: "pencil") { ownPositionEdit.edit(p) }
            Button("Position löschen …", systemImage: "trash", role: .destructive) { ownPositionEdit.delete(p) }
        }
        if p.asset.classification.securityKey != nil {
            Button("Stammdaten bearbeiten", systemImage: "pencil") {
                onClassify(editRequest(p))
            }
        }
        if editsPurchasePrice(p), let purchasePriceEdit {
            Button("Einstandskurs bearbeiten …", systemImage: "eurosign") { purchasePriceEdit(p) }
        }
        if let history, history.available(p) {
            Button("Kursverlauf anzeigen", systemImage: "chart.xyaxis.line") { history.open(p) }
        }
        rowMenu(p)
        IsinCopyMenuItem(isin: p.holding.isin)
        TickerCopyMenuItem(isin: p.holding.isin)
        if let activities, !p.identifier.isEmpty {
            Button("Aktivitäten anzeigen", systemImage: "list.bullet") { activities(p) }
        }
        IsinSearchButton(isin: p.holding.isin) { Label("ISIN bei DuckDuckGo suchen", systemImage: "magnifyingglass") }
        SecurityPageMenuItem(position: p)
        // figures leave the app only while privacy mode is off and the vault is open (`exportAllowed`)
        Button("Position kopieren", systemImage: "doc.on.doc") { model.copyHoldings(p.clipboardLine) }
            .disabled(!model.exportAllowed)
        Button("Alle Positionen kopieren", systemImage: "doc.on.doc.fill") { if model.exportAllowed { copyAll() } }
            .disabled(!model.exportAllowed)
        if let export {
            Button("Als CSV exportieren …", systemImage: "square.and.arrow.up", action: export).disabled(!model.exportAllowed)
        }
    }

    // MARK: footer

    @ViewBuilder
    private var footer: some View {
        let totals = DepotPosition.footerTotals(positions)
        // from the rows' own gains: merged positions and Sachwerte carry theirs
        let gain = DepotMetrics.unrealized(positions.map(\.gain))
        let showsCount = positions.count != totalCount || countInBand != totalCount
        let showsValue = positions.count != totalCount || totalValueInBand == nil || totals.valueCents != totalValueInBand
        let value = Text(totals.valueCents.map { Money.format($0, currency: currency) } ?? "–").sensitive(.amounts)
            .foregroundStyle(totals.valueCents == nil ? Theme.tertiary : Theme.text)
        if showsCount || showsValue || (wide && tableFits) || (notesCalculatedGain && anyCalculatedGain) {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 10) {
                    if showsCount {
                        Text(positions.count == totalCount ? String(localized: "\(totalCount) Positionen") : String(localized: "\(positions.count) von \(totalCount) Positionen"))
                            .foregroundStyle(Theme.secondary)
                    }
                    Spacer()
                    if wide && tableFits {
                        // the same column widths as the rows above, so every total sits under its column
                        Group {
                            if showsValue { value } else { Color.clear.frame(height: 1) }
                        }
                        .frame(width: valueW, alignment: .trailing)
                        Text(totals.share.map { DepotFormat.percent($0 * 100, digits: 1) } ?? "–").sensitive(.amounts)
                            .foregroundStyle(totals.share == nil ? Theme.tertiary : Theme.secondary)
                            .frame(width: shareW, alignment: .trailing)
                        // amount and percentage like the rows above; the percentage is the sum over the sum of costs
                        VStack(alignment: .trailing, spacing: 1) {
                            Text(gain.map { Money.signed($0.amountCents, currency: currency) } ?? "–").sensitive(.amounts)
                            if let pct = gain?.percent { Text(DepotFormat.percent(pct, signed: true)).sensitive(.amounts) }
                        }
                        .foregroundStyle(gain.map { DepotFormat.tint($0.amountCents) } ?? Theme.tertiary)
                        .frame(width: gainW, alignment: .trailing)
                        Color.clear.frame(width: editW, height: 1)
                    } else if showsValue {
                        value
                    }
                }
                .appFont(.callout, weight: .semibold, monospacedDigit: true)
                if notesCalculatedGain, anyCalculatedGain {
                    Text("GuV teils aus dem Einstandskurs berechnet; Positionen ohne Einstandskurs sind nicht enthalten.")
                        .appFont(.caption2).foregroundStyle(Theme.tertiary)
                }
            }
            .padding(.horizontal, 14).padding(.vertical, 8)
        }
    }
}

extension DepotPositionsTable where RowMenu == EmptyView {
    init(positions: [DepotPosition], totalCount: Int, sort: Binding<DepotSort>, wide: Bool, currency: String,
         onClassify: @escaping (ClassificationEditRequest) -> Void, copyAll: @escaping () -> Void) {
        self.init(positions: positions, totalCount: totalCount, sort: sort, wide: wide, currency: currency,
                  onClassify: onClassify, copyAll: copyAll, rowMenu: { _ in EmptyView() })
    }
}

/// A column header that sorts its table: a faint double chevron says so, the active column shows its direction.
struct SortHeaderButton: View {
    let title: LocalizedStringKey
    let active: Bool
    let ascending: Bool
    let toggle: () -> Void

    var body: some View {
        Button(action: toggle) {
            HStack(spacing: 3) {
                Text(title).lineLimit(1)
                Image(systemName: active ? (ascending ? "chevron.up" : "chevron.down") : "chevron.up.chevron.down")
                    .imageScale(.small)
                    .foregroundStyle(active ? Theme.text : Theme.tertiary)
            }
            .appFont(.caption, weight: .semibold)
            .foregroundStyle(active ? Theme.text : Theme.secondary)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help("Nach dieser Spalte sortieren")
        .accessibilityValue(active ? (ascending ? Text("aufsteigend sortiert") : Text("absteigend sortiert")) : Text(""))
    }
}

/// Click and double click on a row, only when the host wants them (a double click first: a single
/// click may leave the view).
private struct RowTaps: ViewModifier {
    let position: DepotPosition
    let onSelect: ((DepotPosition) -> Void)?
    let onOpen: ((DepotPosition) -> Void)?

    func body(content: Content) -> some View {
        if onSelect != nil || onOpen != nil {
            content
                .onTapGesture(count: 2) { onOpen?(position) }
                .onTapGesture { onSelect?(position) }
                .accessibilityAddTraits(.isButton)
        } else {
            content
        }
    }
}
