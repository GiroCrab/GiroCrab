import SwiftUI
import GiroCrabCore

/// Column 3: permanent context & receipt inspector. See `docs/INSPEKTOR_UI.md`.
struct InspectorView: View {
    @Environment(AppModel.self) private var model
    /// Order and hidden cards (#448), see `InspectorLayout`.
    @AppStorage(InspectorLayout.defaultsKey) private var layoutValue = ""
    @State private var editingLayout = LaunchOptions.current.inspectorEdit
    @State private var revealedNoteBookingID: Booking.ID?
    @AppStorage(InspectorDetail.defaultsKey) private var detailValue = InspectorDetail.advanced.rawValue

    /// Einfach is `SimpleInspector`; „Anpassen“ belongs to Erweitert.
    private var detail: InspectorDetail { InspectorDetail(rawValue: detailValue) ?? .advanced }
    private var layout: InspectorLayout { InspectorLayout(storageValue: layoutValue) }

    private func updateLayout(_ change: (inout InspectorLayout) -> Void) {
        var next = layout
        change(&next)
        withAnimation(Motion.animation(.snappy(duration: 0.2))) { layoutValue = next.persistedValue }
    }

    var body: some View {
        // The bar sits above the scroll view instead of in a `safeAreaInset` or as its first row:
        // there it got no clicks, and clicks below it landed a row too low (macOS 27, #448, #492).
        VStack(spacing: 0) {
            if showsBookingCards && detail == .advanced {
                InspectorLayoutBar(editing: $editingLayout, canReset: !layout.isStandard) {
                    updateLayout { $0 = .standard }
                }
            }
            ScrollViewReader { proxy in
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        if model.mainColumn == .planned {
                            PlannedInspector()
                        } else if model.mainColumn == .directDebits {
                            MandateInspector()
                        } else if model.mainColumn == .subscriptions {
                            SubscriptionInspector()
                        } else {
                            SelectedLoanCard()
                            SelectedSavingsCard()
                            if model.isMultiSelection {
                                MultiSelectionCard()
                            } else if let booking = model.selectedBooking {
                                if editingLayout {
                                    InspectorLayoutEditor(booking: booking, layout: layout, update: updateLayout)
                                        .environment(\.inspectorGrouped, false)
                                } else if detail == .simple {
                                    SimpleInspector(booking: booking) {
                                        proxy.scrollTo(InspectorSection.note.id)
                                    }
                                } else {
                                    ForEach(visibleSections(for: booking)) { section in
                                        InspectorSectionCard(section: section, booking: booking, standardLayout: layout.isStandard) {
                                            proxy.scrollTo(InspectorSection.note.id)
                                        }
                                        .id(section.id)
                                        #if os(macOS)
                                        if layout.isStandard && section == .categories {
                                            MerchantHistoryCard(booking: booking, presentation: .details)
                                        }
                                        #endif
                                    }
                                }
                                if !editingLayout && booking.externalId.hasPrefix("advanzia-post-") {
                                    AdvanziaDelayedHoldAction(bookingID: booking.id)
                                }
                            } else {
                                VStack(alignment: .leading, spacing: 8) {
                                    Label("Keine Buchung ausgewählt", systemImage: "doc.text.magnifyingglass")
                                        .appFont(.headline)
                                    Text("Wählen Sie eine Buchung, um Beleg, Händler-Historie und Kategorie zu sehen.")
                                        .appFont(.callout).foregroundStyle(Theme.secondary)
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .flatSection()
                            }
                        }
                    }
                    #if !os(macOS)
                    .padding(.horizontal, 4)
                    #endif
                    .padding(.vertical, 8)
                }
                #if os(macOS)
                .contentMargins(.vertical, 4, for: .scrollIndicators)
                #endif
                .onChange(of: model.pendingNoteFocus, initial: true) { _, requestedID in
                    guard let requestedID, requestedID == model.selectedBookingID else { return }
                    editingLayout = false
                    if layout.hidden.contains(.note) { revealedNoteBookingID = requestedID }
                }
                .onChange(of: model.selectedBookingID) { _, selectedID in
                    if revealedNoteBookingID != selectedID { revealedNoteBookingID = nil }
                }
                .onChange(of: detailValue) { _, _ in editingLayout = false }
                #if os(macOS)
                .onChange(of: model.inspectorLayoutRequest) { _, _ in editingLayout = detail == .advanced }
                #endif
                .onChange(of: editingLayout) { _, editing in
                    if editing { revealedNoteBookingID = nil }
                }
            }
        }
        #if os(macOS)
        // the groups stand out from a slightly darker base, as in System Settings
        .background(Color.primary.opacity(0.035))
        .background(Theme.inspectorBackground)
        #else
        .background(Color(uiColor: .systemGroupedBackground))
        #endif
    }

    private func visibleSections(for booking: Booking) -> [InspectorSection] {
        let sections: [InspectorSection]
        if revealedNoteBookingID == booking.id, layout.hidden.contains(.note) {
            sections = layout.visible + [.note]
        } else {
            sections = layout.visible
        }
        // The salary card renders nothing for an outflow. Skip the section so the
        // flat list does not show a divider with no content below it.
        return sections.filter { $0 != .salary || booking.amountCents > 0 }
    }

    /// The single-booking cards are shown, so their layout can be edited.
    private var showsBookingCards: Bool {
        model.mainColumn != .planned && model.mainColumn != .directDebits && model.mainColumn != .subscriptions
            && !model.isMultiSelection && model.selectedBooking != nil
    }
}

/// The loan's progress above the booking cards while a loan account is selected. A view of its
/// own so that only it follows the sidebar selection, not the whole inspector.
private struct SelectedLoanCard: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if case .account(let id) = model.shownSelection, let a = model.account(for: id), a.kind == .loan {
            LoanProgressCard(account: a)
        }
    }
}

/// The interest card above the booking cards while a configured offline savings account is
/// selected. A view of its own so only it follows the sidebar selection.
private struct SelectedSavingsCard: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if case .account(let id) = model.shownSelection, let a = model.account(for: id),
           a.kind == .savings, model.savingsInfo(id) != nil {
            SavingsInterestCard(account: a)
        }
    }
}

struct ReceiptCard: View {
    @Environment(AppModel.self) private var model
    @Environment(\.textScale) private var textScale
    let booking: Booking
    /// The standard Mac inspector shows `ReceiptControls` below the receipt's minimum height.
    var includesControls = true

    /// Name des eigenen Kontos hinter der Gegenkonto-IBAN (#2211) — nur der Grund `OwnAccount`
    /// nennt es; alle anderen Sätze brauchen keinen Kontonamen.
    private func ownAccountName(for booking: Booking) -> String? {
        let iban = booking.counterpartyIban.replacingOccurrences(of: " ", with: "")
        guard !iban.isEmpty else { return nil }
        return model.accountsByID.values.first {
            $0.iban.replacingOccurrences(of: " ", with: "").caseInsensitiveCompare(iban) == .orderedSame
        }?.name
    }

    /// Der Hinweis auf die Umbuchung. Nur der Grund `OwnAccount` nennt einen Kontonamen — und nur
    /// dann trägt er die Redaktion der Felder darüber, damit der Name im Datenschutz-Modus und im
    /// Fehlerbericht nicht stehen bleibt (#2637).
    @ViewBuilder
    private func transferCauseBanner(_ cause: TransferReason) -> some View {
        let accountName = ownAccountName(for: booking)
        let banner = Label(
            transferCauseText(cause, ownAccountName: accountName),
            systemImage: "arrow.left.arrow.right",
        )
            .appFont(.caption)
            .foregroundStyle(Theme.secondary)
            .fixedSize(horizontal: false, vertical: true)
        if cause == .ownAccount, let accountName,
           !accountName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            banner.sensitive()
        } else {
            banner
        }
    }

    /// The purpose: an Amazon order one item per line, else the cleaned text.
    @ViewBuilder var purposeText: some View {
            if let ref = AmazonOrderRef.parse(purpose: booking.purpose, merchantDomain: booking.merchantDomain, bookingText: booking.bookingText, itemRefs: booking.itemRefs), !ref.itemList.isEmpty {
                // Amazon order: one item per line instead of the ";" purpose run;
                // an item with a stored ASIN opens its product page (#354)
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(Array(ref.itemList.enumerated()), id: \.offset) { index, item in
                        if let url = ref.productURL(at: index) {
                            Link(destination: url) {
                                Text(item)
                                    .appFont(.callout)
                                    .foregroundStyle(Theme.accent)
                                    .multilineTextAlignment(.leading)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                            .sensitive()
                            .help("Produkt auf \(ref.domain) öffnen")
                        } else {
                            Text(item)
                                .sensitive()
                                .appFont(.callout)
                                .foregroundStyle(Theme.text)
                                .textSelection(.enabled)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            } else if !booking.cleanPurpose.isEmpty {
                Text(booking.cleanPurpose)
                    .sensitive()
                    .appFont(.callout)
                    .foregroundStyle(Theme.text)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
    }

    /// Refund: jump to the order it belongs to.
    @ViewBuilder private var refundJump: some View {
            if let source = model.amazonRefundSource(booking) {
                // refund: jump to the order it belongs to (same order code)
                Button {
                    model.selectedBookingID = source.id
                } label: {
                    Label {
                        source.items.isEmpty ? Text("Zur erstatteten Bestellung springen") : Text("Erstattung zu: \(source.items)")
                    } icon: {
                        Image(systemName: "arrow.uturn.backward")
                    }
                    .sensitive()
                    .appFont(.caption)
                }
                .buttonStyle(.borderless)
                .foregroundStyle(Theme.accent)
                .help("Zur erstatteten Bestellung springen")
            }
    }

    /// Head, booking details and controls as three groups (docs/INSPEKTOR_UI.md).
    var body: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 12) {
                    MerchantSignet(merchant: booking.merchant, categorySymbol: booking.categorySymbol, size: 48)
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(alignment: .firstTextBaseline, spacing: 6) {
                            Text(booking.merchant.name)
                                .sensitive()
                                .appFont(.title3, weight: .semibold)
                                .foregroundStyle(Theme.text)
                                .textSelection(.enabled)
                                .fixedSize(horizontal: false, vertical: true)
                            Spacer(minLength: 0)
                            BookingTextEditButton(booking: booking)
                        }
                        // with the recognition off no logo shows, so there is no domain to set (#1373)
                        if model.merchantRecognitionEnabled {
                            MerchantDomainRow(merchant: booking.merchant)
                                .id(booking.merchant.key) // a typed domain belongs to its merchant, not to the next one
                        }
                    }
                }
                Text(Money.signed(booking.amountCents, currency: booking.currency))
                    .sensitive(.amounts)
                    .appFont(.largeTitle, weight: .semibold, monospacedDigit: true)
                    .foregroundStyle(Money.ink(booking.amountCents))
                HStack(spacing: 6) {
                    Image(systemName: "calendar").foregroundStyle(Theme.tertiary)
                    Text(DateText.long(booking.bookingDate))
                    Spacer()
                    FlowBadge(flow: booking.flow, split: booking.splitCount > 0)
                }
                .appFont(.caption)
                .foregroundStyle(Theme.secondary)
            }
            .inspectorGroup()
            VStack(alignment: .leading, spacing: 0) {
                InspectorValueRow("Konto") { Text(booking.accountName).sensitive() }
                InspectorRowDivider()
                InspectorValueRow("Zahlungsart") { Text(booking.paymentMethod).sensitive() }
                if !booking.counterpartyIban.isEmpty {
                    InspectorRowDivider()
                    InspectorValueRow("Gegenkonto") {
                        counterpartyIBAN.textSelection(.enabled).sensitive()
                    }
                }
                if booking.flow == .transfer, booking.splitCount == 0, let cause = booking.transferReason {
                    InspectorRowDivider()
                    transferCauseBanner(cause).padding(.vertical, 5)
                }
                let orderItems = AmazonOrderRef.parse(purpose: booking.purpose, merchantDomain: booking.merchantDomain, bookingText: booking.bookingText, itemRefs: booking.itemRefs)?.itemList ?? []
                if !orderItems.isEmpty || !booking.cleanPurpose.isEmpty {
                    InspectorRowDivider()
                    InspectorValueRow("Verwendungszweck", stacked: true) { purposeText }
                }
                if model.amazonRefundSource(booking) != nil {
                    InspectorRowDivider()
                    refundJump.padding(.vertical, 5)
                }
            }
            .inspectorGroup()
            if includesControls { ReceiptControls(booking: booking) }
        }
    }

    private var counterpartyIBAN: Text {
        let iban = Text(formatIBAN(booking.counterpartyIban)).monospaced()
        if let counter = model.counterAccount(for: booking) {
            return Text("⇄ \(counter.name) (\(iban))")
        }
        return iban
    }
}

/// The pencil beside the merchant name: corrects counterparty and purpose.
struct BookingTextEditButton: View {
    @Environment(AppModel.self) private var model
    @Environment(\.textScale) private var textScale
    let booking: Booking
    @State private var editing = false
    @State private var draftName = ""
    @State private var draftPurpose = ""

    var body: some View {
        Button {
            draftName = booking.counterparty
            draftPurpose = booking.purpose
            editing = true
        } label: {
            Label("Text bearbeiten …", systemImage: "pencil")
                .labelStyle(.iconOnly)
                #if os(iOS)
                .frame(minWidth: 44, minHeight: 44)
                #endif
                .contentShape(Rectangle())
        }
        .buttonStyle(.borderless)
        .appFont(.body)
        .help("Gegenpartei und Verwendungszweck korrigieren")
        .capturablePopover(isPresented: $editing) {
            VStack(alignment: .leading, spacing: 8) {
                Text("Gegenpartei").appFont(.caption).foregroundStyle(Theme.secondary)
                TextField("Gegenpartei", text: $draftName).textFieldStyle(.roundedBorder).sensitive().focusedOnAppear()
                Text("Verwendungszweck").appFont(.caption).foregroundStyle(Theme.secondary)
                TextEditor(text: $draftPurpose)
                    .sensitive()
                    .appFont(.callout).frame(height: 90 * textScale)
                    .overlay(RoundedRectangle(cornerRadius: 5).stroke(Theme.secondary.opacity(0.3)))
                HStack {
                    Spacer()
                    Button("Abbrechen") { editing = false }
                        .keyboardShortcut(.cancelAction)
                    Button("Speichern") {
                        model.updateText(counterparty: draftName, purpose: draftPurpose, for: booking)
                        editing = false
                    }.keyboardShortcut(.defaultAction)
                }
            }
            .padding(14).frame(width: 340 * textScale)
        }
    }
}

/// Free-text user note (imported from MoneyMoney or typed here).
struct NoteCard: View {
    @Environment(AppModel.self) private var model
    @Environment(\.textScale) private var textScale
    let booking: Booking
    var scrollToNote: (() -> Void)?
    @State private var draft = ""
    /// The booking `draft` was started from. The inspector reuses the card for the next selected
    /// booking (no `.id`: rebuilding the text editor on every selection was a large part of the
    /// inspector's update), so a save that runs after the switch (focus loss from the click in
    /// the list) must still go to this booking, never to the new one.
    @State private var draftBooking: Booking?
    /// The text last stored for `draftBooking`: a second save of the same text (focus loss, then
    /// the switch) writes nothing.
    @State private var savedText: String?
    /// Identity of the text editor. It stays across bookings, except after typing: the editor's
    /// undo history then holds the previous booking's edits, and ⌘Z in the next booking's note
    /// would bring that text back (and the next save store it there). A new editor drops it.
    @State private var editorID = 0
    @State private var typed = false
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Notiz").paneCaption()
            TextEditor(text: $draft)
                .id(editorID)
                .appFont(.callout)
                .frame(minHeight: 54 * textScale, maxHeight: 120 * textScale)
                .sensitive()
                .scrollContentBackground(.hidden)
                .padding(4)
                // the group itself is `Theme.systemSurface`: the field needs its own recessed surface
                .background(RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Theme.canvas))
                .overlay(RoundedRectangle(cornerRadius: 6, style: .continuous).strokeBorder(Theme.border, lineWidth: 0.5))
                // an empty editor read as a blank box; the label ties it to the heading for VoiceOver (UI-Audit INS-10)
                .overlay(alignment: .topLeading) {
                    if draft.isEmpty && !focused {
                        Text("Notiz hinzufügen …")
                            .appFont(.callout).foregroundStyle(Theme.tertiary)
                            .padding(.leading, 9).padding(.top, 5) // 5/1 plus the field's 4 pt padding
                            .allowsHitTesting(false)
                            .accessibilityHidden(true)
                    }
                }
                .accessibilityLabel(Text("Notiz"))
                .focused($focused)
                .onChange(of: focused) { _, f in if !f { save() } }
                // Esc: leave the note (saves via focus loss) and go back to the list
                .onKeyPress(.escape) {
                    focused = false
                    model.focusListToken &+= 1
                    return .handled
                }
        }
        .inspectorGroup()
        .onAppear { start(booking); claimFocus() }
        .onDisappear { save() }
        .onChange(of: draft) { if focused { typed = true } }
        .onChange(of: booking.id) {
            // what was typed for the previous booking is stored first; then the editor is left,
            // as with a new card, unless the new booking asked for it
            save()
            start(booking)
            focused = false
            if typed {
                typed = false
                editorID &+= 1
            }
            claimFocus()
        }
        .onChange(of: booking.note) {
            if !focused, draftBooking?.id == booking.id { start(booking) }
        }
        .onChange(of: model.pendingNoteFocus) { _, _ in claimFocus() }
    }

    private func start(_ b: Booking) {
        draft = b.note
        draftBooking = b
        savedText = nil
    }

    /// Takes the focus requested by a double-click / Return in the list for this booking.
    private func claimFocus() {
        // The layout editor shows a preview of the card and must leave the request for
        // the editable card. Give a newly revealed inspector one layout pass before scrolling.
        guard let scrollToNote, model.pendingNoteFocus == booking.id else { return }
        DispatchQueue.main.async {
            guard model.pendingNoteFocus == booking.id else { return }
            guard model.selectedBookingID == booking.id else {
                model.pendingNoteFocus = nil
                return
            }
            scrollToNote()
            model.pendingNoteFocus = nil
            focused = true
        }
    }

    private func save() {
        guard let b = draftBooking else { return }
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard text != (savedText ?? b.note) else { return }
        model.updateNote(draft, for: b)
        savedText = text
    }
}

private struct MerchantDomainErrorKey: EnvironmentKey {
    static var defaultValue: Binding<String?>? { nil }
}

extension EnvironmentValues {
    /// Where a `MerchantDomainRow` reports a failed write: Settings › Händler sets its pane
    /// error here, because the main window's alert lies behind the Settings window (#2127).
    var merchantDomainError: Binding<String?>? {
        get { self[MerchantDomainErrorKey.self] }
        set { self[MerchantDomainErrorKey.self] = newValue }
    }
}

/// The domain typed into a `MerchantDomainRow` and not saved yet; nil: the row is not being edited.
@MainActor @Observable
final class MerchantDomainDraft {
    var text: String?
}

/// One draft per merchant key, for a list that drops the state of a row out of view. Not observed itself:
/// typing re-runs only its own row.
@MainActor
final class MerchantDomainDrafts {
    private var drafts: [String: MerchantDomainDraft] = [:]

    subscript(key: String) -> MerchantDomainDraft {
        if let draft = drafts[key] { return draft }
        let draft = MerchantDomainDraft()
        drafts[key] = draft
        return draft
    }
}

/// Resolved logo domain with source and an edit button (manual override).
struct MerchantDomainRow: View {
    @Environment(AppModel.self) private var model
    @Environment(\.merchantDomainError) private var paneError
    let merchant: MerchantInfo
    /// Set where the row can go away while its text is being edited; else the row keeps its own.
    var draft: MerchantDomainDraft?
    @State private var ownDraft = MerchantDomainDraft()

    private var text: String? {
        get { (draft ?? ownDraft).text }
        nonmutating set { (draft ?? ownDraft).text = newValue }
    }

    private var sourceLabel: String {
        switch merchant.domainSource {
        case "dictionary": return String(localized: "Wörterbuch")
        case "company": return String(localized: "Firmenname")
        case "person": return String(localized: "Privatperson")
        case "override": return String(localized: "manuell")
        default: return String(localized: "keine Domain")
        }
    }

    var body: some View {
        if let shown = text {
            HStack(spacing: 4) {
                TextField("z. B. enbw.com", text: Binding(get: { shown }, set: { if text != nil { text = $0 } }))
                    .textFieldStyle(.roundedBorder)
                    .sensitive()
                    .appFont(.caption)
                    .frame(maxWidth: 180)
                    .autocorrectionDisabled()
                    .onSubmit(save)
                Button("Logo laden", action: save).controlSize(.small)
                if merchant.domainSource == "override" {
                    Button { apply(nil) } label: { Label("Automatische Erkennung wiederherstellen", systemImage: "arrow.uturn.backward") }
                        .labelStyle(.iconOnly)
                        .buttonStyle(.borderless).help("Automatische Erkennung wiederherstellen")
                }
                Button { text = nil } label: { Label("Abbrechen", systemImage: "xmark") }
                    .labelStyle(.iconOnly).buttonStyle(.borderless)
                    .help("Abbrechen").keyboardShortcut(.cancelAction)
            }
        } else {
            HStack(spacing: 4) {
                Image(systemName: "globe").appFont(.caption2)
                Text(merchant.domain.isEmpty ? (merchant.isPerson ? String(localized: "Privatperson – kein Logo") : String(localized: "Domain festlegen")) : merchant.domain)
                    .appFont(.caption)
                    // a guessed domain spells out the (redacted) counterparty; dictionary brands show their logo anyway
                    .sensitive(merchant.domain.isEmpty || merchant.domainSource == "dictionary" ? [] : .personal)
                if !merchant.domain.isEmpty {
                    Text("· \(sourceLabel)").appFont(.caption2)
                }
                Button {
                    text = merchant.domain
                } label: { Label("Domain bearbeiten", systemImage: "pencil").labelStyle(.iconOnly).appFont(.caption2) }
                    .buttonStyle(.borderless)
                    .help("Eigene Domain für das Logo eintragen")
            }
            .foregroundStyle(Theme.tertiary)
        }
    }

    private func save() {
        apply(text)
    }

    /// With a pane error (Settings › Händler) a failed write shows there and keeps the row open.
    private func apply(_ domain: String?) {
        guard let paneError else {
            model.setMerchantDomain(merchant, domain)
            text = nil
            return
        }
        do {
            try model.storeMerchantDomain(merchant, domain)
            paneError.wrappedValue = nil
            text = nil
        } catch {
            paneError.wrappedValue = describe(error)
        }
    }
}

/// Salary / pension marking of an inflow (GitHub #37). Drives the
/// "Seit letztem Gehalt" period of the income tiles.
struct SalaryCard: View {
    @Environment(AppModel.self) private var model
    let booking: Booking

    private enum Choice: Hashable { case auto, yes, no }

    private var choice: Choice {
        switch booking.salaryFlag {
        case .some(true): .yes
        case .some(false): .no
        case .none: .auto
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Gehalt / Rente")
                .appFont(.subheadline, weight: .semibold)
                .foregroundStyle(booking.isSalary ? Theme.inflow : Theme.text)
            Picker("Gehalt / Rente", selection: Binding(
                get: { choice },
                set: { new in
                    model.setSalaryFlag(booking, new == .auto ? nil : new == .yes)
                }
            )) {
                Text("Automatisch").tag(Choice.auto)
                Text("Ja").tag(Choice.yes)
                Text("Nein").tag(Choice.no)
            }
            .labelsHidden()
            .pickerStyle(.segmented)
            Text(hint)
                .appFont(.caption)
                .foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .inspectorGroup()
    }

    private var hint: LocalizedStringKey {
        switch choice {
        case .yes: "Als Gehalt markiert. Weitere Eingänge von diesem Konto zählen ebenfalls als Gehalt."
        case .no: "Wird nie als Gehalt gezählt."
        case .auto where booking.isSalary: "Als Gehalt erkannt (Purpose-Code, Geschäftsvorfallcode oder Verwendungszweck)."
        case .auto: "Nicht als Gehalt erkannt. Markieren Sie den Eingang, damit der Zeitraum „Seit letztem Gehalt“ ihn nutzt."
        }
    }
}

/// A split booking has no type of its own: its parts count by their categories (#1662).
struct FlowBadge: View {
    let flow: FlowKind
    var split = false

    private var color: Color {
        if split { return Theme.secondary }
        return switch flow {
        case .investment: Theme.invest
        case .income: Theme.inflow
        case .loan: Theme.loan
        case .transfer: Theme.secondary
        case .consumption: Theme.outflow
        }
    }

    var body: some View {
        Text(split ? String(localized: "Aufgeteilt") : flow.label)
            .appFont(.caption2, weight: .semibold)
            .foregroundStyle(color)
            .padding(.horizontal, 7).padding(.vertical, 2)
            .background(Capsule().fill(color.opacity(0.08)))
    }
}

struct MerchantHistoryCard: View {
    @Environment(AppModel.self) private var model
    let booking: Booking
    enum Presentation { case full, summary, details }
    var presentation: Presentation = .full

    private var figures: MerchantFigures? { model.merchantFigures(for: booking) }
    /// Below the figures of all accounts, if there are both.
    private var accountStats: MerchantStats? { figures?.all == nil ? nil : figures?.account }

    private var main: (stats: MerchantStats, currency: String)? {
        figures.flatMap { f in f.all.map { ($0, "EUR") } ?? f.account.map { ($0, f.accountCurrency) } }
    }
    private var mainLabel: LocalizedStringKey? {
        guard let figures, figures.account != nil else { return nil }
        return figures.all == nil ? "Dieses Konto" : "Alle Konten"
    }

    private var hasSecurityDetails: Bool {
        !booking.merchant.isin.isEmpty || !booking.merchant.assetClass.isEmpty || !booking.merchant.wkn.isEmpty
    }

    var body: some View {
        if presentation != .details || accountStats != nil || hasSecurityDetails {
            VStack(alignment: .leading, spacing: 4) {
                if presentation == .summary {
                    HStack {
                        historyLink
                        Spacer(minLength: 0)
                        if let mainLabel {
                            Text(mainLabel).appFont(.caption).foregroundStyle(Theme.secondary)
                        }
                    }
                    // Reserve the same space before and after the merchant statistics arrive (#492).
                    statsRows(label: nil, main?.stats, currency: main?.currency ?? "EUR", reservesPeriod: true)
                } else {
                    if presentation == .full {
                        historyLink
                        if let main { statsRows(label: mainLabel, main.stats, currency: main.currency) }
                    }
                    if let accountStats {
                        statsRows(label: "Dieses Konto", accountName: booking.accountName, accountStats, currency: figures?.accountCurrency ?? "EUR")
                    }
                    if hasSecurityDetails {
                        if presentation == .full || accountStats != nil { InspectorRowDivider() }
                        securityDetails
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .inspectorGroup()
        }
    }

    private var historyLink: some View {
        // The heading opens the list of this merchant's bookings (#495).
        Button { model.focusMerchant(of: booking) } label: {
            HStack(spacing: 4) {
                Text("Händler-Historie").paneCaption()
                Image(systemName: "chevron.right")
                    .appFont(.caption, weight: .semibold)
                    .foregroundStyle(Theme.secondary)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(booking.merchant.key.isEmpty)
        .help("Alle Buchungen dieses Händlers im gewählten Zeitraum anzeigen")
        .accessibilityHint("Alle Buchungen dieses Händlers im gewählten Zeitraum anzeigen")
    }

    private var securityDetails: some View {
        VStack(spacing: 0) {
            if !booking.merchant.assetClass.isEmpty {
                InspectorValueRow("Anlage") { Text(booking.merchant.assetClass).sensitive(.labels) }
            }
            if !booking.merchant.isin.isEmpty { securityRow("ISIN", booking.merchant.isin, divided: !booking.merchant.assetClass.isEmpty) }
            if !booking.merchant.wkn.isEmpty {
                securityRow("WKN", booking.merchant.wkn, divided: !booking.merchant.assetClass.isEmpty || !booking.merchant.isin.isEmpty)
            }
        }
    }

    private func securityRow(_ title: LocalizedStringKey, _ value: String, divided: Bool) -> some View {
        VStack(spacing: 0) {
            if divided { InspectorRowDivider() }
            InspectorValueRow(title) {
                Text(value).appFont(.callout, design: .monospaced).textSelection(.enabled).sensitive([.personal, .labels])
            }
        }
    }

    /// Count, sum, average and period as label/value rows; without statistics the values read "–".
    private func statsRows(
        label: LocalizedStringKey?, accountName: String? = nil, _ stats: MerchantStats?, currency: String, reservesPeriod: Bool = false
    ) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if let label {
                HStack(spacing: 4) {
                    Text(label)
                    if let accountName { Text("·"); Text(accountName).sensitive(.personal) }
                }
                .appFont(.caption, weight: .medium).foregroundStyle(Theme.secondary).lineLimit(1)
                .padding(.vertical, 4)
            }
            InspectorValueRow("Buchungen") { statValue(stats.map { "\($0.count)×" } ?? "–") }
            InspectorRowDivider()
            InspectorValueRow("Summe") { statValue(stats.map { Money.format($0.totalCents, currency: currency) } ?? "–", sensitive: true) }
            InspectorRowDivider()
            InspectorValueRow("Ø Betrag") { statValue(stats.map { Money.format($0.averageCents, currency: currency) } ?? "–", sensitive: true) }
            let hasPeriod = stats.map { !$0.firstDate.isEmpty } ?? false
            if hasPeriod || reservesPeriod {
                InspectorRowDivider()
                InspectorValueRow("Zeitraum", stacked: true) {
                    let period = if let stats, hasPeriod {
                        Text("Seit \(DateText.medium(stats.firstDate)) · zuletzt \(DateText.medium(stats.lastDate))")
                    } else {
                        Text(verbatim: "–")
                    }
                    Group {
                        if reservesPeriod { period.lineLimit(2, reservesSpace: true) } else { period }
                    }
                }
                .opacity(hasPeriod ? 1 : 0)
                .accessibilityHidden(!hasPeriod)
            }
        }
    }

    private func statValue(_ value: String, sensitive: Bool = false) -> some View {
        Text(value).appFont(.callout, weight: .semibold, monospacedDigit: true)
            .sensitive(sensitive ? .amounts : [])
    }
}

/// 1-click category grid: top-level categories, then one grid of
/// sub-categories per opened level (any depth, #101); plus
/// "Regel für diesen Händler erstellen …".
struct CategoryGridCard: View {
    @Environment(AppModel.self) private var model
    /// Column minimums grow with the text, or larger text gets more, narrower tiles (UI-Audit INS-2).
    @Environment(\.textScale) private var textScale
    let booking: Booking
    /// Opened categories from the top level down; nil = the booking's branch.
    @State private var openPath: [Int64]?
    /// Live filter over the whole tree; non-empty shows the matches flat.
    @State private var query = ""
    /// The full grid hides behind "Alle Kategorien".
    @State private var showAll = false
    /// A hidden receipt card would take „Geprüft“ and the actions with it: they come here then.
    @AppStorage(InspectorLayout.defaultsKey) private var layoutValue = ""

    /// The booking's category's ancestors, plus the category itself when it
    /// has sub-categories.
    private var currentPath: [Int64] {
        guard let cid = booking.categoryId else { return [] }
        var path = ancestry(of: cid)
        if path.last == cid, model.categoryTree.node(cid)?.children == nil { path.removeLast() }
        return path
    }

    /// The category and its ancestors, from the top level down.
    private func ancestry(of cid: Int64) -> [Int64] {
        var path: [Int64] = []
        var next: Int64? = cid
        while let id = next, path.count < 32, let c = model.categories.first(where: { $0.id == id }) {
            path.insert(id, at: 0)
            next = c.parentId
        }
        return path
    }

    /// Every category of the tree whose name contains the query, parents before children.
    static func matches(_ nodes: [CategoryNode], query: String) -> [CategoryNode] {
        nodes.flatMap { node in
            (node.category.name.localizedStandardContains(query) ? [node] : []) + matches(node.children ?? [], query: query)
        }
    }

    /// Two equal columns, as in the Golden Gate workbench.
    private static let columns = [GridItem(.flexible(), spacing: 6), GridItem(.flexible(), spacing: 6)]

    /// A match: a leaf is assigned, a parent opens its branch; either ends the search.
    private func pickMatch(_ node: CategoryNode) {
        if node.children == nil {
            model.setCategory(node.id, for: booking)
            openPath = nil   // show the assigned category's branch, not one opened before
            query = ""
        } else {
            openBranch(of: node)
        }
    }

    /// A category with sub-categories opens the next level, a leaf is assigned.
    private func pick(_ node: CategoryNode, level: Int, in path: [Int64]) {
        if node.children == nil {
            model.setCategory(node.id, for: booking)
        } else {
            openPath = Array(path.prefix(level)) + [node.id]
        }
    }

    /// Opens the full grid at a parent category's branch (a parent is not assigned directly).
    private func openBranch(of node: CategoryNode) {
        openPath = ancestry(of: node.id)
        showAll = true
        query = ""
    }

    private var current: GiroCrabCore.Category? {
        booking.categoryId.flatMap { id in model.categories.first { $0.id == id } }
    }

    var body: some View {
        let path = openPath ?? currentPath
        VStack(alignment: .leading, spacing: 8) {
            InspectorValueRow("Kategorie") { currentValue }
            Text("Taste C").appFont(.caption2).foregroundStyle(Theme.tertiary)
            #if !os(macOS)
            suggestionBox
            #endif
            PillSearchField(placeholder: "Kategorie suchen …", text: $query)
                .sensitive(.labels)
            if !query.isEmpty { resultList }
            Button {
                withAnimation(.easeInOut(duration: 0.15)) { showAll.toggle() }
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "chevron.right").rotationEffect(.degrees(showAll ? 90 : 0)).accessibilityHidden(true)
                    Text("Alle Kategorien")
                    Spacer(minLength: 0)
                }
                .appFont(.caption, weight: .semibold).foregroundStyle(Theme.secondary)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(.isButton)
            .accessibilityValue(showAll ? Text("Aufgeklappt") : Text("Zugeklappt"))
            if showAll { grid(path: path) }
            #if os(macOS)
            // A late suggestion must not move the search results or the grid under the pointer.
            suggestionBox
            #endif
            if !booking.parts.isEmpty {
                SplitPartList(booking: booking)
            }
            if InspectorLayout(storageValue: layoutValue).hiddenSections.contains(.receipt) {
                // inside this group already: no second frame
                ReceiptControls(booking: booking, grouped: false)
            }
        }
        .inspectorGroup()
        .onChange(of: booking.id) { _, _ in openPath = nil; query = ""; showAll = false }
    }

    /// The assigned category with its symbol, the split, or the empty state.
    @ViewBuilder private var currentValue: some View {
        if let c = current {
            HStack(spacing: 5) {
                Image(systemName: c.sfSymbol)
                    .foregroundStyle(Color.readable(hex: c.colorHex.isEmpty ? "#64748B" : c.colorHex))
                    .accessibilityHidden(true)
                Text(c.path).sensitive(.labels)
            }
        } else if booking.splitCount > 0 {
            // the parts have the categories, listed below (#1662)
            Text("Aufgeteilt in \(Int(booking.splitCount)) Teile").foregroundStyle(Theme.secondary)
        } else {
            Text("Ohne Kategorie").foregroundStyle(Theme.secondary)
        }
    }

    /// Matches of the search as rows: symbol, name, the branch above it, a check on the current one.
    @ViewBuilder private var resultList: some View {
        let found = Self.matches(model.categoryTree, query: query)
        if found.isEmpty {
            Text("Keine Treffer").appFont(.caption).foregroundStyle(Theme.secondary)
        } else {
            VStack(spacing: 0) {
                ForEach(Array(found.prefix(Self.resultLimit).enumerated()), id: \.element.id) { index, node in
                    if index > 0 { InspectorRowDivider() }
                    resultRow(node)
                }
            }
            if found.count > Self.resultLimit {
                Text("\(found.count - Self.resultLimit) weitere – Suche eingrenzen")
                    .appFont(.caption2).foregroundStyle(Theme.secondary)
            }
        }
    }

    private static let resultLimit = 8

    private func resultRow(_ node: CategoryNode) -> some View {
        let c = node.category
        let parent = c.path == c.name ? "" : c.path
        return Button { pickMatch(node) } label: {
            HStack(spacing: 8) {
                Image(systemName: c.sfSymbol)
                    .foregroundStyle(Color.readable(hex: c.colorHex.isEmpty ? "#64748B" : c.colorHex))
                    .frame(minWidth: 18)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 1) {
                    Text(c.name).appFont(.callout).foregroundStyle(Theme.text).sensitive(.labels)
                    if !parent.isEmpty {
                        Text(parent).appFont(.caption2).foregroundStyle(Theme.secondary).sensitive(.labels)
                    }
                }
                Spacer(minLength: 0)
                if node.id == booking.categoryId {
                    Image(systemName: "checkmark").foregroundStyle(Theme.accent).accessibilityHidden(true)
                } else if node.children != nil {
                    Image(systemName: "chevron.right").appFont(.caption2).foregroundStyle(Theme.tertiary).accessibilityHidden(true)
                }
            }
            .padding(.vertical, 5)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(node.id == booking.categoryId ? .isSelected : [])
    }

    /// Top level, then one grid per opened level (#101).
    @ViewBuilder private func grid(path: [Int64]) -> some View {
        LazyVGrid(columns: Self.columns, spacing: 6) {
            ForEach(model.categoryTree) { node in
                CategoryChip(category: node.category, selected: node.id == path.first, usesSystemSurface: true) {
                    pick(node, level: 0, in: path)
                }
            }
        }
        ForEach(Array(path.enumerated()), id: \.element) { level, id in
            if let kids = model.categoryTree.node(id)?.children {
                let selected = level + 1 < path.count ? path[level + 1] : booking.categoryId
                Divider()
                LazyVGrid(columns: Self.columns, spacing: 6) {
                    ForEach(kids) { kid in
                        CategoryChip(category: kid.category, selected: kid.id == selected, usesSystemSurface: true) {
                            pick(kid, level: level + 1, in: path)
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder private var suggestionBox: some View {
        if let suggestion = model.categorySuggestion, suggestion.bookingId == booking.id, booking.categoryId == nil,
           let category = model.categories.first(where: { $0.id == suggestion.categoryId }) {
            CategorySuggestionBox(booking: booking, suggestion: suggestion, category: category)
        }
    }
}

/// "Vorschlag (aus Historie)" (#664): the category earlier bookings of this
/// payee got, to accept with one click or to turn into a rule. Dashed, so it
/// never reads as an assigned category.
struct CategorySuggestionBox: View {
    @Environment(AppModel.self) private var model
    let booking: Booking
    let suggestion: CategorySuggestion
    let category: GiroCrabCore.Category

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Label("Vorschlag (aus Historie)", systemImage: "clock.arrow.circlepath")
                .appFont(.caption, weight: .semibold).foregroundStyle(Theme.secondary)
            HStack(spacing: 6) {
                Image(systemName: category.sfSymbol).appFont(.subheadline)
                Text(category.path).appFont(.callout, weight: .semibold).lineLimit(2).sensitive(.labels)
            }
            .foregroundStyle(Theme.text)
            reason.appFont(.caption2).foregroundStyle(Theme.secondary)
            // side by side while both labels fit, else stacked (narrow inspector, larger text)
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 6) { buttons }
                VStack(spacing: 6) { buttons }
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(Theme.systemSurface))
        .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous)
            .strokeBorder(Theme.accent, style: StrokeStyle(lineWidth: 1, dash: [4, 3])))
    }

    @ViewBuilder private var buttons: some View {
        Button { model.setCategory(category.id, for: booking) } label: {
            Label("Übernehmen", systemImage: "checkmark").fixedSize().frame(maxWidth: .infinity)
        }
        .buttonStyle(.borderedProminent).tint(Theme.accent)
        Button {
            model.openRuleEditor(draft: Self.ruleDraft(model.newRuleDraft(from: booking), booking: booking, suggestion: suggestion))
        } label: {
            Label("Als Regel …", systemImage: "wand.and.stars").fixedSize().frame(maxWidth: .infinity)
        }
        .buttonStyle(.bordered)
    }

    /// "Als Regel …": the usual draft with the suggested category, matching the
    /// IBAN when that is what told this payee apart from a namesake.
    static func ruleDraft(_ base: Rule, booking: Booking, suggestion: CategorySuggestion) -> Rule {
        var rule = base
        rule.categoryId = suggestion.categoryId
        let iban = booking.counterpartyIban.filter { !$0.isWhitespace }
        if suggestion.basis == .iban, !iban.isEmpty {
            rule.field = .counterpartyIban
            rule.pattern = iban
        }
        return rule
    }

    /// At least two bookings back a suggestion, so the plural always fits. The
    /// core weighs the votes, so a split count says why it still decided.
    private var reason: Text {
        let (n, of) = (Int(suggestion.support), Int(suggestion.considered))
        switch (suggestion.basis, n == of) {
        case (.iban, true): return Text("Wie alle \(n) Buchungen an diese IBAN")
        case (.merchant, true): return Text("Wie alle \(n) Buchungen bei diesem Händler")
        case (.iban, false): return Text("Wie \(n) von \(of) Buchungen an diese IBAN; zeitnahe zählen mehr, Regel-Buchungen weniger")
        case (.merchant, false): return Text("Wie \(n) von \(of) Buchungen bei diesem Händler; zeitnahe zählen mehr, Regel-Buchungen weniger")
        case (.similar, true): return Text("Wie alle \(n) Buchungen mit ähnlichem Text")
        case (.similar, false): return Text("Wie \(n) von \(of) Buchungen mit ähnlichem Text; ähnlichere und zeitnahe zählen mehr")
        }
    }
}

struct CategoryChip: View {
    let category: GiroCrabCore.Category
    var selected: Bool
    var usesSystemSurface = false
    /// Label override (e.g. the path below the top-level category); default: the name.
    var title: String?
    let action: () -> Void

    var body: some View {
        // inspector (Golden Gate): no fill, a hairline; selected in the category's own colour
        let fill = usesSystemSurface ? Color.clear : Theme.card
        let border = usesSystemSurface ? Theme.systemSeparator : Theme.border
        let tint = category.colorHex.isEmpty ? Theme.accent : Color(hex: category.colorHex)
        let selectedFill = usesSystemSurface ? tint.opacity(0.14) : Theme.selection
        let selectedBorder = usesSystemSurface ? tint : Theme.accent
        Button(action: action) {
            HStack(spacing: 5) {
                Image(systemName: category.sfSymbol).appFont(.subheadline)
                    .foregroundStyle(usesSystemSurface ? AnyShapeStyle(Color.readable(hex: category.colorHex.isEmpty ? "#64748B" : category.colorHex)) : AnyShapeStyle(Theme.text))
                // two lines instead of shrinking: long names stay at the text size (#343)
                Text(title ?? category.name).appFont(.caption).lineLimit(2).sensitive(.labels)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 8).padding(.vertical, 4)
            .frame(maxHeight: .infinity)
            // Selected: accent fill and border, text in the normal colour – accent-
            // coloured text on an accent fill is unreadable with light accents (yellow).
            .foregroundStyle(Theme.text)
            #if os(macOS)
            // Keep the inspector grid's line breaks when a different category is selected.
            .fontWeight(selected && !usesSystemSurface ? .semibold : nil)
            #else
            .fontWeight(selected ? .semibold : nil)
            #endif
            .background(RoundedRectangle(cornerRadius: 8, style: .continuous).fill(selected ? selectedFill : fill))
            .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(selected ? selectedBorder : border, lineWidth: selected && !usesSystemSurface ? 1.5 : 1))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// SEPA & raw bank data, collapsed by default.
struct RawDataCard: View {
    @Environment(AppModel.self) private var model
    @Environment(\.reportRedaction) private var redaction
    let booking: Booking
    @State private var expanded = false

    private func sepa(_ key: String) -> String? {
        guard let r = booking.purpose.range(of: key + "+") else { return nil }
        let rest = booking.purpose[r.upperBound...]
        return rest.split(separator: " ").first.map(String.init)
    }

    private var clipboardText: String {
        var fields: [(String, String)] = [
            (String(localized: "Verwendungszweck (roh)"), booking.purpose.isEmpty ? "–" : booking.purpose)
        ]
        if !booking.bookingText.isEmpty { fields.append((String(localized: "Buchungstext"), booking.bookingText)) }
        if let ref = AmazonOrderRef.parse(purpose: booking.purpose, merchantDomain: booking.merchantDomain, bookingText: booking.bookingText) {
            if ref.orderURL != nil { fields.append((String(localized: "Bestellnummer"), ref.code)) }
            if ref.isSubscription { fields.append((String(localized: "Bestelltyp"), String(localized: "Abonnement (Spar-Abo) – wiederkehrende Abbuchung"))) }
        }
        if let value = sepa("EREF") { fields.append((String(localized: "EREF (Ende-zu-Ende-Referenz)"), value)) }
        if let value = sepa("MREF") { fields.append((String(localized: "MREF (Mandatsreferenz)"), value)) }
        if let value = sepa("CRED") { fields.append((String(localized: "Gläubiger-ID"), value)) }
        if !booking.purposeCode.isEmpty { fields.append((String(localized: "Purpose-Code"), booking.purposeCode)) }
        if !booking.gvc.isEmpty { fields.append((String(localized: "Geschäftsvorfallcode"), booking.gvc)) }
        if !booking.counterpartyIban.isEmpty { fields.append((String(localized: "IBAN Gegenkonto"), formatIBAN(booking.counterpartyIban))) }
        fields.append((String(localized: "Gegenpartei (roh)"), booking.counterparty))
        if !booking.valueDate.isEmpty { fields.append((String(localized: "Wertstellung"), DateText.medium(booking.valueDate))) }
        fields.append((String(localized: "Konto"), booking.accountName))
        return fields.map { "\($0.0): \($0.1)" }.joined(separator: "\n")
    }

    var body: some View {
        // A plain button header instead of `DisclosureGroup`: inside the macOS
        // `.inspector` the group's chevron-only hit target did not expand (#320).
        VStack(alignment: .leading, spacing: 0) {
            Button {
                expanded.toggle()
            } label: {
                HStack(spacing: 6) {
                    Text("SEPA & Bank-Rohdaten").paneCaption()
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right")
                        .appFont(.caption, weight: .semibold)
                        .foregroundStyle(Theme.secondary)
                        .rotationEffect(.degrees(expanded ? 90 : 0))
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(.isButton)
            if expanded {
                Button("Rohdaten kopieren", systemImage: "doc.on.doc") {
                    guard model.exportAllowed, redaction.allowsWholeBookingCopy else { return }
                    ClipboardPaymentCheck.copyRawBooking(clipboardText)
                }
                .disabled(!model.exportAllowed || !redaction.allowsWholeBookingCopy)
                .help("Vor dem Teilen persönliche Angaben wie Namen und IBAN unkenntlich machen.")
                .padding(.top, 8)
                Text("Vor dem Teilen persönliche Angaben wie Namen und IBAN unkenntlich machen.")
                    .appFont(.caption2).foregroundStyle(Theme.secondary)
                    .padding(.top, 4)
                VStack(alignment: .leading, spacing: 0) {
                    row("Verwendungszweck (roh)", booking.purpose.isEmpty ? "–" : booking.purpose)
                    if !booking.bookingText.isEmpty { row("Buchungstext", booking.bookingText) }
                    if let ref = AmazonOrderRef.parse(purpose: booking.purpose, merchantDomain: booking.merchantDomain, bookingText: booking.bookingText) {
                        if let url = ref.orderURL {
                            InspectorRowDivider()
                            InspectorValueRow("Bestellnummer") {
                                Link(ref.code, destination: url)
                                    .appFont(.caption, design: .monospaced)
                                    .foregroundStyle(Theme.accent)
                                    .help("Bestellung auf \(ref.domain) öffnen")
                                    .sensitive() // order numbers identify the purchase (#301)
                            }
                        }
                        if ref.isSubscription {
                            row("Bestelltyp", "Abonnement (Spar-Abo) – wiederkehrende Abbuchung", hides: [])
                        }
                    }
                    if let e = sepa("EREF") { row("EREF (Ende-zu-Ende-Referenz)", e) }
                    if let m = sepa("MREF") { row("MREF (Mandatsreferenz)", m) }
                    if let c = sepa("CRED") { row("Gläubiger-ID", c) }
                    if !booking.purposeCode.isEmpty { row("Purpose-Code", booking.purposeCode, hides: []) }
                    if !booking.gvc.isEmpty { row("Geschäftsvorfallcode", booking.gvc, hides: []) }
                    if !booking.counterpartyIban.isEmpty { row("IBAN Gegenkonto", formatIBAN(booking.counterpartyIban)) }
                    row("Gegenpartei (roh)", booking.counterparty)
                    if !booking.valueDate.isEmpty { row("Wertstellung", DateText.medium(booking.valueDate), hides: []) }
                    row("Konto", booking.accountName)
                }
                .padding(.top, 8)
            }
        }
        .inspectorGroup()
    }

    /// `hides`: what the bug report screenshot covers (#301); raw data is personal.
    /// The value sits below its label (`stacked`): raw texts are long and monospaced.
    private func row(_ title: LocalizedStringKey, _ value: String, hides: ReportRedaction = .personal) -> some View {
        VStack(spacing: 0) {
            InspectorRowDivider()
            InspectorValueRow(title, stacked: true) {
                Text(value).appFont(.caption, design: .monospaced).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .sensitive(hides)
            }
        }
    }
}

/// Inspector for several selected bookings: count, sums and the bulk actions.
struct MultiSelectionCard: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        let many = model.selectedBookings
        let totals = SelectionTotal.grouped(many, shares: model.selectionShares)
        VStack(alignment: .leading, spacing: 8) {
            Label("\(many.count) Buchungen ausgewählt", systemImage: "checkmark.circle")
                .appFont(.headline)
            VStack(alignment: .leading, spacing: 4) {
                if totals.count > 1 {
                    ForEach(totals, id: \.currency) { total in
                        LabeledContent("Summe \(total.currency)") {
                            Text(Money.format(total.cents, currency: total.currency)).sensitive(.amounts)
                        }
                    }
                } else if let total = totals.first {
                    LabeledContent("Summe") { Text(Money.format(total.cents, currency: total.currency)).sensitive(.amounts) }
                    if let flow = total.flow {
                        if flow.income != 0 {
                            LabeledContent("Einnahmen") {
                                Text(Money.format(flow.income, currency: total.currency)).sensitive(.amounts)
                            }
                        }
                        if flow.expense != 0 {
                            LabeledContent("Ausgaben") {
                                Text(Money.format(flow.expense, currency: total.currency)).sensitive(.amounts)
                            }
                        }
                    }
                }
            }
            .appFont(.callout, monospacedDigit: true)
            MultiSelectionTags(bookings: many)
            Button {
                model.showCategorizer = true
            } label: {
                Label("Kategorisieren …", systemImage: "tag").frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)
            // #725: like the single booking's "Geprüft" switch, for the whole selection
            let allChecked = !many.isEmpty && many.allSatisfy(\.checked)
            Button {
                if let first = many.first { model.setChecked(!allChecked, for: first) }
            } label: {
                Label(allChecked ? "Als neu markieren" : "Als geprüft markieren", systemImage: "checkmark.circle")
                    .frame(maxWidth: .infinity)
            }
            .controlSize(.large)
            Button("Auswahl aufheben") {
                if let id = model.selectedBookingID { model.selectBooking(id) }
            }
            #if os(macOS)
            Text("⌘-Klick fügt eine Buchung hinzu oder entfernt sie, ⇧-Klick wählt einen Bereich, ⌘A alle.")
                .appFont(.caption).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            #endif
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .inspectorGroup()
    }
}

/// „Geprüft“ and the booking's main actions: the receipt's last lines, kept outside its
/// height-limited scroll area in the standard Mac inspector so they never scroll away.
struct ReceiptControls: View {
    @Environment(AppModel.self) private var model
    let booking: Booking
    /// false inside a group that already frames it (the category group's fallback).
    var grouped = true

    @ViewBuilder private var pendingBadge: some View {
        if booking.isPending {
            Text("Vorgemerkt")
                .appFont(.caption2, weight: .medium)
                .foregroundStyle(Theme.warning)
                .padding(.horizontal, 6).padding(.vertical, 2)
                .background(RoundedRectangle(cornerRadius: 4, style: .continuous).fill(Theme.warning.opacity(0.16)))
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            // a native switch with its shortcut, the pending state beside the label
            HStack(spacing: 8) {
                Toggle(isOn: Binding(get: { booking.checked }, set: { model.setChecked($0, for: booking) })) {
                    HStack(spacing: 6) {
                        Text("Geprüft").appFont(.callout, weight: .medium)
                        #if os(macOS)
                        // keyboard shortcut hint: only meaningful on the Mac
                        Text(verbatim: "⇧⌘U").appFont(.caption2).foregroundStyle(Theme.tertiary)
                            .accessibilityHidden(true)
                        pendingBadge
                        #else
                        // the switch sits at the trailing edge here: the badge goes beside the label, not over the switch
                        pendingBadge
                        #endif
                    }
                }
                .toggleStyle(.switch)
                #if os(macOS)
                .controlSize(.small)
                #endif
            }
            ReceiptActionButtons(booking: booking)
        }
        .inspectorGroup(if: grouped)
    }
}

/// „Aufteilen“ and „Regel erstellen“ of a booking: two equal buttons with their symbols.
struct ReceiptActionButtons: View {
    @Environment(AppModel.self) private var model
    let booking: Booking

    var body: some View {
        HStack(spacing: 8) {
            Button { model.openSplit(booking) } label: {
                let title: LocalizedStringKey = booking.splitCount > 0 ? "Aufteilung bearbeiten …" : "Aufteilen …"
                Label(title, systemImage: "arrow.triangle.branch").frame(maxWidth: .infinity)
            }
            // pending bookings and loan payments linked by hand can't be split (#1662)
            .disabled(model.splitBlockReason(for: booking) != nil)
            .help(model.splitBlockReason(for: booking) ?? "")
            Button { model.openRuleEditor(from: booking) } label: {
                Label("Regel erstellen", systemImage: "wand.and.stars").frame(maxWidth: .infinity)
            }
            .help("Regel für diesen Händler erstellen …")
        }
        .buttonStyle(.bordered)
        .buttonBorderShape(.roundedRectangle(radius: 8))
        .appFont(.callout)
    }
}
