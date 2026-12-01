import SwiftUI
import GiroCrabCore

/// Local presentation preference; never changes the vault or the booking filter.
enum BookingDensity: String, CaseIterable, Identifiable {
    case compact, standard, spacious

    static let defaultsKey = "bookingDensity"
    var id: String { rawValue }

    var title: String {
        switch self {
        case .compact: String(localized: "Kompakt")
        case .standard: String(localized: "Standard")
        case .spacious: String(localized: "Großzügig")
        }
    }

    var verticalPadding: CGFloat {
        switch self {
        case .compact: 3
        case .standard: 4
        case .spacious: 7
        }
    }

    /// Spacious always shows the inline details; compact and standard expand the
    /// selected row in place (#1748).
    func showsDetails(isActive: Bool) -> Bool {
        self == .spacious || isActive
    }

    /// Prefer the already cleaned text, avoiding a duplicate of the row title.
    func purpose(for booking: Booking) -> String {
        ListPurpose.text(for: booking) ?? ""
    }
}
