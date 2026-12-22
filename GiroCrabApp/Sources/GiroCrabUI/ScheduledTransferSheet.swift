import SwiftUI
import GiroCrabCore

/// The scheduled transfer being changed or deleted at the bank.
struct ScheduledDraft {
    var action: ScheduledTransferAction = .change
    /// `planned_transfers.id` of the order.
    var orderRowID: Int64 = 0
    var accountID: Int64?
    var name = ""
    var iban = ""
    var bic = ""
    var amountText = ""
    var purpose = ""
    var date = ScheduledDraft.tomorrow
    var pin = ""

    init() {}

    init(order o: ScheduledTransferInfo, action: ScheduledTransferAction) {
        self.action = action
        orderRowID = o.id
        accountID = o.accountId
        name = o.recipientName
        iban = BatchRow.grouped(o.recipientIban)
        amountText = Money.plain(o.amountCents)
        purpose = o.purpose
        date = DateText.date(o.executionDate) ?? Self.tomorrow
    }

    static var tomorrow: Date { Calendar.current.date(byAdding: .day, value: 1, to: Date()) ?? Date() }

    var cents: Int64? {
        guard let c = Money.parseCents(amountText), c > 0 else { return nil }
        return c
    }
    var ibanValid: Bool { validateIban(iban: iban) }
    private var bicText: String { bic.trimmingCharacters(in: .whitespaces) }
    var bicValid: Bool { bicText.isEmpty || TransferSheetView.looksLikeBIC(bicText) }

    var isValid: Bool {
        let n = name.trimmingCharacters(in: .whitespaces)
        return accountID != nil && !n.isEmpty && n.count <= 70 && ibanValid && bicValid && cents != nil
            && purpose.count <= 140 && date >= Calendar.current.startOfDay(for: Self.tomorrow)
    }

    func request() -> ScheduledTransferRequest? {
        guard let accountID, let cents else { return nil }
        return ScheduledTransferRequest(
            accountId: accountID, action: action, orderRowId: orderRowID,
            recipientName: name, recipientIban: iban, recipientBic: bicText.isEmpty ? nil : bicText,
            amountCents: cents, purpose: purpose, executionDate: DateText.iso(date))
    }
}

/// Terminüberweisung ändern oder löschen: a form, then a read-only review, then the bank's TAN
/// request (`TwoFactorSheet`). A deletion starts at the review.
struct ScheduledTransferSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.textScale) private var textScale
    @State private var reviewing = false

    private var draft: ScheduledDraft { model.scheduledDraft }
    private var isDelete: Bool { draft.action == .delete }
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
            if reviewing || isDelete { review } else { editor }
            if let e = model.transferError {
                Label(e, systemImage: "exclamationmark.triangle.fill")
                    .foregroundStyle(Theme.negative).appFont(.callout)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 20).padding(.vertical, 8)
            }
            Divider()
            HStack {
                Button("Abbrechen", role: .cancel) { model.cancelScheduledSheet(); dismiss() }
                    .keyboardShortcut(.cancelAction)
                Spacer()
                if reviewing && !isDelete {
                    Button("Zurück") { reviewing = false; model.transferError = nil }
                }
                primaryButton
            }
            .padding(14)
        }
        .macFrame(width: 560)
        .task { reviewing = reviewing || isDelete }
    }

    @ViewBuilder private var primaryButton: some View {
        if isDelete {
            // HIG: a destructive action is never the default button
            Button("Terminüberweisung löschen", role: .destructive) { model.startScheduledTransfer() }
                .buttonStyle(.borderedProminent).tint(.red)
        } else if reviewing {
            Button("Jetzt mit TAN freigeben") { model.startScheduledTransfer() }
                .keyboardShortcut(.defaultAction).buttonStyle(.borderedProminent)
        } else {
            Button("Weiter") {
                model.transferError = nil
                model.scheduledDraft.iban = TransferSheetView.groupedIBAN(draft.iban)
                reviewing = true
            }
            .keyboardShortcut(.defaultAction).buttonStyle(.borderedProminent).disabled(!draft.isValid)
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
                    TextField("BIC", text: $model.scheduledDraft.bic, prompt: Text("optional"))
                        .transferField()
                        .appFont(.body, design: .monospaced)
                        .autocorrectionDisabled()
                        .frame(maxWidth: 160 * textScale)
                        .sensitive()
                }
            }
            Section {
                LabeledContent("Betrag") {
                    HStack(spacing: 6) {
                        TextField("Betrag", text: $model.scheduledDraft.amountText, prompt: Text(Money.plain(0)))
                            .transferField(alignment: .trailing)
                            .appFont(.body, monospacedDigit: true)
                            .frame(maxWidth: 160 * textScale)
                            .sensitive(.amounts)
                        Text("€").foregroundStyle(Theme.secondary)
                        Spacer(minLength: 0)
                    }
                }
                LabeledContent("Verwendungszweck") {
                    TextField("Verwendungszweck", text: $model.scheduledDraft.purpose, prompt: Text("optional"), axis: .vertical)
                        .transferField().lineLimit(1...3).sensitive()
                }
                DatePicker("Ausführung", selection: $model.scheduledDraft.date,
                           in: ScheduledDraft.tomorrow..., displayedComponents: .date)
            }
        }
        .formStyle(.grouped)
        .onChange(of: draft.purpose) { _, new in
            if new.count > 140 { model.scheduledDraft.purpose = String(new.prefix(140)) }
        }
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
                if !draft.purpose.isEmpty { line("Verwendungszweck", draft.purpose) }
                line("Ausführung", DateText.medium(DateText.iso(draft.date)), sensitive: false)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .card()
            if !pinStored {
                SecureField("Banking-PIN", text: Bindable(model).scheduledDraft.pin, prompt: Text("wird nicht gespeichert"))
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
