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
            case .row(let booking, let isLast, let striped):
                DayCardRow(booking: booking, isLast: isLast, striped: striped)
                    .macStreamInset()
            }
        }
    }
}

#if os(macOS)
/// Keep the account signet at the row inset. Only bookings have a date column.
struct NewBookingsHeaderLayout {
    let density: BookingDensity
    let scale: CGFloat

    var gap: CGFloat { density == .compact ? 8 : 12 }
    var signetSize: CGFloat {
        switch density {
        case .compact: 26
        case .standard: 32
        case .spacious: 36
        }
    }

    var textStart: CGFloat { ViewLayout.streamRowInset + signetSize * scale + gap }

    // Match the amount text inside the booking badge or its reserved space.
    var amountTextInset: CGFloat { density == .standard ? 0 : 8 }

    func stacksSummary(width: CGFloat) -> Bool {
        // Keep room for the name and the pending total beside it.
        width - textStart - ViewLayout.streamRowInset - amountTextInset < 320 * scale
    }
}
#endif

/// Top of an account card: signet, name, IBAN · bank, balance and pending sum.
private struct NewBookingsCardHeader: View {
    @Environment(AppModel.self) private var model
    #if os(iOS)
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    #endif
    #if os(macOS)
    @Environment(\.bookingDensity) private var density
    @Environment(\.textScale) private var scale
    @Environment(\.compactBookingWidth) private var width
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
        #if os(macOS)
        let layout = NewBookingsHeaderLayout(density: density, scale: scale)
        let stacked = layout.stacksSummary(width: width)
        let signetSize = layout.signetSize
        let gap = layout.gap
        #else
        let stacked = stacksSummary
        let signetSize: CGFloat = 36
        let gap: CGFloat = 12
        #endif
        let summaryLayout = stacked
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
            : AnyLayout(HStackLayout(alignment: .top, spacing: 12))
        VStack(spacing: 0) {
            HStack(alignment: .top, spacing: gap) {
                if let a = section.account {
                    AccountSignet(account: a, size: signetSize, color: model.accountColor(a.id), onSelection: false)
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
                            Text(a.balanceUnknown ? "—" : Money.format(a.balanceCents, currency: a.currency))
                                .appFont(.headline, monospacedDigit: true)
                                .fixedSize() // keep the balance and currency together (#343)
                                .sensitive(.amounts)
                                .foregroundStyle(a.balanceUnknown ? Theme.secondary
                                                 : (a.balanceCents < 0 ? Theme.negative : Theme.text))
                                .accessibilityLabel(Text(verbatim: a.balanceUnknown
                                    ? String(localized: "Saldo unbekannt")
                                    : Money.format(a.balanceCents, currency: a.currency)))
                        }
                        if section.pendingCents != 0 {
                            Text("Vorgemerkt: \(Money.format(section.pendingCents, currency: section.account?.currency ?? "EUR"))")
                                .appFont(.caption, monospacedDigit: true)
                                .fixedSize(horizontal: !stacked, vertical: true)
                                .sensitive(.amounts)
                                .foregroundStyle(Theme.secondary)
                        }
                    }
                    #if os(macOS)
                    .padding(.trailing, stacked ? 0 : layout.amountTextInset)
                    #endif
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            #if os(macOS)
            // A missing account still has a title and bookings, but no signet.
            .padding(.leading, section.account == nil ? layout.textStart - ViewLayout.streamRowInset : 0)
            .padding(.horizontal, ViewLayout.streamRowInset)
            #else
            .padding(.horizontal, 14)
            #endif
            .padding(.vertical, 12)
            Rectangle().fill(Theme.border).frame(height: 1)
        }
        .modifier(DayCardSegment())
    }
}
