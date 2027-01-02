import SwiftUI
import GiroCrabCore

/// What the band says about an account or a securities depot, as switched on in „Ansicht anpassen“
/// (`docs/KOPFBAND_UI.md`): the same switches for both.
struct AccountIdentity: DynamicProperty {
    enum Detail: Hashable {
        case bank, identifier, holder, offline, note, positions
    }

    @AppStorage(ViewLayout.headerBankNameKey) private var showBankName = true
    @AppStorage(ViewLayout.headerAccountIdentifierKey) private var showIdentifier = true
    @AppStorage(ViewLayout.headerAccountHolderKey) private var showHolder = true
    @AppStorage(ViewLayout.headerAccountNoteKey) private var showNote = true
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif

    /// Most important first: where the room ends, the last ones go.
    @MainActor
    func details(_ account: Account, model: AppModel) -> [(id: Detail, text: String)] {
        common(account, identifier: Self.identifier(account)) + [
            (.offline, model.isOffline(account.id) ? OfflineAccountOptions.subtitle(account) : ""),
            (.note, showNote ? CompactAccountLine.text(subtitle: "", note: model.accountNote(for: account.id)) : ""),
        ].filter { !$0.text.isEmpty }
    }

    func depotDetails(_ depot: Account, positions: String) -> [(id: Detail, text: String)] {
        common(depot, identifier: Self.depotIdentifier(depot)) + (positions.isEmpty ? [] : [(.positions, positions)])
    }

    private func common(_ account: Account, identifier: String) -> [(id: Detail, text: String)] {
        [
            (.bank, showBankName ? account.bankName : ""),
            (.identifier, showIdentifier ? identifier : ""),
            (.holder, showHolder ? accountHolderLine(account) ?? "" : ""),
        ].filter { !$0.text.isEmpty }
    }

    private static func identifier(_ account: Account) -> String {
        if !account.iban.isEmpty { return formatIBAN(account.iban) }
        #if os(macOS)
        return account.accountNumber
        #else
        return ""
        #endif
    }

    /// A depot's own number, named as such; like an account's number only on the Mac.
    private static func depotIdentifier(_ depot: Account) -> String {
        #if os(macOS)
        if !depot.accountNumber.isEmpty { return String(localized: "Depotnr. \(depot.accountNumber)") }
        #endif
        return identifier(depot)
    }

    /// On the iPhone; not in a narrow iPad window, the line stays single there.
    @MainActor
    var wraps: Bool {
        #if os(iOS)
        sizeClass == .compact && UIDevice.current.userInterfaceIdiom == .phone
        #else
        false
        #endif
    }
}

struct AccountIdentityLine: View {
    @Environment(\.reportRedaction) private var redaction
    @Environment(\.displayScale) private var displayScale
    @Environment(\.textScale) private var textScale
    let account: Account
    let details: [(id: AccountIdentity.Detail, text: String)]
    let wraps: Bool
    /// Dots instead of hairlines between the details (a depot); only on a single line.
    var dots = false

    var body: some View {
        // dividerInset: the divider (a hairline, one pixel wide) and the HStack gap after it
        BookingHeaderDetailsLayout(spacing: dots ? 5 : 8, maxLines: wraps ? .max : 1, dividerInset: 8 + 1 / displayScale) {
            ForEach(details, id: \.id) { detail in
                HStack(spacing: dots ? 5 : 8) {
                    if detail.id != details.first?.id {
                        if dots {
                            Text(verbatim: "·").accessibilityHidden(true)
                        } else {
                            Divider().frame(height: 12 * textScale).accessibilityHidden(true)
                        }
                    }
                    switch detail.id {
                    case .bank, .identifier:
                        AccountCopyTarget(account: account) { text(detail.text) }
                    case .holder, .offline, .note:
                        text(detail.text)
                    case .positions:
                        text(detail.text, .amounts)
                    }
                }
            }
            BandFetchDetail()
        }
        .appFont(.caption)
        .foregroundStyle(BandText.secondary)
        .lineLimit(1)
        .clipped()
        .contentShape(Rectangle())
    }

    private func text(_ text: String, _ kind: ReportRedaction = .personal) -> some View {
        Text(text)
            .sensitive(kind)
            .appFont(.caption)
            .foregroundStyle(BandText.secondary)
            .lineLimit(1)
            .bandHelp(redaction.masking(text, kind))
    }
}

/// Offers the account's bank details on a right click.
struct AccountCopyTarget<Content: View>: View {
    @Environment(AppModel.self) private var model
    @Environment(\.reportRedaction) private var redaction
    let account: Account?
    @ViewBuilder let content: () -> Content

    var body: some View {
        if let account = BookingHeaderCopyAccess.accountForMenu(account, unlocked: model.isUnlocked, redaction: redaction) {
            content().contextMenu { AccountCopyMenu(account: account) }
        } else {
            content()
        }
    }
}
