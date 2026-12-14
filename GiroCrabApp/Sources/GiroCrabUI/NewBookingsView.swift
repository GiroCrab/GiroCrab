import SwiftUI
import GiroCrabCore

/// „Neue Umsätze“ (#352) keeps its account headings, but each heading and
/// booking is an individual child of the stream's lazy stack. A keyboard jump
/// can resolve a distant row directly, even before its account is on screen.
struct NewBookingsCards: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        let sections = model.newBookingSections
        if sections.isEmpty, !model.isLoadingSelection {
            ContentUnavailableView(
                "Keine neuen Umsätze",
                systemImage: "checkmark.circle",
                description: Text("Alle Buchungen sind geprüft.")
            )
            .frame(maxWidth: .infinity)
            .padding(.top, 40)
            .macStreamInset()
        }
        ForEach(NewBookingsStreamItem.flatten(sections)) { item in
            switch item {
            case .heading(let section):
                NewBookingsCardHeader(section: section)
                    .padding(.top, 14)
                    .macStreamInset()
            case .row(let booking, let isLast):
                DayCardRow(booking: booking, isLast: isLast)
                    .macStreamInset()
            }
        }
    }
}

/// Top of an account card: signet, name, IBAN · bank, balance and pending sum.
private struct NewBookingsCardHeader: View {
    @Environment(AppModel.self) private var model
    #if os(iOS)
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    #endif
    let section: NewBookingsSection

    private var stacksSummary: Bool {
        #if os(iOS)
        horizontalSizeClass == .compact && dynamicTypeSize.isAccessibilitySize
        #else
        false
        #endif
    }

    private var detail: String {
        guard let a = section.account else { return "" }
        let number = a.iban.isEmpty ? a.accountNumber : formatIBAN(a.iban)
        return [number, a.bankName].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    var body: some View {
        let stacked = stacksSummary
        let summaryLayout = stacked
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
            : AnyLayout(HStackLayout(alignment: .top, spacing: 12))
        VStack(spacing: 0) {
            // signet size, gap and inset match `BookingRow`, so the name lines up with the rows below (#1556)
            HStack(alignment: .top, spacing: 12) {
                if let a = section.account {
                    AccountSignet(account: a, size: 36, color: model.accountColor(a.id), onSelection: false)
                }
                summaryLayout {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(section.title)
                            .appFont(.headline)
                            .sensitive()
                            .foregroundStyle(Theme.text)
                            .lineLimit(stacked ? nil : 1)
                        if !detail.isEmpty {
                            Text(detail)
                                .appFont(.caption)
                                .sensitive()
                                .foregroundStyle(Theme.secondary)
                                .lineLimit(1)
                        }
                    }
                    if !stacked { Spacer() }
                    VStack(alignment: stacked ? .leading : .trailing, spacing: 2) {
                        if let a = section.account {
                            Text(Money.format(a.balanceCents, currency: a.currency))
                                .appFont(.headline, monospacedDigit: true)
                                .fixedSize() // keep the balance and currency together (#343)
                                .sensitive(.amounts)
                                .foregroundStyle(a.balanceCents < 0 ? Theme.negative : Theme.text)
                        }
                        if section.pendingCents != 0 {
                            Text("Vorgemerkt: \(Money.format(section.pendingCents, currency: section.account?.currency ?? "EUR"))")
                                .appFont(.caption, monospacedDigit: true)
                                .fixedSize(horizontal: !stacked, vertical: true)
                                .sensitive(.amounts)
                                .foregroundStyle(Theme.secondary)
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            Rectangle().fill(Theme.border).frame(height: 1)
        }
        .modifier(DayCardSegment())
    }
}
