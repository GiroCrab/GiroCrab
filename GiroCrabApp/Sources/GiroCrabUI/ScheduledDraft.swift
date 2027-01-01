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
    var amountText = "" {
        didSet { cents = Self.parsedCents(amountText) }
    }
    /// The loaded order's amount or the parsed input. Kept beside `amountText`, because
    /// a locale's grouping (e.g. Indian `12,34,567.00`) need not parse back.
    private(set) var cents: Int64? = nil
    var purpose = ""
    var date = ScheduledDraft.tomorrow
    var pin = ""

    init() {}

    init(order o: ScheduledTransferInfo, action: ScheduledTransferAction, amountText: String? = nil) {
        self.action = action
        orderRowID = o.id
        accountID = o.accountId
        name = o.recipientName
        iban = BatchRow.grouped(o.recipientIban)
        self.amountText = amountText ?? Money.plain(o.amountCents)
        cents = o.amountCents > 0 ? o.amountCents : nil
        purpose = o.purpose
        date = DateText.date(o.executionDate) ?? Self.tomorrow
    }

    static var tomorrow: Date { Calendar.current.date(byAdding: .day, value: 1, to: Date()) ?? Date() }

    private static func parsedCents(_ text: String) -> Int64? {
        guard let c = Money.parseCents(text), c > 0 else { return nil }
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
