#if os(macOS)
import AppKit
import GiroCrabCore
import SwiftUI

/// Prototype (developer, `--native-list`, demo vault only): the booking list as an `NSTableView` whose rows
/// draw themselves, to compare its scrolling with `BookingStreamView`. Design page: `docs/BUCHUNGSLISTE_UI.md`.
/// Missing on purpose: privacy redaction (hence the demo vault only), context menu, drag and drop, expanded
/// rows, downloaded logos, status icons, the analysis cards.
struct NativeBookingStream: View {
    @Environment(AppModel.self) private var model
    @Environment(\.bookingDensity) private var density
    @Environment(\.textScale) private var textScale
    @Environment(\.listSelectionPalette) private var palette
    @Environment(\.negativeAmountStyle) private var negativeStyle

    /// The lists the prototype can show; every other one stays with `BookingStreamView`.
    static func handles(_ model: AppModel, redaction: ReportRedaction) -> Bool {
        LaunchOptions.current.nativeList && model.demoActive && redaction.isEmpty && !model.showsNewBookings
            && !model.allAccounts.isEmpty && DepotFolderOverview.depots(model) == nil
    }

    var body: some View {
        @Bindable var model = model
        VStack(spacing: 0) {
            StreamHeaderCard(part: .band)
            StreamHeaderCard(part: .diagram)
            StreamHeaderCard(part: .filters)
            StreamHeaderCard(part: .figureRow)
            Divider()
            NativeBookingTable(
                model: model, items: model.streamItems, balances: model.listBalances,
                selectedIDs: model.selectedBookingIDs, selectedID: model.selectedBookingID,
                topRequest: model.streamTopRequest, endRequest: model.streamEndRequest, jump: model.scrollToDay,
                look: NativeBookingLook(compact: density == .compact, scale: textScale, palette: palette,
                                        amountInk: { $0 == 0 ? Theme.outflow : negativeStyle.ink($0) })
            )
        }
        .background(Theme.row)
        .onChange(of: model.scrollToDay) { _, jump in
            // the detail pane follows a jump from the chart
            guard let day = jump?.day, let first = model.dayGroups.first(where: { $0.date == day })?.bookings.first else { return }
            model.selectedBookingID = first.id
        }
        .modifier(ToolbarSearchFallback(text: $model.searchText, showsLiteralSearch: model.naturalSearch != nil,
                                        searchLiterally: model.searchLiterally))
        .bookingOutputSheets()
    }
}

/// What the rows need from the SwiftUI environment.
struct NativeBookingLook {
    var compact: Bool
    var scale: CGFloat
    var palette: ListSelectionPalette
    var amountInk: (Int64) -> Color

    var rowHeight: CGFloat { (compact ? 28 : 53) * scale }
    var headerHeight: CGFloat { 28 * scale }

    func draws(like other: NativeBookingLook) -> Bool {
        compact == other.compact && scale == other.scale && palette == other.palette
    }
}

private struct NativeBookingTable: NSViewRepresentable {
    let model: AppModel
    let items: [StreamItem]
    let balances: ListBalances
    let selectedIDs: Set<Booking.ID>
    let selectedID: Booking.ID?
    let topRequest: Int
    let endRequest: Int
    let jump: DayJump?
    let look: NativeBookingLook

    func makeCoordinator() -> NativeBookingController { NativeBookingController(model: model, look: look) }

    func makeNSView(context: Context) -> NSScrollView {
        let controller = context.coordinator
        let table = controller.table
        let column = NSTableColumn(identifier: .init("booking"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.headerView = nil
        table.style = .plain
        table.intercellSpacing = .zero
        table.backgroundColor = .clear
        table.allowsMultipleSelection = true
        table.allowsTypeSelect = false
        table.focusRingType = .none
        table.dataSource = controller
        table.delegate = controller
        table.target = controller
        table.doubleAction = #selector(NativeBookingController.editNote)

        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        scroll.automaticallyAdjustsContentInsets = false
        controller.observe(scroll)
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        context.coordinator.update(items: items, balances: balances, look: look, selectedIDs: selectedIDs,
                                   selectedID: selectedID, topRequest: topRequest, endRequest: endRequest, jump: jump)
    }
}

@MainActor
private final class NativeBookingController: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    let model: AppModel
    let table = NativeBookingTableView()
    private var look: NativeBookingLook
    /// The stream as given; kept so that a new array is told apart by its storage.
    private var items: [StreamItem] = []
    private var rows: [StreamItem] = []
    private var rowByBooking: [Booking.ID: Int] = [:]
    private var rowByDay: [String: Int] = [:]
    private var balances = ListBalances()
    private var shownRequests: (top: Int, end: Int, jump: UUID?)?
    private var shownSelectedID: Booking.ID?
    private var applyingSelection = false
    private var isLiveScrolling = false
    private var userScrolled = false
    private var followUpPending = false

    init(model: AppModel, look: NativeBookingLook) {
        self.model = model
        self.look = look
        super.init()
        table.onSelectAll = { [weak model] in model?.selectAllBookings() }
        table.onReturn = { [weak self] in self?.editNote() }
    }

    func observe(_ scroll: NSScrollView) {
        let center = NotificationCenter.default
        scroll.contentView.postsBoundsChangedNotifications = true
        center.addObserver(self, selector: #selector(didScroll), name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        center.addObserver(self, selector: #selector(liveScrollStarted), name: NSScrollView.willStartLiveScrollNotification, object: scroll)
        center.addObserver(self, selector: #selector(liveScrollEnded), name: NSScrollView.didEndLiveScrollNotification, object: scroll)
    }

    // MARK: Data

    func update(items new: [StreamItem], balances: ListBalances, look: NativeBookingLook, selectedIDs: Set<Booking.ID>,
                selectedID: Booking.ID?, topRequest: Int, endRequest: Int, jump: DayJump?) {
        let relook = !look.draws(like: self.look)
        self.look = look
        self.balances = balances
        if relook || !Self.sameStorage(items, new) {
            items = new
            rows = look.compact ? new.filter { if case .header = $0 { false } else { true } } : new
            index()
            applyingSelection = true
            table.reloadData()
            applyingSelection = false
        }
        applySelection(selectedIDs)

        let requests = (top: topRequest, end: endRequest, jump: jump?.token)
        if let shown = shownRequests {
            if shown.top != requests.top { scroll(toY: 0) }
            if shown.end != requests.end, !rows.isEmpty { table.scrollRowToVisible(rows.count - 1) }
            if shown.jump != requests.jump, let day = jump?.day, let row = rowByDay[day] {
                scroll(toY: table.rect(ofRow: row).minY)
            } else if selectedID != shownSelectedID, let row = selectedID.flatMap({ rowByBooking[$0] }), shown.top == requests.top {
                table.scrollRowToVisible(row)
            }
        }
        shownRequests = requests
        shownSelectedID = selectedID
    }

    /// The held array keeps its storage alive, so another array never has the same address.
    private static func sameStorage(_ a: [StreamItem], _ b: [StreamItem]) -> Bool {
        a.count == b.count && (a.isEmpty || a.withUnsafeBufferPointer(\.baseAddress) == b.withUnsafeBufferPointer(\.baseAddress))
    }

    private func index() {
        rowByBooking.removeAll(keepingCapacity: true)
        rowByDay.removeAll(keepingCapacity: true)
        for (n, item) in rows.enumerated() {
            switch item {
            case .header(let day, _): rowByDay[day.date] = n
            case .row(let b, _, _):
                rowByBooking[b.id] = n
                if rowByDay[b.bookingDate] == nil { rowByDay[b.bookingDate] = n }
            }
        }
    }

    private func applySelection(_ ids: Set<Booking.ID>) {
        let wanted = IndexSet(ids.compactMap { rowByBooking[$0] })
        guard wanted != table.selectedRowIndexes else { return }
        applyingSelection = true
        table.selectRowIndexes(wanted, byExtendingSelection: false)
        applyingSelection = false
    }

    private func scroll(toY y: CGFloat) {
        guard let scroll = table.enclosingScrollView else { return }
        scroll.contentView.scroll(to: NSPoint(x: 0, y: y))
        scroll.reflectScrolledClipView(scroll.contentView)
    }

    // MARK: Table

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        if case .header = rows[row] { look.headerHeight } else { look.rowHeight }
    }

    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool {
        if case .header = rows[row] { false } else { true }
    }

    func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
        let id = NSUserInterfaceItemIdentifier("row")
        let view = tableView.makeView(withIdentifier: id, owner: nil) as? NativeBookingRowView ?? NativeBookingRowView()
        view.identifier = id
        view.fill = NSColor(look.palette.fill)
        return view
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let id = NSUserInterfaceItemIdentifier("cell")
        let cell = tableView.makeView(withIdentifier: id, owner: nil) as? NativeBookingCell ?? NativeBookingCell()
        cell.identifier = id
        let balance: RunningBalance? = switch rows[row] {
        case .header(let day, _): balances.days[day.date]
        case .row(let b, _, _): balances.bookings[b.id]
        }
        cell.show(rows[row], balance: balance, look: look, selected: tableView.isRowSelected(row))
        return cell
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !applyingSelection else { return }
        let ids = table.selectedRowIndexes.compactMap { booking(at: $0)?.id }
        if ids.count == 1 {
            let clicked = NSApp.currentEvent.map { $0.type == .leftMouseDown || $0.type == .leftMouseUp } ?? false
            shownSelectedID = ids[0]
            model.selectBooking(ids[0], fromListClick: clicked)
        } else {
            model.selectedBookingIDs = Set(ids)
            if let current = model.selectedBookingID, ids.contains(current) { return }
            shownSelectedID = booking(at: table.selectedRow)?.id
            model.selectedBookingID = shownSelectedID
        }
    }

    private func booking(at row: Int) -> Booking? {
        guard rows.indices.contains(row), case .row(let b, _, _) = rows[row] else { return nil }
        return b
    }

    @objc func editNote() {
        guard let b = model.selectedBooking else { return }
        model.editNote(for: b)
    }

    // MARK: Scrolling

    @objc private func liveScrollStarted() { isLiveScrolling = true }
    @objc private func liveScrollEnded() { isLiveScrolling = false }

    /// Paging and the chart marker follow at most 20 times a second, never inside the scroll step.
    @objc private func didScroll() {
        userScrolled = userScrolled || isLiveScrolling
        guard !followUpPending else { return }
        followUpPending = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in self?.followScroll() }
    }

    private func followScroll() {
        followUpPending = false
        guard userScrolled, !rows.isEmpty else { return }
        userScrolled = false
        let visible = table.visibleRect
        if model.hasMoreBookings {
            if visible.maxY >= table.bounds.height - 1 {
                model.loadRestOfStream()
            } else if NSMaxRange(table.rows(in: visible)) >= rows.count - Int(model.appendPageSize / 3) {
                model.loadMoreBookings()
            }
        }
        let top = table.row(at: NSPoint(x: 1, y: visible.minY + 24))
        guard rows.indices.contains(top) else { return }
        let day = switch rows[top] {
        case .header(let day, _): day.date
        case .row(let b, _, _): b.bookingDate
        }
        if model.scrollFocusDay != day { model.scrollFocusDay = day }
    }
}

private final class NativeBookingTableView: NSTableView {
    var onSelectAll: (() -> Void)?
    var onReturn: (() -> Void)?

    /// ⌘A covers every booking of the filter, not only the loaded rows (#1696).
    override func selectAll(_ sender: Any?) { onSelectAll?() }

    override func keyDown(with event: NSEvent) {
        if event.charactersIgnoringModifiers == "\r" { onReturn?() } else { super.keyDown(with: event) }
    }
}

private final class NativeBookingRowView: NSTableRowView {
    var fill = NSColor.selectedContentBackgroundColor
    override var isSelected: Bool {
        didSet { for case let cell as NativeBookingCell in subviews { cell.selected = isSelected } }
    }
    override func drawSelection(in dirtyRect: NSRect) {
        fill.setFill()
        bounds.fill()
    }
}

/// One day header or booking, drawn in a single pass: no subviews, no layout.
private final class NativeBookingCell: NSView {
    private var item: StreamItem?
    private var balance: RunningBalance?
    private var look: NativeBookingLook?
    var selected = false { didSet { if selected != oldValue { needsDisplay = true } } }

    /// Glyph outlines by their path data, in a unit square (few brands, many rows).
    private static var glyphs: [String: CGPath] = [:]

    override var isFlipped: Bool { true }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layerContentsRedrawPolicy = .duringViewResize
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    /// Clicks belong to the table.
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    func show(_ item: StreamItem, balance: RunningBalance?, look: NativeBookingLook, selected: Bool) {
        self.item = item
        self.balance = balance
        self.look = look
        self.selected = selected
        switch item {
        case .header(let day, _): setAccessibilityLabel(DateText.dayHeader(day.date))
        case .row(let b, _, _): setAccessibilityLabel("\(Self.name(b)), \(Self.amount(b))")
        }
        needsDisplay = true
    }

    private static func name(_ b: Booking) -> String { b.merchant.name.isEmpty ? b.bookingText : b.merchant.name }

    private static func amount(_ b: Booking) -> String {
        let cents = b.shownCents ?? b.amountCents
        let code = b.currency.isEmpty ? "EUR" : b.currency.uppercased()
        return cents > 0 ? Money.signed(cents, currency: code) : Money.format(cents, currency: code)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let item, let look else { return }
        switch item {
        case .header(let day, _): drawHeader(day, look)
        case .row(let b, _, let n): drawBooking(b, striped: n % 2 == 1, look)
        }
        NSColor.separatorColor.setFill()
        NSRect(x: 0, y: bounds.maxY - 1, width: bounds.width, height: 1).fill()
    }

    private func drawHeader(_ day: DayGroup, _ look: NativeBookingLook) {
        NSColor(Theme.accent).withAlphaComponent(0.1).setFill()
        bounds.fill()
        let inset = ViewLayout.streamRowInset
        let area = bounds.insetBy(dx: inset, dy: 0)
        var right: CGFloat = 0
        if let balance {
            right = text(String(localized: "Tagessaldo \(balance.text)"), .caption, nil, Theme.secondary, in: area, look, trailing: true) + 12
        }
        text(DateText.dayHeader(day.date), .subheadline, .semibold, Theme.secondary,
             in: NSRect(x: area.minX, y: 0, width: max(0, area.width - right), height: area.height), look)
    }

    private func drawBooking(_ b: Booking, striped: Bool, _ look: NativeBookingLook) {
        if striped, !selected {
            NSColor(Theme.text).withAlphaComponent(0.03).setFill()
            bounds.fill()
        }
        let s = look.scale
        let primary = selected ? look.palette.primary : Theme.text
        let secondary = selected ? look.palette.secondary : Theme.secondary
        let area = bounds.insetBy(dx: ViewLayout.streamRowInset, dy: 0)
        var x = area.minX

        // unchecked bookings carry the dot
        if !b.checked {
            NSColor(selected ? look.palette.primary : Theme.accent).setFill()
            NSBezierPath(ovalIn: NSRect(x: x, y: bounds.midY - 3.5 * s, width: 7 * s, height: 7 * s)).fill()
        }
        x += 15 * s
        if look.compact {
            text(DateText.medium(b.bookingDate), .caption, nil, secondary, in: NSRect(x: x, y: 0, width: 80 * s, height: bounds.height), look)
            x += 84 * s
        }
        let signet = (look.compact ? 20 : 32) * s
        drawSignet(b, in: NSRect(x: x, y: bounds.midY - signet / 2, width: signet, height: signet), look)
        x += signet + 12 * s

        let cents = b.shownCents ?? b.amountCents
        let ink = !selected ? look.amountInk(cents) : (cents > 0 ? look.palette.positive : look.palette.primary)
        let amountWidth = text(Self.amount(b), .body, .semibold, ink, in: area, look, trailing: true, digits: true)
        let width = max(0, area.maxX - max(amountWidth, 100 * s) - 12 * s - x)
        let purpose = ListPurpose.text(for: b) ?? b.paymentMethod
        let category = b.splitCount > 0 ? "\(String(localized: "Aufgeteilt")) (\(b.splitCount))" : b.categoryName
        let categoryInk = selected ? secondary : (b.categoryColorHex.isEmpty ? Theme.secondary : Color.readable(hex: b.categoryColorHex))
        if look.compact {
            let third = width / 3
            text(Self.name(b), .body, .semibold, primary, in: NSRect(x: x, y: 0, width: third - 8, height: bounds.height), look)
            text(category, .callout, nil, categoryInk, in: NSRect(x: x + third, y: 0, width: third - 8, height: bounds.height), look)
            text(purpose, .callout, nil, secondary, in: NSRect(x: x + 2 * third, y: 0, width: third, height: bounds.height), look)
        } else {
            let top = NSRect(x: x, y: 8 * s, width: width, height: 18 * s)
            let bottom = NSRect(x: x, y: 28 * s, width: width, height: 17 * s)
            text(Self.name(b), .body, .semibold, primary, in: top, look)
            let categoryWidth = min(170 * s, width * 0.4)
            text(category, .callout, nil, categoryInk, in: NSRect(x: x, y: bottom.minY, width: categoryWidth - 8, height: bottom.height), look)
            text(purpose, .callout, nil, secondary,
                 in: NSRect(x: x + categoryWidth, y: bottom.minY, width: width - categoryWidth, height: bottom.height), look)
        }
    }

    private func drawSignet(_ b: Booking, in rect: NSRect, _ look: NativeBookingLook) {
        let m = b.merchant
        let ink = m.isPerson ? Theme.personText : (selected ? look.palette.readable(hex: m.colorHex) : Color.readable(hex: m.colorHex))
        let fill = m.isPerson ? NSColor(Theme.personFill)
            : (selected ? NSColor(look.palette.tagFill) : NSColor(Color(hex: m.colorHex)).withAlphaComponent(0.09))
        fill.setFill()
        let radius = rect.width * (m.isPerson ? 0.5 : 0.22)
        NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius).fill()
        if !m.isPerson, !m.svgPath.isEmpty, let context = NSGraphicsContext.current?.cgContext {
            let glyph = Self.glyphs[m.svgPath] ?? SVGPathShape(d: m.svgPath).path(in: CGRect(x: 0, y: 0, width: 1, height: 1)).cgPath
            Self.glyphs[m.svgPath] = glyph
            let inner = rect.insetBy(dx: rect.width * 0.2, dy: rect.height * 0.2)
            context.saveGState()
            context.translateBy(x: inner.minX, y: inner.minY)
            context.scaleBy(x: inner.width, y: inner.height)
            context.addPath(glyph)
            context.setFillColor(NSColor(ink).cgColor)
            context.fillPath()
            context.restoreGState()
        } else {
            let string = NSAttributedString(string: m.monogram, attributes: [
                .font: NSFont.systemFont(ofSize: rect.width * 0.36, weight: .semibold), .foregroundColor: NSColor(ink),
            ])
            let size = string.size()
            string.draw(at: NSPoint(x: rect.midX - size.width / 2, y: rect.midY - size.height / 2))
        }
    }

    private static let truncating: NSParagraphStyle = {
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        return style
    }()

    /// Draws one line, centred vertically in `rect`; returns the width of the whole text.
    @discardableResult
    private func text(_ value: String, _ style: Font.TextStyle, _ weight: Font.Weight?, _ color: Color, in rect: NSRect,
                      _ look: NativeBookingLook, trailing: Bool = false, digits: Bool = false) -> CGFloat {
        guard !value.isEmpty, rect.width > 0 else { return 0 }
        var font = style.appKitFont(scale: look.scale, weight: weight)
        if digits { font = .monospacedDigitSystemFont(ofSize: font.pointSize, weight: .semibold) }
        let string = NSAttributedString(string: value, attributes: [
            .font: font, .foregroundColor: NSColor(color), .paragraphStyle: Self.truncating,
        ])
        let size = string.size()
        let width = min(ceil(size.width), rect.width)
        string.draw(with: NSRect(x: trailing ? rect.maxX - width : rect.minX, y: rect.midY - size.height / 2, width: width, height: size.height),
                    options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
        return width
    }
}
#endif
