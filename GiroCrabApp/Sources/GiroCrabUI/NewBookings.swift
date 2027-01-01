import Foundation
import GiroCrabCore

/// One card of „Neue Umsätze“ (GitHub #352): an account and its unreviewed bookings.
struct NewBookingsSection: Identifiable, Equatable {
    let accountID: Int64
    /// nil for a booking whose account the sidebar does not list (archived, hidden).
    let account: Account?
    let title: String
    let bookings: [Booking]
    var id: Int64 { accountID }

    /// Sum of the card's pending bookings ("Vorgemerkt").
    var pendingCents: Int64 { bookings.filter(\.isPending).reduce(0) { $0 + $1.amountCents } }
}

/// A heading or an individually addressable row of the unread booking stream.
enum NewBookingsStreamItem: Identifiable {
    case heading(NewBookingsSection)
    /// The row tints start again in every account, so checking a booking shifts only the rows of its own account.
    case row(Booking, isLast: Bool, striped: Bool)

    var id: StreamSlot {
        switch self {
        case .heading(let section): .newBookingsHeading(section.id)
        case .row(let booking, _, _): .newBooking(booking.id)
        }
    }

    static func flatten(_ sections: [NewBookingsSection]) -> [Self] {
        var items: [Self] = []
        for section in sections {
            items.append(.heading(section))
            for (index, booking) in section.bookings.enumerated() {
                items.append(.row(booking, isLast: index == section.bookings.count - 1, striped: index % 2 == 1))
            }
        }
        return items
    }
}

enum NewBookings {
    /// Groups bookings by account: known accounts in sidebar order, then unknown ones
    /// in the order they first appear. Each section keeps the bookings' order.
    /// Checked bookings are left out: the previous list may still be on screen
    /// while the page loads in the background.
    /// `keeping`: a checked booking that still shows (the row the user just checked).
    static func sections(bookings: [Booking], accounts: [Account], keeping: Booking.ID? = nil) -> [NewBookingsSection] {
        let bookings = bookings.filter { !$0.checked || $0.id == keeping }
        let byAccount = Dictionary(grouping: bookings, by: \.accountId)
        var sections = accounts.compactMap { account in
            byAccount[account.id].map { NewBookingsSection(accountID: account.id, account: account, title: account.name, bookings: $0) }
        }
        let known = Set(accounts.map(\.id))
        var seen = Set<Int64>()
        for b in bookings where !known.contains(b.accountId) && seen.insert(b.accountId).inserted {
            sections.append(NewBookingsSection(accountID: b.accountId, account: nil, title: b.accountName, bookings: byAccount[b.accountId] ?? []))
        }
        return sections
    }
}
