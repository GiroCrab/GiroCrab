import SwiftUI
import GiroCrabCore
#if os(macOS)
import AppKit
#endif

/// "Neue Überweisung": SEPA credit transfer via FinTS (HKCCS). After the
/// confirmation card the model starts the session; the bank's TAN request is
/// shown by the existing `TwoFactorSheet`.
struct TransferSheetView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.textScale) private var textScale
    @Environment(\.dynamicTypeSize) private var typeSize
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    private var isCompact: Bool { sizeClass == .compact }
    #else
    private var isCompact: Bool { false }
    #endif
    @State private var step: Step = .form
    @State private var exportingGiroCode: PNGFileDocument?
    /// The recipient list under the name field (shared with the standing order form, #1475).
    @State private var suggestions = RecipientSuggestions()
    @FocusState private var amountFocused: Bool
    /// Return then adds a line instead of pressing the default button.
    @FocusState private var purposeFocused: Bool
    /// The recipient and purpose as typed, with their line breaks; the draft stays one line.
    @State private var typedName = ""
    @State private var typedPurpose = ""
    /// "Empfänger verwalten" (#978).
    @State private var managingRecipients = false
    @State private var dropTargeted = false
    @State private var importNote: String?
    /// Measured form and sheet heights: the sheet takes what the form needs (#879).
    @State private var formFit = FormFit()
    /// Opt-in clipboard check (#663): what the banner offers.
    @State private var clipboardOffer: ClipboardPaymentCheck.Offer?
    @AppStorage(ClipboardPaymentCheck.enabledKey) private var clipboardCheck = ClipboardPaymentCheck.enabledDefault
    /// Highest fitted height of the current step: the sheet grows, never shrinks,
    /// so Überweisung ⇄ Umbuchung does not resize it and scroll it on the way back (#881).
    @State private var heightFloor: CGFloat = 0

    private let maxPurpose = 140

    /// The form, then either the review before sending or the GiroCode.
    enum Step { case form, review, giroCode }

    /// Own accounts that can receive a transfer: any kind, but with an IBAN, not archived, not the sender.
    private var ownTargets: [Account] { model.ownTransferTargets(from: account) }

    /// The chosen own target lives in the draft, so reopening the sheet (e.g. after a declined
    /// instant transfer) keeps the same account (#1893).
    private var ownTargetID: Int64? {
        get { model.transferDraft.ownTargetID }
        nonmutating set { model.transferDraft.ownTargetID = newValue }
    }
    private var ownTargetSelection: Binding<Int64?> {
        Binding(get: { model.transferDraft.ownTargetID }, set: { model.transferDraft.ownTargetID = $0 })
    }

    /// Fills name and IBAN from the chosen own account (owner, else account name).
    private func applyOwnTarget(_ id: Int64?) {
        guard let t = ownTargets.first(where: { $0.id == id }) else { return }
        model.transferDraft.name = AppModel.ownRecipientName(t)
        model.transferDraft.iban = t.iban
        model.transferDraft.bic = ""
        suggestions.items = []
    }

    /// "Umbuchung": the recipient is one of the user's own accounts. Kept in the
    /// draft so the batch sheet's switch can open the form in this mode.
    private var ownTransfer: Bool { model.transferDraft.ownTransfer }

    private func setOwnTransfer(_ on: Bool) {
        model.transferDraft.ownTransfer = on
        applyOwnTransfer(on)
    }

    private func applyOwnTransfer(_ on: Bool) {
        if on {
            if !ownTargets.contains(where: { $0.id == ownTargetID }) { ownTargetID = ownTargets.first?.id }
            applyOwnTarget(ownTargetID)
        } else {
            model.transferDraft.name = ""
            model.transferDraft.iban = ""
            model.transferDraft.bic = ""
        }
    }

    /// Savings account as sender: the bank allows only an internal transfer (#582).
    private var internalOnly: Bool { account?.kind == .savings }

    private var account: Account? {
        model.transferFormAccounts.first { $0.id == model.transferDraft.accountID }
    }
    /// The account can send from GiroCrab (FinTS / bunq); otherwise the form
    /// ends with a GiroCode for the bank's app.
    private var canSend: Bool {
        model.canSendTransfer(from: account?.id)
    }
    private var giroCodePayload: String? {
        guard let cents else { return nil }
        let d = model.transferDraft
        return GiroCode.payload(name: d.name, iban: d.iban, bic: bicText, amountCents: cents, purpose: d.purpose)
    }
    private var ibanValid: Bool { validateIban(iban: model.transferDraft.iban) }
    /// The recipient's bank from the Bundesbank BLZ list (#1563); German IBANs only.
    private var recipientBank: String? { bankNameForIban(iban: model.transferDraft.iban) }
    private var bicText: String { model.transferDraft.bic.trimmingCharacters(in: .whitespaces) }
    private var bicValid: Bool { bicText.isEmpty || Self.looksLikeBIC(bicText) }
    private var cents: Int64? {
        guard let c = Money.parseCents(model.transferDraft.amountText), c > 0 else { return nil }
        return c
    }
    private var isBunq: Bool { account?.connector == .bunq }
    private var sendsInstant: Bool {
        model.transferDraft.instant && account?.connector?.offersInstantChoice == true
    }
    private var isMagicDemoAccount: Bool {
        guard let id = account?.connectionId,
              let c = model.connections.first(where: { $0.id == id }) else { return false }
        return AppModel.isMagicDemoLogin(c.loginName)
    }
    private var pinStored: Bool {
        guard let id = account?.connectionId else { return false }
        return model.isDemo || (model.connectionStatus(id)?.hasPin ?? false)
    }
    private var canReview: Bool {
        account != nil
            && !model.transferDraft.name.trimmingCharacters(in: .whitespaces).isEmpty
            && ibanValid && bicValid && cents != nil
            && model.transferDraft.purpose.count <= maxPurpose
            && model.mayTransfer(from: account, toIBAN: model.transferDraft.iban)
    }

    /// The height the form needs (#879), at most what the screen offers;
    /// `nil` (fixed 700 pt) until measured or before macOS 15.
    /// The fitted sheet shows the whole form: no scroll bars, also not for the
    /// moment the form has grown and the sheet not yet (#881).
    private var formFitsSheet: Bool {
        #if os(macOS)
        let screen = NSScreen.main?.visibleFrame.height ?? 900
        guard let h = formFit.height(min: 0, max: .infinity) else { return false }
        return h <= screen - 120
        #else
        return false
        #endif
    }

    private var fittedHeight: CGFloat? {
        #if os(macOS)
        let screen = NSScreen.main?.visibleFrame.height ?? 900
        return formFit.height(min: 420, max: screen - 120).map { max($0, heightFloor) }
        #else
        return nil
        #endif
    }

    var body: some View {
        @Bindable var model = model
        VStack(spacing: 0) {
            Group {
                header
                // Tagesgeld: only Umbuchung, said in the form; no switch.
                if step == .form && !internalOnly && (model.canBatchTransfer || !ownTargets.isEmpty || ownTransfer) {
                    TransferKindPicker(batch: false, offersOwn: !ownTargets.isEmpty || ownTransfer).padding(.bottom, 10)
                }
                if step == .form, let offer = clipboardOffer {
                    ClipboardPaymentBanner(offer: offer, apply: { acceptClipboard($0) }, ignore: { clipboardOffer = nil })
                        .padding(.horizontal, 20).padding(.bottom, 10)
                }
                if step == .form && model.transferDraft.fromLink {
                    linkWarning.padding(.horizontal, 20).padding(.bottom, 10)
                }
                Divider()
                switch step {
                case .form:
                    form(draft: $model.transferDraft)
                    #if os(macOS)
                    demoHint($model.transferDraft)
                        .padding(.horizontal, 20).padding(.bottom, 12)
                    #endif
                case .review: sendConfirmation
                case .giroCode: giroCodeView
                }
                if model.transferError != nil || model.transferInstantDeclined != nil {
                    VStack(alignment: .leading, spacing: 8) {
                        if let e = model.transferError {
                            Label(e, systemImage: "exclamationmark.triangle.fill")
                                .foregroundStyle(Theme.negative).appFont(.callout)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        if let reason = model.transferInstantDeclined {
                            instantDeclined(reason)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 20).padding(.bottom, 12)
                }
            }
            // "Als normale Überweisung senden" waits with the form open: nothing on it changes until the
            // order is built. The buttons below stay live: Cancel and "Weiter" end the click.
            .disabled(step == .form && model.transferBusy)
            OrderRefusalLine()
            if model.orderStartWaiting { OrderStartWaitingLine() }
            Divider()
            buttons.padding(14)
        }
        .macFrame(width: 560, height: fittedHeight == nil ? 700 : nil)
        .frame(height: fittedHeight)
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { formFit.total = $0 }
        // The GiroCode view does not scroll on macOS: back to the fixed height.
        .onChange(of: step) { formFit = FormFit(total: formFit.total); heightFloor = 0 }
        .onChange(of: fittedHeight) { _, h in if let h, h > heightFloor { heightFloor = h } }
        .task { // screenshots
            switch model.options.demoSheetName {
            case "transfer-confirm": step = .review
            case "transfer-girocode": step = .giroCode
            case "transfer-recipients": managingRecipients = true
            case "transfer-suggestions": suggestions.keepHighlight = 0; suggestions.items = suggestions.recipients("n", model: model)
            default: break
            }
        }
        .task { // the demo offers fictional data and leaves the real clipboard untouched
            if model.options.demoSheetName == "transfer-clipboard" {
                clipboardOffer = ClipboardPaymentCheck.offer(for: .demo)
                return
            }
            let offer = await ClipboardPaymentCheck.filtered(checkClipboard())
            // the pattern detection is async: offer only on a still open, still empty form
            guard step == .form, ClipboardPaymentCheck.isEmpty(model.transferDraft, ownTransfer: ownTransfer) else { return }
            clipboardOffer = offer
        }
        .overlay {
            if dropTargeted {
                RoundedRectangle(cornerRadius: 12).strokeBorder(Theme.accent, style: StrokeStyle(lineWidth: 2, dash: [6]))
                    .background(Theme.accent.opacity(0.06)).allowsHitTesting(false)
            }
        }
        // what was hidden or shown again there applies to an open list at once
        .capturableSheet(isPresented: $managingRecipients, onDismiss: { suggestions.refresh(model: model) }) { KnownRecipientsSheet() }
        .onDrop(of: [.fileURL], isTargeted: $dropTargeted) { providers in
            guard step == .form, let p = providers.first else { return false }
            _ = p.loadObject(ofClass: URL.self) { url, _ in
                guard let url else { return }
                Task { @MainActor in await importInvoice(url) }
            }
            return true
        }
        // ⌘V outside a text field (inside one, normal paste keeps working).
#if os(macOS)
        .onPasteCommand(of: [.plainText]) { _ in pasteFromClipboard() }
#endif
        .onAppear {
            if internalOnly && !ownTransfer { setOwnTransfer(true) }
            // Opened as Umbuchung from the batch sheet's switch.
            else if ownTransfer { setOwnTransfer(!ownTargets.isEmpty) }
        }
        // Switched on from outside (the kind switch); switching off is done by
        // whoever switches off, so a template or paste keeps its fields.
        .onChange(of: model.transferDraft.ownTransfer) { _, on in if on { applyOwnTransfer(true) } }
        .onChange(of: model.transferDraft.accountID) { _, _ in
            if internalOnly && !ownTransfer { setOwnTransfer(true); return }
            if !internalOnly && ownTransfer && ownTargets.isEmpty { setOwnTransfer(false); return }
            guard ownTransfer else { return }
            if !ownTargets.contains(where: { $0.id == ownTargetID }) { ownTargetID = ownTargets.first?.id }
            applyOwnTarget(ownTargetID)
        }
    }

    private var title: LocalizedStringKey {
        switch step {
        case .form: "Neue Überweisung"
        case .review: "Überweisung prüfen"
        case .giroCode: "GiroCode scannen"
        }
    }

    private var header: some View {
        EntryHeader(title: title) { headerActions }
    }

    @ViewBuilder private var headerActions: some View {
        if step == .form {
            TransferTemplatesMenu()
            Button { managingRecipients = true } label: { Label("Empfänger", systemImage: "person.2") }
                .help("Empfänger verwalten: veraltete IBANs nicht mehr vorschlagen")
                #if os(iOS)
                .labelStyle(.iconOnly)
                #endif
            #if os(macOS)
            Button { pasteFromClipboard() } label: { Label("Einfügen", systemImage: "doc.on.clipboard") }
                .keyboardShortcut("v", modifiers: [.command, .shift])
                .help("Erkennt IBAN, Betrag, Empfänger und Zweck (⇧⌘V; ⌘V außerhalb von Textfeldern). Rechnung (PDF, ZUGFeRD, GiroCode) hierher ziehen.")
            #else
            PaymentPasteButton { report(PaymentParser.parseText($0)) }
                .labelStyle(.iconOnly)
            #endif
        }
    }

    /// The form was filled from a `girocrab://transfer` link (`PaymentLink`): another app or a
    /// web page chose recipient and IBAN, so the user checks them before anything is sent.
    private var linkWarning: some View {
        Label {
            VStack(alignment: .leading, spacing: 2) {
                Text("Aus einem Link übernommen").appFont(.callout, weight: .semibold)
                Text("Empfänger, IBAN und Betrag stammen aus einer anderen App oder Webseite. Bitte mit der Rechnung vergleichen, bevor Sie die Überweisung freigeben.")
                    .appFont(.caption)
                    .foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        } icon: {
            Image(systemName: "exclamationmark.shield").foregroundStyle(Theme.warning)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(10)
        .background(Theme.warning.opacity(0.12), in: RoundedRectangle(cornerRadius: 10))
    }

    // MARK: form

    private func form(draft: Binding<TransferDraft>) -> some View {
        Form {
            Section {
                LabeledContent("Von") {
                    SourceAccountPicker(selection: draft.accountID, accounts: model.transferFormAccounts)
                }
            } footer: {
                if account != nil && !canSend { noDirectTransferNote }
            }

            if internalOnly {
                Section {
                    Label("Vom Tagesgeldkonto sind nur Umbuchungen auf eigene Girokonten möglich.", systemImage: "arrow.left.arrow.right")
                        .appFont(.callout)
                }
            }

            Section {
                if ownTransfer {
                    OwnTargetFields(targets: ownTargets, selection: ownTargetSelection, name: draft.wrappedValue.name,
                                    select: applyOwnTarget)
                } else {
                    LabeledContent("Empfänger") {
                        RecipientNameField(name: draft.name, typed: $typedName, suggestions: suggestions, pick: pick)
                    }
                    LabeledContent("IBAN") {
                        HStack(spacing: 8) {
                            IBANInput(iban: draft.iban)
                            validity(draft.wrappedValue.iban.isEmpty ? nil : ibanValid,
                                     valid: "Prüfsumme korrekt", invalid: "IBAN ungültig (Prüfsumme/Länge)")
                        }
                        .withBankLine(draft.wrappedValue.iban, alignment: transferFieldEdge)
                    }
                    LabeledContent("BIC") {
                        HStack(spacing: 8) {
                            TextField("BIC", text: draft.bic, prompt: Text("optional"))
                                .transferField()
                                .appFont(.body, design: .monospaced)
                                .autocorrectionDisabled()
                                // 8 or 11 characters: as wide as the amount (HIG: size fits the input)
                                .frame(maxWidth: 160 * textScale)
                                .sensitive()
                            validity(bicText.isEmpty ? nil : bicValid, valid: "BIC gültig", invalid: "BIC ungültig")
                            Spacer(minLength: 0)
                        }
                    }
                }
            } footer: {
                if let importNote { Text(importNote) }
            }

            Section {
                LabeledContent("Betrag") {
                    HStack(spacing: 6) {
                        TextField("Betrag", text: draft.amountText, prompt: Text(Money.plain(0)))
                            .transferField(alignment: .trailing)
                            .appFont(.body, monospacedDigit: true)
                            .focused($amountFocused)
                            .frame(maxWidth: 160 * textScale)
                            .sensitive(.amounts)
                        Text("€").foregroundStyle(Theme.secondary)
                        Spacer(minLength: 0)
                    }
                }
                LabeledContent("Verwendungszweck") {
                    LinesEditor(label: "Verwendungszweck", prompt: "optional", lines: 4,
                                text: draft.purpose, typed: $typedPurpose, maxLines: 4, maxLength: maxPurpose)
                        .focused($purposeFocused)
                        .sensitive()
                }
                if canSend && account?.connector?.offersInstantChoice == true {
                    // Mutually exclusive choices in one pop-up (HIG): one row
                    // instead of a radio group of three.
                    Picker("Ausführung", selection: executionMode(draft)) {
                        Text("Normale Überweisung").tag(ExecutionMode.regular)
                        Text("Terminüberweisung").tag(ExecutionMode.scheduled)
                        Text("Echtzeitüberweisung (SEPA Instant)").tag(ExecutionMode.instant)
                    }
                    .pickerStyle(.menu)
                    if draft.wrappedValue.executionMode == .scheduled {
                        DatePicker("Ausführungsdatum", selection: draft.executionDate,
                                   in: (Calendar.current.date(byAdding: .day, value: 1, to: Date()) ?? Date())...,
                                   displayedComponents: .date)
                    }
                }
            } footer: {
                paymentFooter(draft.wrappedValue)
            }

            if canSend && !pinStored {
                Section {
                    LabeledContent(isBunq ? "bunq-API-Schlüssel" : "Banking-PIN") {
                        SecureField(isBunq ? "bunq-API-Schlüssel" : "Banking-PIN", text: draft.pin,
                                    prompt: Text("wird nicht gespeichert"))
                            // not a login: without this, AutoFill takes the field above (the purpose) for the user name
                            .textContentType(.oneTimeCode)
                            .transferField()
                    }
                }
            }
            #if os(iOS)
            // scrolls with the form: below it, it took the room of the fields (#1527)
            if showsDemoHint {
                Section { demoHint(draft) }
                    .listRowInsets(EdgeInsets())
                    .listRowBackground(Color.clear)
            }
            #endif
        }
        .formStyle(.grouped)
        // The list floats over the form below the name field (a row would clip
        // it), so the sheet keeps its size while typing (#881).
        .recipientSuggestionList(suggestions, pick: pick)
        .scrollIndicators(formFitsSheet ? .never : .automatic)
        .reportsFormFit($formFit)
    }

    private var showsDemoHint: Bool { canSend && (model.isDemo || isMagicDemoAccount) }

    /// Demo PIN. macOS: under the form, outside it: inside a section it would be a box in a
    /// box (HIG), in a footer macOS makes it narrower than the sections; same 20 pt margins as
    /// the sections and the error lines below. iOS: a section without a background of its own.
    @ViewBuilder private func demoHint(_ draft: Binding<TransferDraft>) -> some View {
        if showsDemoHint {
            DemoHintBanner(style: .pinAndTan, buttonTitle: "PIN 12345 einfügen") { draft.pin.wrappedValue = "12345" }
        }
    }

    /// Check mark or cross after a field that has a value.
    private func validity(_ ok: Bool?, valid: LocalizedStringKey, invalid: LocalizedStringKey) -> some View {
        FieldValidity(ok: ok, valid: valid, invalid: invalid)
    }

    /// Not while the bank's refusal is shown below the form: that box says it all.
    private func showsInstantNote(_ d: TransferDraft) -> Bool {
        d.executionMode == .instant && canSend && account?.connector?.offersInstantChoice == true
            && model.transferInstantDeclined == nil
    }

    /// Only what needs attention: an invalid amount, the purpose limit once it
    /// is close, the instant-transfer note.
    @ViewBuilder private func paymentFooter(_ d: TransferDraft) -> some View {
        let amountInvalid = !d.amountText.isEmpty && cents == nil
        let nearLimit = d.purpose.count >= maxPurpose - 20
        if amountInvalid || nearLimit || showsInstantNote(d) {
            VStack(alignment: .leading, spacing: 6) {
                if amountInvalid || nearLimit {
                    HStack {
                        if amountInvalid { Text("Betrag > 0 eingeben").foregroundStyle(Theme.negative) }
                        Spacer()
                        if nearLimit {
                            Text("\(d.purpose.count)/\(maxPurpose)")
                                .monospacedDigit()
                                .foregroundStyle(d.purpose.count >= maxPurpose ? Theme.negative : Theme.tertiary)
                        }
                    }
                }
                if showsInstantNote(d) { instantNote }
            }
        }
    }

    /// Takes name and IBAN, closes the list and goes on to the amount.
    private func pick(_ r: KnownRecipient) {
        suggestions.take(r)
        model.transferDraft.name = r.name
        model.transferDraft.iban = r.iban
        amountFocused = true
    }

    /// Why this account ends in a GiroCode instead of a direct transfer.
    @ViewBuilder private var noDirectTransferNote: some View {
        if model.bankingGate(forAccount: account?.id) != nil {
            // Security lock: no direct transfer, the GiroCode needs no bank contact.
            Label("Die Sicherheitssperre verhindert direkte Überweisungen von diesem Konto. Am Ende erhalten Sie einen GiroCode zum Scannen in der App Ihrer Bank.", systemImage: "exclamationmark.shield")
        } else if account?.connector == .comdirect {
            // The comdirect REST API has no payment endpoint; FinTS has.
            Label("Die comdirect-Schnittstelle (REST) kann keine Überweisungen ausführen. Verbinden Sie das Konto zusätzlich per FinTS, um direkt zu überweisen. Sonst erhalten Sie am Ende einen GiroCode zum Scannen in der comdirect-App.", systemImage: "qrcode")
        } else {
            Label("Von diesem Konto kann GiroCrab nicht direkt überweisen. Am Ende erhalten Sie einen GiroCode zum Scannen in der App Ihrer Bank.", systemImage: "qrcode")
        }
    }

    @ViewBuilder private var instantNote: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Kommt in Sekunden an und ist nicht rückholbar. Bietet die Bank sie nicht an, wird nichts gesendet; Sie können sie dann als normale Überweisung senden.")
            if let c = cents, c >= 10_000_000 {
                Label("Viele Banken begrenzen Echtzeitüberweisungen (oft auf 100.000 € oder ein eigenes Limit). Die Bank kann den Auftrag dann ablehnen.", systemImage: "exclamationmark.triangle")
                    .foregroundStyle(Theme.warning)
            }
        }
    }

    private func executionMode(_ draft: Binding<TransferDraft>) -> Binding<ExecutionMode> {
        Binding(get: { draft.wrappedValue.executionMode }, set: { draft.wrappedValue.executionMode = $0 })
    }

    // MARK: confirmation

    /// The transfer as EPC QR code for the bank's app: the only way out for
    /// read-only accounts (e.g. C24), on request for sendable ones.
    private var giroCodeView: some View {
        let d = model.transferDraft
        let payload = giroCodePayload
        // iPhone: the rows below the code, beside it they had room for one letter per line (#1527)
        let layout = isCompact ? AnyLayout(VStackLayout(alignment: .center, spacing: 16))
            : AnyLayout(HStackLayout(alignment: .top, spacing: 16))
        let content = VStack(alignment: .leading, spacing: 14) {
            layout {
                Group {
                    if let payload, let cg = GiroCode.image(for: payload) {
                        Image(decorative: cg, scale: 1)
                            .interpolation(.none)
                            .resizable()
                            .accessibilityLabel(Text("GiroCode"))
                    } else {
                        Image(systemName: "qrcode").resizable().foregroundStyle(Theme.tertiary)
                    }
                }
                .frame(width: 200, height: 200)
                .sensitive() // the code carries name, IBAN, amount and purpose
                VStack(alignment: .leading, spacing: 8) {
                    amountHeadline
                    summaryRow("An", d.name)
                    summaryRow("IBAN", d.iban)
                    if let recipientBank { summaryRow("Bank", recipientBank) }
                    if !bicText.isEmpty { summaryRow("BIC", bicText.uppercased()) }
                    summaryRow("Zweck", d.purpose.isEmpty ? "–" : LinesEditor.oneLine(d.purpose))
                    summaryRow("Von", account.map { "\($0.name) · \(formatIBAN($0.iban))" } ?? "–")
                }
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 12).fill(Theme.card))
            .overlay(RoundedRectangle(cornerRadius: 12).stroke(Theme.border))
            if let payload { giroCodeActions(payload) }
            Label("In der App Ihrer Bank „Fotoüberweisung“ bzw. „QR-Code scannen“ wählen, den Code scannen und dort mit TAN freigeben. GiroCrab sendet nichts.", systemImage: "camera.viewfinder")
                .appFont(.callout).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if canSend {
                Label("Ausführungsdatum und Echtzeitüberweisung wählen Sie in der App Ihrer Bank; ein GiroCode enthält sie nicht.", systemImage: "info.circle")
                    .appFont(.callout).foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(20)
        #if os(iOS)
        return ScrollView { content }
        #else
        return content
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .fileExporter(isPresented: Binding(get: { exportingGiroCode != nil }, set: { if !$0 { exportingGiroCode = nil } }),
                      document: exportingGiroCode, contentType: .png, defaultFilename: "GiroCode.png") { _ in }
        #endif
    }

    /// Copy / save (macOS) or share (iOS) the code as a picture.
    private func giroCodeActions(_ payload: String) -> some View {
        HStack(spacing: 8) {
            #if os(macOS)
            Button("Bild kopieren", systemImage: "doc.on.doc") {
                if let png = GiroCode.png(for: payload) { BugReport.copyToPasteboard(png) }
            }
            Button("Sichern …", systemImage: "square.and.arrow.down") {
                exportingGiroCode = GiroCode.png(for: payload).map(PNGFileDocument.init(data:))
            }
            #else
            ShareLink(item: GiroCodeImage(payload: payload), preview: SharePreview("GiroCode")) {
                Label("Bild teilen", systemImage: "square.and.arrow.up")
            }
            #endif
        }
        .help("Das Bild enthält IBAN, Empfänger und Betrag.")
        .buttonStyle(.bordered)
        .controlSize(.small)
    }

    /// The amount at the top of the review and the GiroCode step.
    private var amountHeadline: some View {
        Text(Money.format(cents ?? 0))
            .appFont(.largeTitle, weight: .semibold, monospacedDigit: true)
            .sensitive(.amounts)
    }

    /// Read-only review in the same grouped style as the form: the amount first,
    /// then recipient, payment and execution, each as label + value.
    private var sendConfirmation: some View {
        let d = model.transferDraft
        return Form {
            Section {
                amountHeadline
                    .frame(maxWidth: .infinity, alignment: .center)
                    .padding(.vertical, 6)
            }
            // Same rows and labels as the form (the bank as a row of its own), without headings (#881).
            Section {
                reviewRow("Von", account.map { "\($0.name) · \(formatIBAN($0.iban))" } ?? "–")
            }
            Section {
                reviewRow("Empfänger", d.name)
                reviewRow("IBAN", d.iban, monospaced: true)
                if let recipientBank { reviewRow("Bank", recipientBank) }
                if !bicText.isEmpty { reviewRow("BIC", bicText.uppercased(), monospaced: true) }
            }
            Section {
                reviewRow("Verwendungszweck", d.purpose.isEmpty ? "–" : LinesEditor.oneLine(d.purpose))
                reviewRow("Ausführung", sendsInstant
                    ? String(localized: "Sofort (Echtzeitüberweisung)")
                    : d.executionDateISO.map { String(format: String(localized: "Am %@ (Terminüberweisung)"), $0) }
                        ?? String(localized: "Heute (SEPA-Überweisung)"), hides: [])
            } footer: {
                Label("Bitte Empfänger und IBAN genau prüfen. Eine freigegebene Überweisung lässt sich meist nicht mehr zurückholen.", systemImage: "exclamationmark.shield")
            }
        }
        .formStyle(.grouped)
        .reportsFormFit($formFit)
    }

    private func reviewRow(_ label: LocalizedStringKey, _ value: String, monospaced: Bool = false,
                           hides: ReportRedaction = .personal) -> some View {
        LabeledContent(label) {
            Text(value)
                .appFont(.body, design: monospaced ? .monospaced : .default)
                .multilineTextAlignment(.trailing)
                .textSelection(.enabled)
                .sensitive(hides)
        }
    }

    /// Rows of the GiroCode review: all of them are personal.
    private func summaryRow(_ k: LocalizedStringKey, _ v: String) -> some View {
        HStack(alignment: .firstTextBaseline) {
            Text(k).foregroundStyle(Theme.secondary).fixedSize().frame(minWidth: 90 * textScale, alignment: .leading)
            Text(v).textSelection(.enabled).fixedSize(horizontal: false, vertical: true).sensitive()
            Spacer(minLength: 0)
        }
    }

    /// Instant was not possible and nothing was sent: offer a regular
    /// transfer, which needs its own approval.
    private func instantDeclined(_ reason: String) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Label("Echtzeitüberweisung nicht ausgeführt", systemImage: "bolt.slash.fill")
                .appFont(.callout, weight: .bold)
            Text(String(format: String(localized: "Es wurde kein Geld gesendet. Grund der Bank: %@"), reason))
                .appFont(.callout).fixedSize(horizontal: false, vertical: true)
            Button("Als normale Überweisung senden") { model.sendAsRegularTransfer() }
                .disabled(model.transferBusy)
            Text("Kommt in der Regel am nächsten Bankarbeitstag an. Sie geben sie erneut frei.")
                .appFont(.caption).foregroundStyle(Theme.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.orange.opacity(0.1), in: RoundedRectangle(cornerRadius: 8))
    }

    // MARK: buttons

    @ViewBuilder private var buttons: some View {
        if typeSize.isAccessibilitySize {
            VStack(spacing: 10) { buttonItems }.fixedSize(horizontal: false, vertical: true)
        } else {
            HStack { buttonItems }
        }
    }

    @ViewBuilder private var buttonItems: some View {
        switch step {
        case .giroCode:
            Button("Zurück") { step = .form }
            Spacer()
            Button("Fertig") { dismiss() }
                .keyboardShortcut(.defaultAction)
                .buttonStyle(.borderedProminent)
        case .review:
            // Back and the approval only: HIG, never Cancel, Back and Done
            // together. Esc goes back to the form; it closes from there.
            Button("Zurück") { model.cancelOrderStart(); step = .form }
                .keyboardShortcut(.cancelAction)
            Spacer()
            Button(isBunq ? "In der bunq-App freigeben" : "Jetzt mit TAN freigeben") { model.startTransfer() }
                .keyboardShortcut(.defaultAction)
                .buttonStyle(.borderedProminent)
                .disabled(model.transferBusy)
        case .form:
            Button("Abbrechen", role: .cancel) { dismiss() }
                .keyboardShortcut(.cancelAction)
            Spacer()
            if canSend {
                // nothing is sent, so no PIN needed
                Button("Als GiroCode anzeigen") { leaveForm(to: .giroCode) }
                    .disabled(!canReview || giroCodePayload == nil)
            }
            let next: Step = canSend ? .review : .giroCode
            Button(next == .review ? "Weiter" : "GiroCode erstellen") { leaveForm(to: next) }
                .keyboardShortcut(purposeFocused || suggestions.focused ? nil : .defaultAction)
                .buttonStyle(.borderedProminent)
                .disabled(!canReview || (canSend && !pinStored && model.transferDraft.pin.isEmpty)
                          || (!canSend && giroCodePayload == nil))
        }
    }

    private func leaveForm(to next: Step) {
        model.cancelOrderStart()  // "Als normale Überweisung senden" still waiting: this step is left
        model.transferError = nil
        model.transferDraft.iban = Self.groupedIBAN(model.transferDraft.iban)  // grouped even if the field never lost the focus
        step = next
    }

    // MARK: clipboard / invoice drop

    #if os(macOS)
    private func pasteFromClipboard() {
        report(PaymentParser.parseClipboard())
    }
    #endif

    private func importInvoice(_ url: URL) async {
        importNote = String(localized: "Lese Rechnung …")
        report(await PaymentParser.parseFile(url) ?? ParsedPayment())
    }

    private func report(_ p: ParsedPayment, onlyEmpty: Bool = false) {
        guard !p.isEmpty else { importNote = String(localized: "Nichts Erkennbares gefunden"); return }
        // nil also clears a "Lese Rechnung …" left behind
        guard model.fillTransferDraft(p, onlyEmpty: onlyEmpty) else { importNote = nil; return }
        importNote = String(localized: "Felder ausgefüllt – bitte prüfen")
    }

    /// Opt-in (#663): offers the clipboard as a payment when the empty form opens.
    private func checkClipboard() -> ClipboardPaymentCheck.Offer? {
        guard clipboardCheck else { return nil }
        return ClipboardPaymentCheck.check(
            draftEmpty: ClipboardPaymentCheck.isEmpty(model.transferDraft, ownTransfer: ownTransfer),
            lastHandled: &model.clipboardChangeCountHandled)
    }

    private func acceptClipboard(_ p: ParsedPayment) {
        clipboardOffer = nil
        report(p, onlyEmpty: true)
    }

    // MARK: helpers

    /// Upper-case, only A–Z/0–9, groups of four.
    static func groupedIBAN(_ raw: String) -> String {
        let clean = raw.uppercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }
        return stride(from: 0, to: clean.count, by: 4).map { i -> String in
            let s = clean.index(clean.startIndex, offsetBy: i)
            let e = clean.index(s, offsetBy: min(4, clean.count - i))
            return String(clean[s..<e])
        }.joined(separator: " ")
    }

    static func looksLikeBIC(_ s: String) -> Bool {
        let u = Array(s.uppercased())
        guard u.count == 8 || u.count == 11 else { return false }
        return u[..<6].allSatisfy { $0.isASCII && $0.isLetter } && u[6...].allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber) }
    }
}

/// "Von Konto" of the transfer, standing order and batch forms, "Zielkonto" of the first two: the picker
/// draws the selected account's name and IBAN itself (an iOS menu picker),
/// so it is covered as a whole; the label beside it stays readable.
struct SourceAccountPicker: View {
    var label: LocalizedStringKey = "Von Konto"
    let selection: Binding<Int64?>
    let accounts: [Account]
    /// A form row grows with a name on several lines; the batch sheet's columns do not.
    var inForm = true

    var body: some View {
        #if os(iOS)
        if inForm { menu } else { picker.sensitive() }
        #else
        picker.sensitive()
        #endif
    }

    #if os(iOS)
    /// With its own label: the menu-style picker's row cut off a name on several lines, with
    /// larger text (#1527).
    private var menu: some View {
        Menu { picker } label: {
            HStack(spacing: 6) {
                Text(accounts.first { $0.id == selection.wrappedValue }.map(title) ?? "–")
                    .appFont(.body)
                    .multilineTextAlignment(.trailing)
                    .fixedSize(horizontal: false, vertical: true)
                Image(systemName: "chevron.up.chevron.down").appFont(.footnote)
                    .accessibilityHidden(true)
            }
            .foregroundStyle(Color.secondary) // not the secondary shade of the tint
        }
        .sensitive() // on the menu, not its label: hidden, it must not open and list the accounts
    }
    #endif

    private var picker: some View {
        Picker(label, selection: selection) {
            ForEach(accounts) { a in
                Text(title(a)).tag(Optional(a.id))
            }
        }
        .labelsHidden()
    }

    private func title(_ a: Account) -> String { "\(a.name) · \(formatIBAN(a.iban))" }
}

/// The recipient's bank under the IBAN field of the transfer, standing order and
/// mandate forms (#1563), from the Bundesbank BLZ list (German IBANs only). One line,
/// laid out also without a bank: the form must not jump (nor the fitted transfer
/// sheet grow) while the IBAN is typed (#881).
struct IBANBankLine: View {
    let iban: String

    var body: some View {
        let bank = bankNameForIban(iban: iban)
        Text(bank ?? " ")
            .appFont(.caption)
            .foregroundStyle(Theme.secondary)
            .lineLimit(1)
            .help(bank ?? "")
            .sensitive() // follows from the IBAN, often names the city
            .opacity(bank == nil ? 0 : 1)
            .accessibilityHidden(bank == nil)
    }
}

extension View {
    /// An IBAN field with its `IBANBankLine` under it, on the edge the field's text starts from.
    func withBankLine(_ iban: String, alignment: Alignment = .trailing) -> some View {
        VStack(spacing: 4) {
            self
            IBANBankLine(iban: iban).frame(maxWidth: .infinity, alignment: alignment)
        }
    }
}

/// A known recipient's IBAN with its bank (#1563), under the name in the form's
/// suggestions and in "Empfänger verwalten": tells apart several IBANs of one name.
/// The IBAN never truncates, the bank does.
struct RecipientIBANLine: View {
    let iban: String

    var body: some View {
        HStack(spacing: 0) {
            Text(formatIBAN(iban)).appFont(.caption, design: .monospaced).fixedSize()
            if let bank = bankNameForIban(iban: iban) {
                Text(verbatim: " · \(bank)").appFont(.caption)
            }
        }
        .foregroundStyle(Theme.secondary)
        .lineLimit(1)
        .sensitive()
    }
}

/// Says in an order sheet that a fetch kept the order from being sent, and offers to stop it (`pauseFetch`).
struct OrderRefusalLine: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if let text = model.orderRefusal {
            VStack(alignment: .leading, spacing: 8) {
                Label(text, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(Theme.negative).appFont(.callout)
                    .fixedSize(horizontal: false, vertical: true)
                if model.canPauseFetch {
                    Button("Abruf unterbrechen") { model.pauseFetch() }
                        .buttonStyle(.bordered)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 20).padding(.vertical, 8)
        }
    }
}

/// Says why an order sheet's approve button is off: the click waits for the banking policy (`startOrder`).
struct OrderStartWaitingLine: View {
    var body: some View {
        HStack(spacing: 8) {
            ProgressView().controlSize(.small)
            Text("Sicherheitssperre wird geprüft …").appFont(.callout).foregroundStyle(Theme.secondary)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 20).padding(.vertical, 8)
        .accessibilityElement(children: .combine)
    }
}

extension View {
    /// A text field of the transfer form. macOS: bezeled, so an empty field
    /// reads as a field (#881); iOS keeps the inline trailing style.
    func transferField(alignment: TextAlignment = .leading) -> some View {
        #if os(macOS)
        labelsHidden().textFieldStyle(.roundedBorder).multilineTextAlignment(alignment)
        #else
        labelsHidden().multilineTextAlignment(.trailing)
        #endif
    }
}

/// The edge a `transferField`'s text starts from (for the bank line under it).
#if os(macOS)
let transferFieldEdge = Alignment.leading
#else
let transferFieldEdge = Alignment.trailing
#endif
