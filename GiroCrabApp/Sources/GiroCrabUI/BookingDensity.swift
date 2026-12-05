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

    /// Compact streams show their dates in the rows instead.
    var showsDatedDayHeaders: Bool { self != .compact }

    var verticalPadding: CGFloat {
        switch self {
        case .compact: 3
        case .standard: 4
        case .spacious: 7
        }
    }

    /// Spacious always shows the inline details; compact expands the selected row in
    /// place (#1748). Standard keeps its two lines: the inspector shows the details.
    func showsDetails(isActive: Bool) -> Bool {
        self == .spacious || (self == .compact && isActive)
    }

    /// Prefer the already cleaned text, avoiding a duplicate of the row title.
    func purpose(for booking: Booking) -> String {
        ListPurpose.text(for: booking) ?? ""
    }
}
