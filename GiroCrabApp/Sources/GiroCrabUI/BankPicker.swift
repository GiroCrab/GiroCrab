import SwiftUI
import GiroCrabCore

/// Link between an embedded add form and the assistant's footer: whether the
/// form is complete, and what "Hinzufügen" does.
@Observable final class AddBankSubmit {
    var canSubmit = false
    @ObservationIgnored var action: () -> Void = {}

    func update(_ ok: Bool, _ action: @escaping () -> Void) {
        self.action = action
        if canSubmit != ok { canSubmit = ok }
    }

    /// Forgets the form shown before: switching to another way to connect must
    /// never leave its "Hinzufügen" behind (it added the PSD2 login instead of
    /// the direct one when the new form did not report itself).
    func reset() { update(false, {}) }
}

/// Add form for a bank with a dedicated connector (bunq, comdirect, Trade
/// Republic, PayPal, American Express, Amazon Visa).
struct KindAddForm: View {
    @Environment(AppModel.self) private var model
    let kind: ConnectorKind
    var onAdded: () -> Void = {}
    /// Inside the "Bank hinzufügen" assistant: no own button; readiness and the
    /// add action go to the assistant's footer.
    var submit: AddBankSubmit? = nil
    @State private var login = ""

    private var canAdd: Bool { !(loginRequired && login.trimmingCharacters(in: .whitespaces).isEmpty) }
    private var loginRequired: Bool { Self.loginRequired(kind) }

    private func commit() {
        model.addConnection(kind, login: kind == .tradeRepublic ? normalizePhoneNumber(input: login) : login)
        login = ""
        onAdded()
    }

    /// Banks that need the login to sign in. For the others (Amazon, Amex,
    /// PayPal, bunq …) the field is only an optional display name.
    static func loginRequired(_ kind: ConnectorKind) -> Bool {
        [.comdirect, .tradeRepublic, .advanzia, .volksbankKasselGoettingen, .direkt1822, .finTsGeneric, .alteLeipziger,
         // their connectors refuse to sign in without it (customer number, user name, token)
         .hanseaticBank, .easybank, .ibkr, .trading212, .kontist, .volkswagenBank, .uberspace, .fordMoney, .opelDirektbank, .bhw, .monefit, .goAndGrow, .ayvensBank, .bwBankCard, .bitvavo].contains(kind)
