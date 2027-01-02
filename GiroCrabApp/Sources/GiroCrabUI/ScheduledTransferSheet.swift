import SwiftUI
import GiroCrabCore

/// Terminüberweisung ändern oder löschen: a form, then a read-only review, then the bank's TAN
/// request (`TwoFactorSheet`). A deletion starts at the review.
/// Design page: `docs/TERMINUEBERWEISUNG_UI.md`.
struct ScheduledTransferSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.textScale) private var textScale
    #if os(iOS)
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    #endif
    @State private var reviewing = false
    /// Verwendungszweck as typed, with its line breaks; the draft stays one line (like `StandingOrderSheet`).
    @State private var typedPurpose = ""
    /// Return then adds a line instead of pressing the default button.
    @FocusState private var purposeFocused: Bool

    private var draft: ScheduledDraft { model.scheduledDraft }
    private var isDelete: Bool { draft.action == .delete }
    /// The exact optional BIC sent as `recipientBic` by `ScheduledDraft.request()`.
    private var bicText: String { draft.bic.trimmingCharacters(in: .whitespaces) }
    private var account: Account? { model.allAccounts.first { $0.id == draft.accountID } }
    private var pinStored: Bool {
        guard let id = account?.connectionId else { return false }
        return model.isDemo || (model.connectionStatus(id)?.hasPin ?? false)
    }

    private var title: LocalizedStringKey {
        if isDelete { return "Terminüberweisung löschen" }
        return reviewing ? "Änderung prüfen" : "Terminüberweisung ändern"
    }

    var body: some View {
        VStack(spacing: 0) {
            EntryHeader(title: title) {}
            Divider()
            if reviewing || isDelete {
                #if os(iOS)
                // large text: the review scrolls instead of being squeezed (values stay whole, buttons stay reachable)
                ScrollView { review }
                #else
                review
                #endif
            } else {
                editor
            }
            #if os(iOS)
            Spacer(minLength: 0)  // a tall sheet keeps the title and the content at the top
            #endif
            if let e = model.transferError {
                Label(e, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(Theme.negative).appFont(.callout)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 20).padding(.vertical, 8)
            }
            OrderRefusalLine()
            if model.orderStartWaiting { OrderStartWaitingLine() }
            Divider()
            buttons.padding(14)
        }
        .macFrame(width: 560)
        .task { reviewing = reviewing || isDelete }
    }

    private var cancelButton: some View {
        Button("Abbrechen", role: .cancel) { model.cancelScheduledSheet(); dismiss() }
            .keyboardShortcut(.cancelAction)
    }

    @ViewBuilder private var backButton: some View {
        if reviewing && !isDelete {
            Button("Zurück") { model.cancelOrderStart(); reviewing = false; model.transferError = nil }
        }
    }

    @ViewBuilder private var buttons: some View {
        #if os(iOS)
        if dynamicTypeSize.isAccessibilitySize {
            // large text: stacked, the main action on top (side by side the labels break into many lines)
            VStack(spacing: 12) {
                primaryButton.frame(maxWidth: .infinity).fixedSize(horizontal: false, vertical: true)
                backButton
                cancelButton
            }
        } else {
            sideBySideButtons
        }
        #else
        sideBySideButtons
        #endif
    }

    private var sideBySideButtons: some View {
        HStack {
            cancelButton
            Spacer()
            backButton
            primaryButton
        }
    }

    @ViewBuilder private var primaryButton: some View {
        if isDelete {
            // HIG: a destructive action is never the default button
            Button("Terminüberweisung löschen", role: .destructive) { model.startScheduledTransfer() }
                .buttonStyle(.borderedProminent).tint(.red).disabled(model.transferBusy)
        } else if reviewing {
            Button("Jetzt mit TAN freigeben") { model.startScheduledTransfer() }
                .keyboardShortcut(.defaultAction).buttonStyle(.borderedProminent).disabled(model.transferBusy)
        } else {
            Button("Weiter") {
                model.transferError = nil
                model.scheduledDraft.iban = TransferSheetView.groupedIBAN(draft.iban)
                reviewing = true
            }
            .keyboardShortcut(purposeFocused ? nil : .defaultAction).buttonStyle(.borderedProminent).disabled(!draft.isValid)
        }
    }

    private var editor: some View {
        @Bindable var model = model
        return Form {
            Section {
                LabeledContent("Von Konto") {
                    Text(account.map { "\($0.name) · \(formatIBAN($0.iban))" } ?? "").sensitive()
                }
            }
            Section {
                LabeledContent("Empfänger") {
                    TextField("Empfänger", text: $model.scheduledDraft.name).transferField().sensitive()
                }
                LabeledContent("IBAN") {
                    HStack(spacing: 8) {
                        IBANInput(iban: $model.scheduledDraft.iban)
                        FieldValidity(ok: draft.iban.isEmpty ? nil : draft.ibanValid,
                                      valid: "Prüfsumme korrekt", invalid: "IBAN ungültig (Prüfsumme/Länge)")
                    }
                }
                LabeledContent("BIC") {
                    HStack(spacing: 8) {
                        TextField("BIC", text: $model.scheduledDraft.bic, prompt: Text("optional"))
                            .transferField()
                            .appFont(.body, design: .monospaced)
                            .autocorrectionDisabled()
                            .frame(maxWidth: 160 * textScale)
                            .sensitive()
                        FieldValidity(ok: draft.bic.trimmingCharacters(in: .whitespaces).isEmpty ? nil : draft.bicValid,
                                      valid: "BIC gültig", invalid: "BIC ungültig")
                        Spacer(minLength: 0)
                    }
                }
            }
            Section {
                LabeledContent("Betrag") {
                    HStack(spacing: 6) {
                        TextField("Betrag", text: $model.scheduledDraft.amountText, prompt: Text(Money.plain(0)))
                            .transferField(alignment: .trailing)
                            .appFont(.body, monospacedDigit: true)
                            #if os(iOS)
                            .keyboardType(.decimalPad)
                            #endif
                            .frame(maxWidth: 160 * textScale)
                            .sensitive(.amounts)
                        Text("€").foregroundStyle(Theme.secondary)
                        Spacer(minLength: 0)
                    }
                }
                LabeledContent("Verwendungszweck") {
                    LinesEditor(label: "Verwendungszweck", prompt: "optional", lines: 4,
                                text: $model.scheduledDraft.purpose, typed: $typedPurpose, maxLines: 4, maxLength: 140)
                        .focused($purposeFocused)
                        .sensitive()
                }
                DatePicker("Ausführung", selection: $model.scheduledDraft.date,
                           in: ScheduledDraft.tomorrow..., displayedComponents: .date)
            }
        }
        .formStyle(.grouped)
        .frame(minHeight: 380)
    }

    private var review: some View {
        VStack(alignment: .leading, spacing: 12) {
            if isDelete {
                Label("Die Terminüberweisung wird bei der Bank gelöscht und nicht ausgeführt.",
                      systemImage: "exclamationmark.triangle")
                    .appFont(.callout).foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            VStack(alignment: .leading, spacing: 10) {
                Text(Money.format(draft.cents ?? 0))
                    .appFont(.title, weight: .semibold, monospacedDigit: true).fixedSize().sensitive(.amounts)
                line("Von Konto", account.map { "\($0.name) · \(formatIBAN($0.iban))" } ?? "")
                line("Empfänger", draft.name)
                line("IBAN", draft.iban, mono: true)
                if !bicText.isEmpty { line("BIC", bicText, mono: true) }
                if !draft.purpose.isEmpty { line("Verwendungszweck", draft.purpose) }
                line("Ausführung", DateText.medium(DateText.iso(draft.date)), sensitive: false)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .card()
            if !pinStored {
                SecureField("Banking-PIN", text: Bindable(model).scheduledDraft.pin, prompt: Text("wird nicht gespeichert"))
                    .disabled(model.transferBusy)
                    .frame(maxWidth: 360 * textScale)
            }
            if !isDelete {
                Label("Bitte Empfänger und IBAN genau prüfen. Die Bank bestätigt die Änderung mit einer TAN.",
                      systemImage: "exclamationmark.shield")
                    .appFont(.callout).foregroundStyle(Theme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(20)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private func line(_ label: LocalizedStringKey, _ value: String, mono: Bool = false, sensitive: Bool = true) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).appFont(.caption).foregroundStyle(Theme.secondary)
            let t = Text(value).appFont(.callout, monospacedDigit: mono).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            if sensitive { t.sensitive() } else { t }
        }
    }
}
