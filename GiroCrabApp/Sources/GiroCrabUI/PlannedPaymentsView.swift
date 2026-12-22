import SwiftUI
import GiroCrabCore
#if os(macOS)
import AppKit
#endif

/// „Geplant“ (GitHub #240): everything already ordered at the bank but not
/// booked yet, across accounts. Only real orders – never guesses from the
/// booking history (those stay in the recurring-payments view).
struct PlannedPaymentsView: View {
    @Environment(AppModel.self) private var model
    @FocusState private var listFocused: Bool
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if !typeSize.isAccessibilitySize { overview }
            if model.plannedPayments.isEmpty {
                if typeSize.isAccessibilitySize {
                    ScrollView {
                        overview
                        emptyState
                    }
                } else {
                    emptyState.frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            } else {
                ScrollViewReader { proxy in
                    ScrollView {
                        if typeSize.isAccessibilitySize { overview }
                        LazyVStack(spacing: 0) {
                            ForEach(model.plannedMonths) { month in
                                monthHeader(month)
                                    .padding(.top, 14)
                                ForEach(Array(month.items.enumerated()), id: \.element.id) { index, p in
                                    PlannedRow(payment: p, isLast: index == month.items.count - 1)
                                        .id(p.id)
                                }
                            }
                        }
                        .padding(.horizontal, 20)
                        .padding(.bottom, 18)
                    }
                    // Keyboard like the booking list: ↑/↓ move the selection, which
                    // scrolls into view; a click on a row gives the list the focus.
                    // Appearing never takes the focus (#1533): the list shows up only once
                    // the background load is in, and grabbing the focus then turned the
                    // sidebar's selection from accent blue to grey a moment after the click.
                    .focusable()
                    .focusEffectDisabled()
                    .focused($listFocused)
                    .onKeyPress(.downArrow) { model.movePlannedSelection(1); return .handled }
                    .onKeyPress(.upArrow) { model.movePlannedSelection(-1); return .handled }
                    .onKeyPress(.escape) {
                        guard model.selectedPlannedID != nil else { return .ignored }
                        model.selectedPlannedID = nil
                        return .handled
                    }
                    .onChange(of: model.selectedPlannedID) { _, id in
                        listFocused = true
                        guard let id else { return }
                        withAnimation(Motion.animation(.easeOut(duration: 0.15))) { proxy.scrollTo(id) }
                    }
                }
            }
        }
        .padding(.top, 16)
        .safeAreaInset(edge: .top, spacing: 0) { band }
        .background(Theme.canvas)
        #if os(iOS)
        // iPhone: the filters need the width of the row, so the action goes to the navigation bar (HIG)
        .toolbar {
            ToolbarItem(placement: .primaryAction) { newStandingOrderButton }
        }
        #endif
        .task(id: model.plannedRequest) {
            await model.reloadPlanned()
        }
    }

    private var band: some View {
        let totals = model.currentPlannedTotals
        return PlainViewBand(title: Text("Geplant"),
                             value: totals.map { Text(Money.format($0.outgoingCents)) },
                             caption: totals.map { _ in Text("Abgehend · \(model.plannedHorizon.title)") },
                             extra: totals.map { Text("Eingehend \(Money.format($0.incomingCents))") })
    }

    private var overview: some View {
        @Bindable var model = model
        return VStack(alignment: .leading, spacing: 12) {
            #if os(iOS)
            Text("Zahlungen, die bei der Bank bereits beauftragt, aber noch nicht gebucht sind.")
                .appFont(.caption).foregroundStyle(Theme.secondary).fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, 20)
            #endif
            let filterLayout = typeSize.isAccessibilitySize
                ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8))
                : AnyLayout(HStackLayout(spacing: 12))
            filterLayout {
                Picker("Konto", selection: $model.plannedAccountFilter) {
                    Text("Alle Konten").tag(Int64?.none)
                    Divider()
                    ForEach(model.allAccounts) { a in
                        // names like „Girokonto“ repeat across banks
                        Label(accountWithBank(a.name, bank: a.sidebarBankName), systemImage: a.sfSymbol).tag(Int64?.some(a.id))
                    }
                }
                .pickerStyle(.menu)
                .labelsHidden()
                .sensitive(model.plannedAccountFilter == nil ? [] : .personal) // the selected account's name
                .frame(minWidth: 150, maxWidth: typeSize.isAccessibilitySize ? .infinity : 240, alignment: .leading)
                Picker("Zeitraum", selection: $model.plannedHorizon) {
                    ForEach(PlannedHorizon.allCases) { Text($0.title).tag($0) }
                }
                .pickerStyle(.menu)
                .labelsHidden()
                .frame(maxWidth: typeSize.isAccessibilitySize ? .infinity : 140, alignment: .leading)
                if !typeSize.isAccessibilitySize { Spacer(minLength: 0) }
                #if os(macOS)
                newStandingOrderButton
                #endif
            }
            .padding(.horizontal, 20)
        }
    }

    private var emptyState: some View {
        ContentUnavailableView(
            "Keine geplanten Zahlungen",
            systemImage: "calendar.badge.clock",
            description: Text("Terminüberweisungen und Daueraufträge deiner Bank erscheinen hier bis zur Ausführung."))
    }

    @ViewBuilder private var newStandingOrderButton: some View {
        if model.canEditStandingOrders {
            Button { model.newStandingOrder() } label: {
                Label("Dauerauftrag anlegen …", systemImage: "plus")
            }
            .help("Legt bei der Bank einen neuen Dauerauftrag an (mit TAN).")
        }
    }

    /// Top of a month card, like the day header of the booking stream.
    private func monthHeader(_ month: PlannedMonth) -> some View {
        let sum = month.sumCents
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4))
            : AnyLayout(HStackLayout())
        return VStack(spacing: 0) {
            layout {
                Text(DateText.date(month.id + "-01")?.formatted(.dateTime.month(.wide).year()) ?? month.id)
                    .appFont(.subheadline, weight: .semibold)
                    .foregroundStyle(Theme.text)
                if !typeSize.isAccessibilitySize { Spacer() }
                Text(Money.signed(sum))
                    .fixedSize()
                    .sensitive(.amounts)
                    .appFont(.subheadline, monospacedDigit: true)
                    .foregroundStyle(sum > 0 ? Theme.inflow : Theme.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            Rectangle().fill(Theme.border).frame(height: 1)
        }
        .modifier(DayCardSegment())
    }
}

/// Planned payments and mandates share the booking list's selection and amount colours on Mac.
struct PaymentRowStyle: ViewModifier {
    let selected: Bool
    let palette: ListSelectionPalette
    var active = true
    var hasOpenReturn = false

    var selection: ListSelectionPalette? {
        #if os(macOS)
        selected ? palette : nil
        #else
        nil
        #endif
    }

    // Keep an outstanding warning at full contrast. The pause icon still indicates inactivity.
    var showsInactiveReturn: Bool {
        #if os(macOS)
        !active && hasOpenReturn
        #else
        false
        #endif
    }

    var rowOpacity: Double { active || selection != nil || showsInactiveReturn ? 1 : 0.65 }
    var returnWarning: Color { selection?.readable(hex: Theme.negativeSpec.light) ?? Theme.negative }

    func icon(_ name: String) -> some View {
        let tint = active ? Theme.accent : Theme.tertiary
        return Image(systemName: name)
            .foregroundStyle(selection?.primary ?? tint)
            .frame(width: 36, height: 36)
            .background(Circle().fill(selection?.tagFill ?? tint.opacity(0.12)))
    }

    func body(content: Content) -> some View {
        content
            .opacity(rowOpacity)
            #if os(macOS)
            .foregroundStyle(selection?.primary ?? Color.primary)
            .environment(\.onSelectedBookingRow, selected)
            .background { if let selection { ListSelectionFill(palette: selection) } }
            #else
            .background(selected ? Theme.selection : Color.clear)
            #endif
    }
}

/// One planned payment as a slice of a month card (same look as a booking row).
private struct PlannedRow: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.listSelectionPalette) private var palette
    let payment: PlannedPayment
    let isLast: Bool

    var body: some View {
        let p = payment
        // all accounts: names like „Girokonto“ repeat across banks, so the bank comes along
        let account = model.plannedAccountFilter == nil
            ? p.accountLabel(bank: model.accountsByID[p.accountId]?.sidebarBankName)
            : p.accountName
        let row = PaymentRowStyle(selected: model.selectedPlannedID == p.id, palette: palette)
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
            : AnyLayout(HStackLayout(spacing: 12))
        VStack(spacing: 0) {
            layout {
                HStack(spacing: 12) {
                    row.icon(p.kindSymbol)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(p.counterparty).appFont(.body, weight: .medium).lineLimit(typeSize.isAccessibilitySize ? nil : 1).sensitive()
                        Text(p.purpose.isEmpty ? account : "\(p.purpose) · \(account)")
                            .appFont(.callout).foregroundStyle(RowText.secondary).lineLimit(typeSize.isAccessibilitySize ? nil : 1).sensitive()
                        Text(p.kindText).appFont(.caption).foregroundStyle(RowText.tertiary)
                    }
                }
                if !typeSize.isAccessibilitySize { Spacer(minLength: 8) }
                VStack(alignment: typeSize.isAccessibilitySize ? .leading : .trailing, spacing: 2) {
                    AmountLabel(cents: p.amountCents).lineLimit(1).fixedSize()
                    Text(DateText.medium(p.date)).appFont(.caption, monospacedDigit: true).foregroundStyle(RowText.secondary)
                }
            }
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .topLeading)
            .padding(.horizontal, 14)
            .padding(.vertical, 5)
            .modifier(row)
            .contentShape(Rectangle())
            .onTapGesture {
                model.selectedPlannedID = p.id
                #if os(iOS)
                model.showBookingSheet = true
                #endif
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(row.selected ? [.isButton, .isSelected] : .isButton)
            .contextMenu { PlannedActions(payment: p) }
            if !isLast {
                Rectangle().fill(Theme.border.opacity(0.7)).frame(height: 1).padding(.leading, 64)
            }
        }
        .modifier(DayCardSegment())
    }
}

/// An account name with its bank („Girokonto bei DKB“), where names like „Girokonto“ repeat
/// across banks; the name alone when there is no bank to show or the name already says it.
func accountWithBank(_ name: String, bank: String?) -> String {
    let bank = (bank ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
    guard !bank.isEmpty, !name.localizedCaseInsensitiveContains(bank) else { return name }
    return String(localized: "\(name) bei \(bank)")
}

extension PlannedPayment {
    /// The account with its bank, for the list of all accounts (see [`accountWithBank`]).
    func accountLabel(bank: String?) -> String { accountWithBank(accountName, bank: bank) }

    var kindSymbol: String {
        switch kind {
        case .standingOrder: "repeat"
        case .directDebit: "arrow.down.circle"
        case .scheduledTransfer: "calendar.badge.clock"
        }
    }

    /// "Terminüberweisung", "Lastschrift" or "Dauerauftrag · monatlich".
    var kindText: String {
        if kind == .directDebit { return String(localized: "Lastschrift") }
        guard kind == .standingOrder else { return String(localized: "Terminüberweisung") }
        return String(localized: "Dauerauftrag") + " · " + rhythmText
    }

    /// How often a standing order runs, in words.
    var rhythmText: String {
        let n = Int(rhythmInterval)
        if rhythmUnit == "W" {
            return n <= 1 ? String(localized: "wöchentlich") : String(localized: "alle \(n) Wochen")
        }
        switch n {
        case ...1: return String(localized: "monatlich")
        case 3: return String(localized: "vierteljährlich")
        case 6: return String(localized: "halbjährlich")
        case 12: return String(localized: "jährlich")
        default: return String(localized: "alle \(n) Monate")
        }
    }
}

/// Actions on one planned payment (context menu and inspector).
struct PlannedActions: View {
    @Environment(AppModel.self) private var model
    let payment: PlannedPayment

    var body: some View {
        if let order = model.standingOrder(for: payment), model.canEditStandingOrders {
            if order.canChange {
                Button("Dauerauftrag ändern …", systemImage: "pencil") { model.editStandingOrder(order) }
            }
            if order.canDelete {
                Button("Dauerauftrag löschen …", systemImage: "trash", role: .destructive) { model.deleteStandingOrder(order) }
            }
            Divider()
        }
        if let order = model.scheduledTransfer(for: payment), model.canEditScheduledTransfers {
            if order.canChange {
                Button("Terminüberweisung ändern …", systemImage: "pencil") { model.editScheduledTransfer(order) }
            }
            if order.canDelete {
                Button("Terminüberweisung löschen …", systemImage: "trash", role: .destructive) { model.deleteScheduledTransfer(order) }
            }
            Divider()
        }
        Button("Konto anzeigen", systemImage: "building.columns") {
            model.sidebarSelection = .account(payment.accountId)
        }
        if !payment.counterpartyIban.isEmpty {
            Button("IBAN kopieren", systemImage: "doc.on.doc") {
                #if os(macOS)
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(payment.counterpartyIban, forType: .string)
                #else
                UIPasteboard.general.string = payment.counterpartyIban
                #endif
            }
        }
    }
}

/// Inspector of „Geplant“: details of the selected payment (HIG: an inspector
/// shows the selection, never a leftover from another list).
struct PlannedInspector: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if let p = model.plannedPayments.first(where: { $0.id == model.selectedPlannedID }) {
            VStack(alignment: .leading, spacing: 0) {
                VStack(alignment: .leading, spacing: 6) {
                    Text(p.counterparty).appFont(.title3, weight: .semibold).sensitive()
                    Text(Money.format(p.amountCents))
                        .appFont(.title, weight: .semibold, monospacedDigit: true)
                        .foregroundStyle(p.amountCents < 0 ? Theme.negative : Theme.invest)
                        .fixedSize().sensitive(.amounts)
                    Text(p.kindText).appFont(.callout).foregroundStyle(Theme.secondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .flatSection()
                Divider()
                VStack(alignment: .leading, spacing: 8) {
                    field("Ausführung", DateText.medium(p.date), sensitive: false)
                    field("Konto", p.accountName)
                    if !p.counterpartyIban.isEmpty { field("IBAN", p.counterpartyIban, mono: true) }
                    if !p.purpose.isEmpty { field("Verwendungszweck", p.purpose) }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .flatSection()
                Divider()
                HStack { PlannedActions(payment: p) }
                    .buttonStyle(.bordered)
                    .flatSection(vertical: 10)
            }
        } else {
            VStack(alignment: .leading, spacing: 8) {
                Label("Keine Zahlung ausgewählt", systemImage: "calendar.badge.clock")
                    .appFont(.headline)
                Text("Wählen Sie eine geplante Zahlung, um Details zu sehen.")
                    .appFont(.callout).foregroundStyle(Theme.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .flatSection()
        }
    }

    @ViewBuilder
    private func field(_ label: LocalizedStringKey, _ value: String, mono: Bool = false, sensitive: Bool = true) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).appFont(.caption).foregroundStyle(Theme.secondary)
            let t = Text(value).appFont(.callout, monospacedDigit: mono).textSelection(.enabled)
            if sensitive { t.sensitive() } else { t }
        }
    }
}
