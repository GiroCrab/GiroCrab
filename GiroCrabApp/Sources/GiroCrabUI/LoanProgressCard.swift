import SwiftUI
import GiroCrabCore

/// Repayment progress of a loan plus the editable "Ursprünglicher Kreditbetrag"
/// (HKSAL only reports the remaining balance, so live loans need it entered once).
struct LoanProgressCard: View {
    @Environment(AppModel.self) private var model
    let account: Account
    var compact = false
    @State private var text = ""
    @State private var editing = false
    @Environment(\.textScale) private var textScale

    private var manual: ManualLoan? { model.manualLoan(account.id) }
    private var initial: Int64? { account.initialBalanceCents.map { abs($0) }.flatMap { $0 > 0 ? $0 : nil } }
    private var repaid: Double? {
        guard !account.balanceUnknown, let p = initial else { return nil }
        let outstanding = model.isOffline(account.id)
            ? max(0, -Double(account.balanceCents))
            : Double(account.balanceCents.magnitude)
        return max(0, min(1, 1 - outstanding / Double(p)))
    }

    /// Amount field with cancel (✕) and save (✓) as pictograms: words squeezed
    /// next to the heading shrank to "…". The names stay as help and for VoiceOver.
    @ViewBuilder private var editor: some View {
        HStack(spacing: 6) {
            TextField("z. B. \(Money.plain(28_000_000))", text: $text)
                .textFieldStyle(.roundedBorder).onSubmit(commit)
                .frame(minWidth: 90 * textScale, maxWidth: compact ? 130 * textScale : .infinity)
                .sensitive(.amounts)
            Button { editing = false } label: { Label("Abbrechen", systemImage: "xmark").labelStyle(.iconOnly) }
                .controlSize(.small).keyboardShortcut(.cancelAction)
                .help("Abbrechen")
                .fixedSize()
            Button(action: commit) { Label("Speichern", systemImage: "checkmark").labelStyle(.iconOnly) }
                .controlSize(.small).keyboardShortcut(.defaultAction)
                .help("Speichern")
                .fixedSize()
        }
    }

    private func commit() {
        let trimmed = text.trimmingCharacters(in: .whitespaces)
        if trimmed.isEmpty {
            model.setAccountInitialBalance(account.id, cents: nil)
        } else if let c = Money.parseCents(trimmed) {
            model.setAccountInitialBalance(account.id, cents: c)
        }
        editing = false
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            // heading and share; in the card the amount gets the next row, so a
            // narrow detail column never breaks "Tilgung" in the middle of the word
            HStack {
                if !compact { Label("Tilgung", systemImage: "house").appFont(.headline).fixedSize() }
                if account.balanceUnknown {
                    Text("Saldo unbekannt")
                        .sensitive(.amounts)
                        .appFont(.callout, weight: .semibold).foregroundStyle(Theme.secondary)
                        .fixedSize()
                } else if let repaid {
                    Text("\(repaid.formatted(.percent.precision(.fractionLength(0)))) getilgt")
                        .sensitive(.amounts)
                        .appFont(.callout, weight: .semibold).foregroundStyle(Theme.loan)
                        .fixedSize()
                } else {
                    Text("Ursprünglicher Kreditbetrag fehlt").appFont(.caption).foregroundStyle(Theme.secondary)
                }
                Spacer(minLength: 0)
                if compact { amountControls }
            }
            if !compact { amountControls }
            if let repaid {
                ProgressView(value: repaid).progressViewStyle(.linear).tint(Theme.loan)
                    .sensitive(.amounts)
                    .accessibilityLabel("Tilgung")
                    .accessibilityValue("\(repaid.formatted(.percent.precision(.fractionLength(0)))) getilgt")
            }
            if let manual, !compact {
                ManualLoanDetails(loan: manual)
            }
        }
        .modifier(CardIf(enabled: !compact))
    }

    /// The original amount: a button to edit it, the editor, or for manual loans
    /// (amount, Stand and rate live in the loan editor) the "Stand" button in the header.
    @ViewBuilder private var amountControls: some View {
        if manual != nil {
            if compact {
                Button("Stand neu setzen …") { model.openLoanEditor(.anchor, accountId: account.id) }
                    .buttonStyle(.borderless).appFont(.caption)
            }
        } else if editing {
            editor
        } else {
            Button(initial == nil ? "Betrag eingeben" : "Ursprünglich: \(Money.format(initial!, currency: account.currency))") {
                text = initial.map { Money.plain($0) } ?? ""
                editing = true
            }
            .buttonStyle(.borderless).appFont(.caption)
            .sensitive(initial == nil ? [] : .amounts) // the original loan amount
            .help("Ursprünglicher Kreditbetrag bearbeiten")
        }
    }
}

/// Combined repayment of several loans, one entry per currency (#569). Only loans with a known
/// original amount count, so share, debt and amount describe the same loans.
struct LoanTotal: Equatable {
    var currency: String
    var count = 0
    var originalCents: Int64 = 0
    var outstandingCents: Int64 = 0
    /// Loans left out because their original amount is not entered.
    var missingCount = 0
    /// Loans left out because their current balance has not been reported yet.
    var unknownCount = 0

    var repaid: Double? {
        originalCents > 0 ? max(0, min(1, 1 - Double(outstandingCents) / Double(originalCents))) : nil
    }

    static func totals(of accounts: [Account], isOffline: (Int64) -> Bool) -> [LoanTotal] {
        var byCurrency: [String: LoanTotal] = [:]
        for account in accounts where account.kind == .loan {
            var total = byCurrency[account.currency] ?? LoanTotal(currency: account.currency)
            if account.balanceUnknown {
                total.unknownCount += 1
            } else if let original = account.initialBalanceCents.map({ abs($0) }), original > 0 {
                total.count += 1
                total.originalCents += original
                // same reading of the balance as the single loan's card
                total.outstandingCents += isOffline(account.id)
                    ? max(0, -account.balanceCents)
                    : abs(account.balanceCents)
            } else {
                total.missingCount += 1
            }
            byCurrency[account.currency] = total
        }
        return byCurrency.values.sorted { $0.currency < $1.currency }
    }
}

/// Head of a selection with two or more loans, e.g. a user group for one property
/// (`docs/KOPFBAND_UI.md`).
struct LoanTotalCard: View {
    let totals: [LoanTotal]

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(totals, id: \.currency) { total in
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text("Gesamttilgung").appFont(.headline).fixedSize()
                        // tells the rows apart even without any original amount
                        if totals.count > 1 {
                            Text(total.currency).appFont(.headline).fixedSize()
                        }
                        if let repaid = total.repaid {
                            Text("\(repaid.formatted(.percent.precision(.fractionLength(0)))) getilgt")
                                .sensitive(.amounts)
                                .appFont(.callout, weight: .semibold).foregroundStyle(Theme.loan)
                                .fixedSize()
                        }
                        Spacer(minLength: 0)
                    }
                    if let repaid = total.repaid {
                        ProgressView(value: repaid).progressViewStyle(.linear).tint(Theme.loan)
                            .sensitive(.amounts)
                            .accessibilityLabel("Gesamttilgung")
                            .accessibilityValue("\(repaid.formatted(.percent.precision(.fractionLength(0)))) getilgt")
                        Text("Restschuld \(Money.format(total.outstandingCents, currency: total.currency)) von \(Money.format(total.originalCents, currency: total.currency))")
                            .sensitive(.amounts)
                            .appFont(.caption).foregroundStyle(Theme.secondary)
                    }
                    if total.missingCount > 0 {
                        Text("Nicht eingerechnet, ursprünglicher Kreditbetrag fehlt: \(total.missingCount)")
                            .sensitive(.amounts) // how many loans: a quantity
                            .appFont(.caption).foregroundStyle(Theme.secondary)
                    }
                    if total.unknownCount > 0 {
                        Text("Saldo unbekannt")
                            .sensitive(.amounts)
                            .appFont(.caption).foregroundStyle(Theme.secondary)
                    }
                }
            }
        }
    }
}

private struct CardIf: ViewModifier {
    let enabled: Bool
    func body(content: Content) -> some View {
        if enabled { content.flatSection() } else { content }
    }
}
